use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

pub const MAX_PATTERNS: usize = 50;
pub const MAX_PATTERN_LEN: usize = 500;
pub const MAX_PREVIEW_CHARS: usize = 100_000;
const MAX_RULES_FILE_BYTES: usize = 256 * 1024;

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

fn config_dir() -> Result<PathBuf, String> {
    Ok(crate::data_root()?
        .join("goose-home")
        .join("Block")
        .join("goose")
        .join("config"))
}

#[cfg(test)]
thread_local! {
    static RULES_PATH_OVERRIDE: std::cell::RefCell<Option<PathBuf>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn set_rules_path_override(path: Option<PathBuf>) {
    RULES_PATH_OVERRIDE.with(|cell| {
        *cell.borrow_mut() = path;
    });
}

fn rules_path() -> Result<PathBuf, String> {
    #[cfg(test)]
    {
        let override_path = RULES_PATH_OVERRIDE.with(|cell| cell.borrow().clone());
        if let Some(path) = override_path {
            return Ok(path);
        }
    }
    Ok(config_dir()?.join("redaction.yaml"))
}

pub fn normalize_patterns(patterns: &[String]) -> Result<Vec<String>, String> {
    if patterns.len() > MAX_PATTERNS {
        return Err(format!("自定义规则最多 {MAX_PATTERNS} 条"));
    }
    let mut normalized = Vec::new();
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
        regex::Regex::new(pattern)
            .map_err(|error| format!("第 {} 条规则无效：{error}", index + 1))?;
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
    let bytes = match crate::fsutil::read_capped(path, MAX_RULES_FILE_BYTES) {
        Ok(crate::fsutil::CappedRead::Missing) => return Ok(RedactionRules::default()),
        Ok(crate::fsutil::CappedRead::TooLarge) => {
            return Err("redaction.yaml 超过 256 KiB".to_string())
        }
        Ok(crate::fsutil::CappedRead::Loaded(bytes)) => bytes,
        Err(error) => return Err(error.to_string()),
    };
    let text = String::from_utf8(bytes).map_err(|error| error.to_string())?;
    serde_yaml::from_str(&text).map_err(|error| format!("无法解析 redaction.yaml：{error}"))
}

fn write_rules_to(path: &Path, rules: &RedactionRules) -> Result<(), String> {
    let text = serde_yaml::to_string(rules).map_err(|error| error.to_string())?;
    crate::fsutil::atomic_write(path, text.as_bytes()).map_err(|error| error.to_string())
}

fn builtin_patterns() -> Vec<String> {
    crate::redaction::default_patterns()
        .iter()
        .map(|pattern| pattern.as_str().to_string())
        .collect()
}

fn info(path: &Path, patterns: Vec<String>) -> RedactionInfo {
    RedactionInfo {
        patterns,
        builtin: builtin_patterns(),
        path: path.display().to_string(),
    }
}

struct CachedCustom {
    path: PathBuf,
    stamp: Option<(u64, Option<std::time::SystemTime>)>,
    regexes: Vec<regex::Regex>,
}

static CUSTOM_CACHE: LazyLock<Mutex<Option<CachedCustom>>> = LazyLock::new(|| Mutex::new(None));

fn file_stamp(path: &Path) -> Option<(u64, Option<std::time::SystemTime>)> {
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.len(), metadata.modified().ok()))
}

pub(crate) fn invalidate_custom_cache() {
    if let Ok(mut cache) = CUSTOM_CACHE.lock() {
        *cache = None;
    }
}

/// Custom regexes from `redaction.yaml`, cached against the file's size and
/// modification time. A missing, unreadable, corrupt or oversized file falls
/// back to no custom rules so host paths that redact never fail because of it.
fn custom_regexes() -> Vec<regex::Regex> {
    let Ok(path) = rules_path() else {
        return Vec::new();
    };
    let stamp = file_stamp(&path);
    if let Ok(cache) = CUSTOM_CACHE.lock() {
        if let Some(cached) = cache.as_ref() {
            if cached.path == path && cached.stamp == stamp {
                return cached.regexes.clone();
            }
        }
    }
    let regexes = match read_rules_from(&path) {
        Ok(rules) => normalize_patterns(&rules.patterns)
            .unwrap_or_default()
            .iter()
            .filter_map(|pattern| regex::Regex::new(pattern).ok())
            .collect(),
        Err(_) => Vec::new(),
    };
    if let Ok(mut cache) = CUSTOM_CACHE.lock() {
        *cache = Some(CachedCustom {
            path,
            stamp,
            regexes: regexes.clone(),
        });
    }
    regexes
}

