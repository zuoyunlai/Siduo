//! ACP message-level policy helpers used by the bridge's frame pumps.
//!
//! Kept separate from WebSocket framing (`ws_protocol.rs`): these functions
//! understand ACP JSON-RPC payloads (permission tracking, task notifications,
//! redaction + permission annotation) and do not perform any I/O.

use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

/// The backend contract manifest is the single source for the deep-contract
/// handshake the bridge advertises on behalf of the bundled goose sidecar.
/// `include_str!` also makes Cargo track the manifest as an input: editing
/// `ui/src/backendContract.json` rebuilds this crate.
const BACKEND_CONTRACT_JSON: &str = include_str!("../../../../../ui/src/backendContract.json");

/// Which upstream produced a server payload. Only the bundled goose sidecar
/// gets the bridge's deep-contract handshake; external backends never do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ServerPayloadMode {
    External,
    BundledSidecar,
}

impl ServerPayloadMode {
    /// Applies the mode's upstream transform. `External` is the pre-existing
    /// redaction + policy annotation path; `BundledSidecar` runs the same
    /// transform first and then injects the handshake into `initialize`
    /// responses, so redaction is never bypassed.
    pub(crate) fn transform(self, payload: &[u8]) -> Option<Vec<u8>> {
        match self {
            Self::External => transform_server_payload(payload),
            Self::BundledSidecar => transform_bundled_sidecar_payload(payload),
        }
    }
}

/// Builds `{version, capabilities}` from the manifest once and caches it.
fn deep_contract_handshake() -> Option<&'static Value> {
    static HANDSHAKE: OnceLock<Option<Value>> = OnceLock::new();
    HANDSHAKE
        .get_or_init(|| {
            let manifest: Value = serde_json::from_str(BACKEND_CONTRACT_JSON).ok()?;
            let version = manifest.get("contractVersion")?.as_str()?.to_string();
            let capabilities = manifest
                .get("deepCapabilities")?
                .as_array()?
                .iter()
                .map(|entry| entry.get("id").and_then(Value::as_str).map(str::to_string))
                .collect::<Option<Vec<String>>>()?;
            if capabilities.is_empty() {
                return None;
            }
            Some(json!({ "version": version, "capabilities": capabilities }))
        })
        .as_ref()
}

/// Writes the deep-contract handshake into an `initialize` response at
/// `result.agentCapabilities._meta.siduo.deepContract`, preserving every other
/// field (including `_meta.goose`). Returns `None` for anything that is not a
/// response carrying an `agentCapabilities` object, or when the manifest could
/// not be parsed.
fn inject_deep_contract_handshake(payload: &[u8]) -> Option<Vec<u8>> {
    let handshake = deep_contract_handshake()?;
    let text = std::str::from_utf8(payload).ok()?;
    if !text.contains("\"agentCapabilities\"") {
        return None;
    }
    let mut value: Value = serde_json::from_str(text).ok()?;
    let capabilities = value
        .pointer_mut("/result/agentCapabilities")?
        .as_object_mut()?;
    let meta = capabilities
        .entry("_meta")
        .or_insert_with(|| Value::Object(Default::default()))
        .as_object_mut()?;
    let siduo = meta
        .entry("siduo")
        .or_insert_with(|| Value::Object(Default::default()))
        .as_object_mut()?;
    siduo.insert("deepContract".to_string(), handshake.clone());
    serde_json::to_vec(&value).ok()
}

/// Bundled-sidecar transform: run the existing redaction/policy transform first
/// (never bypassing it), then add the deep-contract handshake to `initialize`
/// responses. Returns `Some` only when the frame changed.
pub(crate) fn transform_bundled_sidecar_payload(payload: &[u8]) -> Option<Vec<u8>> {
    let redacted = transform_server_payload(payload);
    let effective = redacted.as_deref().unwrap_or(payload);
    if let Some(injected) = inject_deep_contract_handshake(effective) {
        return Some(injected);
    }
    redacted
}

