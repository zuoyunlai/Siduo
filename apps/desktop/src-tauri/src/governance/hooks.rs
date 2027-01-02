//! Host-side `PreToolUse` hook callback (tool-governance-gateway FR-009).
//!
//! A backend that reads Claude-format hooks (the bundled goose through the
//! patches, or an external ACP CLI) gets one host-owned `PreToolUse` entry
//! pointing at the existing `siduo_mcp` loopback listener. The entry carries a
//! ticket scoped to `(backend, session, turn)`: [`begin_turn`] rotates it on
//! every turn and [`end_turn`] drops it, so a ticket copied out of the
//! workspace file stops working as soon as the turn that wrote it ends. A
//! ticket that does not resolve is answered with an explicit `deny`, never with
//! silence — the failure direction is "refuse", not "let it run".
//!
//! The callback enforces `forbidden` only. `allow` and `prompt` answer with an
//! empty decision, which leaves the call to the backend's own approval flow: a
//! hook cannot open the approval dialog, and answering `allow` there would be
//! laxer than the policy (FR-004). The evaluator is the same single one the
//! bridge uses; this module has no matching code of its own (FR-001).
//!
//! Nothing secret leaves the module: a denial carries a rule ID plus a reason
//! key, never the command, a path or a credential.

use crate::governance::audit::{self, Event, Kind};
use crate::governance::config::{self, SemanticMode};
use crate::governance::intent::ToolIntent;
use crate::governance::policy::{self, DecisionKind};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};
use tauri::Emitter;

/// Route of the hook callback on the existing `siduo_mcp` loopback listener.
/// No new listener is opened (NFR-002).
pub(crate) const HOOK_PATH: &str = "/governance/hooks/pretooluse";
/// Event the window listens on to render the same banner the bridge raises on
/// `_siduo/governance/blocked` (FR-017). A hook denial happens before the
/// bridge, so the host emits it itself here.
pub(crate) const BLOCKED_EVENT: &str = "governance://blocked";
/// Header carrying the turn ticket; the listener reads header names
/// case-insensitively.
pub(crate) const TICKET_HEADER: &str = "x-siduo-hook";
pub(crate) const REASON_TICKET_INVALID: &str = "governance.reason.hook-ticket-invalid";
const RULE_TICKET_INVALID: &str = "governance.hook-ticket-invalid";
/// Transport label for callbacks whose ticket did not resolve, so an
/// unattributed request can never be counted as a real backend's decision.
const UNKNOWN_TRANSPORT: &str = "hook";
const TIER: &str = "semantic";
/// The callback is a loopback round trip; a backend that waits longer than
/// this is broken anyway. The same budget is written into the hook entry.
const HOOK_TIMEOUT_SECS: u64 = 5;

/// One turn-scoped ticket: what the host writes into the workspace hook entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ticket {
    token: String,
    turn: u64,
    url: String,
}

#[derive(Clone, Debug)]
struct Holder {
    backend_id: String,
    session_id: String,
    transport: String,
    workspace: PathBuf,
}

#[derive(Default)]
struct Registry {
    /// Live tickets, keyed by the token the hook entry presents.
    tickets: HashMap<String, Holder>,
    /// Last turn number per `(backend, session)`, so a turn never repeats a
    /// number even after its ticket was dropped.
    turns: HashMap<String, u64>,
}

fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(Registry::default()))
}

fn lock() -> MutexGuard<'static, Registry> {
    registry()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Handle used to raise the banner the hook callback is not otherwise able to
/// show. It is the already-running app handle, not a new process or channel
/// (NFR-002); set on the first turn that installs a hook entry.
fn app_handle() -> &'static Mutex<Option<tauri::AppHandle>> {
    static APP: OnceLock<Mutex<Option<tauri::AppHandle>>> = OnceLock::new();
    APP.get_or_init(|| Mutex::new(None))
}

fn set_app(app: tauri::AppHandle) {
    *app_handle()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(app);
}

fn emit_blocked(payload: Value) {
    let app = app_handle()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    if let Some(app) = app {
        let _ = app.emit(BLOCKED_EVENT, payload);
    }
}

