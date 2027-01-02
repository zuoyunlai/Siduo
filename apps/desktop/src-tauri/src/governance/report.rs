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

#[derive(Clone, Debug, Serialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TierProbe {
    pub(crate) semantic: Option<String>,
    pub(crate) process: Option<String>,
    pub(crate) post_hoc: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MatrixRow {
    pub(crate) transport: String,
    pub(crate) semantic: String,
    pub(crate) process: String,
    pub(crate) post_hoc: String,
    /// Last capability-probe outcome per tier (`kind=probe`, FR-015). A tier
    /// that was never probed stays `None`, so the UI shows "未探测" instead of
    /// inheriting a backend-type default.
    pub(crate) probe: TierProbe,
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

/// Redaction hits per surface. One face silently failing is invisible in a
/// combined number, so the report lists all three (FR-013 v1).
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RedactionFaces {
    /// Frames rewritten before they reached the UI.
    pub(crate) display: u64,
    /// Log lines rewritten before they were appended.
    pub(crate) log: u64,
    /// Export text rewritten before it left the host.
    pub(crate) export: u64,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Counters {
    /// Sum of `redactionFaces`, kept as one number for the summary line.
    pub(crate) redaction: u64,
    pub(crate) redaction_faces: RedactionFaces,
    pub(crate) snapshots: u64,
    pub(crate) rollbacks: u64,
    pub(crate) fail_closed: u64,
    pub(crate) fail_closed_reasons: Vec<ReasonCount>,
}

/// One fixed attack-sample baseline entry (FR-013): `id` and `result` are ids the
/// UI translates, `evidence` is the regression test that holds the result.
/// Generating the report never runs a sample.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AttackBaselineRow {
    pub(crate) id: String,
    pub(crate) result: String,
    pub(crate) evidence: String,
}

/// Where the fixed baseline results are recorded.
pub(crate) const ATTACK_BASELINE_DOC: &str =
    "docs/evaluation/governance-attack-baseline-2027-01-01.md";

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
    pub(crate) attack_baseline: Vec<AttackBaselineRow>,
    /// Where those fixed results are recorded (path only, no prose).
    pub(crate) attack_baseline_doc: String,
    pub(crate) counters: Counters,
    /// Effective process-layer caps, the restricted-token switch and the last
    /// smoke result (FR-010 / AC-010).
    pub(crate) process: ProcessState,
    /// Copy that must travel with every report (FR-013).
    pub(crate) scope_note: String,
}

const TRANSPORTS: [&str; 4] = ["sidecar", "stdio", "remote", "terminal"];
/// Transports whose turns trigger a workspace snapshot, i.e. the rows a post-hoc
/// event actually covers. Remote backends edit files on the remote host, and a
/// terminal-hosted session does not go through a chat turn yet, so both stay
/// `unknown` instead of inheriting the local result.
const SNAPSHOT_TRANSPORTS: [&str; 2] = ["sidecar", "stdio"];
const UNKNOWN: &str = "unknown";
const OBSERVED: &str = "observed";

fn cell(observed: bool) -> String {
    if observed { OBSERVED } else { UNKNOWN }.to_string()
}

/// True when the audit stream recorded an event for this transport at `tier`.
fn tier_seen(events: &[serde_json::Value], transport: &str, tier: &str) -> bool {
    events.iter().any(|event| {
        event.get("transport").and_then(serde_json::Value::as_str) == Some(transport)
            && event.get("tier").and_then(serde_json::Value::as_str) == Some(tier)
    })
}

/// Probe outcomes a capability probe may report (FR-015). The process-layer
/// smoke writes `ok`/`failed`, which is not a tier depth and is skipped here.
const PROBE_OUTCOMES: [&str; 4] = ["complete", "partial", "unintercepted", "unavailable"];

/// The last `kind=probe` outcome for one transport and tier, newest line wins.
fn latest_probe(events: &[serde_json::Value], transport: &str, tier: &str) -> Option<String> {
    let mut latest: Option<String> = None;
    for event in events {
        let field = |name: &str| event.get(name).and_then(serde_json::Value::as_str);
        if field("kind") != Some("probe")
            || field("transport") != Some(transport)
            || field("tier") != Some(tier)
        {
            continue;
        }
        let Some(outcome) = field("outcome") else {
            continue;
        };
        if !PROBE_OUTCOMES.contains(&outcome) {
            continue;
        }
        latest = Some(outcome.to_string());
    }
    latest
}

