//! Redaction rules for the server host: the same 10 built-in token patterns as
//! the desktop host plus optional user regexes from `redaction.yaml` in the
//! goose config directory. The server applies them to its own log output; tool
//! output redaction parity for the external ACP backend is tracked separately.

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub const MAX_PATTERNS: usize = 50;
pub const MAX_PATTERN_LEN: usize = 500;
pub const MAX_PREVIEW_CHARS: usize = 100_000;
const MAX_RULES_FILE_BYTES: u64 = 256 * 1024;

/// Single source of truth — parsed at compile time from `scripts/redaction_patterns.json`.
/// Do not edit patterns inline; update the JSON file and rebuild.
#[derive(serde::Deserialize)]
struct RedactionManifest {
    patterns: Vec<String>,
}

/// Built-in token patterns from the shared manifest.
pub fn builtin_patterns() -> Vec<&'static str> {
    static MANIFEST: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
        let manifest: RedactionManifest = serde_json::from_str(include_str!(
            "../../../scripts/redaction_patterns.json"
        ))
        .expect("valid redaction patterns manifest");
        manifest.patterns
    });
    MANIFEST.iter().map(|s| s.as_str()).collect()
}

#[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct RedactionRules {
    #[serde(default)]
    pub patterns: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RedactionInfo {
    pub patterns: Vec<String>,
    pub builtin: Vec<String>,
    pub path: String,
}

/// `redaction.yaml` sits next to goose's `config.yaml` in the goose config dir
/// (the same file the desktop host's patched goose reads).
pub fn rules_path() -> Result<PathBuf, String> {
    Ok(crate::prompts::config_dir()?.join("redaction.yaml"))
}

pub fn builtin() -> Vec<String> {
    builtin_patterns().iter().map(|p| p.to_string()).collect()
}

pub fn normalize_patterns(patterns: &[String]) -> Result<Vec<String>, String> {
    if patterns.len() > MAX_PATTERNS {
        return Err(format!("自定义规则最多 {MAX_PATTERNS} 条"));
    }
    let mut normalized: Vec<String> = Vec::new();
    for (index, pattern) in patterns.iter().enumerate() {
        let pattern = pattern.trim();
        if pattern.is_empty() {
            continue;
        }
        if pattern.len() > MAX_PATTERN_LEN {
            return Err(format!(
                "第 {} 条规则超过 {MAX_PATTERN_LEN} 字符",
                index + 1
            ));
        }
        Regex::new(pattern).map_err(|error| format!("第 {} 条规则无效：{error}", index + 1))?;
        if !normalized.iter().any(|existing| existing == pattern) {
            normalized.push(pattern.to_string());
        }
    }
    if normalized.len() > MAX_PATTERNS {
        return Err(format!("自定义规则最多 {MAX_PATTERNS} 条"));
    }
    Ok(normalized)
}

fn read_rules_from(path: &Path) -> Result<RedactionRules, String> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(RedactionRules::default())
        }
        Err(error) => return Err(format!("无法读取 redaction.yaml：{error}")),
    };
    if bytes.len() as u64 > MAX_RULES_FILE_BYTES {
        return Err("redaction.yaml 超过 256 KiB".to_string());
    }
    let text = String::from_utf8(bytes).map_err(|error| error.to_string())?;
    serde_yaml::from_str(&text).map_err(|error| format!("无法解析 redaction.yaml：{error}"))
}

fn info(path: &Path, patterns: Vec<String>) -> RedactionInfo {
    RedactionInfo {
        patterns,
        builtin: builtin(),
        path: path.display().to_string(),
    }
}

pub fn get() -> Result<RedactionInfo, String> {
    let path = rules_path()?;
    let rules = read_rules_from(&path)?;
    Ok(info(&path, rules.patterns))
}

pub fn save(patterns: &[String]) -> Result<RedactionInfo, String> {
    let path = rules_path()?;
    let normalized = normalize_patterns(patterns)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let rules = RedactionRules {
        patterns: normalized.clone(),
    };
    let text = serde_yaml::to_string(&rules).map_err(|error| error.to_string())?;
    fs::write(&path, text).map_err(|error| format!("无法保存 redaction.yaml：{error}"))?;
    invalidate_cache();
    Ok(info(&path, normalized))
}

