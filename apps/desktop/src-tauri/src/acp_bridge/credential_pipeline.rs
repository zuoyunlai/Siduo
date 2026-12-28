//! Bridge credential injection and method-level audit pipeline (ADR 0008 baseline).
//! Pure ACP message policy lives in `payload_policy.rs`; this module owns the
//! per-bridge credential context, Siduo MCP server injection and audit sink.

use super::*;
/// Which backend/host an outbound `session/new` / `session/load` /
/// `session/resume` goes to, and where the registry lives (P2 T029).
/// Credentials are looked up only under `host_id`.
#[derive(Clone)]
pub(crate) struct BridgeCredentialContext {
    pub root: std::path::PathBuf,
    pub backend_id: String,
    pub host_id: String,
    pub workspace_id: Option<String>,
    /// Runtime incarnation the injected Siduo MCP caller token is bound to.
    pub incarnation: u64,
}

/// Method-level audit sink for one bridge: backend id plus the optional data
/// root used to persist the aggregate across restarts.
#[derive(Clone)]
pub(crate) struct BridgeAudit {
    pub(crate) backend_id: String,
    pub(crate) root: Option<std::path::PathBuf>,
}

impl BridgeAudit {
    pub(crate) fn for_credentials(context: &BridgeCredentialContext) -> Self {
        Self {
            backend_id: context.backend_id.clone(),
            root: Some(context.root.clone()),
        }
    }

    pub(crate) fn memory(backend_id: &str) -> Self {
        Self {
            backend_id: backend_id.to_string(),
            root: None,
        }
    }

    pub(crate) fn record_line(&self, line: &str) {
        match self.root.as_deref() {
            Some(root) => crate::audit::record_line_persisted(root, &self.backend_id, line),
            None => crate::audit::record_line(&self.backend_id, line),
        }
    }
}

/// A blocking reader that polls a short socket timeout so a teardown flag
/// interrupts it even while the client is idle. Timeouts are retried inside
/// `read` without consuming bytes, so `read_exact` never loses a partial frame.
pub(crate) struct InterruptibleStream {
    pub(crate) inner: TcpStream,
    pub(crate) stop: Arc<AtomicBool>,
}

impl Read for InterruptibleStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.stop.load(Ordering::SeqCst) {
                return Ok(0);
            }
            match self.inner.read(buffer) {
                Ok(read) => return Ok(read),
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock
                            | io::ErrorKind::TimedOut
                            | io::ErrorKind::Interrupted
                    ) => {}
                Err(error) => return Err(error),
            }
        }
    }
}

pub(crate) fn audited_transform(
    context: Option<&BridgeCredentialContext>,
    audit: &BridgeAudit,
) -> impl Fn(&str) -> Result<String, String> + Send + Sync + 'static {
    let context = context.cloned();
    let audit = audit.clone();
    move |line: &str| {
        audit.record_line(line);
        match context.as_ref() {
            Some(context) => apply_bridge_credentials(line, context),
            None => Ok(line.to_string()),
        }
    }
}

pub(crate) fn bridge_now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