/// Payload for [`BLOCKED_EVENT`], shaped like the bridge's `_siduo/governance/blocked`
/// parameters so the UI renders both through one code path (FR-017). Only the
/// rule ID, the reason key, the rule's own pattern and the intent hash travel —
/// never the command, a path or a file's content (NFR-003).
fn blocked_payload(
    session_id: &str,
    backend_id: &str,
    rule_id: &str,
    reason_key: &str,
    matched: &str,
    intent_hash: &str,
) -> Value {
    json!({
        "sessionId": session_id,
        "backendId": backend_id,
        "ruleId": rule_id,
        "reasonKey": reason_key,
        "matched": matched,
        "intentHash": intent_hash,
    })
}

/// Clamps the transport label a caller supplies. An unknown value falls back to
/// the external-stdio label instead of inventing a matrix row.
fn normalize_transport(value: Option<&str>) -> &'static str {
    match value.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some("sidecar") => "sidecar",
        Some("remote") => "remote",
        Some("terminal") => "terminal",
        _ => "stdio",
    }
}

/// Rotates the ticket for one turn and returns what the hook entry must carry.
///
/// Only one ticket per workspace is live: the entry lives in the workspace's
/// own settings file, so a second session sharing that workspace must replace
/// the entry rather than leave a sibling behind that would deny its calls.
pub(crate) fn begin_turn(
    backend_id: &str,
    session_id: &str,
    transport: Option<&str>,
    workspace: &Path,
    port: u16,
) -> Ticket {
    let mut guard = lock();
    guard
        .tickets
        .retain(|_, holder| holder.workspace != workspace);
    let key = format!("{backend_id}\u{1f}{session_id}");
    let turn = {
        let counter = guard.turns.entry(key).or_insert(0);
        *counter += 1;
        *counter
    };
    let token = crate::goose::generate_token();
    guard.tickets.insert(
        token.clone(),
        Holder {
            backend_id: backend_id.to_string(),
            session_id: session_id.to_string(),
            transport: normalize_transport(transport).to_string(),
            workspace: workspace.to_path_buf(),
        },
    );
    Ticket {
        token,
        turn,
        url: format!("http://127.0.0.1:{port}{HOOK_PATH}"),
    }
}

/// Drops every ticket issued for a workspace, so the hook entry that is about
/// to be removed cannot be replayed if a copy of it survives elsewhere.
pub(crate) fn end_turn(workspace: &Path) {
    lock()
        .tickets
        .retain(|_, holder| holder.workspace != workspace);
}

/// The `PreToolUse` action written into `.claude/settings.json`. No matcher:
/// every tool call of the turn is offered to the gateway, which is what makes
/// this layer backend-independent.
pub(crate) fn action(ticket: &Ticket) -> Value {
    json!({
        "type": "http",
        "url": ticket.url,
        "headers": { "X-Siduo-Hook": ticket.token },
        "timeout": HOOK_TIMEOUT_SECS,
    })
}

/// A denial in the Claude hook response shape. Only the documented
/// `hookSpecificOutput` block is written: an out-of-schema top-level
/// `decision` value would make a strict hook runtime drop the answer, and some
/// backends then treat a missing decision as "no opinion" (fail-open). The
/// reason is `<ruleId>:<reasonKey>` — no command text, no path, no file
/// content (NFR-003).
fn denial(rule_id: &str, reason_key: &str) -> Value {
    json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": format!("{rule_id}:{reason_key}"),
        }
    })
}

fn record(
    root: Option<&Path>,
    holder: &Holder,
    kind: Kind,
    rule_id: &str,
    intent_hash: &str,
    outcome: &str,
    actor: &str,
) {
    audit::record(
        root,
        &Event {
            backend_id: &holder.backend_id,
            transport: &holder.transport,
            tier: TIER,
            kind,
            rule_id,
            intent_hash,
            outcome,
            actor,
        },
    );
}

/// What one callback produced: the answer written back to the backend plus the
/// banner payload when the call was refused (FR-017).
pub(crate) struct Outcome {
    answer: Value,
    notice: Option<Value>,
}