pub fn preview(text: &str, patterns: &[String]) -> Result<String, String> {
    if text.chars().count() > MAX_PREVIEW_CHARS {
        return Err(format!("测试文本最多 {MAX_PREVIEW_CHARS} 字符"));
    }
    let patterns = normalize_patterns(patterns)?;
    let mut regexes: Vec<Regex> = builtin_patterns()
        .iter()
        .filter_map(|pattern| Regex::new(pattern).ok())
        .collect();
    for pattern in patterns {
        regexes.push(Regex::new(&pattern).map_err(|error| error.to_string())?);
    }
    Ok(redact_with(&regexes, text))
}

/// Masks every match with one `*` per matched character range length, the same
/// behavior as the desktop `redact_with` (byte length of the match).
pub fn redact_with(patterns: &[Regex], text: &str) -> String {
    let mut output = text.to_string();
    for pattern in patterns {
        output = pattern
            .replace_all(&output, |captures: &regex::Captures<'_>| {
                "*".repeat(captures[0].len())
            })
            .into_owned();
    }
    output
}

struct CachedRules {
    stamp: Option<(u64, Option<std::time::SystemTime>)>,
    regexes: Vec<Regex>,
}

static CACHE: OnceLock<Mutex<Option<CachedRules>>> = OnceLock::new();

fn invalidate_cache() {
    if let Some(cache) = CACHE.get() {
        if let Ok(mut guard) = cache.lock() {
            *guard = None;
        }
    }
}

/// Built-in patterns plus the user's custom rules, cached against the rules
/// file's size and mtime. A missing/corrupt/oversized file falls back to the
/// built-in patterns so redaction never fails because of user rules.
pub fn active_patterns() -> Vec<Regex> {
    let path = match rules_path() {
        Ok(path) => path,
        Err(_) => {
            return builtin_patterns()
                .iter()
                .filter_map(|pattern| Regex::new(pattern).ok())
                .collect()
        }
    };
    let stamp = fs::metadata(&path)
        .ok()
        .map(|meta| (meta.len(), meta.modified().ok()));
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock() {
        if let Some(cached) = guard.as_ref() {
            if cached.stamp == stamp {
                return cached.regexes.clone();
            }
        }
    }
    let mut regexes: Vec<Regex> = builtin_patterns()
        .iter()
        .filter_map(|pattern| Regex::new(pattern).ok())
        .collect();
    if let Ok(rules) = read_rules_from(&path) {
        if let Ok(normalized) = normalize_patterns(&rules.patterns) {
            for pattern in normalized {
                if let Ok(regex) = Regex::new(&pattern) {
                    regexes.push(regex);
                }
            }
        }
    }
    if let Ok(mut guard) = cache.lock() {
        *guard = Some(CachedRules {
            stamp,
            regexes: regexes.clone(),
        });
    }
    regexes
}

/// Applies built-in plus custom rules to a log line.
pub fn redact_text(text: &str) -> String {
    redact_with(&active_patterns(), text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_and_custom_patterns_mask_text() {
        let patterns = normalize_patterns(&[
            "  secret-[0-9]+  ".to_string(),
            "".to_string(),
            "secret-[0-9]+".to_string(),
        ])
        .unwrap();
        assert_eq!(patterns, vec!["secret-[0-9]+"]);
        let preview = preview(
            "token sk-abcdefghijklmnopqrstuvwxyz and secret-42",
            &patterns,
        )
        .unwrap();
        assert!(!preview.contains("sk-abcdefghijklmnopqrstuvwxyz"));
        assert!(!preview.contains("secret-42"));
        assert!(preview.contains(" and "));
        assert!(preview.contains('*'));
    }

    #[test]
    fn rejects_invalid_rules() {
        assert!(normalize_patterns(&["(".to_string()]).is_err());
        assert!(normalize_patterns(&["x".repeat(MAX_PATTERN_LEN + 1)]).is_err());
        assert!(normalize_patterns(&vec!["x".to_string(); MAX_PATTERNS + 1]).is_err());
        assert!(preview(&"x".repeat(MAX_PREVIEW_CHARS + 1), &[]).is_err());
    }
}
