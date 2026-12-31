//! Protection report v0 (tool-governance-gateway FR-013).
//!
//! The command returns *structured* facts only; the UI renders and translates
//! the Markdown and the JSON is the same object. Everything here is derived
//! from `governance-audit.jsonl` plus in-memory samples, so the report can only
//! state what this machine observed. Process-layer and post-hoc depth stay
//! `unknown` until capability probing (FR-015) exists, and nothing claims the
//! backend is sandboxed.

use crate::governance::audit::{self, Sample};
use crate::governance::proc::{self, ProcessState};
use serde::Serialize;
use std::path::Path;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MatrixRow {
    pub(crate) transport: String,
    pub(crate) semantic: String,
    pub(crate) process: String,
    pub(crate) post_hoc: String,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DecisionRow {
    pub(crate) rule_id: String,
    pub(crate) kind: String,
    pub(crate) count: u64,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ActorRow {
    pub(crate) actor: String,
    pub(crate) count: u64,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReasonCount {
    pub(crate) reason: String,
    pub(crate) count: u64,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Counters {
    pub(crate) redaction: u64,
    pub(crate) snapshots: u64,
    pub(crate) rollbacks: u64,
    pub(crate) fail_closed: u64,
    pub(crate) fail_closed_reasons: Vec<ReasonCount>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GovernanceReport {
    pub(crate) generated_at: String,
    pub(crate) contract_version: String,
    /// Four backend kinds × three tiers; `unknown` means "not observed here".
    pub(crate) matrix: Vec<MatrixRow>,
    pub(crate) decisions: Vec<DecisionRow>,
    /// Who adjudicated each decision: `host` (this host auto-answered), `human`
    /// (the request was forwarded to the approval dialog) or `rule` (evaluator
    /// verdict written upstream by the bridge).
    pub(crate) actors: Vec<ActorRow>,
    pub(crate) samples: Vec<Sample>,
    /// Fixed baseline reference, never executed while generating the report.
    pub(crate) attack_baseline: String,
    pub(crate) counters: Counters,
    /// Effective process-layer caps, the restricted-token switch and the last
    /// smoke result (FR-010 / AC-010).
    pub(crate) process: ProcessState,
    /// Copy that must travel with every report (FR-013).
    pub(crate) scope_note: String,
}

const TRANSPORTS: [&str; 4] = ["sidecar", "stdio", "remote", "terminal"];
const UNKNOWN: &str = "unknown";
const OBSERVED: &str = "observed";

/// Builds the report from the audit stream at `root`.
pub(crate) fn build(root: &Path) -> GovernanceReport {
    let events = audit::read_events(root);
    let observed = audit::observed_transports(&events);
    let matrix = TRANSPORTS
        .iter()
        .map(|transport| {
            let observed_here = observed.iter().any(|value| value == transport);
            MatrixRow {
                transport: (*transport).to_string(),
                semantic: if observed_here { OBSERVED } else { UNKNOWN }.to_string(),
                process: UNKNOWN.to_string(),
                post_hoc: UNKNOWN.to_string(),
            }
        })
        .collect();
    let decisions = audit::decision_counts(&events)
        .into_iter()
        .map(|(rule_id, kind, count)| DecisionRow {
            rule_id,
            kind,
            count,
        })
        .collect();
    let actors = audit::actor_counts(&events)
        .into_iter()
        .map(|(actor, count)| ActorRow { actor, count })
        .collect();
    let mut fail_closed_reasons: Vec<ReasonCount> = Vec::new();
    for event in &events {
        if event.get("kind").and_then(serde_json::Value::as_str) != Some("blocked") {
            continue;
        }
        let outcome = event
            .get("outcome")
            .and_then(serde_json::Value::as_str)
            .unwrap_or(UNKNOWN);
        if !matches!(outcome, "policy-load-error" | "governance-timeout") {
            continue;
        }
        match fail_closed_reasons
            .iter_mut()
            .find(|entry| entry.reason == outcome)
        {
            Some(entry) => entry.count += 1,
            None => fail_closed_reasons.push(ReasonCount {
                reason: outcome.to_string(),
                count: 1,
            }),
        }
    }
    fail_closed_reasons.sort_by(|left, right| left.reason.cmp(&right.reason));
    let counters = Counters {
        redaction: audit::redaction_hits() + audit::count_by_kind(&events, audit::Kind::Redaction),
        snapshots: audit::count_by_kind(&events, audit::Kind::Snapshot),
        rollbacks: audit::count_by_kind(&events, audit::Kind::Rollback),
        fail_closed: fail_closed_reasons.iter().map(|entry| entry.count).sum(),
        fail_closed_reasons,
    };
    GovernanceReport {
        generated_at: utc_now_iso(),
        contract_version: crate::acp_bridge::contract_version().to_string(),
        matrix,
        decisions,
        actors,
        samples: audit::samples(),
        attack_baseline: "unknown（docs/evaluation/ 未记录本版攻击样本结果；报告生成时不现场执行）"
            .to_string(),
        counters,
        process: proc::state_at(Some(root)),
        scope_note:
            "本报告只声明在本机观察到的事实，不代表该后端已被沙箱隔离；未观察到的层标为 unknown。"
                .to_string(),
    }
}

fn utc_now_iso() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let days = seconds / 86_400;
    let time = seconds % 86_400;
    let (year, month, day) = civil_from_days(days as i64);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        time / 3600,
        (time % 3600) / 60,
        time % 60
    )
}

/// Howard Hinnant's days-to-civil conversion, so no date crate is needed.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m as u32, d as u32)
}

/// FR-013 entry point: exported from Settings → Diagnostics. The UI saves the
/// returned JSON (machine-readable) and a Markdown rendering built from it.
#[tauri::command]
pub fn governance_report() -> Result<GovernanceReport, String> {
    let root = crate::data_root()?;
    Ok(build(&root))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::governance::audit::{Event, Kind};

    fn temp_root(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "siduo-governance-report-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn report_counts_decisions_and_marks_unobserved_layers_unknown() {
        let root = temp_root("matrix");
        let event =
            |kind: Kind, rule_id: &'static str, outcome: &'static str, actor: &'static str| Event {
                backend_id: "bundled",
                transport: "sidecar",
                tier: "semantic",
                kind,
                rule_id,
                intent_hash: "0123456789abcdef",
                outcome,
                actor,
            };
        audit::record(
            Some(&root),
            &event(Kind::Blocked, "builtin.rm-recursive", "rejected", "rule"),
        );
        audit::record(
            Some(&root),
            &event(Kind::Decision, "builtin.allow", "allowed", "host"),
        );
        audit::record(
            Some(&root),
            &event(
                Kind::Blocked,
                "policy-load-error",
                "policy-load-error",
                "host",
            ),
        );

        let report = build(&root);
        assert_eq!(
            report.contract_version,
            crate::acp_bridge::contract_version()
        );
        assert!(report.generated_at.ends_with('Z'));
        let sidecar = report
            .matrix
            .iter()
            .find(|row| row.transport == "sidecar")
            .expect("sidecar row");
        assert_eq!(sidecar.semantic, OBSERVED);
        assert_eq!(sidecar.process, UNKNOWN);
        assert_eq!(sidecar.post_hoc, UNKNOWN);
        let stdio = report
            .matrix
            .iter()
            .find(|row| row.transport == "stdio")
            .expect("stdio row");
        assert_eq!(stdio.semantic, UNKNOWN);
        assert_eq!(report.counters.fail_closed, 1);
        assert_eq!(
            report.counters.fail_closed_reasons[0].reason,
            "policy-load-error"
        );
        assert!(report
            .decisions
            .iter()
            .any(|row| row.rule_id == "builtin.rm-recursive" && row.count == 1));
        // The report answers "who let it through": rules rejected one call, the
        // host auto-allowed one, and the host also failed closed once.
        let actor = |name: &str| {
            report
                .actors
                .iter()
                .find(|row| row.actor == name)
                .map(|row| row.count)
        };
        assert_eq!(actor("rule"), Some(1));
        assert_eq!(actor("host"), Some(2));
        assert_eq!(actor("human"), None);
        let json = serde_json::to_string(&report).unwrap();
        assert!(!json.contains("rm -rf"));
        assert!(json.contains("\"scopeNote\""));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn civil_dates_match_known_epochs() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_000), (2024, 10, 4));
    }
}