/// Records a server `session/request_permission` request whose answer has not
/// arrived yet. The bundled-sidecar relay uses this set to decide whether a
/// client disconnect must keep the sidecar tunnel open, so goose does not treat
/// the still-pending permission as cancelled.
pub(crate) fn note_server_permission_request(payload: &[u8], pending: &Mutex<HashSet<String>>) {
    if !payload
        .windows("session/request_permission".len())
        .any(|window| window == b"session/request_permission")
    {
        return;
    }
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
    if pending.lock().map(|set| set.is_empty()).unwrap_or(true) {
        return;
    }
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
    if !payload.contains("toolNotification") || !payload.contains("task_execution") {
        return None;
    }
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

/// Redacts one upstream text frame before it reaches the UI/transcript
/// (ADR 0008 bridge baseline). Returns `Some` only when the text changed, so
/// plain frames keep the fast raw-copy path. Redaction can only protect the
/// display and stored transcript; the external backend has already seen the
/// payload internally.
///
/// Policy adjudication is **not** done here: the relay asks
/// [`crate::governance::bridge::screen`] for one decision and writes (or
/// forwards) the result, so the evaluator stays the single decision point.
pub(crate) fn transform_server_payload(payload: &[u8]) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(payload).ok()?;
    // Parse-aware path: JSON escapes (`\u0061` etc.) hide a token from a
    // raw-text regex, but after deserializing the string value contains the real
    // token and `redact_if_secret` can mask it. Running the full JSON parse on
    // every frame defeated the raw fast path, so only do it when the raw text
    // has a secret hint or could hide one behind a unicode escape.
    let raw_redacted = crate::redaction::redact_if_secret(text);
    if has_json_unicode_escape(text) || matches!(raw_redacted, std::borrow::Cow::Owned(_)) {
        if let Some(json_redacted) = redact_json_payload(text) {
            crate::governance::audit::record_redaction_hit(
                crate::governance::audit::RedactionFace::Display,
            );
            return Some(json_redacted.into_bytes());
        }
    }
    match raw_redacted {
        std::borrow::Cow::Borrowed(_) => None,
        std::borrow::Cow::Owned(redacted) => {
            crate::governance::audit::record_redaction_hit(
                crate::governance::audit::RedactionFace::Display,
            );
            Some(redacted.into_bytes())
        }
    }
}

/// True only for an actual JSON `\uXXXX` escape, not for a backslash escaped
/// before a literal `u` (for example a serialized `C:\\users` path).
fn has_json_unicode_escape(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut index = 0;
    while index + 1 < bytes.len() {
        if bytes[index] == b'\\' {
            if bytes[index + 1] == b'u' {
                return true;
            }
            index += 2;
        } else {
            index += 1;
        }
    }
    false
}

/// Redacts every string value inside a parsed JSON payload. Returns a new
/// compact encoding only when at least one string changed.
fn redact_json_payload(text: &str) -> Option<String> {
    let mut value: Value = serde_json::from_str(text).ok()?;
    if !redact_json_value(&mut value) {
        return None;
    }
    serde_json::to_string(&value).ok()
}