/// Handles one hook callback: resolves the ticket, evaluates the intent the
/// backend reported and answers with a decision (or an empty object when the
/// hook layer has nothing to say). `root` is the data root the audit stream
/// lives in; `None` falls back to the application data root.
pub(crate) fn decide(root: Option<&Path>, presented: &str, body: &str) -> Value {
    let owned = root
        .map(Path::to_path_buf)
        .or_else(|| crate::data_root().ok());
    let outcome = decide_in(owned.as_deref(), presented, body);
    if let Some(payload) = outcome.notice {
        emit_blocked(payload);
    }
    outcome.answer
}

fn refusal(answer: Value, notice: Value) -> Outcome {
    Outcome {
        answer,
        notice: Some(notice),
    }
}

/// The data root is a parameter so tests never write into the real audit
/// stream (the same split `bridge::screen` uses).
fn decide_in(root: Option<&Path>, presented: &str, body: &str) -> Outcome {
    let resolved = {
        let guard = lock();
        guard.tickets.get(presented.trim()).cloned()
    };
    let payload: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let Some(holder) = resolved else {
        // Unknown, expired or forged ticket: refuse instead of allowing. The
        // event names no backend because the ticket could not name one. The
        // session is whatever the caller claims (it is unverified), so the
        // banner can still be scoped to the right window.
        let claimed = payload
            .get("session_id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        audit::record(
            root,
            &Event {
                backend_id: "unknown",
                transport: UNKNOWN_TRANSPORT,
                tier: TIER,
                kind: Kind::Blocked,
                rule_id: RULE_TICKET_INVALID,
                intent_hash: "",
                outcome: "denied",
                actor: "rule",
            },
        );
        return refusal(
            denial(RULE_TICKET_INVALID, REASON_TICKET_INVALID),
            blocked_payload(
                claimed,
                "unknown",
                RULE_TICKET_INVALID,
                REASON_TICKET_INVALID,
                "",
                "",
            ),
        );
    };
    // A ticket is scoped to one session; a payload claiming another one is a
    // replay of an entry that should already be gone.
    let session_matches =
        payload.get("session_id").and_then(Value::as_str) == Some(holder.session_id.as_str());
    if !session_matches {
        record(
            root,
            &holder,
            Kind::Blocked,
            RULE_TICKET_INVALID,
            "",
            "denied",
            "rule",
        );
        return refusal(
            denial(RULE_TICKET_INVALID, REASON_TICKET_INVALID),
            blocked_payload(
                &holder.session_id,
                &holder.backend_id,
                RULE_TICKET_INVALID,
                REASON_TICKET_INVALID,
                "",
                "",
            ),
        );
    }
    let Some(intent) = ToolIntent::from_hook_payload(&payload) else {
        // Nothing adjudicable (no command, no path): say nothing and let the
        // backend's own flow decide, same as an intent-less ACP request.
        record(
            root,
            &holder,
            Kind::Unavailable,
            "governance.no-intent",
            "",
            "no-intent",
            "host",
        );
        return Outcome {
            answer: json!({}),
            notice: None,
        };
    };
    let decision = policy::evaluate(&intent);
    let mode = config::semantic_mode(root);
    let intent_hash = intent.hash();
    match decision.decision {
        DecisionKind::Forbidden if mode == SemanticMode::Enforce => {
            audit::record_sample(&decision.rule_id, &intent_hash, &decision.matched);
            record(
                root,
                &holder,
                Kind::Blocked,
                &decision.rule_id,
                &intent_hash,
                "rejected",
                "rule",
            );
            refusal(
                denial(&decision.rule_id, &decision.reason_key),
                blocked_payload(
                    &holder.session_id,
                    &holder.backend_id,
                    &decision.rule_id,
                    &decision.reason_key,
                    &decision.matched,
                    &intent_hash,
                ),
            )
        }
        DecisionKind::Forbidden => {
            // Compare mode is advisory: the verdict is recorded, not enforced.
            record(
                root,
                &holder,
                Kind::Decision,
                &decision.rule_id,
                &intent_hash,
                "compared",
                "rule",
            );
            Outcome {
                answer: json!({}),
                notice: None,
            }
        }
        DecisionKind::Prompt => {
            // A hook cannot open the approval dialog, so the request keeps
            // flowing to whatever approves it; `prompt` never becomes `allow`.
            record(
                root,
                &holder,
                Kind::Decision,
                &decision.rule_id,
                &intent_hash,
                "prompted",
                "human",
            );
            Outcome {
                answer: json!({}),
                notice: None,
            }
        }
        DecisionKind::Allow => {
            record(
                root,
                &holder,
                Kind::Decision,
                &decision.rule_id,
                &intent_hash,
                "allowed",
                "human",
            );
            Outcome {
                answer: json!({}),
                notice: None,
            }
        }
    }
}

