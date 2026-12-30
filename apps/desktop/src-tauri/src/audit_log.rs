//! Structured, secret-free audit events shared with the bundled sidecar.
//!
//! Events are JSON lines written to
//! `<data_root>/logs/siduo-audit-YYYY-MM-DD.log`, which the existing log
//! viewer lists and reads like any other daily log. Never pass secret values
//! (only names, decisions, rules and match counts).

use serde_json::{Map, Value};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

pub const AUDIT_LOG_DIR_ENV: &str = "SIDUO_AUDIT_LOG_DIR";
static AUDIT_DIR: OnceLock<PathBuf> = OnceLock::new();
static WRITE_LOCK: Mutex<()> = Mutex::new(());

pub fn init(dir: PathBuf) {
    let _ = AUDIT_DIR.set(dir);
}

pub fn audit_log_name(date: &str) -> String {
    format!("siduo-audit-{date}.log")
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn append_line(path: &Path, line: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{line}")
}

pub fn append_to_dir(
    dir: &Path,
    source: &str,
    event: &str,
    fields: Map<String, Value>,
) -> std::io::Result<()> {
    let date = crate::logging::local_date();
    let path = dir.join(audit_log_name(&date));
    let mut object = Map::new();
    object.insert("ts".to_string(), Value::from(now_secs()));
    object.insert("source".to_string(), Value::from(source));
    object.insert("event".to_string(), Value::from(event));
    object.extend(fields);
    let line = Value::Object(object).to_string();
    let _guard = WRITE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    append_line(&path, &line)
}

/// Append one host-side audit event. No-op until `init` ran.
pub fn record_host(event: &str, fields: Value) {
    let Some(dir) = AUDIT_DIR.get() else {
        return;
    };
    let fields = fields.as_object().cloned().unwrap_or_default();
    let _ = append_to_dir(dir, "host", event, fields);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("siduo-audit-log-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn appends_json_lines_with_required_fields() {
        let dir = temp_dir("append");
        let fields = json!({ "name": "OPENAI_API_KEY" })
            .as_object()
            .cloned()
            .unwrap();
        append_to_dir(&dir, "host", "secret_broker_served", fields.clone()).unwrap();
        append_to_dir(&dir, "goose", "redaction", Map::new()).unwrap();

        let entries: Vec<Value> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| std::fs::read_to_string(entry.path()).unwrap())
            .flat_map(|text| {
                text.lines()
                    .map(|line| serde_json::from_str::<Value>(line).unwrap())
                    .collect::<Vec<_>>()
            })
            .collect();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0]["source"], "host");
        assert_eq!(entries[0]["event"], "secret_broker_served");
        assert_eq!(entries[0]["name"], "OPENAI_API_KEY");
        assert!(entries[0]["ts"].as_u64().is_some());
        assert_eq!(entries[1]["source"], "goose");
        assert_eq!(entries[1]["event"], "redaction");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
