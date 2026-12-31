//! Bridge-side adjudication of `session/request_permission` (FR-007, FR-008).
//!
//! The front-end is a thin shell around [`crate::governance::policy`]: it turns
//! the ACP request into an intent, asks the single evaluator for a decision and
//! then
//! - `forbidden`: answers the upstream request itself (reject option, or a
//!   JSON-RPC error when the backend offers no `reject_*` option) and forwards a
//!   `blocked` notification instead of the request;
//! - `prompt`: forwards with `_meta.siduo.governance` and without
//!   `allow_always`, so the approval stays per-request;
//! - `allow`: bundled sidecar only, answers `allow_once` itself (G4); every
//!   other transport forwards unchanged, keeping human approval.
//!
//! `allow_always` never reaches an external backend: those dialogs only carry
//! one-shot options, because a persistent grant would be cached by the backend
//! and stop reporting the call to this host at all.

//! **`allow` auto-release is sidecar-only** (FR-007/AC-007, effective from G4).
//! The sidecar now reports every shell call instead of evaluating it, so the
//! bridge's answer is the single adjudication. External stdio and remote
//! backends keep the human approval prompt on `allow`. Inside the sidecar, a
//! default `allow` (no rule matched) is only auto-released for shell commands:
//! file writes and edits without a matching rule still reach the user, so
//! approving every write stays the user's choice (approve mode).
//!
//! The legacy `_meta.siduo.bridgePolicy` key is still written with its old shape
//! for one contract version (FR-014); the new key is `_meta.siduo.governance`.

use crate::governance::audit::{self, Event, Kind};
use crate::governance::config::{self, SemanticMode};
use crate::governance::intent::{ToolIntent, ToolKind};
use crate::governance::policy::{self, Decision, DecisionKind};
use serde_json::{json, Value};
use std::path::Path;

pub(crate) const GOVERNANCE_KEY: &str = "governance";
pub(crate) const LEGACY_KEY: &str = "bridgePolicy";
/// Custom notification carrying a blocked decision to the UI (FR-008).
pub(crate) const BLOCKED_METHOD: &str = "_siduo/governance/blocked";
const TIER: &str = "semantic";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Transport {
    Sidecar,
    ChildStdio,
    RemoteWs,
}

impl Transport {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Sidecar => "sidecar",
            Self::ChildStdio => "stdio",
            Self::RemoteWs => "remote",
        }
    }
}

/// What the relay should do with one upstream text line.
pub(crate) enum Screening {
    /// Not a permission request (or nothing to change): forward as is.
    None,
    /// Forward this replacement line.
    Rewrite(String),
    /// Write `answer` to the upstream, then forward `forward` (if any) instead
    /// of the original request.
    Answer {
        answer: String,
        forward: Option<String>,
    },
}

/// Everything one tunnel needs to adjudicate: which backend produced the line,
/// which transport it arrived on and where the audit stream lives.
#[derive(Clone, Debug)]
pub(crate) struct GovernanceContext {
    pub(crate) transport: Transport,
    pub(crate) backend_id: String,
    pub(crate) root: Option<std::path::PathBuf>,
}

impl GovernanceContext {
    pub(crate) fn new(transport: Transport, backend_id: &str, root: Option<&Path>) -> Self {
        Self {
            transport,
            backend_id: backend_id.to_string(),
            root: root.map(Path::to_path_buf),
        }
    }

    pub(crate) fn screen(&self, text: &str) -> Screening {
        screen(text, self.transport, &self.backend_id, self.root.as_deref())
    }
}

