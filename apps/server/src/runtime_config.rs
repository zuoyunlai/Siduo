use crate::logging::LogSink;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// Mirrors `ui/src/features.ts` (`FEATURE_DEFINITIONS`). Only these IDs are
/// forwarded to the browser; unknown IDs are dropped.
const KNOWN_FEATURES: [&str; 16] = [
    "AttentionCenter",
    "ContextChips",
    "Elicitation",
    "SymbolIndex",
    "LspDiagnostics",
    "SubagentTasks",
    "Dictation",
    "Preview",
    "LocalControl",
    "Terminal",
    "ExternalBackend",
    "RemoteWorkspace",
    "MultiBackend",
    "SharedLibrary",
    "SiduoMcp",
    "TerminalBackend",
];

#[derive(Clone, Debug, Serialize)]
pub struct Branding {
    pub name: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeConfig {
    pub version: String,
    pub read_only: bool,
    pub branding: Branding,
    pub features: BTreeMap<String, bool>,
}

impl RuntimeConfig {
    pub fn default_with(read_only: bool) -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION").to_string(),
            read_only,
            branding: Branding {
                name: "司舵".to_string(),
            },
            features: BTreeMap::new(),
        }
    }

    /// Optional `<data-dir>/config.json`. Missing → defaults. Malformed or
    /// wrongly typed → defaults + warning; never blocks startup (FR-009).
    pub fn load(data_dir: &Path, default_read_only: bool, log: &LogSink) -> Self {
        let path = data_dir.join("config.json");
        let raw = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Self::default_with(default_read_only);
            }
            Err(error) => {
                log.warn(
                    "config",
                    &format!("无法读取 {}：{error}；使用默认配置", path.display()),
                );
                return Self::default_with(default_read_only);
            }
        };
        match Self::parse(&raw, default_read_only) {
            Ok(config) => config,
            Err(error) => {
                log.warn(
                    "config",
                    &format!("{} 配置非法（{error}），已回退默认配置", path.display()),
                );
                Self::default_with(default_read_only)
            }
        }
    }

    fn parse(raw: &str, default_read_only: bool) -> Result<Self, String> {
        let value: Value =
            serde_json::from_str(raw).map_err(|error| format!("JSON 解析失败：{error}"))?;
        let object = value.as_object().ok_or("顶层必须是对象")?;
        let mut config = Self::default_with(default_read_only);

        if let Some(read_only) = object.get("readOnly") {
            config.read_only = read_only.as_bool().ok_or("readOnly 必须是布尔值")?;
        }
        if let Some(branding) = object.get("branding") {
            let branding = branding.as_object().ok_or("branding 必须是对象")?;
            if let Some(name) = branding.get("name") {
                let name = name.as_str().ok_or("branding.name 必须是字符串")?.trim();
                if name.is_empty()
                    || name.chars().count() > 64
                    || name.chars().any(|ch| ch.is_control())
                {
                    return Err("branding.name 不合法".to_string());
                }
                config.branding.name = name.to_string();
            }
        }
        if let Some(features) = object.get("features") {
            let features = features.as_object().ok_or("features 必须是对象")?;
            for (key, value) in features {
                if !KNOWN_FEATURES.contains(&key.as_str()) {
                    continue;
                }
                let enabled = value
                    .as_bool()
                    .ok_or_else(|| format!("features.{key} 必须是布尔值"))?;
                config.features.insert(key.clone(), enabled);
            }
        }
        Ok(config)
    }

    pub fn to_json(&self, workspace: Option<&str>) -> Value {
        let mut value =
            serde_json::to_value(self).unwrap_or_else(|_| Value::Object(Default::default()));
        if let Some(object) = value.as_object_mut() {
            object.insert("capabilities".to_string(), capabilities());
        }
        if let Some(workspace) = workspace {
            if let Some(object) = value.as_object_mut() {
                object.insert(
                    "workspace".to_string(),
                    Value::String(workspace.to_string()),
                );
            }
        }
        value
    }

    /// Applies a settings patch from `POST /api/settings`. Only `readOnly`
    /// and `features` are accepted; unknown top-level keys, unknown feature
    /// IDs and non-boolean values are rejected. A patch that changes nothing
    /// is also rejected. On success the next configuration is written to
    /// `<data-dir>/config.json` and becomes the in-memory configuration.
    pub fn update_from_json(&mut self, raw: &str, data_dir: &Path) -> Result<(), String> {
        let value: Value =
            serde_json::from_str(raw).map_err(|error| format!("JSON 解析失败：{error}"))?;
        let object = value.as_object().ok_or("顶层必须是对象")?;
        for key in object.keys() {
            if key != "readOnly" && key != "features" {
                return Err(format!("不支持的设置项：{key}"));
            }
        }
        let mut next = self.clone();
        let mut changed = false;
        if let Some(read_only) = object.get("readOnly") {
            let read_only = read_only.as_bool().ok_or("readOnly 必须是布尔值")?;
            if read_only != next.read_only {
                changed = true;
            }
            next.read_only = read_only;
        }
        if let Some(features) = object.get("features") {
            let features = features.as_object().ok_or("features 必须是对象")?;
            for (key, value) in features {
                if !KNOWN_FEATURES.contains(&key.as_str()) {
                    return Err(format!("未知的能力标识：{key}"));
                }
                let enabled = value
                    .as_bool()
                    .ok_or_else(|| format!("features.{key} 必须是布尔值"))?;
                if next.features.get(key).copied() != Some(enabled) {
                    changed = true;
                }
                next.features.insert(key.clone(), enabled);
            }
        }
        if !changed {
            return Err("没有可保存的变更".to_string());
        }
        let persisted = json!({
            "readOnly": next.read_only,
            "branding": { "name": next.branding.name },
            "features": next.features,
        });
        fs::create_dir_all(data_dir).map_err(|error| format!("无法创建设置目录：{error}"))?;
        let path = data_dir.join("config.json");
        let text = serde_json::to_string_pretty(&persisted)
            .map_err(|error| format!("无法序列化配置：{error}"))?;
        fs::write(&path, format!("{text}\n"))
            .map_err(|error| format!("无法写入 {}：{error}", path.display()))?;
        *self = next;
        Ok(())
    }
}