fn redact_json_value(value: &mut Value) -> bool {
    match value {
        Value::String(text) => match crate::redaction::redact_if_secret(text) {
            std::borrow::Cow::Owned(redacted) => {
                *text = redacted;
                true
            }
            std::borrow::Cow::Borrowed(_) => false,
        },
        Value::Array(items) => {
            let mut changed = false;
            for item in items.iter_mut() {
                changed |= redact_json_value(item);
            }
            changed
        }
        Value::Object(map) => {
            let mut changed = false;
            for entry in map.values_mut() {
                changed |= redact_json_value(entry);
            }
            changed
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn initialize_response(meta: Value) -> Vec<u8> {
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": {
                "protocolVersion": 1,
                "agentCapabilities": {
                    "loadSession": true,
                    "_meta": meta,
                }
            }
        })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn redacts_a_token_whose_prefix_is_unicode_escaped() {
        let token = format!("sk-ant-{}", "b".repeat(20));
        let escaped = token.replace('s', "\\u0073").replace('k', "\\u006b");
        assert!(!escaped.contains("sk-"));
        let text = format!(
            "{{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{{\"text\":\"{escaped}\"}}}}"
        );
        let transformed = transform_server_payload(text.as_bytes()).expect("changed");
        let parsed: Value = serde_json::from_slice(&transformed).unwrap();
        let output = parsed["params"]["text"].as_str().unwrap();
        assert!(!output.contains("sk-ant-"), "{output}");
        assert!(output.contains("********"), "{output}");
    }

    #[test]
    fn redacts_a_token_hidden_behind_json_unicode_escapes() {
        let token = format!("sk-ant-{}", "a".repeat(20));
        let escaped = token.replace('a', "\\u0061");
        // Build the raw JSON text by hand so the escape sequence stays in the wire.
        let text = format!(
            "{{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{{\"text\":\"{escaped}\"}}}}"
        );
        let transformed = transform_server_payload(text.as_bytes()).expect("changed");
        let parsed: Value = serde_json::from_slice(&transformed).unwrap();
        let output = parsed["params"]["text"].as_str().unwrap();
        assert!(!output.contains("sk-ant-"), "{output}");
        assert!(output.contains("********"), "{output}");
    }

    #[test]
    fn bundled_sidecar_transform_injects_manifest_handshake_and_preserves_meta() {
        let original = initialize_response(json!({
            "goose": { "localInference": {} },
            "other": "kept"
        }));
        let transformed = transform_bundled_sidecar_payload(&original).expect("initialize changed");
        let parsed: Value = serde_json::from_slice(&transformed).unwrap();

        // The manifest is the single source: exact version and capability ids.
        let manifest: Value = serde_json::from_str(BACKEND_CONTRACT_JSON).unwrap();
        let manifest_ids: Vec<&str> = manifest["deepCapabilities"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["id"].as_str().unwrap())
            .collect();
        assert_eq!(
            serde_json::json!(manifest_ids),
            serde_json::json!(crate::acp_bridge::contract::deep_capability_ids())
        );
        let contract = &parsed["result"]["agentCapabilities"]["_meta"]["siduo"]["deepContract"];
        assert_eq!(contract["version"], manifest["contractVersion"]);
        assert_eq!(contract["capabilities"], serde_json::json!(manifest_ids));
        assert_eq!(contract["version"], crate::acp_bridge::contract_version());

        // Existing _meta entries and sibling capability fields survive.
        let meta = &parsed["result"]["agentCapabilities"]["_meta"];
        assert_eq!(meta["goose"]["localInference"], json!({}));
        assert_eq!(meta["other"], "kept");
        assert_eq!(parsed["result"]["agentCapabilities"]["loadSession"], true);
        assert_eq!(parsed["result"]["protocolVersion"], 1);
    }

    #[test]
    fn bundled_sidecar_transform_redacts_before_injecting_handshake() {
        let token = "ghp_1234567890abcdefghijklmnopqrstuvwxyz";
        let original = initialize_response(json!({
            "goose": { "note": token }
        }));
        let transformed = transform_bundled_sidecar_payload(&original).expect("changed");
        let text = String::from_utf8(transformed.clone()).unwrap();
        assert!(!text.contains(token), "redaction must still apply");
        let parsed: Value = serde_json::from_slice(&transformed).unwrap();
        assert!(parsed
            .pointer("/result/agentCapabilities/_meta/siduo/deepContract/version")
            .is_some());
    }

    #[test]
    fn bundled_sidecar_transform_ignores_non_initialize_and_non_capability_payloads() {
        let other = br#"{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s1"}}"#;
        assert!(transform_bundled_sidecar_payload(other).is_none());
        let request = br#"{"jsonrpc":"2.0","id":1,"method":"session/new","params":{}}"#;
        assert!(transform_bundled_sidecar_payload(request).is_none());
        let no_meta = br#"{"jsonrpc":"2.0","id":1,"result":{"agentCapabilities":"plain"}}"#;
        assert!(transform_bundled_sidecar_payload(no_meta).is_none());
    }

    #[test]
    fn external_transform_never_injects_the_deep_contract() {
        let original = initialize_response(json!({ "goose": { "localInference": {} } }));
        assert!(
            transform_server_payload(&original).is_none(),
            "plain initialize must stay untouched on external backends"
        );
        assert!(ServerPayloadMode::External.transform(&original).is_none());
        let bundled = ServerPayloadMode::BundledSidecar
            .transform(&original)
            .expect("bundled sidecar injects");
        let parsed: Value = serde_json::from_slice(&bundled).unwrap();
        assert!(parsed
            .pointer("/result/agentCapabilities/_meta/siduo/deepContract")
            .is_some());
    }
}
