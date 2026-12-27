//! Bridge credential injection and method-level audit pipeline (ADR 0008 baseline).
//! Pure ACP message policy lives in `payload_policy.rs`; this module owns the
//! per-bridge credential context, Zoder MCP server injection and audit sink.

use super::*;
/// Which backend/host an outbound `session/new` goes to, and where the
/// registry lives (P2 T029). Credentials are looked up only under `host_id`.
#[derive(Clone)]
pub(crate) struct BridgeCredentialContext {
    pub root: std::path::PathBuf,
    pub backend_id: String,
    pub host_id: String,
    pub workspace_id: Option<String>,
    /// Runtime incarnation the injected Zoder MCP caller token is bound to.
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

/// Adds the Zoder MCP entry with a fresh short-lived caller token to
/// `session/new` only when this backend holds an explicit current grant.
fn inject_zoder_server(
    line: &str,
    context: &BridgeCredentialContext,
    registry: &crate::mcp_registry::McpRegistryFile,
    grants: &crate::mcp_registry::McpGrantsFile,
) -> Result<String, String> {
    let mut value: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(_) => return Ok(line.to_string()),
    };
    if value.get("method").and_then(Value::as_str) != Some("session/new") {
        return Ok(line.to_string());
    }
    if !crate::features::is_enabled(&context.root, crate::features::ZODER_MCP) {
        return Ok(line.to_string());
    }
    if !crate::zoder_mcp::zoder_grant_present(
        registry,
        grants,
        &context.host_id,
        &context.backend_id,
        context.workspace_id.as_deref(),
    ) {
        return Ok(line.to_string());
    }
    let server = crate::zoder_mcp::global_server()?;
    let thread_id = value
        .pointer("/params/_meta/zoder/threadId")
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
            .map_err(|error| format!("无法序列化 Zoder MCP 注入请求：{error}"));
    };
    if !list.iter().any(|server| {
        server.get("name").and_then(Value::as_str) == Some(crate::zoder_mcp::ZODER_SERVER_ID)
    }) {
        list.push(entry);
    }
    serde_json::to_string(&value).map_err(|error| format!("无法序列化 Zoder MCP 注入请求：{error}"))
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
    inject_zoder_server(&rewritten, context, &registry, &grants)
}