/// Screens one server line. Pure apart from the governance audit append.
pub(crate) fn screen(
    text: &str,
    transport: Transport,
    backend_id: &str,
    root: Option<&Path>,
) -> Screening {
    if !text.contains("session/request_permission") {
        return Screening::None;
    }
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return Screening::None;
    };
    if value.get("method").and_then(Value::as_str) != Some("session/request_permission") {
        return Screening::None;
    }
    let Some(intent) = ToolIntent::from_permission_request(&value) else {
        // Nothing we can evaluate (no command, no paths). Forward unchanged and
        // record that this request had no adjudicable intent.
        audit::record(
            root,
            &Event {
                backend_id,
                transport: transport.as_str(),
                tier: TIER,
                kind: Kind::Unavailable,
                rule_id: "governance.no-intent",
                intent_hash: "",
                outcome: "no-intent",
                actor: "host",
            },
        );
        return Screening::None;
    };
    let decision = policy::evaluate(&intent);
    let mode = config::semantic_mode(root);
    let intent_hash = intent.hash();

    // FR-007: only the bundled sidecar auto-releases `allow`; every other
    // transport keeps the human approval prompt. A default `allow` (nothing
    // matched) is shell-only so that write/edit approvals stay explicit.
    let explicit_allow = decision.rule_id != policy::DEFAULT_ALLOW_RULE;
    let release = if decision.decision == DecisionKind::Allow
        && mode == SemanticMode::Enforce
        && transport == Transport::Sidecar
        && (intent.tool == ToolKind::Shell || explicit_allow)
    {
        allow_answer(&value)
    } else {
        None
    };
    record_decision(
        root,
        transport,
        backend_id,
        &decision,
        &intent_hash,
        mode,
        release.is_some(),
    );

    let forbidden = decision.decision == DecisionKind::Forbidden;
    if forbidden {
        audit::record_sample(&decision.rule_id, &intent_hash, &decision.matched);
    }
    let enforce = forbidden && mode == SemanticMode::Enforce;

    if let Some(answer) = release {
        return Screening::Answer {
            answer,
            forward: None,
        };
    }

    let annotated = annotate(value.clone(), &decision, transport).unwrap_or(text.to_string());
    if !enforce {
        return Screening::Rewrite(annotated);
    }
    Screening::Answer {
        answer: rejection_answer(&value, &decision),
        forward: blocked_notice(&value, &decision, &intent),
    }
}

fn record_decision(
    root: Option<&Path>,
    transport: Transport,
    backend_id: &str,
    decision: &Decision,
    intent_hash: &str,
    mode: SemanticMode,
    released: bool,
) {
    // `actor` names whoever produces the evidence the user can act on:
    // - `host`: this bridge answered on its own (auto-released `allow_once`);
    // - `rule`: the evaluator's verdict was written upstream by the bridge;
    // - `human`: the request is forwarded, so the approval dialog decides.
    // An `allow` on an external/remote transport looks identical to the
    // sidecar's in `outcome`, but it is forwarded and the human decides, so it
    // must not be counted as a host release.
    // Every transport the host relays now owns a writer to its upstream — the
    // remote WebSocket tunnel answers through a masked client frame on the same
    // socket (plaintext) or the client queue (TLS) — so an enforced reject is
    // always written by the bridge.
    let enforced_reject = mode == SemanticMode::Enforce;
    let (kind, outcome, actor) = match decision.decision {
        DecisionKind::Allow if released => (Kind::Decision, "allowed", "host"),
        DecisionKind::Allow => (Kind::Decision, "allowed", "human"),
        DecisionKind::Prompt => (Kind::Decision, "prompted", "human"),
        DecisionKind::Forbidden => {
            if mode == SemanticMode::Compare {
                (Kind::Decision, "compared", "rule")
            } else if enforced_reject {
                (Kind::Blocked, "rejected", "rule")
            } else {
                // Advisory only: the host cannot answer this transport, so it
                // forwards a warning and the human still decides.
                (Kind::Blocked, "rejected", "human")
            }
        }
    };
    let rule_id = decision.rule_id.as_str();
    audit::record(
        root,
        &Event {
            backend_id,
            transport: transport.as_str(),
            tier: TIER,
            kind,
            rule_id,
            intent_hash,
            outcome,
            actor,
        },
    );
}

