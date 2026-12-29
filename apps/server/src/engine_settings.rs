//! Goose engine settings: read and write `GOOSE_*` keys in the goose
//! `config.yaml` (same schema as the desktop host, compiled in from
//! `ui/src/settings/engine.json`, so one source of truth feeds both hosts).

use serde::Deserialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const MAX_CONFIG_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SettingDef {
    key: String,
    field: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    min: Option<u64>,
    #[serde(default)]
    min_exclusive: Option<f64>,
    #[serde(default)]
    max: Option<f64>,
    #[serde(default)]
    values: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct EngineSchema {
    settings: Vec<SettingDef>,
}

static SCHEMA: OnceLock<EngineSchema> = OnceLock::new();

fn schema() -> &'static EngineSchema {
    SCHEMA.get_or_init(|| {
        serde_json::from_str(include_str!("../../../ui/src/settings/engine.json"))
            .expect("engine.json must be valid")
    })
}

fn setting_def(key: &str) -> Option<&'static SettingDef> {
    schema().settings.iter().find(|def| def.key == key)
}

/// The external goose backend reads `config.yaml` from the goose config dir
/// (`~/.config/goose`, or `$XDG_CONFIG_HOME/goose`).
pub fn config_path() -> Result<PathBuf, String> {
    Ok(crate::prompts::config_dir()?.join("config.yaml"))
}

fn read_config_text(path: &Path) -> Result<String, String> {
    match fs::read(path) {
        Ok(bytes) if bytes.len() as u64 > MAX_CONFIG_BYTES => Err("配置文件超过 1 MiB".to_string()),
        Ok(bytes) => {
            String::from_utf8(bytes).map_err(|error| format!("配置文件不是 UTF-8：{error}"))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(format!("无法读取配置：{error}")),
    }
}

fn read_value(content: &str, key: &str) -> String {
    let prefix = format!("{key}:");
    for line in content.lines() {
        // Top-level keys start at column 0; nested keys must not satisfy the read.
        if let Some(rest) = line.strip_prefix(&prefix) {
            let value = rest.trim().trim_matches('"').trim();
            if !value.is_empty() {
                return value.to_string();
            }
        }
    }
    String::new()
}

fn validate_setting_value(def: &SettingDef, value: &str) -> Result<(), String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let invalid = || format!("设置值无效：{}={trimmed}", def.key);
    if trimmed.chars().any(char::is_control) {
        return Err(invalid());
    }
    match def.kind.as_str() {
        "bool" => {
            if !matches!(trimmed, "true" | "false" | "1" | "0") {
                return Err(invalid());
            }
        }
        "int" => {
            let parsed: u64 = trimmed.parse().map_err(|_| invalid())?;
            if def.min.is_some_and(|min| parsed < min) {
                return Err(invalid());
            }
        }
        "number" => {
            let parsed: f64 = trimmed.parse().map_err(|_| invalid())?;
            if def.min_exclusive.is_some_and(|min| parsed <= min) {
                return Err(invalid());
            }
            if def.max.is_some_and(|max| parsed > max) {
                return Err(invalid());
            }
        }
        "url" => {
            if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
                return Err(invalid());
            }
        }
        "enum" if !def.values.iter().any(|candidate| candidate == trimmed) => {
            return Err(invalid());
        }
        _ => {}
    }
    Ok(())
}

fn update_setting_content(content: &str, key: &str, value: &str) -> String {
    let newline = if content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let prefix = format!("{key}:");
    let mut lines: Vec<String> = content
        .lines()
        .filter(|line| !line.starts_with(&prefix))
        .map(str::to_string)
        .collect();
    let trimmed = value.trim();
    if !trimmed.is_empty() {
        lines.push(format!("{key}: {trimmed}"));
    }
    let mut output = lines.join(newline);
    if !output.is_empty() && !output.ends_with(newline) {
        output.push_str(newline);
    }
    output
}

/// Every schema field with its stored value (empty when unset or missing).
pub fn read(config_path: &Path) -> Result<BTreeMap<String, String>, String> {
    let content = read_config_text(config_path)?;
    Ok(schema()
        .settings
        .iter()
        .map(|def| (def.field.clone(), read_value(&content, &def.key)))
        .collect())
}

pub fn save(config_path: &Path, key: &str, value: &str) -> Result<(), String> {
    let Some(def) = setting_def(key) else {
        return Err("不支持的设置项".to_string());
    };
    validate_setting_value(def, value)?;
    let content = read_config_text(config_path)?;
    let output = update_setting_content(&content, key, value);
    if let Some(parent) = config_path.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("无法创建配置目录：{error}"))?;
    }
    fs::write(config_path, output).map_err(|error| format!("无法保存配置：{error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("siduo-serve-engine-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn reads_saves_and_clears_settings() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("config.yaml");
        // Missing file: every field reads as empty.
        let initial = read(&path).unwrap();
        assert_eq!(initial["maxTurns"], "");
        assert!(initial.contains_key("maxTurns"));

        save(&path, "GOOSE_MAX_TURNS", "25").unwrap();
        save(&path, "GOOSE_AUTO_EFFORT_ENABLED", "true").unwrap();
        let values = read(&path).unwrap();
        assert_eq!(values["maxTurns"], "25");
        assert_eq!(values["autoEffortEnabled"], "true");

        // Saving again replaces the top-level key in place.
        save(&path, "GOOSE_MAX_TURNS", "40").unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("GOOSE_MAX_TURNS:").count(), 1);
        assert!(text.contains("GOOSE_MAX_TURNS: 40"));

        // Empty value removes the key.
        save(&path, "GOOSE_MAX_TURNS", "").unwrap();
        assert_eq!(read(&path).unwrap()["maxTurns"], "");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn validates_keys_and_values() {
        let dir = temp_dir("invalid");
        let path = dir.join("config.yaml");
        assert_eq!(
            save(&path, "NOT_A_SETTING", "x").unwrap_err(),
            "不支持的设置项"
        );
        assert!(save(&path, "GOOSE_AUTO_COMPACT_THRESHOLD", "2")
            .unwrap_err()
            .contains("设置值无效"));
        assert!(save(&path, "GOOSE_AUTO_COMPACT_THRESHOLD", "0")
            .unwrap_err()
            .contains("设置值无效"));
        assert!(save(&path, "GOOSE_AUTO_COMPACT_THRESHOLD", "0.5").is_ok());
        assert!(save(&path, "GOOSE_MAX_TURNS", "0")
            .unwrap_err()
            .contains("设置值无效"));
        assert!(!path.exists() || read(&path).unwrap()["autoCompactThreshold"] == "0.5");
        let _ = fs::remove_dir_all(&dir);
    }
}