/// Adds the Siduo MCP entry with a fresh short-lived caller token to
/// `session/new`, `session/load` and `session/resume` only when this backend
/// holds an explicit current grant. Injection is idempotent: an existing entry
/// with the Siduo server name is refreshed in place (new token), never
/// duplicated.
fn inject_siduo_server(
    line: &str,
    context: &BridgeCredentialContext,
    registry: &crate::mcp_registry::McpRegistryFile,
    grants: &crate::mcp_registry::McpGrantsFile,
) -> Result<String, String> {
    let mut value: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(_) => return Ok(line.to_string()),
    };
    if !matches!(
        value.get("method").and_then(Value::as_str),
        Some("session/new" | "session/load" | "session/resume")
    ) {
        return Ok(line.to_string());
    }
    if !crate::features::is_enabled(&context.root, crate::features::SIDUO_MCP) {
        return Ok(line.to_string());
    }
    if !crate::siduo_mcp::siduo_grant_present(
        registry,
        grants,
        &context.host_id,
        &context.backend_id,
        context.workspace_id.as_deref(),
    ) {
        return Ok(line.to_string());
    }
    let server = crate::siduo_mcp::global_server()?;
    let thread_id = value
        .pointer("/params/_meta/siduo/threadId")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty() && value.len() <= 128)
        .map(str::to_string);
    let Some(entry) = server.injection_for(
        &context.root,
        registry,
        grants,
        &context.host_id,
        &context.backend_id,
        context.incarnation.max(1),
        context.workspace_id.as_deref(),
        thread_id,
        bridge_now_secs(),
    ) else {
        return Ok(line.to_string());
    };
    let Some(params) = value.get_mut("params").and_then(Value::as_object_mut) else {
        return Ok(line.to_string());
    };
    let servers = params
        .entry("mcpServers".to_string())
        .or_insert_with(|| json!([]));
    let Some(list) = servers.as_array_mut() else {
        *servers = json!([entry]);
        return serde_json::to_string(&value)
            .map_err(|error| format!("无法序列化司舵 MCP 注入请求：{error}"));
    };
    match list.iter().position(|server| {
        server.get("name").and_then(Value::as_str) == Some(crate::siduo_mcp::SIDUO_SERVER_ID)
    }) {
        Some(index) => {
            list[index] = entry;
            // Drop any additional duplicate Siduo entries so the list keeps a
            // single refreshed entry.
            let mut kept = false;
            list.retain(|server| {
                if server.get("name").and_then(Value::as_str)
                    == Some(crate::siduo_mcp::SIDUO_SERVER_ID)
                {
                    if kept {
                        return false;
                    }
                    kept = true;
                }
                true
            });
        }
        None => list.push(entry),
    }
    serde_json::to_string(&value).map_err(|error| format!("无法序列化司舵 MCP 注入请求：{error}"))
}