/// Rotates the per-turn hook ticket and mirrors it into the workspace's
/// `.claude/settings.json`; `phase = "end"` removes the entry again.
///
/// Both phases are best effort from the turn's point of view — the UI calls
/// them fire-and-forget — but a failure to install revokes the ticket, so a
/// hook entry can never outlive the authority behind it.
#[tauri::command]
pub fn governance_turn_hooks(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::goose::BackendState>,
    workspace: String,
    backend_id: String,
    session_id: String,
    transport: Option<String>,
    phase: Option<String>,
) -> Result<(), String> {
    // Same workspace guards as `native_hook_add`: this command writes into the
    // project's `.claude/settings.json`, so it must never reach an untrusted or
    // non-active workspace.
    crate::workspace_scope::require_local_scope(&state)?;
    crate::workspace::require_active_workspace(&state, &workspace)?;
    crate::workspace_trust::require_trusted(&state.home, &workspace, "写入治理 hooks")?;
    let path = Path::new(&workspace);
    let ending = phase.as_deref() == Some("end");
    // Remote/virtual workspaces have no local file to own: the entry is written
    // only where a Claude-format backend could actually read it.
    if !path.is_dir() {
        if ending {
            end_turn(path);
        }
        return Ok(());
    }
    if ending {
        let removed = crate::hooks_info::remove_host_hook(&workspace);
        end_turn(path);
        return removed;
    }
    if backend_id.trim().is_empty() || session_id.trim().is_empty() {
        return Err("治理 hooks 需要后端与会话标识".to_string());
    }
    let port = crate::siduo_mcp::global_server()
        .map_err(|error| format!("司舵 MCP 监听不可用：{error}"))?
        .port;
    let ticket = begin_turn(&backend_id, &session_id, transport.as_deref(), path, port);
    if let Err(error) = crate::hooks_info::upsert_host_hook(&workspace, action(&ticket)) {
        end_turn(path);
        return Err(error);
    }
    // Kept so a later `deny` can raise the same banner the bridge shows: the
    // hook answer reaches the backend, not the window (FR-017).
    set_app(app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn workspace(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "siduo-hook-{}-{}-{}",
            name,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn shell_payload(session: &str, command: &str) -> String {
        json!({
            "event": "PreToolUse",
            "hook_event_name": "PreToolUse",
            "session_id": session,
            "tool_name": "developer__shell",
            "tool_input": { "command": command },
        })
        .to_string()
    }

    /// The answer alone; the banner payload is asserted separately.
    fn answer(root: Option<&Path>, presented: &str, body: &str) -> Value {
        decide_in(root, presented, body).answer
    }

    #[test]
    fn a_turn_ticket_is_reusable_inside_the_turn_and_dies_with_it() {
        let dir = workspace("reuse");
        let ticket = begin_turn("b1", "s1", Some("stdio"), &dir, 1234);
        // The turn counter is process-wide per (backend, session), so only its
        // presence is asserted here.
        assert!(ticket.turn >= 1);
        assert_eq!(action(&ticket)["headers"]["X-Siduo-Hook"], ticket.token);

        // Two calls in the same turn: both are evaluated, neither is refused.
        for _ in 0..2 {
            let answer = answer(None, &ticket.token, &shell_payload("s1", "git status"));
            assert!(answer.get("hookSpecificOutput").is_none(), "{answer}");
        }

        end_turn(&dir);
        let after = answer(None, &ticket.token, &shell_payload("s1", "git status"));
        assert_eq!(after["hookSpecificOutput"]["permissionDecision"], "deny");
        assert_eq!(
            after["hookSpecificOutput"]["permissionDecisionReason"],
            format!("{RULE_TICKET_INVALID}:{REASON_TICKET_INVALID}")
        );
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn the_next_turn_rotates_the_ticket_and_retires_the_old_one() {
        let dir = workspace("rotate");
        let first = begin_turn("b1", "s1", Some("stdio"), &dir, 1234);
        let second = begin_turn("b1", "s1", Some("stdio"), &dir, 1234);
        assert_ne!(first.token, second.token);
        assert_eq!(second.turn, first.turn + 1);

        let old = answer(None, &first.token, &shell_payload("s1", "git status"));
        assert_eq!(old["hookSpecificOutput"]["permissionDecision"], "deny");
        let current = answer(None, &second.token, &shell_payload("s1", "git status"));
        assert!(current.get("hookSpecificOutput").is_none(), "{current}");
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_ticket_does_not_authorize_another_session() {
        let dir = workspace("session");
        let ticket = begin_turn("b1", "s1", Some("stdio"), &dir, 1234);

        let answer = answer(None, &ticket.token, &shell_payload("s2", "git status"));

        assert_eq!(answer["hookSpecificOutput"]["permissionDecision"], "deny");
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_forbidden_command_is_denied_without_the_command_text() {
        let dir = workspace("forbid");
        let ticket = begin_turn("b1", "s1", Some("stdio"), &dir, 1234);

        let answer = answer(None, &ticket.token, &shell_payload("s1", "rm -rf /"));

        assert_eq!(answer["hookSpecificOutput"]["permissionDecision"], "deny");
        let reason = answer["hookSpecificOutput"]["permissionDecisionReason"]
            .as_str()
            .expect("reason");
        assert!(reason.contains(':'), "{reason}");
        assert!(!reason.contains("rm -rf"), "{reason}");
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn an_unknown_ticket_is_denied_instead_of_ignored() {
        let dir = workspace("forged");
        let ticket = begin_turn("b1", "s1", Some("stdio"), &dir, 1234);
        let forged = format!("{}x", ticket.token);

        let answer = answer(None, &forged, &shell_payload("s1", "git status"));

        assert_eq!(answer["hookSpecificOutput"]["permissionDecision"], "deny");
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_refusal_carries_the_same_banner_payload_as_the_bridge_without_the_command() {
        let dir = workspace("notice");
        let ticket = begin_turn("b1", "s1", Some("sidecar"), &dir, 1234);

        let refused = decide_in(None, &ticket.token, &shell_payload("s1", "rm -rf /"));
        // The banner names the same rule and reason the hook answer carries.
        let reason = refused.answer["hookSpecificOutput"]["permissionDecisionReason"]
            .as_str()
            .expect("reason");
        let (rule_id, reason_key) = reason.split_once(':').expect("ruleId:reasonKey");
        let notice = refused.notice.expect("banner payload");
        assert_eq!(notice["ruleId"], rule_id);
        assert_eq!(notice["reasonKey"], reason_key);
        assert_eq!(notice["sessionId"], "s1");
        assert_eq!(notice["backendId"], "b1");
        assert!(notice["intentHash"]
            .as_str()
            .is_some_and(|hash| !hash.is_empty()));
        assert!(!notice.to_string().contains("rm -rf"), "{notice}");

        // A ticket that no longer resolves is refused *and* announced.
        end_turn(&dir);
        let stale = decide_in(None, &ticket.token, &shell_payload("s1", "git status"));
        let stale_notice = stale.notice.expect("banner payload");
        assert_eq!(stale_notice["ruleId"], RULE_TICKET_INVALID);
        assert_eq!(stale_notice["reasonKey"], REASON_TICKET_INVALID);
        assert_eq!(stale_notice["backendId"], "unknown");
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn an_allowed_call_raises_no_banner() {
        let dir = workspace("quiet");
        let ticket = begin_turn("b1", "s1", Some("stdio"), &dir, 1234);

        let outcome = decide_in(None, &ticket.token, &shell_payload("s1", "git status"));

        assert!(outcome.notice.is_none());
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn the_hook_entry_is_one_http_action_on_the_existing_listener() {
        let dir = workspace("action");
        let ticket = begin_turn("b1", "s1", Some("remote"), &dir, 4711);
        let action = action(&ticket);

        assert_eq!(action["type"], "http");
        assert_eq!(action["url"], format!("http://127.0.0.1:4711{HOOK_PATH}"));
        assert!(HOOK_PATH.starts_with("/governance/"));
        fs::remove_dir_all(dir).ok();
    }
}