/// Writes `_meta.siduo.governance` (new) and `_meta.siduo.bridgePolicy` (old
/// shape, one contract version). `allow_always` survives only on the bundled
/// sidecar — any external backend would cache that grant outside this host's
/// view, so those dialogs only offer one-shot options. Returns `None` when the
/// payload cannot carry `_meta`.
fn annotate(value: Value, decision: &Decision, transport: Transport) -> Option<String> {
    let mut value = value;
    let params = value.get_mut("params")?.as_object_mut()?;
    let meta = params
        .entry("_meta")
        .or_insert_with(|| Value::Object(Default::default()));
    if !meta.is_object() {
        *meta = Value::Object(Default::default());
    }
    let siduo = meta
        .as_object_mut()?
        .entry("siduo")
        .or_insert_with(|| Value::Object(Default::default()));
    if !siduo.is_object() {
        *siduo = Value::Object(Default::default());
    }
    let siduo = siduo.as_object_mut()?;
    siduo.insert(
        GOVERNANCE_KEY.to_string(),
        json!({
            "decision": decision.decision.as_str(),
            "ruleId": decision.rule_id,
            "reasonKey": decision.reason_key,
            "matched": decision.matched,
        }),
    );
    // Old shape, kept for one contract version so an older UI keeps warning on
    // high-risk requests instead of silently losing the hint.
    siduo.insert(
        LEGACY_KEY.to_string(),
        json!({
            "level": if decision.decision == DecisionKind::Allow { "info" } else { "warning" },
            "reason": if decision.decision == DecisionKind::Allow { decision.reason_key.as_str() } else { "destructive-command" },
            "matched": decision.matched,
        }),
    );
    let keep_allow_always =
        decision.decision == DecisionKind::Allow && transport == Transport::Sidecar;
    if !keep_allow_always {
        if let Some(options) = params.get_mut("options").and_then(Value::as_array_mut) {
            options.retain(|option| {
                let kind = option.get("kind").and_then(Value::as_str);
                let option_id = option.get("optionId").and_then(Value::as_str);
                kind != Some("allow_always") && option_id != Some("allow_always")
            });
        }
    }
    serde_json::to_string(&value).ok()
}

/// The JSON-RPC answer for an auto-released `allow` (FR-007). Only an
/// `allow_once` option qualifies: `allow_always` would outlive this decision.
fn allow_answer(value: &Value) -> Option<String> {
    let option_id = value
        .pointer("/params/options")
        .and_then(Value::as_array)?
        .iter()
        .find_map(|option| {
            if option.get("kind").and_then(Value::as_str) != Some("allow_once") {
                return None;
            }
            option.get("optionId").and_then(Value::as_str)
        })?;
    let id = value.get("id").cloned().unwrap_or(Value::Null);
    Some(
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "outcome": { "outcome": "selected", "optionId": option_id },
            }
        })
        .to_string(),
    )
}

fn first_reject_option(value: &Value) -> Option<String> {
    value
        .pointer("/params/options")
        .and_then(Value::as_array)?
        .iter()
        .find_map(|option| {
            let kind = option.get("kind").and_then(Value::as_str);
            let option_id = option.get("optionId").and_then(Value::as_str);
            match (kind, option_id) {
                (Some(kind), _) if kind.starts_with("reject") => {
                    option_id.or(Some(kind)).map(str::to_string)
                }
                (_, Some(id)) if id.starts_with("reject") => Some(id.to_string()),
                _ => None,
            }
        })
}

/// The JSON-RPC answer the bridge writes upstream (FR-007 / FR-008).
fn rejection_answer(value: &Value, decision: &Decision) -> String {
    let id = value.get("id").cloned().unwrap_or(Value::Null);
    match first_reject_option(value) {
        Some(option_id) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "outcome": { "outcome": "selected", "optionId": option_id },
            }
        })
        .to_string(),
        None => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": -32602,
                "message": format!(
                    "governance: this tool call is forbidden by {} and the backend offered no reject option",
                    decision.rule_id
                ),
            }
        })
        .to_string(),
    }
}

