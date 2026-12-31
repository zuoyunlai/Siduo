//! Governance configuration file (NFR-006: internal switches are config files,
//! never a user-facing "turn governance off" toggle).
//!
//! `<data root>/governance.json` may carry
//!
//! ```json
//! { "semantic": { "mode": "compare" } }
//! ```
//!
//! `compare` keeps the decision in the audit stream and in the approval notice
//! but does not answer the upstream request itself — the gray-release mode used
//! while the built-in goose policy still evaluates. Missing or unreadable
//! configuration means `enforce`: a broken config never weakens governance.

use serde_json::Value;
use std::path::Path;

pub(crate) const CONFIG_FILE: &str = "governance.json";
const MAX_CONFIG_BYTES: u64 = 16 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SemanticMode {
    Enforce,
    Compare,
}

pub(crate) fn semantic_mode(root: Option<&Path>) -> SemanticMode {
    let Some(root) = root else {
        return SemanticMode::Enforce;
    };
    let path = root.join(CONFIG_FILE);
    let Ok(metadata) = std::fs::metadata(&path) else {
        return SemanticMode::Enforce;
    };
    if metadata.len() > MAX_CONFIG_BYTES {
        crate::log_warn!("governance", "governance.json is too large; enforcing");
        return SemanticMode::Enforce;
    }
    let Ok(text) = std::fs::read_to_string(&path) else {
        return SemanticMode::Enforce;
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        crate::log_warn!("governance", "governance.json is not valid JSON; enforcing");
        return SemanticMode::Enforce;
    };
    match value.pointer("/semantic/mode").and_then(Value::as_str) {
        Some("compare") => SemanticMode::Compare,
        _ => SemanticMode::Enforce,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "siduo-governance-config-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn defaults_to_enforce_and_never_downgrades_on_bad_config() {
        let root = temp_root("default");
        assert_eq!(semantic_mode(Some(&root)), SemanticMode::Enforce);
        std::fs::write(root.join(CONFIG_FILE), "{ not json").unwrap();
        assert_eq!(semantic_mode(Some(&root)), SemanticMode::Enforce);
        std::fs::write(root.join(CONFIG_FILE), r#"{"semantic":{"mode":"compare"}}"#).unwrap();
        assert_eq!(semantic_mode(Some(&root)), SemanticMode::Compare);
        std::fs::write(root.join(CONFIG_FILE), r#"{"semantic":{"mode":"off"}}"#).unwrap();
        assert_eq!(
            semantic_mode(Some(&root)),
            SemanticMode::Enforce,
            "unknown modes are not a way to disable governance"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
