//! Governance audit stream (tool-governance-gateway FR-012).
//!
//! One JSON line per governance decision in `<data root>/governance-audit.jsonl`.
//! Append-only with a single rotated backup; a corrupt existing file only makes
//! the report read fewer lines, it never blocks startup or recording.
//!
//! The line fields are fixed: `{ts, backendId, transport, tier, kind, ruleId,
//! intentHash, outcome, actor}`. `actor` answers *who produced the outcome*
//! (`host` auto-answer, `human` dialog decision, `rule` evaluator rejection).
//! Command text, file content, prompts and credentials are never written — only
//! a rule ID, a short intent hash and one of the three actor names.

use serde_json::{json, Value};
use std::collections::VecDeque;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) const AUDIT_FILE: &str = "governance-audit.jsonl";
pub(crate) const ROTATED_FILE: &str = "governance-audit.1.jsonl";
/// Rotate before the file grows past this size; one backup is kept.
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// At most this many blocked samples are kept for the report.
const MAX_SAMPLES: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Decision,
    Blocked,
    Snapshot,
    Rollback,
    Redaction,
    Unavailable,
    /// Capability/process probing (FR-015, and the FR-010 smoke experiment).
    Probe,
}

impl Kind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Decision => "decision",
            Self::Blocked => "blocked",
            Self::Snapshot => "snapshot",
            Self::Rollback => "rollback",
            Self::Redaction => "redaction",
            Self::Unavailable => "unavailable",
            Self::Probe => "probe",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Event<'a> {
    pub(crate) backend_id: &'a str,
    pub(crate) transport: &'a str,
    pub(crate) tier: &'a str,
    pub(crate) kind: Kind,
    pub(crate) rule_id: &'a str,
    pub(crate) intent_hash: &'a str,
    pub(crate) outcome: &'a str,
    /// Who produced the outcome, i.e. who finally adjudicated the call:
    /// `host` (this host answered `allow_once` itself), `human` (the request was
    /// forwarded to the approval dialog — including an `allow` on an external
    /// backend, whose `outcome` still reads `allowed`) or `rule` (the evaluator's
    /// verdict was written upstream by the bridge). Never the command text.
    pub(crate) actor: &'a str,
}

/// A blocked-call sample for the report: hash + rule ID + the first characters
/// of the matched program. Never the full command.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct Sample {
    pub(crate) intent_hash: String,
    pub(crate) rule_id: String,
    /// Masked program: at most 8 characters followed by `…`.
    pub(crate) masked: String,
    /// Unix seconds.
    pub(crate) ts: u64,
}