/// What the web host can do for the browser UI. Declared by the server
/// instead of inferred from "is this Tauri": only settings is wired so far;
/// the rest stay false until the matching server routes exist.
pub fn capabilities() -> Value {
    json!({
        "desktop": false,
        "settings": true,
        "backends": true,
        "workspaceCreate": true,
        "git": true,
        "workspaceWrite": true,
        "workspaceFiles": true,
        "fileSearch": true,
        "notifications": false,
        "openPath": false,
        "pairing": false,
        "localControl": false,
        "preview": false,
        "voice": true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_config_and_filters_unknown_features() {
        let raw = r#"{
            "readOnly": true,
            "branding": {"name": "MySiduo"},
            "features": {"Terminal": false, "Preview": true, "NotAFeature": true}
        }"#;
        let config = RuntimeConfig::parse(raw, false).unwrap();
        assert!(config.read_only);
        assert_eq!(config.branding.name, "MySiduo");
        assert_eq!(config.features.get("Terminal"), Some(&false));
        assert_eq!(config.features.get("Preview"), Some(&true));
        assert!(!config.features.contains_key("NotAFeature"));
    }

    #[test]
    fn rejects_wrong_types_and_bad_branding() {
        assert!(RuntimeConfig::parse(r#"{"readOnly":"yes"}"#, false).is_err());
        assert!(RuntimeConfig::parse(r#"{"branding":{"name":""}}"#, false).is_err());
        assert!(RuntimeConfig::parse(r#"{"features":{"Terminal":"no"}}"#, false).is_err());
        assert!(RuntimeConfig::parse("not json", false).is_err());
    }

    #[test]
    fn json_includes_workspace_only_when_given() {
        let config = RuntimeConfig::default_with(false);
        let without = config.to_json(None);
        assert!(without.get("workspace").is_none());
        let with = config.to_json(Some("/tmp/ws"));
        assert_eq!(
            with.get("workspace").and_then(Value::as_str),
            Some("/tmp/ws")
        );
    }

    #[test]
    fn json_declares_server_capabilities() {
        let config = RuntimeConfig::default_with(false);
        let value = config.to_json(None);
        let caps = value
            .get("capabilities")
            .and_then(Value::as_object)
            .expect("capabilities object");
        assert_eq!(caps.get("settings").and_then(Value::as_bool), Some(true));
        assert_eq!(caps.get("desktop").and_then(Value::as_bool), Some(false));
        assert_eq!(
            caps.get("workspaceFiles").and_then(Value::as_bool),
            Some(true)
        );
        assert_eq!(caps.get("fileSearch").and_then(Value::as_bool), Some(true));
        assert_eq!(caps.get("voice").and_then(Value::as_bool), Some(true));
    }

    #[test]
    fn update_persists_and_reloads() {
        let dir =
            std::env::temp_dir().join(format!("siduo-runtime-config-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let mut config = RuntimeConfig::default_with(false);
        config
            .update_from_json(
                r#"{"readOnly": true, "features": {"Preview": false}}"#,
                &dir,
            )
            .unwrap();
        assert!(config.read_only);
        assert_eq!(config.features.get("Preview"), Some(&false));

        let raw = fs::read_to_string(dir.join("config.json")).unwrap();
        let reloaded = RuntimeConfig::parse(&raw, false).unwrap();
        assert!(reloaded.read_only);
        assert_eq!(reloaded.features.get("Preview"), Some(&false));
        assert_eq!(reloaded.branding.name, "司舵");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_rejects_bad_patches() {
        let dir =
            std::env::temp_dir().join(format!("siduo-runtime-config-bad-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut config = RuntimeConfig::default_with(false);

        // Unknown key, unknown feature, wrong type, empty patch, no change.
        assert!(config
            .update_from_json(r#"{"branding": {"name": "x"}}"#, &dir)
            .is_err());
        assert!(config
            .update_from_json(r#"{"features": {"NotAFeature": true}}"#, &dir)
            .is_err());
        assert!(config
            .update_from_json(r#"{"readOnly": "yes"}"#, &dir)
            .is_err());
        assert!(config.update_from_json("{}", &dir).is_err());
        assert!(config
            .update_from_json(r#"{"readOnly": false}"#, &dir)
            .is_err());
        assert!(config.update_from_json("not json", &dir).is_err());
        assert!(!config.read_only);
        assert!(config.features.is_empty());
        assert!(!dir.join("config.json").exists());
    }
}
