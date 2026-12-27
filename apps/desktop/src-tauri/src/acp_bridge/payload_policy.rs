//! ACP message-level policy helpers used by the bridge's frame pumps.
//!
//! Kept separate from WebSocket framing (`ws_protocol.rs`): these functions
//! understand ACP JSON-RPC payloads (permission tracking, task notifications,
//! redaction + permission annotation) and do not perform any I/O.

use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::Mutex;

/// Records a server `session/request_permission` request whose answer has not
/// arrived yet. The bundled-sidecar relay uses this set to decide whether a
/// client disconnect must keep the sidecar tunnel open, so goose does not treat
/// the still-pending permission as cancelled.
pub(crate) fn note_server_permission_request(payload: &[u8], pending: &Mutex<HashSet<String>>) {
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(payload) else {
        return;
    };
    if value.get("method").and_then(serde_json::Value::as_str) != Some("session/request_permission")
    {
        return;
    }
    let Some(id) = value.get("id") else {
        return;
    };
    if let Ok(mut set) = pending.lock() {
        set.insert(id.to_string());
    }
}

/// Removes a pending permission request once the client answers it (either a
/// result or an error is an answer).
pub(crate) fn note_client_permission_answer(payload: &str, pending: &Mutex<HashSet<String>>) {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(payload) else {
        return;
    };
    if value.get("result").is_none() && value.get("error").is_none() {
        return;
    }
    let Some(id) = value.get("id") else {
        return;
    };
    if let Ok(mut set) = pending.lock() {
        set.remove(&id.to_string());
    }
}

/// Move task_execution tool-notification data into a goose session update so
/// the client receives one native event instead of re-parsing tool metadata.
pub(crate) fn lift_subagent_task(payload: &str) -> Option<(String, Option<String>)> {
    let mut value: Value = serde_json::from_str(payload).ok()?;
    let session_id = value
        .pointer("/params/sessionId")
        .and_then(Value::as_str)?
        .to_string();
    let tool_call_id = value
        .pointer("/params/update/toolCallId")
        .and_then(Value::as_str)?
        .to_string();
    let data = value.pointer("/params/update/_meta/toolNotification/params/data")?;
    if data.get("type").and_then(Value::as_str) != Some("task_execution") {
        return None;
    }
    let event = data.clone();

    if let Some(meta) = value
        .pointer_mut("/params/update/_meta")
        .and_then(Value::as_object_mut)
    {
        meta.remove("toolNotification");
        if meta.is_empty() {
            if let Some(update) = value
                .pointer_mut("/params/update")
                .and_then(Value::as_object_mut)
            {
                update.remove("_meta");
            }
        }
    }

    let native = json!({
        "jsonrpc": "2.0",
        "method": "_goose/unstable/session/update",
        "params": {
            "sessionId": session_id,
            "update": {
                "sessionUpdate": "subagent_task",
                "parentToolCallId": tool_call_id,
                "event": event,
            }
        }
    });
    Some((value.to_string(), Some(native.to_string())))
}

/// Transforms one upstream text frame before it reaches the UI/transcript
/// (ADR 0008 bridge baseline): secret-like tokens are masked, and a high-risk
/// `session/request_permission` request gets a non-blocking
/// `params._meta.zoder.bridgePolicy` warning. Returns `Some` only when the text
/// changed, so plain frames keep the fast raw-copy path. Redaction can only
/// protect the display and stored transcript; the external backend has already
/// seen the payload internally.
pub(crate) fn transform_server_payload(payload: &[u8]) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(payload).ok()?;
    let redacted = crate::redaction::redact_if_secret(text);
    if let Some(annotated) = crate::bridge_policy::annotate_permission_request(redacted.as_ref()) {
        return Some(annotated.into_bytes());
    }
    match redacted {
        std::borrow::Cow::Borrowed(_) => None,
        std::borrow::Cow::Owned(redacted) => Some(redacted.into_bytes()),
    }
}