static WRITE_LOCK: Mutex<()> = Mutex::new(());
static SAMPLES: Mutex<VecDeque<Sample>> = Mutex::new(VecDeque::new());
/// Bridge-face redaction hits since process start. The display face changes
/// text before it reaches the UI, so a counter is enough for the report; the
/// per-hit event stream is reserved for decisions.
static REDACTION_HITS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Called by the frame redactor when a payload actually changed.
pub(crate) fn record_redaction_hit() {
    REDACTION_HITS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn redaction_hits() -> u64 {
    REDACTION_HITS.load(std::sync::atomic::Ordering::Relaxed)
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

pub(crate) fn audit_path(root: &Path) -> PathBuf {
    root.join(AUDIT_FILE)
}

/// Appends one event. `root == None` is a no-op (bridges without a data root in
/// tests); I/O failures are logged and never propagate into the tunnel.
pub(crate) fn record(root: Option<&Path>, event: &Event<'_>) {
    let Some(root) = root else {
        return;
    };
    let line = json!({
        "ts": now_secs(),
        "backendId": event.backend_id,
        "transport": event.transport,
        "tier": event.tier,
        "kind": event.kind.as_str(),
        "ruleId": event.rule_id,
        "intentHash": event.intent_hash,
        "outcome": event.outcome,
        "actor": event.actor,
    })
    .to_string();
    let path = audit_path(root);
    let _guard = WRITE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Err(error) = append_line(&path, &line) {
        crate::log_warn!(
            "governance",
            "failed to append governance audit event: {error}"
        );
    }
}

fn append_line(path: &Path, line: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if let Ok(metadata) = std::fs::metadata(path) {
        if metadata.len() > MAX_FILE_BYTES {
            let rotated = path.with_file_name(ROTATED_FILE);
            let _ = std::fs::remove_file(&rotated);
            std::fs::rename(path, &rotated)?;
        }
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{line}")
}

/// Remembers a blocked sample for the report (bounded ring, newest wins).
pub(crate) fn record_sample(rule_id: &str, intent_hash: &str, program: &str) {
    let masked: String = {
        let mut chars = program.chars().take(8).collect::<String>();
        if program.chars().count() > 8 {
            chars.push('…');
        }
        chars
    };
    let sample = Sample {
        intent_hash: intent_hash.to_string(),
        rule_id: rule_id.to_string(),
        masked,
        ts: now_secs(),
    };
    if let Ok(mut samples) = SAMPLES.lock() {
        if samples.len() == MAX_SAMPLES {
            samples.pop_front();
        }
        samples.push_back(sample);
    }
}

pub(crate) fn samples() -> Vec<Sample> {
    SAMPLES
        .lock()
        .map(|samples| samples.iter().cloned().collect())
        .unwrap_or_default()
}

/// Reads every well-formed event from the current and rotated file. Bad lines
/// are skipped, so a corrupt file never breaks the report.
pub(crate) fn read_events(root: &Path) -> Vec<Value> {
    let mut events = Vec::new();
    for path in [root.join(ROTATED_FILE), audit_path(root)] {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            if let Ok(value) = serde_json::from_str::<Value>(line) {
                if value.is_object() {
                    events.push(value);
                }
            }
        }
    }
    events
}

/// Aggregates decision counts per (kind, rule ID), the order the report shows.
pub(crate) fn decision_counts(events: &[Value]) -> Vec<(String, String, u64)> {
    let mut counts: std::collections::BTreeMap<(String, String), u64> = Default::default();
    for event in events {
        let Some(object) = event.as_object() else {
            continue;
        };
        let kind = object
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string();
        if !matches!(kind.as_str(), "decision" | "blocked") {
            continue;
        }
        let rule_id = object
            .get("ruleId")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string();
        *counts.entry((rule_id, kind)).or_default() += 1;
    }
    let mut rows: Vec<(String, String, u64)> = counts
        .into_iter()
        .map(|((rule_id, kind), count)| (rule_id, kind, count))
        .collect();
    rows.sort();
    rows
}

/// Aggregates decision counts per actor (`host` / `human` / `rule`), so the
/// report can answer who let a call through without storing the command.
pub(crate) fn actor_counts(events: &[Value]) -> Vec<(String, u64)> {
    let mut counts: std::collections::BTreeMap<String, u64> = Default::default();
    for event in events {
        let Some(object) = event.as_object() else {
            continue;
        };
        let kind = object.get("kind").and_then(Value::as_str).unwrap_or("");
        if !matches!(kind, "decision" | "blocked") {
            continue;
        }
        let actor = object
            .get("actor")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string();
        *counts.entry(actor).or_default() += 1;
    }
    counts.into_iter().collect()
}

pub(crate) fn count_by_kind(events: &[Value], kind: Kind) -> u64 {
    events
        .iter()
        .filter(|event| event.get("kind").and_then(Value::as_str) == Some(kind.as_str()))
        .count() as u64
}

/// Transports (backend kinds) that produced at least one event.
pub(crate) fn observed_transports(events: &[Value]) -> Vec<String> {
    let mut transports: Vec<String> = events
        .iter()
        .filter_map(|event| event.get("transport").and_then(Value::as_str))
        .map(str::to_string)
        .collect();
    transports.sort();
    transports.dedup();
    transports
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "siduo-governance-audit-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp root");
        dir
    }

    fn event<'a>(kind: Kind, rule_id: &'a str, outcome: &'a str) -> Event<'a> {
        Event {
            backend_id: "bundled",
            transport: "sidecar",
            tier: "semantic",
            kind,
            rule_id,
            intent_hash: "0123456789abcdef",
            outcome,
            actor: "rule",
        }
    }

    #[test]
    fn appends_fixed_fields_and_never_the_command() {
        let root = temp_root("append");
        record(
            Some(&root),
            &event(Kind::Blocked, "builtin.rm-recursive", "rejected"),
        );
        let text = std::fs::read_to_string(audit_path(&root)).unwrap();
        assert!(text.contains("\"ruleId\":\"builtin.rm-recursive\""));
        assert!(text.contains("\"intentHash\":\"0123456789abcdef\""));
        assert!(text.contains("\"kind\":\"blocked\""));
        assert!(text.contains("\"actor\":\"rule\""));
        assert!(!text.contains("rm -rf"));
        let events = read_events(&root);
        assert_eq!(events.len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn corrupt_lines_are_skipped_and_new_events_still_record() {
        let root = temp_root("corrupt");
        std::fs::write(audit_path(&root), "not json\n{\"kind\":\"decision\"}\n").unwrap();
        record(
            Some(&root),
            &event(Kind::Decision, "builtin.allow", "allowed"),
        );
        let events = read_events(&root);
        assert_eq!(events.len(), 2);
        assert_eq!(
            events
                .last()
                .and_then(|event| event.get("ruleId"))
                .and_then(Value::as_str),
            Some("builtin.allow")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn counts_group_by_rule_and_kind() {
        let root = temp_root("counts");
        record(Some(&root), &event(Kind::Blocked, "b", "rejected"));
        record(Some(&root), &event(Kind::Blocked, "a", "rejected"));
        record(Some(&root), &event(Kind::Decision, "a", "allowed"));
        let events = read_events(&root);
        let rows = decision_counts(&events);
        assert_eq!(rows[0], ("a".to_string(), "blocked".to_string(), 1));
        assert_eq!(rows[1], ("a".to_string(), "decision".to_string(), 1));
        assert_eq!(rows[2], ("b".to_string(), "blocked".to_string(), 1));
        assert_eq!(count_by_kind(&events, Kind::Blocked), 2);
        assert_eq!(observed_transports(&events), vec!["sidecar".to_string()]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn redaction_hits_are_counted_for_the_report() {
        let before = redaction_hits();
        record_redaction_hit();
        assert!(redaction_hits() > before);
    }

    #[test]
    fn samples_are_masked_and_bounded() {
        for index in 0..(MAX_SAMPLES + 3) {
            record_sample(&format!("rule-{index}"), "hash", "averylongprogramname");
        }
        let samples = samples();
        assert_eq!(samples.len(), MAX_SAMPLES);
        assert!(samples.iter().all(|sample| sample.masked == "averylon…"));
        assert_eq!(
            samples.last().map(|sample| sample.rule_id.as_str()),
            Some("rule-7")
        );
    }
}