/// Rewrites one client JSON-RPC line through `mcp_secrets`; unrelated lines
/// pass through unchanged. Errors name only the server/field.
pub(crate) fn apply_bridge_credentials(
    line: &str,
    context: &BridgeCredentialContext,
) -> Result<String, String> {
    let (registry, grants) = crate::mcp_registry::load_snapshot(&context.root)?;
    let ctx = crate::mcp_secrets::BridgeContext {
        backend_id: context.backend_id.clone(),
        host_id: context.host_id.clone(),
        workspace_id: context.workspace_id.clone(),
    };
    let lookup = |host: &str, server: &str, field: &str| -> Option<String> {
        // Host boundary: never resolve a credential stored for another host.
        if host != context.host_id {
            return None;
        }
        if field == "oauth.token" {
            crate::mcp_oauth::token_for_bridge(host, server)
        } else {
            crate::secrets::get_mcp_secret(host, server, field)
        }
    };
    let rewritten =
        crate::mcp_secrets::rewrite_client_message(line, &ctx, &registry, &grants, &lookup)?;
    inject_siduo_server(&rewritten, context, &registry, &grants)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp_registry::{grant_set, upsert_entry, McpRegistryEntry};
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(name: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!(
            "siduo-credential-pipeline-{name}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn siduo_registry(root: &std::path::Path) -> McpRegistryEntry {
        let entry = McpRegistryEntry {
            server_id: crate::siduo_mcp::SIDUO_SERVER_ID.to_string(),
            host_id: "local".to_string(),
            name: "Siduo".to_string(),
            transport: "http".to_string(),
            command: String::new(),
            args: Vec::new(),
            cwd: String::new(),
            url: "http://127.0.0.1:1/mcp".to_string(),
            env_names: Vec::new(),
            header_names: Vec::new(),
            workspace_overrides: Vec::new(),
            status: "ok".to_string(),
            oauth: false,
            source: "manual".to_string(),
        };
        upsert_entry(root, entry).unwrap().entries[0].clone()
    }

    fn enable_siduo(root: &std::path::Path) {
        crate::features::set_flags(
            root,
            std::collections::BTreeMap::from([(crate::features::SIDUO_MCP.to_string(), true)]),
        )
        .unwrap();
    }

    fn context(root: &std::path::Path) -> BridgeCredentialContext {
        BridgeCredentialContext {
            root: root.to_path_buf(),
            backend_id: "bundled".to_string(),
            host_id: "local".to_string(),
            workspace_id: None,
            incarnation: 9,
        }
    }

    fn request(method: &str, servers: Value) -> String {
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": {
                "mcpServers": servers,
                "_meta": { "siduo": { "threadId": "t-resume" } }
            }
        })
        .to_string()
    }

    fn siduo_entries(value: &Value) -> Vec<Value> {
        value["params"]["mcpServers"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|server| server["name"] == crate::siduo_mcp::SIDUO_SERVER_ID)
            .cloned()
            .collect()
    }

    fn assert_fresh_token(entry: &Value) {
        let token = entry["headers"][0]["value"].as_str().unwrap();
        let scope = crate::siduo_mcp::global_server()
            .unwrap()
            .token_scope(token)
            .expect("injected token is issued by the global server");
        assert_eq!(scope.backend_id, "bundled");
        assert_eq!(scope.incarnation, 9);
        assert_eq!(scope.thread_id.as_deref(), Some("t-resume"));
    }

    #[test]
    fn injects_siduo_for_new_load_and_resume_only_when_granted() {
        let root = temp_root("methods");
        siduo_registry(&root);
        enable_siduo(&root);
        let context = context(&root);
        let (registry, grants) = crate::mcp_registry::load_snapshot(&root).unwrap();

        // Without a grant every method passes through unchanged.
        for method in ["session/new", "session/load", "session/resume"] {
            let line = request(method, json!([]));
            assert_eq!(
                inject_siduo_server(&line, &context, &registry, &grants).unwrap(),
                line
            );
        }

        grant_set(
            &root,
            "local",
            "bundled",
            None,
            crate::siduo_mcp::SIDUO_SERVER_ID,
            None,
        )
        .unwrap();
        let (registry, grants) = crate::mcp_registry::load_snapshot(&root).unwrap();
        for method in ["session/new", "session/load", "session/resume"] {
            let out =
                inject_siduo_server(&request(method, json!([])), &context, &registry, &grants)
                    .unwrap();
            let value: Value = serde_json::from_str(&out).unwrap();
            let entries = siduo_entries(&value);
            assert_eq!(entries.len(), 1, "method {method}");
            assert_fresh_token(&entries[0]);
        }

        // Unrelated methods are never touched even when granted.
        let unrelated = request("session/prompt", json!([]));
        assert_eq!(
            inject_siduo_server(&unrelated, &context, &registry, &grants).unwrap(),
            unrelated
        );
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn existing_siduo_entry_is_refreshed_in_place_without_duplication() {
        let root = temp_root("refresh");
        siduo_registry(&root);
        enable_siduo(&root);
        grant_set(
            &root,
            "local",
            "bundled",
            None,
            crate::siduo_mcp::SIDUO_SERVER_ID,
            None,
        )
        .unwrap();
        let context = context(&root);
        let (registry, grants) = crate::mcp_registry::load_snapshot(&root).unwrap();
        let line = request(
            "session/resume",
            json!([
                {
                    "name": "other",
                    "command": "npx",
                    "args": ["-y", "srv"],
                    "env": []
                },
                {
                    "type": "http",
                    "name": crate::siduo_mcp::SIDUO_SERVER_ID,
                    "url": "http://127.0.0.1:1/mcp",
                    "headers": [{"name": "X-Siduo-Ticket", "value": "stale-token"}]
                }
            ]),
        );
        let out = inject_siduo_server(&line, &context, &registry, &grants).unwrap();
        let value: Value = serde_json::from_str(&out).unwrap();
        let servers = value["params"]["mcpServers"].as_array().unwrap();
        assert_eq!(
            servers.len(),
            2,
            "the existing entry is replaced, not added"
        );
        assert_eq!(servers[0]["name"], "other");
        let entries = siduo_entries(&value);
        assert_eq!(entries.len(), 1);
        let token = entries[0]["headers"][0]["value"].as_str().unwrap();
        assert_ne!(token, "stale-token");
        assert_fresh_token(&entries[0]);

        // Running injection again is still idempotent.
        let again = inject_siduo_server(&out, &context, &registry, &grants).unwrap();
        let again_value: Value = serde_json::from_str(&again).unwrap();
        assert_eq!(siduo_entries(&again_value).len(), 1);
        assert_eq!(
            again_value["params"]["mcpServers"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_fresh_token(&siduo_entries(&again_value)[0]);
        fs::remove_dir_all(root).ok();
    }
}