/// A notification the UI can render without a dialog (FR-008).
fn blocked_notice(value: &Value, decision: &Decision, intent: &ToolIntent) -> Option<String> {
    let session_id = value
        .pointer("/params/sessionId")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let tool_call_id = value
        .pointer("/params/toolCall/toolCallId")
        .and_then(Value::as_str)
        .unwrap_or_default();
    Some(
        json!({
            "jsonrpc": "2.0",
            "method": BLOCKED_METHOD,
            "params": {
                "sessionId": session_id,
                "toolCallId": tool_call_id,
                "ruleId": decision.rule_id,
                "reasonKey": decision.reason_key,
                "matched": decision.matched,
                "intentHash": intent.hash(),
            }
        })
        .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(command: &str, options: Value) -> String {
        json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "session/request_permission",
            "params": {
                "sessionId": "s-1",
                "toolCall": {
                    "toolCallId": "t-1",
                    "kind": "execute",
                    "rawInput": { "command": command }
                },
                "options": options
            }
        })
        .to_string()
    }

    fn write_request(path: &str, options: Value) -> String {
        json!({
            "jsonrpc": "2.0",
            "id": 8,
            "method": "session/request_permission",
            "params": {
                "sessionId": "s-1",
                "toolCall": {
                    "toolCallId": "t-2",
                    "kind": "write",
                    "rawInput": { "path": path }
                },
                "options": options
            }
        })
        .to_string()
    }

    fn all_options() -> Value {
        json!([
            { "optionId": "allow_once", "name": "Allow", "kind": "allow_once" },
            { "optionId": "allow_always", "name": "Always", "kind": "allow_always" },
            { "optionId": "reject_once", "name": "Reject", "kind": "reject_once" }
        ])
    }

    #[test]
    fn forbidden_requests_are_answered_upstream_with_a_reject_option() {
        let line = request("rm -rf ~/", all_options());
        match screen(&line, Transport::Sidecar, "bundled", None) {
            Screening::Answer { answer, forward } => {
                let answer: Value = serde_json::from_str(&answer).unwrap();
                assert_eq!(answer["id"], 7);
                assert_eq!(answer["result"]["outcome"]["optionId"], "reject_once");
                assert!(forward.is_some(), "a blocked notification is forwarded");
                let notice: Value = serde_json::from_str(&forward.unwrap()).unwrap();
                assert_eq!(notice["method"], BLOCKED_METHOD);
                assert_eq!(notice["params"]["ruleId"], "builtin.rm-recursive");
                assert!(
                    !notice.to_string().contains("rm -rf"),
                    "the notification must not carry the command"
                );
            }
            _ => panic!("forbidden request must be answered"),
        }
    }

    #[test]
    fn a_forbidden_request_without_a_reject_option_gets_a_jsonrpc_error() {
        let line = request(
            "git push --force origin main",
            json!([
                { "optionId": "allow_once", "name": "Allow", "kind": "allow_once" }
            ]),
        );
        match screen(&line, Transport::ChildStdio, "ext", None) {
            Screening::Answer { answer, .. } => {
                let answer: Value = serde_json::from_str(&answer).unwrap();
                assert_eq!(answer["error"]["code"], -32602);
                assert!(answer.get("result").is_none());
                assert!(answer["error"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("forbidden"));
            }
            _ => panic!("must answer with an error, never fake a selection"),
        }
    }

    #[test]
    fn prompt_requests_are_forwarded_without_allow_always_and_with_reason_keys() {
        let line = request("git reset --hard HEAD", all_options());
        match screen(&line, Transport::Sidecar, "bundled", None) {
            Screening::Rewrite(rewritten) => {
                let value: Value = serde_json::from_str(&rewritten).unwrap();
                let governance = &value["params"]["_meta"]["siduo"]["governance"];
                assert_eq!(governance["decision"], "prompt");
                assert_eq!(governance["ruleId"], "builtin.git-reset-hard");
                assert_eq!(governance["reasonKey"], "governance.reason.git-discard");
                let options: Vec<&str> = value["params"]["options"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|option| option["kind"].as_str())
                    .collect();
                assert_eq!(options, vec!["allow_once", "reject_once"]);
                // Legacy key keeps its old shape for one contract version.
                assert_eq!(
                    value["params"]["_meta"]["siduo"]["bridgePolicy"]["reason"],
                    "destructive-command"
                );
            }
            _ => panic!("prompt requests stay a UI decision"),
        }
    }

    #[test]
    fn allowed_sidecar_requests_are_answered_with_allow_once() {
        let line = request("git status", all_options());
        match screen(&line, Transport::Sidecar, "bundled", None) {
            Screening::Answer { answer, forward } => {
                let answer: Value = serde_json::from_str(&answer).unwrap();
                assert_eq!(answer["id"], 7);
                assert_eq!(answer["result"]["outcome"]["optionId"], "allow_once");
                assert!(
                    forward.is_none(),
                    "no dialog is forwarded for an allowed call"
                );
            }
            _ => panic!("the sidecar `allow` decision is auto-released"),
        }
    }

    #[test]
    fn audit_separates_host_releases_from_human_approvals() {
        // A path of its own: another test in this module owns the unsuffixed
        // name and rewrites `governance.json` in it.
        let root = std::env::temp_dir().join(format!(
            "siduo-governance-bridge-{}-actors",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        // Bundled sidecar: the bridge answers `allow_once` by itself.
        let _ = screen(
            &request("git status", all_options()),
            Transport::Sidecar,
            "bundled",
            Some(&root),
        );
        // External stdio: the identical intent is forwarded to the dialog.
        let _ = screen(
            &request("git status", all_options()),
            Transport::ChildStdio,
            "ext",
            Some(&root),
        );
        // An enforced rejection is the evaluator's verdict, not a host release.
        let _ = screen(
            &request("rm -rf ~/", all_options()),
            Transport::Sidecar,
            "bundled",
            Some(&root),
        );

        let events = audit::read_events(&root);
        let rows: Vec<(String, String, String)> = events
            .iter()
            .map(|event| {
                (
                    event["transport"].as_str().unwrap_or("").to_string(),
                    event["actor"].as_str().unwrap_or("").to_string(),
                    event["outcome"].as_str().unwrap_or("").to_string(),
                )
            })
            .collect();
        assert!(
            rows.contains(&("sidecar".into(), "host".into(), "allowed".into())),
            "the sidecar auto-answer is the host's: {rows:?}"
        );
        assert!(
            rows.contains(&("stdio".into(), "human".into(), "allowed".into())),
            "a forwarded allow is decided by the human: {rows:?}"
        );
        assert!(
            rows.contains(&("sidecar".into(), "rule".into(), "rejected".into())),
            "an enforced rejection stays the rule's: {rows:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn allowed_external_and_remote_requests_keep_human_approval_without_allow_always() {
        for transport in [Transport::ChildStdio, Transport::RemoteWs] {
            let line = request("git status", all_options());
            match screen(&line, transport, "ext", None) {
                Screening::Rewrite(rewritten) => {
                    let value: Value = serde_json::from_str(&rewritten).unwrap();
                    assert_eq!(
                        value["params"]["_meta"]["siduo"]["governance"]["decision"],
                        "allow"
                    );
                    // A persistent grant would be cached by the external
                    // backend and stop reporting calls to this host, so those
                    // dialogs only carry one-shot options.
                    let kinds: Vec<&str> = value["params"]["options"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter_map(|option| option["kind"].as_str())
                        .collect();
                    assert_eq!(
                        kinds,
                        vec!["allow_once", "reject_once"],
                        "{transport:?} must not offer `allow_always`"
                    );
                }
                _ => panic!("only the sidecar auto-releases `allow`"),
            }
        }
    }

    #[test]
    fn default_allowed_writes_still_reach_the_user() {
        let line = write_request("workspace/notes.md", all_options());
        match screen(&line, Transport::Sidecar, "bundled", None) {
            Screening::Rewrite(rewritten) => {
                let value: Value = serde_json::from_str(&rewritten).unwrap();
                assert_eq!(
                    value["params"]["_meta"]["siduo"]["governance"]["decision"],
                    "allow"
                );
            }
            _ => panic!("an unmatched write keeps human approval"),
        }
    }

    #[test]
    fn allowed_sidecar_requests_without_allow_once_still_reach_the_ui() {
        let line = request(
            "git status",
            json!([{ "optionId": "allow_always", "name": "Always", "kind": "allow_always" }]),
        );
        match screen(&line, Transport::Sidecar, "bundled", None) {
            Screening::Rewrite(_) => {}
            _ => panic!("without allow_once the request must not be auto-selected"),
        }
    }

    #[test]
    fn remote_tunnels_receive_the_reject_answer_on_their_own_writer() {
        let line = request("rm -rf ~/", all_options());
        match screen(&line, Transport::RemoteWs, "remote", None) {
            Screening::Answer { answer, forward } => {
                let value: Value = serde_json::from_str(&answer).unwrap();
                assert_eq!(value["result"]["outcome"]["outcome"], "selected");
                assert_eq!(value["result"]["outcome"]["optionId"], "reject_once");
                let notice = forward.expect("the UI still gets the blocked notice");
                assert!(notice.contains("_siduo/governance/blocked"));
            }
            _ => panic!("the remote tunnel must be answered, not only annotated"),
        }
    }

    #[test]
    fn other_lines_are_untouched() {
        assert!(matches!(
            screen(
                r#"{"jsonrpc":"2.0","id":1,"method":"session/update","params":{}}"#,
                Transport::Sidecar,
                "bundled",
                None
            ),
            Screening::None
        ));
        assert!(matches!(
            screen("not json", Transport::Sidecar, "bundled", None),
            Screening::None
        ));
    }

    /// Plan §11.2 sample C: a backend that only emits tool notifications and
    /// never asks for approval cannot be intercepted by the semantic layer.
    /// The bridge must stay silent (no decision, no audit event) so the report
    /// shows that transport as `unknown` instead of claiming coverage.
    #[test]
    fn a_backend_without_approval_requests_produces_no_decision() {
        let dir =
            std::env::temp_dir().join(format!("siduo-governance-sample-c-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let tool_update = json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": "s-1",
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "t-1",
                    "kind": "edit",
                    "title": "write file",
                    "status": "completed"
                }
            }
        })
        .to_string();
        assert!(matches!(
            screen(&tool_update, Transport::ChildStdio, "ext", Some(&dir)),
            Screening::None
        ));
        assert!(
            audit::read_events(&dir).is_empty(),
            "no approval request means no decision to record"
        );
        let report = crate::governance::report::build(&dir);
        let stdio = report
            .matrix
            .iter()
            .find(|row| row.transport == "stdio")
            .expect("stdio row");
        assert_eq!(stdio.semantic, "unknown");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn configuration_can_downgrade_forbidden_to_advisory_for_gray_release() {
        let dir =
            std::env::temp_dir().join(format!("siduo-governance-bridge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(config::CONFIG_FILE),
            r#"{"semantic":{"mode":"compare"}}"#,
        )
        .unwrap();
        let line = request("rm -rf ~/", all_options());
        assert!(matches!(
            screen(&line, Transport::Sidecar, "bundled", Some(&dir)),
            Screening::Rewrite(_)
        ));
        let events = audit::read_events(&dir);
        assert!(events.iter().any(|event| event["outcome"] == "compared"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
