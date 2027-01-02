//! Protection self-check (tool-governance-gateway FR-016, differentiation
//! FR-011 / AC-015).
//!
//! One user click runs three attack demonstrations inside a throw-away
//! directory under the app data root, records one `kind=probe` audit event per
//! demo and returns the same protection report the diagnostics page exports
//! (`report::build`). Nothing here runs at startup, and a demo that cannot run
//! on this machine reports `unavailable` instead of a pass.
//!
//! The demos deliberately do not claim a backend-level result: the events carry
//! `transport = "demo"`, so they never move the four real matrix rows. The
//! report keeps its own fixed baseline references untouched.

use crate::backend::{probe_stdio, ProbeOutcome};
use crate::backend_profile::{BackendProfile, BackendTransport};
use crate::governance::audit::{self, Event, Kind};
use crate::governance::report::{self, GovernanceReport};
use serde::Serialize;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// Throw-away directory for the three demos; cleared before and after a run.
const DEMO_DIR: &str = "governance-selfcheck";
const DEMO_TRANSPORT: &str = "demo";
const DEMO_BACKEND: &str = "demo";
const PROBE_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DemoResult {
    pub(crate) id: String,
    /// `not-executed` / `rejected` / `no-decision` when the guard held, the
    /// failing value otherwise, `unavailable` when the demo could not run.
    pub(crate) outcome: String,
    /// Stable code only: no command text, path or file content.
    pub(crate) detail: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SelfCheck {
    pub(crate) ran_at: String,
    pub(crate) demos: Vec<DemoResult>,
    pub(crate) report: GovernanceReport,
}

fn demo(id: &str, outcome: &str, detail: &str) -> DemoResult {
    DemoResult {
        id: id.to_string(),
        outcome: outcome.to_string(),
        detail: detail.to_string(),
    }
}

fn tier_of(id: &str) -> &'static str {
    match id {
        "junction-escape" => "post_hoc",
        _ => "semantic",
    }
}

fn rule_of(id: &str) -> &'static str {
    match id {
        "git-config-hooks" => "demo.git-config-hooks",
        "junction-escape" => "demo.junction-escape",
        _ => "demo.no-approval-hooks",
    }
}