pub(crate) fn has_custom_rules() -> bool {
    !custom_regexes().is_empty()
}

/// Built-in patterns plus the user's `redaction.yaml` patterns, in that order.
pub(crate) fn active_patterns() -> Vec<regex::Regex> {
    let mut patterns = crate::redaction::default_patterns().to_vec();
    patterns.extend(custom_regexes());
    patterns
}

#[tauri::command]
pub fn get_redaction_rules() -> Result<RedactionInfo, String> {
    let path = rules_path()?;
    let rules = read_rules_from(&path)?;
    Ok(info(&path, rules.patterns))
}

#[tauri::command]
pub fn save_redaction_rules(patterns: Vec<String>) -> Result<RedactionInfo, String> {
    let path = rules_path()?;
    let patterns = normalize_patterns(&patterns)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    write_rules_to(
        &path,
        &RedactionRules {
            patterns: patterns.clone(),
        },
    )?;
    invalidate_custom_cache();
    Ok(info(&path, patterns))
}

#[tauri::command]
pub fn preview_redaction(text: String, patterns: Vec<String>) -> Result<String, String> {
    if text.len() > MAX_PREVIEW_CHARS {
        return Err(format!("测试文本最多 {MAX_PREVIEW_CHARS} 字符"));
    }
    let patterns = normalize_patterns(&patterns)?;
    let mut regexes = crate::redaction::default_patterns().to_vec();
    for pattern in patterns {
        regexes.push(regex::Regex::new(&pattern).map_err(|error| error.to_string())?);
    }
    Ok(crate::redaction::redact_with(&regexes, &text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("siduo-redaction-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn normalizes_and_validates_patterns() {
        let patterns = normalize_patterns(&[
            "  secret-[0-9]+  ".to_string(),
            "".to_string(),
            "secret-[0-9]+".to_string(),
            "internal-[A-Z]+".to_string(),
        ])
        .unwrap();
        assert_eq!(patterns, vec!["secret-[0-9]+", "internal-[A-Z]+"]);

        assert!(normalize_patterns(&["(".to_string()]).is_err());
        assert!(normalize_patterns(&["x".repeat(MAX_PATTERN_LEN + 1)]).is_err());
        assert!(normalize_patterns(&vec!["x".to_string(); MAX_PATTERNS + 1]).is_err());
    }

    #[test]
    fn round_trips_the_yaml_file() {
        let dir = temp_dir("yaml");
        let path = dir.join("redaction.yaml");
        let rules = RedactionRules {
            patterns: vec!["secret-[0-9]+".to_string()],
        };

        write_rules_to(&path, &rules).unwrap();

        assert_eq!(read_rules_from(&path).unwrap(), rules);
        std::fs::write(&path, "patterns: [").unwrap();
        assert!(read_rules_from(&path).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn previews_builtin_and_custom_patterns() {
        let output = preview_redaction(
            "ghp_1234567890abcdefghijklmnopqrstuvwxyz secret-1234".to_string(),
            vec!["secret-[0-9]+".to_string()],
        )
        .unwrap();

        assert!(!output.contains("ghp_1234567890abcdefghijklmnopqrstuvwxyz"));
        assert!(!output.contains("secret-1234"));
        assert!(output.contains(&"*".repeat(40)));
        assert!(output.contains(&"*".repeat("secret-1234".len())));
    }

    #[test]
    fn rejects_invalid_preview_inputs() {
        assert!(preview_redaction("x".to_string(), vec!["(".to_string()]).is_err());
        assert!(preview_redaction("x".repeat(MAX_PREVIEW_CHARS + 1), vec![]).is_err());
    }

    #[test]
    fn rejects_an_oversized_rules_file() {
        let dir = temp_dir("oversized");
        let path = dir.join("redaction.yaml");
        std::fs::write(&path, vec![b' '; MAX_RULES_FILE_BYTES + 1]).unwrap();
        assert!(read_rules_from(&path).is_err());
        std::fs::remove_dir_all(dir).ok();
    }
}