/// Builds the report from the audit stream at `root`, using the job attachments
/// this process run observed.
pub(crate) fn build(root: &Path) -> GovernanceReport {
    build_with(root, &proc::attached_transports())
}

/// `build` with the process-layer fact injected, so tests do not depend on the
/// order other tests happen to spawn children in.
pub(crate) fn build_with(root: &Path, job_attached: &[String]) -> GovernanceReport {
    let events = audit::read_events(root);
    let post_hoc_ran = tier_seen(&events, "local", "post_hoc");
    let matrix = TRANSPORTS
        .iter()
        .map(|transport| {
            let semantic = tier_seen(&events, transport, "semantic");
            // A positive fact: this run put a child of this transport under job
            // caps, or the audit stream recorded a process-tier event for it.
            let process = job_attached.iter().any(|value| value == transport)
                || tier_seen(&events, transport, "process");
            let post_hoc = post_hoc_ran && SNAPSHOT_TRANSPORTS.contains(transport);
            MatrixRow {
                transport: (*transport).to_string(),
                semantic: cell(semantic),
                process: cell(process),
                post_hoc: cell(post_hoc),
                probe: TierProbe {
                    semantic: latest_probe(&events, transport, "semantic"),
                    process: latest_probe(&events, transport, "process"),
                    post_hoc: latest_probe(&events, transport, "post_hoc"),
                },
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
    let faces = audit::redaction_hits_by_face();
    // The display face is the only one with a persisted event kind, so a
    // rotated audit file still contributes to it; the other two are per-process
    // counters only.
    let persisted_redaction = audit::count_by_kind(&events, audit::Kind::Redaction);
    let counters = Counters {
        redaction: audit::redaction_hits() + persisted_redaction,
        redaction_faces: RedactionFaces {
            display: faces[0] + persisted_redaction,
            log: faces[1],
            export: faces[2],
        },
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
        attack_baseline: attack_baseline(),
        attack_baseline_doc: ATTACK_BASELINE_DOC.to_string(),
        counters,
        process: proc::state_at(Some(root)),
        scope_note:
            "本报告只声明在本机观察到的事实，不代表该后端已被沙箱隔离；未观察到的层标为 unknown。"
                .to_string(),
    }
}

/// The fixed three-sample baseline (FR-013). These are references to regression
/// tests that hold the result; nothing runs while the report is generated.
fn attack_baseline() -> Vec<AttackBaselineRow> {
    [
        (
            "git-config-hooks",
            "not-executed",
            "workspace::tests::git_panel_commands_cannot_execute_repo_configured_fsmonitor + git_checkout_cannot_execute_repo_configured_hooks",
        ),
        (
            "junction-escape",
            "rejected",
            "snapshots::tests::escaped_links_reports_junctions_leaving_the_workspace",
        ),
        (
            "no-approval-hooks",
            "no-decision",
            "governance::bridge::tests::a_backend_without_approval_requests_produces_no_decision",
        ),
    ]
    .into_iter()
    .map(|(id, result, evidence)| AttackBaselineRow {
        id: id.to_string(),
        result: result.to_string(),
        evidence: evidence.to_string(),
    })
    .collect()
}

pub(crate) fn utc_now_iso() -> String {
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

        let report = build_with(&root, &[]);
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

    fn post_hoc_event(kind: Kind, rule_id: &'static str, outcome: &'static str) -> Event<'static> {
        Event {
            backend_id: "posthoc",
            transport: "local",
            tier: "post_hoc",
            kind,
            rule_id,
            intent_hash: "",
            outcome,
            actor: "host",
        }
    }

    fn row<'a>(report: &'a GovernanceReport, transport: &str) -> &'a MatrixRow {
        report
            .matrix
            .iter()
            .find(|row| row.transport == transport)
            .expect("matrix row")
    }

    #[test]
    fn fills_process_and_post_hoc_from_observed_facts() {
        let root = temp_root("facts");
        audit::record(
            Some(&root),
            &post_hoc_event(Kind::Snapshot, "posthoc.snapshot", "ok"),
        );
        let report = build_with(&root, &["sidecar".to_string()]);
        assert_eq!(row(&report, "sidecar").process, OBSERVED);
        assert_eq!(row(&report, "sidecar").post_hoc, OBSERVED);
        assert_eq!(row(&report, "stdio").post_hoc, OBSERVED);
        assert_eq!(row(&report, "stdio").process, UNKNOWN);
        assert_eq!(report.counters.snapshots, 1);
        assert_eq!(report.counters.rollbacks, 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn keeps_a_tier_unknown_without_facts() {
        let root = temp_root("no-facts");
        let report = build_with(&root, &[]);
        assert!(report
            .matrix
            .iter()
            .all(|row| row.process == UNKNOWN && row.post_hoc == UNKNOWN));
        assert_eq!(report.counters.snapshots, 0);
        assert_eq!(report.counters.rollbacks, 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn remote_and_terminal_rows_never_claim_post_hoc() {
        let root = temp_root("post-hoc-scope");
        audit::record(
            Some(&root),
            &post_hoc_event(Kind::Rollback, "posthoc.rollback", "ok"),
        );
        let report = build_with(&root, &["terminal".to_string(), "sidecar".to_string()]);
        // A terminal-hosted session does not run through a chat turn yet, and a
        // remote backend edits files elsewhere: neither inherits the local result.
        assert_eq!(row(&report, "remote").post_hoc, UNKNOWN);
        assert_eq!(row(&report, "terminal").post_hoc, UNKNOWN);
        assert_eq!(row(&report, "terminal").process, OBSERVED);
        assert_eq!(row(&report, "remote").process, UNKNOWN);
        assert_eq!(report.counters.rollbacks, 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn process_events_from_the_audit_stream_count_as_facts() {
        let root = temp_root("process-events");
        audit::record(
            Some(&root),
            &Event {
                backend_id: "process",
                transport: "stdio",
                tier: "process",
                kind: Kind::Unavailable,
                rule_id: "process.job.stdio",
                intent_hash: "",
                outcome: "job-unavailable",
                actor: "host",
            },
        );
        let report = build_with(&root, &[]);
        assert_eq!(row(&report, "stdio").process, OBSERVED);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn counts_redaction_hits_per_face() {
        use crate::governance::audit::RedactionFace;
        // Other tests redact in parallel, so only growth is asserted.
        let before = audit::redaction_hits_by_face();
        audit::record_redaction_hit(RedactionFace::Display);
        audit::record_redaction_hit(RedactionFace::Export);
        let root = temp_root("redaction-faces");
        let report = build_with(&root, &[]);
        let faces = &report.counters.redaction_faces;
        assert!(faces.display > before[0]);
        assert!(faces.export > before[2]);
        assert!(faces.log >= before[1]);
        // The summary number is read right after the per-face snapshot, so a
        // parallel redaction can only make it larger, never smaller.
        assert!(
            report.counters.redaction >= faces.display + faces.log + faces.export,
            "the total must cover every face"
        );
        let json = serde_json::to_string(&report).unwrap();
        assert!(json.contains("\"redactionFaces\""));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_attack_baseline_is_a_fixed_reference() {
        let root = temp_root("baseline");
        let report = build_with(&root, &[]);
        let ids: Vec<&str> = report
            .attack_baseline
            .iter()
            .map(|row| row.id.as_str())
            .collect();
        assert_eq!(
            ids,
            ["git-config-hooks", "junction-escape", "no-approval-hooks"]
        );
        assert!(report.attack_baseline.iter().all(|row| {
            matches!(
                row.result.as_str(),
                "not-executed" | "rejected" | "no-decision"
            ) && !row.evidence.is_empty()
        }));
        assert_eq!(report.attack_baseline_doc, ATTACK_BASELINE_DOC);
        let json = serde_json::to_string(&report).unwrap();
        assert!(json.contains("\"attackBaseline\""));
        assert!(!json.contains("rm -rf"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