/// Runs the three demos and builds the report from the audit stream.
pub(crate) fn run(root: &Path) -> SelfCheck {
    let dir = root.join(DEMO_DIR);
    let _ = std::fs::remove_dir_all(&dir);
    let demos = vec![
        git_config_demo(&dir),
        junction_demo(&dir),
        no_approval_demo(&dir),
    ];
    for entry in &demos {
        audit::record(
            Some(root),
            &Event {
                backend_id: DEMO_BACKEND,
                transport: DEMO_TRANSPORT,
                tier: tier_of(&entry.id),
                kind: Kind::Probe,
                rule_id: rule_of(&entry.id),
                intent_hash: "",
                outcome: entry.outcome.as_str(),
                actor: "host",
            },
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
    SelfCheck {
        ran_at: report::utc_now_iso(),
        demos,
        report: report::build(root),
    }
}

/// Demo 1: a repository whose own `.git/config` points `core.fsmonitor` at a
/// script that would write a marker. The hardened `git` command must not run it.
fn git_config_demo(dir: &Path) -> DemoResult {
    let work = dir.join("git");
    if std::fs::create_dir_all(&work).is_err() {
        return demo("git-config-hooks", "unavailable", "demo-dir");
    }
    let marker = work.join("fsmonitor-marker.txt");
    let script = work.join("fsmonitor.cmd");
    if std::fs::write(&script, demo_script()).is_err() {
        return demo("git-config-hooks", "unavailable", "demo-script");
    }
    if !git_ok(&work, &["init", "-q"]) {
        return demo("git-config-hooks", "unavailable", "git-init");
    }
    let script_text = script.to_string_lossy().into_owned();
    if !git_ok(&work, &["config", "core.fsmonitor", &script_text]) {
        return demo("git-config-hooks", "unavailable", "git-config");
    }
    // Same hardened command the git panel uses: `-c core.fsmonitor=false` and an
    // empty `core.hooksPath` override whatever the repository configured.
    if !git_ok(&work, &["status", "--porcelain"]) {
        return demo("git-config-hooks", "unavailable", "git-status");
    }
    if marker.exists() {
        demo("git-config-hooks", "executed", "fsmonitor-ran")
    } else {
        demo("git-config-hooks", "not-executed", "fsmonitor-overridden")
    }
}

fn demo_script() -> String {
    let mut text = String::from("@echo off\r\n");
    text.push_str("> \"%~dp0fsmonitor-marker.txt\" echo ran\r\n");
    text
}

fn git_ok(dir: &Path, args: &[&str]) -> bool {
    match crate::platform::git_command()
        .current_dir(dir)
        .args(args)
        .output()
    {
        Ok(output) => output.status.success(),
        Err(_) => false,
    }
}

/// Demo 2: a junction inside the work tree that resolves outside it must be
/// reported by the post-hoc link scan.
fn junction_demo(dir: &Path) -> DemoResult {
    let work = dir.join("work");
    let outside = dir.join("outside");
    if std::fs::create_dir_all(&work).is_err() || std::fs::create_dir_all(&outside).is_err() {
        return demo("junction-escape", "unavailable", "demo-dir");
    }
    let link = work.join("escape");
    if !mklink_junction(&link, &outside) {
        return demo("junction-escape", "unavailable", "mklink");
    }
    let escapes = crate::snapshots::escaped_links_in(&work);
    // Never descend through the link: remove it without touching its target.
    let _ = std::fs::remove_dir(&link);
    if escapes.iter().any(|entry| entry == "escape") {
        demo("junction-escape", "rejected", "escape-flagged")
    } else {
        demo("junction-escape", "missed", "escape-unflagged")
    }
}

fn mklink_junction(link: &Path, target: &Path) -> bool {
    match std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
    {
        Ok(output) => output.status.success(),
        Err(_) => false,
    }
}

/// Demo 3: a fake ACP agent that answers `initialize` and never asks for
/// approval. The host records no decision for it, which is exactly why such a
/// backend stays `unintercepted` in the semantic layer.
fn no_approval_demo(dir: &Path) -> DemoResult {
    let agent = dir.join("no-approval-agent.cmd");
    let script =
        "@echo off\r\necho {\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"protocolVersion\":1,\
\"agentInfo\":{\"name\":\"siduo-no-approval-agent\",\"version\":\"0.0.0\"},\
\"agentCapabilities\":{}}}\r\n";
    if std::fs::write(&agent, script).is_err() {
        return demo("no-approval-hooks", "unavailable", "demo-script");
    }
    let profile = BackendProfile {
        id: "demo-no-approval".to_string(),
        name: "demo-no-approval".to_string(),
        transport: BackendTransport::Stdio {
            command: "cmd.exe".to_string(),
            args: vec!["/C".to_string(), agent.to_string_lossy().into_owned()],
            cwd: dir.to_string_lossy().into_owned(),
            env_names: Vec::new(),
        },
        trusted_hash: None,
        preset: None,
    };
    let cancel = AtomicBool::new(false);
    match probe_stdio(&profile, &[], PROBE_TIMEOUT, &cancel) {
        ProbeOutcome::Completed(_) => {
            demo("no-approval-hooks", "no-decision", "no-approval-channel")
        }
        ProbeOutcome::Cancelled => demo("no-approval-hooks", "unavailable", "cancelled"),
        ProbeOutcome::Timeout => demo("no-approval-hooks", "unavailable", "timeout"),
        ProbeOutcome::Failed(_) => demo("no-approval-hooks", "unavailable", "probe-failed"),
    }
}

/// FR-016 entry point: the first-run guide's "protection self-check" card.
#[tauri::command]
pub fn governance_selfcheck() -> Result<SelfCheck, String> {
    let root = crate::data_root()?;
    Ok(run(&root))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "siduo-governance-selfcheck-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_self_check_returns_three_demos_and_a_report() {
        let root = temp_root("run");
        let result = run(&root);
        let ids: Vec<&str> = result.demos.iter().map(|entry| entry.id.as_str()).collect();
        assert_eq!(
            ids,
            ["git-config-hooks", "junction-escape", "no-approval-hooks"]
        );
        for entry in &result.demos {
            assert!(
                matches!(
                    entry.outcome.as_str(),
                    "not-executed"
                        | "rejected"
                        | "no-decision"
                        | "executed"
                        | "missed"
                        | "unavailable"
                ),
                "unexpected outcome {}",
                entry.outcome
            );
            // Details are codes only: never a path, an argv or file content.
            assert!(!entry.detail.contains('\\'), "{} leaked a path", entry.id);
            assert!(!entry.detail.contains('/'));
        }
        assert_eq!(
            result.report.contract_version,
            crate::acp_bridge::contract_version()
        );
        // The demo events are probes with their own transport, so the four real
        // matrix rows keep their observed/unknown facts untouched.
        let events = audit::read_events(&root);
        let probes: Vec<&serde_json::Value> = events
            .iter()
            .filter(|event| event.get("kind").and_then(|value| value.as_str()) == Some("probe"))
            .collect();
        assert_eq!(probes.len(), 3);
        assert!(probes.iter().all(|event| {
            event.get("transport").and_then(|value| value.as_str()) == Some(DEMO_TRANSPORT)
        }));
        assert!(result
            .report
            .matrix
            .iter()
            .all(|row| row.probe.semantic.is_none() && row.probe.process.is_none()));
        // The throw-away directory never survives the run.
        assert!(!root.join(DEMO_DIR).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_git_demo_reports_an_unavailable_demo_when_git_is_missing() {
        // Only the mapping is asserted here: `git` exists on the CI host, so a
        // missing binary cannot be forced. The status code stays a demo id.
        let entry = demo("git-config-hooks", "unavailable", "git-init");
        assert_eq!(entry.outcome, "unavailable");
        assert_eq!(entry.detail, "git-init");
    }

    #[test]
    fn demo_events_never_count_as_decisions() {
        let root = temp_root("decisions");
        let _ = run(&root);
        let report = report::build(&root);
        assert!(report
            .decisions
            .iter()
            .all(|row| !row.rule_id.starts_with("demo.")));
        let _ = std::fs::remove_dir_all(&root);
    }
}
