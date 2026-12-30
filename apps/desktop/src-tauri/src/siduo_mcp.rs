//! Siduo MCP foundation (P2 T035 / FR-013).
//!
//! A loopback-only HTTP JSON-RPC endpoint protected by a per-run ticket, plus
//! the versioned `siduo_guide` tool. Backends only receive the `siduo` server
//! entry when the user grants it explicitly; the Library stub skill is
//! projected only for backends that hold that grant.

#![allow(dead_code)]

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use std::time::{SystemTime, UNIX_EPOCH};

pub const GUIDE_VERSION: &str = "1.0.0";
pub const SIDUO_SERVER_ID: &str = "siduo";
pub const SIDUO_TOOL_NAME: &str = "siduo_guide";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guide {
    pub version: &'static str,
    pub markdown: String,
}

/// Versioned guide for `siduo_guide`. The version string also appears in the
/// stub skill, so both are generated from this single function.
pub fn guide() -> Guide {
    let markdown = format!(
        "# Siduo guide (v{GUIDE_VERSION})\n\n\
         Siduo shares skills from `.siduo/library/skills` and host-level MCP servers with every backend.\n\
         Use the `siduo_guide` tool for current capabilities, library locations and delegation rules.\n\
         Permission approvals are always asked to the user in Siduo; MCP tools never approve on their own.\n"
    );
    Guide {
        version: GUIDE_VERSION,
        markdown,
    }
}

pub const TOOL_NAMES: [&str; 14] = [
    "list_backends",
    "orchestrator_capabilities",
    "delegate_task",
    "task_status",
    "task_cancel",
    "task_ask",
    "task_gate_create",
    "task_gate_resolve",
    "worker_done",
    "thread_list",
    "thread_read",
    "thread_send",
    "thread_interrupt",
    "siduo_guide",
];

/// Default short-lived token lifetime for injected Siduo MCP entries (T038).
pub const CALLER_TOKEN_TTL_SECS: u64 = 10 * 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallerScope {
    pub backend_id: String,
    pub incarnation: u64,
    /// Thread that owns this injected entry, when known.
    pub thread_id: Option<String>,
    /// Cross-backend thread operations require a separate explicit grant.
    pub cross_backend: bool,
}

#[derive(Clone, Debug)]
struct TokenEntry {
    scope: CallerScope,
    expires_at: u64,
    /// Bound injected tokens carry the host/workspace so every request can
    /// re-check the grant and its trusted hash (runtime_ensure).
    host_id: Option<String>,
    workspace_id: Option<String>,
    root: Option<std::path::PathBuf>,
}

#[derive(Debug, Default)]
pub struct CallerTokens {
    tokens: HashMap<String, TokenEntry>,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

const MAX_CALLER_TOKENS: usize = 512;
const MAX_SERVER_CONNECTIONS: usize = 64;

impl CallerTokens {
    fn prune(&mut self, now: u64) {
        self.tokens.retain(|_, entry| entry.expires_at > now);
        while self.tokens.len() >= MAX_CALLER_TOKENS {
            let Some(oldest) = self
                .tokens
                .iter()
                .min_by_key(|(_, entry)| entry.expires_at)
                .map(|(token, _)| token.clone())
            else {
                break;
            };
            self.tokens.remove(&oldest);
        }
    }

    pub fn issue(&mut self, scope: CallerScope, now: u64, ttl_secs: u64) -> String {
        self.prune(now);
        let token = crate::goose::generate_token();
        self.tokens.insert(
            token.clone(),
            TokenEntry {
                scope,
                expires_at: now.saturating_add(ttl_secs.max(1)),
                host_id: None,
                workspace_id: None,
                root: None,
            },
        );
        token
    }

    fn issue_bound(
        &mut self,
        scope: CallerScope,
        root: &std::path::Path,
        host_id: &str,
        workspace_id: Option<&str>,
        now: u64,
        ttl_secs: u64,
    ) -> String {
        self.prune(now);
        let token = crate::goose::generate_token();
        self.tokens.insert(
            token.clone(),
            TokenEntry {
                scope,
                expires_at: now.saturating_add(ttl_secs.max(1)),
                host_id: Some(host_id.to_string()),
                workspace_id: workspace_id.map(str::to_string),
                root: Some(root.to_path_buf()),
            },
        );
        token
    }

    pub fn validate(&mut self, token: &str, now: u64) -> Option<CallerScope> {
        match self.tokens.get(token) {
            Some(entry) if entry.expires_at > now => Some(entry.scope.clone()),
            Some(_) => {
                self.tokens.remove(token);
                None
            }
            None => None,
        }
    }

    /// Per-request `runtime_ensure` for tokens issued by injection: verifies
    /// expiry and re-checks the persisted grant/trusted_hash before dispatch.
    fn validate_request(
        &mut self,
        token: &str,
        now: u64,
    ) -> Option<(CallerScope, Option<PathBuf>)> {
        let (scope, host_id, workspace_id, root) = {
            let entry = self.tokens.get(token)?;
            if entry.expires_at <= now {
                self.tokens.remove(token);
                return None;
            }
            (
                entry.scope.clone(),
                entry.host_id.clone(),
                entry.workspace_id.clone(),
                entry.root.clone(),
            )
        };
        if scope.thread_id.is_none() && !is_master_scope(&scope) {
            self.tokens.remove(token);
            return None;
        }
        if let Some(host_id) = host_id {
            let root_path = root.as_deref()?;
            if !crate::features::is_enabled(root_path, crate::features::SIDUO_MCP) {
                self.tokens.remove(token);
                return None;
            }
            let (registry, grants) = crate::mcp_registry::load_snapshot(root_path).ok()?;
            if !siduo_grant_present(
                &registry,
                &grants,
                &host_id,
                &scope.backend_id,
                workspace_id.as_deref(),
            ) {
                self.tokens.remove(token);
                return None;
            }
        }
        Some((scope, root))
    }

    pub fn revoke(&mut self, token: &str) {
        self.tokens.remove(token);
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.tokens.len()
    }
}

/// Canonical registry entry for the built-in Siduo MCP server. It is
/// provisioned automatically (never created by hand) and uses the server id
/// and name `siduo` so the bridge replaces it with the injected loopback entry.
pub fn builtin_siduo_entry() -> crate::mcp_registry::McpRegistryEntry {
    crate::mcp_registry::McpRegistryEntry {
        server_id: SIDUO_SERVER_ID.to_string(),
        host_id: "local".to_string(),
        name: SIDUO_SERVER_ID.to_string(),
        transport: "http".to_string(),
        command: String::new(),
        args: Vec::new(),
        cwd: String::new(),
        url: "http://127.0.0.1/mcp".to_string(),
        env_names: Vec::new(),
        header_names: Vec::new(),
        workspace_overrides: Vec::new(),
        status: "ok".to_string(),
        oauth: false,
        source: "builtin".to_string(),
    }
}

/// True only for the exact non-secret target of the built-in Siduo MCP
/// server. Workspace overrides and diagnostic status are allowed to vary.
pub fn is_builtin_siduo_entry(entry: &crate::mcp_registry::McpRegistryEntry) -> bool {
    let canonical = builtin_siduo_entry();
    entry.server_id == canonical.server_id
        && entry.host_id == canonical.host_id
        && entry.name == canonical.name
        && entry.transport == canonical.transport
        && entry.command == canonical.command
        && entry.args == canonical.args
        && entry.cwd == canonical.cwd
        && entry.url == canonical.url
        && entry.env_names == canonical.env_names
        && entry.header_names == canonical.header_names
        && entry.oauth == canonical.oauth
        && entry.source == canonical.source
}

/// Fingerprint the non-secret Siduo MCP target a grant confirms.
pub fn siduo_trusted_hash(host_id: &str, backend_id: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(format!("siduo-mcp:{host_id}:{backend_id}").as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn expected_siduo_hash(
    registry: &crate::mcp_registry::McpRegistryFile,
    host_id: &str,
    backend_id: &str,
) -> Option<String> {
    registry
        .entries
        .iter()
        .find(|entry| entry.host_id == host_id && entry.server_id == SIDUO_SERVER_ID)
        .map(|entry| crate::mcp_registry::trusted_hash_for(entry, backend_id))
}

/// True when the backend holds an explicit, current grant for the Siduo MCP
/// entry on this host/workspace and the entry's non-secret target still hashes
/// to the grant's `trusted_hash`. There is no default injection.
pub fn siduo_grant_present(
    registry: &crate::mcp_registry::McpRegistryFile,
    grants: &crate::mcp_registry::McpGrantsFile,
    host_id: &str,
    backend_id: &str,
    workspace_id: Option<&str>,
) -> bool {
    let Some(expected) = expected_siduo_hash(registry, host_id, backend_id) else {
        return false;
    };
    grants.grants.iter().any(|grant| {
        grant.state == "on"
            && grant.host_id == host_id
            && grant.backend_id == backend_id
            && grant.server_id == SIDUO_SERVER_ID
            && grant.trusted_hash == expected
            && (grant.workspace_id.is_none() || grant.workspace_id.as_deref() == workspace_id)
    })
}

/// Issues a short-lived caller token and returns the ACP `mcpServers` entry for
/// one backend. Returns `None` (no injection) unless an explicit Siduo MCP
/// grant exists for that host/backend/workspace.
#[allow(clippy::too_many_arguments)]
pub fn injection_entry(
    root: &std::path::Path,
    registry: &crate::mcp_registry::McpRegistryFile,
    grants: &crate::mcp_registry::McpGrantsFile,
    tokens: &mut CallerTokens,
    port: u16,
    host_id: &str,
    backend_id: &str,
    incarnation: u64,
    workspace_id: Option<&str>,
    thread_id: Option<String>,
    now: u64,
) -> Option<Value> {
    if incarnation == 0 || !siduo_grant_present(registry, grants, host_id, backend_id, workspace_id)
    {
        return None;
    }
    // Caller tokens are always thread-scoped: without a valid thread id the
    // backend would otherwise receive a token that cannot be authorized and
    // must never be treated as unbounded.
    let thread_id = thread_id.filter(|id| valid_thread_scope(id))?;
    let token = tokens.issue_bound(
        CallerScope {
            backend_id: backend_id.to_string(),
            incarnation,
            thread_id: Some(thread_id),
            cross_backend: false,
        },
        root,
        host_id,
        workspace_id,
        now,
        CALLER_TOKEN_TTL_SECS,
    );
    Some(json!({
        "type": "http",
        "name": SIDUO_SERVER_ID,
        "url": format!("http://127.0.0.1:{port}/mcp"),
        "headers": [{ "name": "X-Siduo-Ticket", "value": token }]
    }))
}

/// `runtime_ensure`: validates a caller token (backend + incarnation + expiry)
/// and re-checks that its grant still exists with the expected trusted hash.
#[allow(clippy::too_many_arguments)]
pub fn runtime_ensure(
    registry: &crate::mcp_registry::McpRegistryFile,
    grants: &crate::mcp_registry::McpGrantsFile,
    tokens: &mut CallerTokens,
    token: &str,
    host_id: &str,
    backend_id: &str,
    incarnation: u64,
    workspace_id: Option<&str>,
    now: u64,
) -> Result<CallerScope, String> {
    let scope = tokens
        .validate(token, now)
        .ok_or_else(|| "调用者令牌无效或已过期".to_string())?;
    if scope.backend_id != backend_id || scope.incarnation != incarnation || incarnation == 0 {
        return Err("调用者令牌与当前运行时 incarnation 不匹配".to_string());
    }
    if !siduo_grant_present(registry, grants, host_id, backend_id, workspace_id) {
        return Err("司舵 MCP 授权已撤销或 trusted_hash 不匹配".to_string());
    }
    Ok(scope)
}

#[tauri::command]
pub fn siduo_mcp_status() -> Value {
    json!({
        "serverId": SIDUO_SERVER_ID,
        "guideVersion": GUIDE_VERSION,
        "tools": TOOL_NAMES,
        "defaultInjected": false
    })
}

const LATEST_PROTOCOL_VERSION: &str = "2025-06-18";
const SUPPORTED_PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

fn id_schema() -> Value {
    json!({
        "type": "string",
        "minLength": 1,
        "maxLength": 128,
        "pattern": "^[A-Za-z0-9._-]+$"
    })
}

fn thread_id_schema() -> Value {
    json!({
        "type": "string",
        "minLength": 1,
        "maxLength": 64,
        "pattern": "^[A-Za-z0-9._-]+$"
    })
}

fn object_schema(properties: Value, required: &[&str]) -> Value {
    let mut schema = json!({
        "type": "object",
        "properties": properties
    });
    if required.is_empty() {
        schema["additionalProperties"] = json!(false);
    } else {
        schema["required"] = json!(required);
    }
    schema
}

fn tool_descriptor(name: &str) -> Value {
    let (description, input_schema) = match name {
        "list_backends" => (
            "List backends that are trusted, enabled and delegable for orchestration.",
            object_schema(json!({}), &[]),
        ),
        "orchestrator_capabilities" => (
            "Report Siduo orchestration capabilities, configured limits and available tools. Permission approvals are never available through MCP.",
            object_schema(json!({}), &[]),
        ),
        "delegate_task" => (
            "Delegate a task to an allowed backend and create a child thread; permission mode cannot be wider than the parent thread and sync waits are limited to 30 seconds.",
            object_schema(
                json!({
                    "taskId": id_schema(),
                    "dispatchId": id_schema(),
                    "spec": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": 4000,
                        "description": "Task description; must not exceed 4000 characters."
                    },
                    "backendId": id_schema(),
                    "model": {
                        "type": "string",
                        "description": "Optional model id; must be declared by the target backend."
                    },
                    "permissionMode": {
                        "type": "string",
                        "enum": [
                            "read-only",
                            "plan",
                            "default",
                            "ask",
                            "accept-edits",
                            "workspace-write",
                            "full-access"
                        ],
                        "description": "Optional permission mode (read-only, plan, default, ask, accept-edits, workspace-write, full-access). It must not be wider than the parent thread's permission mode."
                    },
                    "mode": {
                        "type": "string",
                        "enum": ["async", "sync"],
                        "default": "async",
                        "description": "Delegation mode; sync waits up to waitBudgetSecs for completion."
                    },
                    "waitBudgetSecs": {
                        "type": "integer",
                        "minimum": 0,
                        "maximum": 30,
                        "description": "Sync wait budget in seconds; only used in sync mode."
                    },
                    "childThreadId": thread_id_schema(),
                    "contextId": id_schema(),
                    "referenceTaskIds": {
                        "type": "array",
                        "items": id_schema(),
                        "maxItems": 32
                    },
                    "idempotencyKey": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Optional idempotency key; defaults to taskId:dispatchId."
                    },
                    "isolation": {
                        "type": "string",
                        "enum": ["worktree", "shared"],
                        "default": "worktree",
                        "description": "Optional workspace isolation. Default worktree creates an independent git worktree for a trusted git workspace (non-git or remote parents fall back to the shared workspace); explicit worktree requires a trusted git repository; shared uses the parent workspace."
                    }
                }),
                &["taskId", "dispatchId", "spec", "backendId"],
            ),
        ),
        "worker_done" => (
            "Report a dispatched task's final outcome and optional result from its worker thread.",
            object_schema(
                json!({
                    "taskId": id_schema(),
                    "dispatchId": id_schema(),
                    "outcome": {
                        "type": "string",
                        "enum": ["succeeded", "failed"]
                    },
                    "result": {
                        "type": "string",
                        "maxLength": 2000,
                        "description": "Optional worker result; stored and replayed, capped at 2000 characters."
                    }
                }),
                &["taskId", "dispatchId", "outcome"],
            ),
        ),
        "task_status" => (
            "Return a task and its dispatches when the caller is its coordinator or worker.",
            object_schema(json!({ "taskId": id_schema() }), &["taskId"]),
        ),
        "task_cancel" => (
            "Cancel a task and its active dispatches; only the coordinator thread may cancel.",
            object_schema(json!({ "taskId": id_schema() }), &["taskId"]),
        ),
        "task_ask" => (
            "Send a worker's question about a dispatched task to its parent thread or a UI card.",
            object_schema(
                json!({
                    "taskId": id_schema(),
                    "dispatchId": id_schema(),
                    "messageId": id_schema(),
                    "body": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": 2000,
                        "description": "Question text; capped at 2000 characters."
                    }
                }),
                &["taskId", "dispatchId", "messageId", "body"],
            ),
        ),
        "task_gate_create" => (
            "Create a decision gate for a task; only the coordinator thread may create gates.",
            object_schema(
                json!({
                    "taskId": id_schema(),
                    "gateId": id_schema(),
                    "question": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": 4000
                    },
                    "options": {
                        "type": "array",
                        "maxItems": 16,
                        "items": { "type": "string", "maxLength": 500 }
                    }
                }),
                &["taskId", "gateId", "question"],
            ),
        ),
        "task_gate_resolve" => (
            "Resolve a decision gate with an answer; only the coordinator thread may resolve gates and permission approvals must be answered by the user in the UI.",
            object_schema(
                json!({
                    "gateId": id_schema(),
                    "answer": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": 2000
                    }
                }),
                &["gateId", "answer"],
            ),
        ),
        "thread_list" => (
            "List threads visible to the caller within its own delegation subtree.",
            object_schema(json!({}), &[]),
        ),
        "thread_read" => (
            "Read metadata for one thread visible to the caller.",
            object_schema(
                json!({ "threadId": thread_id_schema() }),
                &["threadId"],
            ),
        ),
        "thread_send" => (
            "Queue a message to a visible thread; cross-backend delivery requires an explicit grant.",
            object_schema(
                json!({
                    "threadId": thread_id_schema(),
                    "messageId": id_schema(),
                    "body": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": 2000,
                        "description": "Message text; capped at 2000 characters."
                    }
                }),
                &["threadId", "messageId", "body"],
            ),
        ),
        "thread_interrupt" => (
            "Request an interrupt for a thread visible to the caller.",
            object_schema(
                json!({ "threadId": thread_id_schema() }),
                &["threadId"],
            ),
        ),
        "siduo_guide" => (
            "Return Siduo's versioned capability, library and permission-approval guide.",
            object_schema(json!({}), &[]),
        ),
        _ => (
            "Siduo orchestration tool.",
            object_schema(json!({}), &[]),
        ),
    };
    json!({
        "name": name,
        "description": description,
        "inputSchema": input_schema
    })
}

/// Pure JSON-RPC dispatch for the loopback server (testable without sockets).
pub fn handle_rpc(body: &str) -> Option<Value> {
    let scope = CallerScope {
        backend_id: "master".to_string(),
        incarnation: 1,
        thread_id: None,
        cross_backend: true,
    };
    let context = ServiceContext::new(
        std::path::PathBuf::new(),
        Vec::new(),
        &now_secs().to_string(),
    );
    handle_rpc_with_service(body, &scope, &context)
}

/// JSON-RPC dispatch bound to one caller scope and service context (T039/T041/T042).
pub fn handle_rpc_with_service(
    body: &str,
    scope: &CallerScope,
    context: &ServiceContext,
) -> Option<Value> {
    let request: Value = match serde_json::from_str(body) {
        Ok(value) => value,
        Err(_) => {
            return Some(json!({
                "jsonrpc": "2.0",
                "id": null,
                "error": { "code": -32700, "message": "parse error" }
            }));
        }
    };
    if !request.is_object() {
        return Some(json!({
            "jsonrpc": "2.0",
            "id": null,
            "error": { "code": -32600, "message": "invalid request" }
        }));
    }
    // A JSON-RPC notification (no `id` field) never produces a response body.
    let id = request.get("id").cloned()?;
    let method = request.get("method").and_then(Value::as_str).unwrap_or("");
    let result = match method {
        "initialize" => {
            let requested = request
                .pointer("/params/protocolVersion")
                .and_then(Value::as_str);
            let protocol_version = requested
                .filter(|version| SUPPORTED_PROTOCOL_VERSIONS.contains(version))
                .unwrap_or(LATEST_PROTOCOL_VERSION);
            json!({
                "protocolVersion": protocol_version,
                "serverInfo": { "name": "siduo", "version": env!("CARGO_PKG_VERSION") },
                "capabilities": { "tools": {}, "ping": {} }
            })
        }
        "ping" => json!({}),
        "tools/list" => {
            let tools: Vec<Value> = TOOL_NAMES
                .iter()
                .map(|name| tool_descriptor(name))
                .collect();
            json!({ "tools": tools })
        }
        "tools/call" => {
            let name = request
                .pointer("/params/name")
                .and_then(Value::as_str)
                .unwrap_or("");
            if !TOOL_NAMES.contains(&name) {
                return Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32602, "message": "unknown tool" }
                }));
            }
            let arguments = request
                .pointer("/params/arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match call_tool(context, scope, name, &arguments) {
                Ok(value) => {
                    if name == SIDUO_TOOL_NAME {
                        json!({
                            "content": [{ "type": "text", "text": guide().markdown }]
                        })
                    } else {
                        json!({
                            "content": [{ "type": "text", "text": value.to_string() }],
                            "structuredContent": value
                        })
                    }
                }
                Err(message) => {
                    json!({
                        "content": [{ "type": "text", "text": message }],
                        "isError": true
                    })
                }
            }
        }
        _ => {
            return Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": "method not found" }
            }))
        }
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.iter()
        .zip(right)
        .fold(0u8, |acc, (a, b)| acc | (a ^ b))
        == 0
}

fn read_request(stream: &mut TcpStream) -> Option<(String, String, String)> {
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    let mut header_end = None;
    let mut content_length = 0usize;
    loop {
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);
        if buffer.len() > 64 * 1024 {
            return None;
        }
        if header_end.is_none() {
            if let Some(pos) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                header_end = Some(pos + 4);
                let head = String::from_utf8_lossy(&buffer[..pos]).into_owned();
                for line in head.lines().skip(1) {
                    if let Some((name, value)) = line.split_once(':') {
                        if name.eq_ignore_ascii_case("content-length") {
                            content_length = value.trim().parse().unwrap_or(0);
                        }
                    }
                }
            }
        }
        if let Some(end) = header_end {
            if content_length > 64 * 1024 {
                return None;
            }
            let body_end = end.checked_add(content_length)?;
            if buffer.len() >= body_end {
                break;
            }
        }
    }
    let end = header_end?;
    let head = String::from_utf8_lossy(&buffer[..end - 4]).into_owned();
    let mut lines = head.lines();
    let request_line = lines.next()?.to_string();
    let ticket = lines
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("x-siduo-ticket")
                .then(|| value.trim().to_string())
        })
        .unwrap_or_default();
    let body = String::from_utf8_lossy(&buffer[end..end + content_length.min(buffer.len() - end)])
        .into_owned();
    Some((request_line, ticket, body))
}

fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    respond_with_headers(stream, status, body, &[]);
}

fn respond_with_headers(
    stream: &mut TcpStream,
    status: &str,
    body: &str,
    headers: &[(&str, &str)],
) {
    let mut response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (name, value) in headers {
        response.push_str(&format!("{name}: {value}\r\n"));
    }
    response.push_str("Connection: close\r\n\r\n");
    response.push_str(body);
    let _ = stream.write_all(response.as_bytes());
}

/// Loopback HTTP server bound to a random port; dropping it stops the loop.
pub struct SiduoMcpServer {
    pub port: u16,
    pub ticket: String,
    tokens: Arc<std::sync::Mutex<CallerTokens>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

struct ConnectionSlot(Arc<AtomicUsize>);

impl Drop for ConnectionSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn serve_connection(
    mut stream: TcpStream,
    accept_tokens: Arc<std::sync::Mutex<CallerTokens>>,
    accept_ticket: String,
    fixed_root: Option<PathBuf>,
    accept_stop: Arc<AtomicBool>,
) {
    if accept_stop.load(Ordering::SeqCst) {
        return;
    }
    let Some((request_line, presented, body)) = read_request(&mut stream) else {
        respond(&mut stream, "400 Bad Request", "{}");
        return;
    };
    let is_master = constant_time_eq(presented.as_bytes(), accept_ticket.as_bytes());
    let (caller, caller_root) = if is_master {
        (
            CallerScope {
                backend_id: "master".to_string(),
                incarnation: 1,
                thread_id: None,
                cross_backend: true,
            },
            None,
        )
    } else {
        let Some((scope, root)) = accept_tokens
            .lock()
            .ok()
            .and_then(|mut tokens| tokens.validate_request(&presented, now_secs()))
        else {
            respond(&mut stream, "401 Unauthorized", "{}");
            return;
        };
        (scope, root)
    };
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let target = parts.next().unwrap_or_default();
    if target != "/mcp" {
        respond(&mut stream, "404 Not Found", "{}");
        return;
    }
    if method != "POST" {
        respond_with_headers(
            &mut stream,
            "405 Method Not Allowed",
            "{}",
            &[("Allow", "POST")],
        );
        return;
    }
    // Bound tokens carry the data root they were injected from; the master
    // ticket falls back to the server root. Targets are always re-read from the
    // policy file so edits take effect without restarting the server.
    let root = caller_root
        .or(fixed_root)
        .unwrap_or_else(|| crate::data_root().unwrap_or_default());
    let context = ServiceContext::for_root(root.clone(), &now_secs().to_string());
    match handle_rpc_with_service(&body, &caller, &context) {
        Some(response) => respond(&mut stream, "200 OK", &response.to_string()),
        None => respond(&mut stream, "202 Accepted", ""),
    }
}

impl SiduoMcpServer {
    pub fn start() -> std::io::Result<Self> {
        Self::start_inner(None)
    }

    /// Test/integration constructor with a fixed data root. Requests still load
    /// the delegation policy through the same per-request loader as production.
    #[cfg(test)]
    pub fn start_with_root(root: std::path::PathBuf) -> std::io::Result<Self> {
        Self::start_inner(Some(root))
    }

    fn start_inner(fixed_root: Option<PathBuf>) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let ticket = crate::goose::generate_token();
        let stop = Arc::new(AtomicBool::new(false));
        let accept_stop = Arc::clone(&stop);
        let accept_ticket = ticket.clone();
        let accept_tokens = Arc::new(std::sync::Mutex::new(CallerTokens::default()));
        let server_tokens = Arc::clone(&accept_tokens);
        let active_connections = Arc::new(AtomicUsize::new(0));
        let handle = thread::spawn(move || {
            while !accept_stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        if active_connections.load(Ordering::SeqCst) >= MAX_SERVER_CONNECTIONS {
                            drop(stream);
                            continue;
                        }
                        active_connections.fetch_add(1, Ordering::SeqCst);
                        let tokens = Arc::clone(&accept_tokens);
                        let ticket = accept_ticket.clone();
                        let fixed = fixed_root.clone();
                        let conn_stop = Arc::clone(&accept_stop);
                        let slot = ConnectionSlot(Arc::clone(&active_connections));
                        thread::spawn(move || {
                            let _slot = slot;
                            serve_connection(stream, tokens, ticket, fixed, conn_stop);
                        });
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(Self {
            port,
            ticket,
            tokens: server_tokens,
            stop,
            handle: Some(handle),
        })
    }
}

impl SiduoMcpServer {
    #[cfg(test)]
    pub(crate) fn token_scope(&self, token: &str) -> Option<CallerScope> {
        self.tokens
            .lock()
            .ok()
            .and_then(|tokens| tokens.tokens.get(token).map(|entry| entry.scope.clone()))
    }

    pub fn issue_caller(&self, scope: CallerScope, now: u64, ttl_secs: u64) -> String {
        self.tokens
            .lock()
            .map(|mut tokens| tokens.issue(scope, now, ttl_secs))
            .unwrap_or_default()
    }

    /// Issues a short-lived caller token and builds the ACP entry for this
    /// server when the backend holds a current Siduo MCP grant.
    #[allow(clippy::too_many_arguments)]
    pub fn injection_for(
        &self,
        root: &std::path::Path,
        registry: &crate::mcp_registry::McpRegistryFile,
        grants: &crate::mcp_registry::McpGrantsFile,
        host_id: &str,
        backend_id: &str,
        incarnation: u64,
        workspace_id: Option<&str>,
        thread_id: Option<String>,
        now: u64,
    ) -> Option<Value> {
        let mut tokens = self.tokens.lock().ok()?;
        injection_entry(
            root,
            registry,
            grants,
            &mut tokens,
            self.port,
            host_id,
            backend_id,
            incarnation,
            workspace_id,
            thread_id,
            now,
        )
    }
}

/// Process-wide Siduo MCP loopback server, started lazily on first injection.
pub fn global_server() -> Result<Arc<SiduoMcpServer>, String> {
    static SERVER: std::sync::OnceLock<std::sync::Mutex<Option<Arc<SiduoMcpServer>>>> =
        std::sync::OnceLock::new();
    let cell = SERVER.get_or_init(|| std::sync::Mutex::new(None));
    let mut guard = cell
        .lock()
        .map_err(|_| "司舵 MCP 服务锁不可用".to_string())?;
    if let Some(server) = guard.as_ref() {
        return Ok(Arc::clone(server));
    }
    let server = Arc::new(SiduoMcpServer::start().map_err(|error| error.to_string())?);
    *guard = Some(Arc::clone(&server));
    Ok(server)
}

impl Drop for SiduoMcpServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect_timeout(
            &std::net::SocketAddr::from(([127, 0, 0, 1], self.port)),
            Duration::from_millis(100),
        );
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

// ---- P3 T039/T041/T042 service layer -------------------------------------

pub const MAX_CHILDREN: usize = 8;
pub const MAX_DEPTH: usize = 2;
pub const MAX_CONCURRENCY: usize = 4;
pub const MAX_SYNC_BUDGET_SECS: u64 = 30;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DelegateTarget {
    pub backend_id: String,
    pub trusted: bool,
    pub enabled: bool,
    pub delegable: bool,
    pub models: Vec<String>,
}

/// Loads the delegation allowlist (`orchestration-policy.json`). Missing or
/// malformed files yield an empty list, so nothing becomes delegable by default.
#[cfg(test)]
pub fn load_delegate_targets(root: &std::path::Path) -> Vec<DelegateTarget> {
    let Ok(file) = crate::orchestration::load_policy(root) else {
        return Vec::new();
    };
    file.targets
        .into_iter()
        .map(|target| DelegateTarget {
            backend_id: target.backend_id,
            trusted: target.trusted,
            enabled: target.enabled,
            delegable: target.delegable,
            models: target.models,
        })
        .collect()
}

#[derive(Clone, Debug)]
pub struct ServiceContext {
    pub root: std::path::PathBuf,
    pub targets: Vec<DelegateTarget>,
    pub limits: crate::orchestration::DelegateLimits,
    pub allow_cross_backend_threads: bool,
    pub parent_busy: bool,
    pub requires_human: bool,
    pub now_iso: String,
}

impl ServiceContext {
    pub fn new(root: std::path::PathBuf, targets: Vec<DelegateTarget>, now_iso: &str) -> Self {
        let policy = crate::orchestration::load_policy(&root).ok();
        let limits = policy
            .as_ref()
            .map(|policy| policy.limits.clone())
            .unwrap_or_default();
        let allow_cross_backend_threads = policy
            .map(|policy| policy.allow_cross_backend_threads)
            .unwrap_or(false);
        Self {
            root,
            targets,
            limits,
            allow_cross_backend_threads,
            parent_busy: false,
            requires_human: false,
            now_iso: now_iso.to_string(),
        }
    }

    /// Production constructor: reads `orchestration-policy.json` exactly once
    /// per request and derives both the delegation targets and limits from it.
    pub fn for_root(root: std::path::PathBuf, now_iso: &str) -> Self {
        let (targets, limits, allow_cross_backend_threads) =
            match crate::orchestration::load_policy(&root) {
                Ok(file) => (
                    file.targets
                        .into_iter()
                        .map(|target| DelegateTarget {
                            backend_id: target.backend_id,
                            trusted: target.trusted,
                            enabled: target.enabled,
                            delegable: target.delegable,
                            models: target.models,
                        })
                        .collect(),
                    file.limits,
                    file.allow_cross_backend_threads,
                ),
                Err(_) => (Vec::new(), Default::default(), false),
            };
        Self {
            root,
            targets,
            limits,
            allow_cross_backend_threads,
            parent_busy: false,
            requires_human: false,
            now_iso: now_iso.to_string(),
        }
    }
}

fn valid_thread_scope(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// Only the in-process master ticket gets an unscoped, cross-backend scope.
/// Bound caller tokens always carry a thread id and must never be treated as
/// master.
fn is_master_scope(scope: &CallerScope) -> bool {
    scope.backend_id == "master" && scope.cross_backend && scope.thread_id.is_none()
}

fn cross_backend_allowed(context: &ServiceContext, scope: &CallerScope) -> bool {
    scope.cross_backend || context.allow_cross_backend_threads
}

fn arg_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| format!("缺少参数：{key}"))
}

/// Wake/answer bodies are worker-controlled content; cap what can be injected
/// into a parent thread's context (audit S7/S9).
const MAX_WAKE_RESULT_CHARS: usize = 2_000;
const MAX_BODY_CHARS: usize = 2_000;
const MAX_SPEC_CHARS: usize = 4_000;
const MAX_GATE_QUESTION_CHARS: usize = 4_000;
const MAX_GATE_OPTION_CHARS: usize = 500;
const MAX_GATE_OPTIONS: usize = 16;
const MAX_GATE_ANSWER_CHARS: usize = 2_000;

fn reserved_message_id(value: &str) -> bool {
    ["wake-", "answer-", "gate-answer-", "interrupt-"]
        .iter()
        .any(|prefix| value.starts_with(prefix))
}

fn valid_permission_mode(mode: &str) -> bool {
    matches!(
        mode,
        "read-only"
            | "plan"
            | "default"
            | "ask"
            | "accept-edits"
            | "workspace-write"
            | "full-access"
    )
}

fn truncate_chars(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_string();
    }
    let mut truncated: String = value.chars().take(max_chars).collect();
    truncated.push('\u{2026}');
    truncated
}

fn opt_str(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn permission_rank(mode: Option<&str>) -> i32 {
    match mode.map(str::trim) {
        None | Some("default") | Some("ask") => 1,
        Some("read-only") | Some("plan") => 0,
        Some("accept-edits") | Some("workspace-write") => 2,
        _ => 3,
    }
}

fn descendants(
    threads: &[crate::thread_store::SiduoThread],
    root: &str,
    out: &mut Vec<crate::thread_store::SiduoThread>,
) {
    if let Some(thread) = threads.iter().find(|thread| thread.thread_id == root) {
        if !out.iter().any(|seen| seen.thread_id == thread.thread_id) {
            out.push(thread.clone());
        }
    }
    for child in threads
        .iter()
        .filter(|thread| thread.parent_thread_id.as_deref() == Some(root))
    {
        if out.iter().any(|seen| seen.thread_id == child.thread_id) {
            continue;
        }
        out.push(child.clone());
        descendants(threads, &child.thread_id, out);
    }
}

fn visible_threads(
    context: &ServiceContext,
    scope: &CallerScope,
) -> Result<Vec<crate::thread_store::SiduoThread>, String> {
    let caller_thread = scope
        .thread_id
        .as_deref()
        .ok_or_else(|| "调用者令牌缺少线程作用域".to_string())?;
    let threads = crate::thread_store::load(&context.root)?.threads;
    let mut all = Vec::new();
    descendants(&threads, caller_thread, &mut all);
    let allow_cross_backend = cross_backend_allowed(context, scope);
    Ok(all
        .into_iter()
        .filter(|thread| thread.backend_id == scope.backend_id || allow_cross_backend)
        .collect())
}

fn authorize_thread(
    context: &ServiceContext,
    scope: &CallerScope,
    thread_id: &str,
) -> Result<crate::thread_store::SiduoThread, String> {
    visible_threads(context, scope)?
        .into_iter()
        .find(|thread| thread.thread_id == thread_id)
        .ok_or_else(|| "线程不存在或无权访问".to_string())
}

fn authorize_worker(
    root: &std::path::Path,
    scope: &CallerScope,
    task_id: &str,
    dispatch_id: &str,
) -> Result<crate::orchestration::Dispatch, String> {
    let file = crate::orchestration::load(root)?;
    let dispatch = file
        .dispatches
        .iter()
        .find(|dispatch| dispatch.dispatch_id == dispatch_id && dispatch.task_id == task_id)
        .ok_or_else(|| "dispatch 不存在或不属于该任务".to_string())?;
    if scope.thread_id.as_deref() != Some(dispatch.thread_id.as_str())
        || scope.backend_id != dispatch.backend_id
    {
        return Err("越权：调用者不是该 dispatch 的 worker".to_string());
    }
    Ok(dispatch.clone())
}

fn authorize_coordinator(
    root: &std::path::Path,
    scope: &CallerScope,
    task_id: &str,
) -> Result<crate::orchestration::Task, String> {
    let file = crate::orchestration::load(root)?;
    let task = file
        .tasks
        .iter()
        .find(|task| task.task_id == task_id)
        .ok_or_else(|| format!("任务不存在：{task_id}"))?;
    match task.parent_thread_id.as_deref() {
        Some(parent) if scope.thread_id.as_deref() == Some(parent) => Ok(task.clone()),
        None if is_master_scope(scope) => Ok(task.clone()),
        _ => Err("越权：只有协调者线程可以执行该操作".to_string()),
    }
}

fn thread_depth(threads: &[crate::thread_store::SiduoThread], thread_id: &str) -> usize {
    let mut depth = 0;
    let mut current = threads
        .iter()
        .find(|thread| thread.thread_id == thread_id)
        .and_then(|thread| thread.parent_thread_id.as_deref());
    while let Some(parent) = current {
        depth += 1;
        if depth > 16 {
            break;
        }
        current = threads
            .iter()
            .find(|thread| thread.thread_id == parent)
            .and_then(|thread| thread.parent_thread_id.as_deref());
    }
    depth
}

fn delivery_mode(context: &ServiceContext, parent_thread_id: Option<&str>) -> &'static str {
    let Some(parent) = parent_thread_id else {
        return "query_only";
    };
    let exists = crate::thread_store::load(&context.root)
        .map(|file| file.threads.iter().any(|thread| thread.thread_id == parent))
        .unwrap_or(false);
    if !exists {
        return "query_only";
    }
    if context.parent_busy {
        "queued"
    } else {
        "prompt"
    }
}

#[allow(clippy::too_many_arguments)]
/// Deterministic, valid worktree name for a delegated child thread. Dots become
/// hyphens (the main worktree validator rejects `..`), and the prefix keeps the
/// name valid even when the thread id starts with a dot or dash.
fn delegation_worktree_name(child_thread_id: &str) -> String {
    let sanitized: String = child_thread_id
        .chars()
        .map(|c| if c == '.' { '-' } else { c })
        .take(40)
        .collect();
    format!("delegate-{sanitized}")
}

fn tool_delegate_task(
    context: &ServiceContext,
    scope: &CallerScope,
    args: &Value,
) -> Result<Value, String> {
    let caller_thread = scope
        .thread_id
        .as_deref()
        .ok_or_else(|| "调用者令牌缺少线程作用域".to_string())?;
    let task_id = arg_str(args, "taskId")?;
    let dispatch_id = arg_str(args, "dispatchId")?;
    let spec = arg_str(args, "spec")?;
    if spec.chars().count() > MAX_SPEC_CHARS {
        return Err("任务描述过长".to_string());
    }
    let backend_id = arg_str(args, "backendId")?;
    let target = context
        .targets
        .iter()
        .find(|target| target.backend_id == backend_id)
        .filter(|target| target.trusted && target.enabled && target.delegable)
        .ok_or_else(|| "目标后端未被信任、未启用或不允许被委派".to_string())?;
    let requested_model = opt_str(args, "model");
    if let Some(model) = requested_model.as_deref() {
        if !target.models.iter().any(|candidate| candidate == model) {
            return Err("目标后端未声明该模型".to_string());
        }
    }
    let threads = crate::thread_store::load(&context.root)?.threads;
    let parent = threads
        .iter()
        .find(|thread| thread.thread_id == caller_thread)
        .ok_or_else(|| "父线程不存在".to_string())?
        .clone();
    if parent.backend_id != scope.backend_id {
        return Err("越权：调用者与父线程后端不一致".to_string());
    }
    let requested_permission = opt_str(args, "permissionMode");
    if let Some(mode) = requested_permission.as_deref() {
        if !valid_permission_mode(mode) {
            return Err("permissionMode 不合法".to_string());
        }
    }
    if permission_rank(requested_permission.as_deref())
        > permission_rank(parent.permission_mode.as_deref())
    {
        return Err("权限不得宽于父线程".to_string());
    }
    let effective_permission = requested_permission
        .clone()
        .or_else(|| parent.permission_mode.clone());
    if thread_depth(&threads, caller_thread) >= context.limits.max_depth {
        return Err(format!("超过委派深度上限（{}）", context.limits.max_depth));
    }
    let mode = opt_str(args, "mode").unwrap_or_else(|| "async".to_string());
    if mode != "async" && mode != "sync" {
        return Err("委派模式只能是 async 或 sync".to_string());
    }
    let mut wait_budget_secs = 0u64;
    if mode == "sync" {
        wait_budget_secs = args
            .get("waitBudgetSecs")
            .and_then(Value::as_u64)
            .unwrap_or(MAX_SYNC_BUDGET_SECS);
        if wait_budget_secs > MAX_SYNC_BUDGET_SECS {
            return Err(format!("同步等待预算不能超过 {MAX_SYNC_BUDGET_SECS} 秒"));
        }
    }
    let child_thread_id = opt_str(args, "childThreadId").unwrap_or_else(|| {
        const SUFFIX: &str = "-child";
        let base: String = task_id.chars().take(64 - SUFFIX.len()).collect();
        format!("{base}{SUFFIX}")
    });
    let context_id = opt_str(args, "contextId");
    let reference_task_ids = match args.get("referenceTaskIds") {
        Some(value) => value
            .as_array()
            .ok_or_else(|| "referenceTaskIds 必须是字符串数组".to_string())?
            .iter()
            .map(|item| {
                item.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| "referenceTaskIds 必须是字符串数组".to_string())
            })
            .collect::<Result<Vec<_>, _>>()?,
        None => Vec::new(),
    };
    let requested = json!({
        "backendId": target.backend_id,
        "model": requested_model,
        "permissionMode": requested_permission,
    });
    let effective = json!({
        "backendId": target.backend_id,
        "model": requested_model,
        "permissionMode": effective_permission,
    });
    let idempotency_key =
        opt_str(args, "idempotencyKey").unwrap_or_else(|| format!("{task_id}:{dispatch_id}"));
    let requested_isolation = opt_str(args, "isolation");
    if let Some(value) = requested_isolation.as_deref() {
        if value != "worktree" && value != "shared" {
            return Err("isolation 只能是 worktree 或 shared".to_string());
        }
    }
    let explicit_worktree = requested_isolation.as_deref() == Some("worktree");
    let title: String = spec.chars().take(80).collect();
    let mut child = crate::thread_store::SiduoThread {
        thread_id: child_thread_id.clone(),
        backend_id: target.backend_id.clone(),
        acp_session_id: None,
        workspace: parent.workspace.clone(),
        workspace_scope: parent.workspace_scope.clone(),
        host_id: parent.host_id.clone(),
        title,
        relation: crate::thread_store::ThreadRelation::Delegated,
        parent_thread_id: Some(caller_thread.to_string()),
        permission_mode: effective_permission,
        isolation: Some(crate::thread_store::ThreadIsolation::Shared),
        handoff: None,
        created_at: context.now_iso.clone(),
        updated_at: context.now_iso.clone(),
    };
    // P0-3: delegated child threads are insert-only. A caller-supplied
    // `childThreadId` that collides with an existing thread is rejected without
    // touching that thread, and the thread insert and task persist are ordered
    // so a task failure compensates the just-inserted child instead of leaving
    // an orphan or overwriting identity/authorization fields.
    crate::thread_store::validate_thread(&child)?;
    // FR-016/FR-014: delegated children follow the same default isolation as
    // fan-out and collaboration templates. Default attempts a worktree for a
    // trusted local git workspace and falls back to the shared parent workspace
    // elsewhere; an explicit `worktree` request must not silently degrade.
    let mut created_worktree: Option<(std::path::PathBuf, String)> = None;
    if requested_isolation.as_deref() != Some("shared") && parent.workspace_scope == "local" {
        let workspace_root = std::path::PathBuf::from(&parent.workspace);
        if workspace_root.join(".git").exists() {
            if !crate::workspace_trust::is_trusted(
                &context.root.join("goose-home"),
                &parent.workspace,
            ) {
                return Err("工作区未被信任，拒绝创建委派工作树".to_string());
            }
            let name = delegation_worktree_name(&child_thread_id);
            let path = crate::workspace::create_worktree_in(&workspace_root, &name)?;
            let path_text = path.to_string_lossy().into_owned();
            child.workspace = path_text.clone();
            child.isolation =
                Some(crate::thread_store::ThreadIsolation::Worktree { path: path_text });
            created_worktree = Some((workspace_root, name));
        } else if explicit_worktree {
            return Err(
                "工作区不是 git 仓库，无法创建独立 worktree；请显式使用 isolation: shared"
                    .to_string(),
            );
        }
    }
    if let Err(error) = crate::thread_store::insert(&context.root, child) {
        if let Some((workspace_root, name)) = &created_worktree {
            let _ = crate::workspace::remove_worktree_in(workspace_root, name);
        }
        return Err(error);
    }
    // Audit S8: one persisted mutation. A failed dispatch no longer leaves a
    // permanent `ready` orphan behind.
    // FR-029 (audit 2026-12-28 A3): child-count and concurrency limits are
    // enforced inside the orchestration mutation (create_dispatched_task_limited)
    // rather than on pre-lock snapshots, so concurrent delegations cannot race
    // past them. Depth stays a pre-check because it only depends on thread
    // hierarchy, which insert-only child creation never rewrites.
    if let Err(error) = crate::orchestration::create_dispatched_task_limited(
        &context.root,
        task_id,
        spec,
        Some(caller_thread.to_string()),
        context_id,
        reference_task_ids,
        dispatch_id,
        target.backend_id.as_str(),
        &child_thread_id,
        &idempotency_key,
        Some(requested.to_string()),
        Some(effective.to_string()),
        &context.now_iso,
        &context.limits,
    ) {
        let _ = crate::thread_store::delete(&context.root, &child_thread_id);
        if let Some((workspace_root, name)) = &created_worktree {
            let _ = crate::workspace::remove_worktree_in(workspace_root, name);
        }
        return Err(error);
    }
    if mode == "sync" {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(wait_budget_secs);
        loop {
            let observed = crate::orchestration::change_generation();
            let file = crate::orchestration::load(&context.root)?;
            if let Some(task) = file.tasks.iter().find(|task| task.task_id == task_id) {
                let finished = matches!(
                    task.status,
                    crate::orchestration::TaskStatus::Completed
                        | crate::orchestration::TaskStatus::Failed
                        | crate::orchestration::TaskStatus::Canceled
                        | crate::orchestration::TaskStatus::Rejected
                        | crate::orchestration::TaskStatus::WaitingInput
                        | crate::orchestration::TaskStatus::WaitingAuth
                        | crate::orchestration::TaskStatus::Blocked
                );
                if finished {
                    let status = match task.status {
                        crate::orchestration::TaskStatus::Completed => "completed",
                        crate::orchestration::TaskStatus::Failed => "failed",
                        crate::orchestration::TaskStatus::Canceled => "canceled",
                        crate::orchestration::TaskStatus::Rejected => "rejected",
                        crate::orchestration::TaskStatus::WaitingInput => "waiting_input",
                        crate::orchestration::TaskStatus::WaitingAuth => "waiting_auth",
                        crate::orchestration::TaskStatus::Blocked => "blocked",
                        _ => "dispatched",
                    };
                    let mut receipt = json!({
                        "taskId": task_id,
                        "dispatchId": dispatch_id,
                        "threadId": child_thread_id,
                        "mode": mode,
                        "status": status,
                        "taskState": status,
                        "waitTimeout": false,
                        "requested": requested,
                        "effective": effective,
                    });
                    if let Some(result) = task.result.as_deref() {
                        receipt["result"] = Value::String(result.to_string());
                    }
                    if let Some(reason) = task.failure_reason.as_deref() {
                        receipt["failureReason"] = Value::String(reason.to_string());
                    }
                    if let Some(reason) = task.blocked_reason.as_deref() {
                        receipt["blockedReason"] = Value::String(reason.to_string());
                    }
                    return Ok(receipt);
                }
            }
            let now = std::time::Instant::now();
            if now >= deadline {
                break;
            }
            let remaining = deadline.saturating_duration_since(now);
            crate::orchestration::wait_for_change(
                observed,
                std::cmp::min(remaining, std::time::Duration::from_millis(500)),
            );
        }
        return Ok(json!({
            "taskId": task_id,
            "dispatchId": dispatch_id,
            "threadId": child_thread_id,
            "mode": mode,
            "status": "pending",
            "taskState": "dispatched",
            "waitTimeout": true,
            "requested": requested,
            "effective": effective,
        }));
    }
    Ok(json!({
        "taskId": task_id,
        "dispatchId": dispatch_id,
        "threadId": child_thread_id,
        "mode": mode,
        "status": "dispatched",
        "taskState": "dispatched",
        "waitTimeout": false,
        "requested": requested,
        "effective": effective,
    }))
}

fn tool_worker_done(
    context: &ServiceContext,
    scope: &CallerScope,
    args: &Value,
) -> Result<Value, String> {
    let task_id = arg_str(args, "taskId")?;
    let dispatch_id = arg_str(args, "dispatchId")?;
    authorize_worker(&context.root, scope, task_id, dispatch_id)?;
    let outcome = match arg_str(args, "outcome")? {
        "succeeded" => crate::orchestration::DispatchOutcome::Succeeded,
        "failed" => crate::orchestration::DispatchOutcome::Failed,
        _ => return Err("outcome 只能是 succeeded 或 failed".to_string()),
    };
    // Worker output is stored and replayed; cap it at the source so neither
    // the task record nor the wake can grow without bound (audit S9).
    let result = opt_str(args, "result").map(|value| truncate_chars(&value, MAX_WAKE_RESULT_CHARS));
    let result_for_wake = result.clone();
    let scope_thread = scope.thread_id.clone().unwrap_or_default();
    // FR-027 (audit 2026-12-28 A2): completion and the parent wake are written
    // in one persisted mutation. Repeating worker_done for the same dispatch
    // returns the stored task and wake (`replayed: true`) instead of failing as
    // a duplicate report or appending another wake; the first outcome wins.
    let report = crate::orchestration::complete_dispatch_with_wake(
        &context.root,
        task_id,
        dispatch_id,
        outcome,
        result,
        &context.now_iso,
        |task| {
            let delivery = delivery_mode(context, task.parent_thread_id.as_deref());
            if delivery != "prompt" && delivery != "queued" {
                return None;
            }
            // Audit S7: worker output is untrusted content, not system text. The
            // wake names its source, quotes the result and caps its size instead
            // of presenting it with a `[system]` authority marker and no limit.
            let wake = format!(
                "委派任务回报（来源：子线程 {}，任务 {}，结果 {}）\n> {}",
                scope_thread,
                task_id,
                if outcome == crate::orchestration::DispatchOutcome::Succeeded {
                    "succeeded"
                } else {
                    "failed"
                },
                truncate_chars(
                    result_for_wake.as_deref().unwrap_or(""),
                    MAX_WAKE_RESULT_CHARS
                )
            );
            Some(crate::orchestration::Message {
                message_id: format!("wake-{task_id}-{dispatch_id}"),
                dispatch_id: Some(dispatch_id.to_string()),
                task_id: Some(task_id.to_string()),
                kind: "wake".to_string(),
                body: wake,
                answer: None,
                answered_by: None,
                parent_thread_id: task.parent_thread_id.clone(),
                delivery_state: Some("pending".to_string()),
                delivery_attempts: None,
                delivered_at: None,
                revision: 0,
            })
        },
    )?;
    let delivery = delivery_mode(context, report.task.parent_thread_id.as_deref());
    let mut response = json!({
        "taskId": task_id,
        "dispatchId": dispatch_id,
        "status": report.task.status,
        "delivery": delivery,
        "replayed": report.replayed,
    });
    if delivery == "prompt" || delivery == "queued" {
        if let Some(wake) = report.wake {
            response["wakePrompt"] = Value::String(wake.body);
        }
    }
    Ok(response)
}

fn tool_task_ask(
    context: &ServiceContext,
    scope: &CallerScope,
    args: &Value,
) -> Result<Value, String> {
    let dispatch_id = arg_str(args, "dispatchId")?;
    let task_id = arg_str(args, "taskId")?;
    let message_id = arg_str(args, "messageId")?;
    if reserved_message_id(message_id) {
        return Err("messageId 使用了系统保留前缀".to_string());
    }
    let body = truncate_chars(arg_str(args, "body")?, MAX_BODY_CHARS);
    authorize_worker(&context.root, scope, task_id, dispatch_id)?;
    let parent_thread_id = crate::orchestration::load(&context.root)
        .ok()
        .and_then(|file| {
            file.tasks
                .iter()
                .find(|task| task.task_id == task_id)
                .and_then(|task| task.parent_thread_id.clone())
        });
    crate::orchestration::record_message(
        &context.root,
        crate::orchestration::Message {
            message_id: message_id.to_string(),
            dispatch_id: Some(dispatch_id.to_string()),
            task_id: Some(task_id.to_string()),
            kind: "ask".to_string(),
            body: body.to_string(),
            answer: None,
            answered_by: None,
            parent_thread_id: parent_thread_id.clone(),
            delivery_state: None,
            delivery_attempts: None,
            delivered_at: None,
            revision: 0,
        },
    )?;
    // A live parent thread receives the question; a missing/inactive parent
    // (or an explicit policy requiring a human) surfaces it as a UI card.
    let delivery = if context.parent_busy
        || context.requires_human
        || !matches!(
            delivery_mode(context, parent_thread_id.as_deref()),
            "prompt" | "queued"
        ) {
        "ui_card"
    } else {
        "parent_thread"
    };
    Ok(json!({ "messageId": message_id, "delivery": delivery, "kind": "ask" }))
}

fn tool_task_gate_create(
    context: &ServiceContext,
    scope: &CallerScope,
    args: &Value,
) -> Result<Value, String> {
    let task_id = arg_str(args, "taskId")?;
    authorize_coordinator(&context.root, scope, task_id)?;
    let gate_id = arg_str(args, "gateId")?;
    let question = arg_str(args, "question")?;
    if question.chars().count() > MAX_GATE_QUESTION_CHARS {
        return Err("决策门问题过长".to_string());
    }
    let options = match args.get("options") {
        None => Vec::new(),
        Some(value) => value
            .as_array()
            .ok_or_else(|| "options 必须是字符串数组".to_string())?
            .iter()
            .map(|item| {
                item.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| "options 必须是字符串数组".to_string())
            })
            .collect::<Result<Vec<_>, _>>()?,
    };
    if options.len() > MAX_GATE_OPTIONS
        || options
            .iter()
            .any(|option| option.is_empty() || option.chars().count() > MAX_GATE_OPTION_CHARS)
    {
        return Err("决策门选项数量或长度超限".to_string());
    }
    let gate = crate::orchestration::create_gate(
        &context.root,
        crate::orchestration::Gate {
            gate_id: gate_id.to_string(),
            task_id: task_id.to_string(),
            question: question.to_string(),
            options,
            resolution: None,
            answered_by: None,
            revision: 0,
        },
    )?;
    Ok(json!({ "gateId": gate.gate_id, "taskId": gate.task_id, "options": gate.options }))
}

fn tool_task_gate_resolve(
    context: &ServiceContext,
    scope: &CallerScope,
    args: &Value,
) -> Result<Value, String> {
    let gate_id = arg_str(args, "gateId")?;
    let answer = arg_str(args, "answer")?;
    if answer.chars().count() > MAX_GATE_ANSWER_CHARS {
        return Err("决策门决议过长".to_string());
    }
    let file = crate::orchestration::load(&context.root)?;
    let gate = file
        .gates
        .iter()
        .find(|gate| gate.gate_id == gate_id)
        .ok_or_else(|| format!("决策门不存在：{gate_id}"))?;
    authorize_coordinator(&context.root, scope, &gate.task_id)?;
    let answered_by = format!(
        "{}:{}",
        scope.backend_id,
        scope.thread_id.as_deref().unwrap_or("coordinator")
    );
    let gate = crate::orchestration::resolve_gate(&context.root, gate_id, answer, &answered_by)?;
    Ok(json!({
        "gateId": gate.gate_id,
        "resolution": gate.resolution,
        "answeredBy": gate.answered_by,
    }))
}

fn tool_task_status(
    context: &ServiceContext,
    scope: &CallerScope,
    args: &Value,
) -> Result<Value, String> {
    let task_id = arg_str(args, "taskId")?;
    let file = crate::orchestration::load(&context.root)?;
    let task = file
        .tasks
        .iter()
        .find(|task| task.task_id == task_id)
        .ok_or_else(|| format!("任务不存在：{task_id}"))?;
    let dispatches: Vec<_> = file
        .dispatches
        .iter()
        .filter(|dispatch| dispatch.task_id == task_id)
        .cloned()
        .collect();
    let gates: Vec<_> = file
        .gates
        .iter()
        .filter(|gate| gate.task_id == task_id)
        .cloned()
        .collect();
    let messages: Vec<_> = file
        .messages
        .iter()
        .filter(|message| message.task_id.as_deref() == Some(task_id))
        .cloned()
        .collect();
    let authorized = match scope.thread_id.as_deref() {
        None => is_master_scope(scope),
        Some(thread) => {
            task.parent_thread_id.as_deref() == Some(thread)
                || dispatches.iter().any(|dispatch| {
                    dispatch.thread_id == thread && dispatch.backend_id == scope.backend_id
                })
        }
    };
    if !authorized {
        return Err("任务不存在或无权访问".to_string());
    }
    Ok(json!({
        "task": task,
        "dispatches": dispatches,
        "gates": gates,
        "messages": messages
    }))
}

fn tool_task_cancel(
    context: &ServiceContext,
    scope: &CallerScope,
    args: &Value,
) -> Result<Value, String> {
    let task_id = arg_str(args, "taskId")?;
    authorize_coordinator(&context.root, scope, task_id)?;
    let task = crate::orchestration::cancel_task(&context.root, task_id, &context.now_iso)?;
    // FR-030 (audit 2026-12-28 A4): canceling a task must also interrupt its
    // running worker turn, not just flip the persisted task state. Persist a
    // thread_interrupt addressed to the worker thread; the UI wake delivery
    // turns it into a session/cancel and acks it.
    let file = crate::orchestration::load(&context.root)?;
    if let Some(dispatch) = file
        .dispatches
        .iter()
        .rev()
        .find(|dispatch| dispatch.task_id == task_id)
    {
        let message_id = format!("interrupt-{task_id}");
        if !file
            .messages
            .iter()
            .any(|message| message.message_id == message_id)
        {
            if let Err(error) = crate::orchestration::record_message(
                &context.root,
                crate::orchestration::Message {
                    message_id: message_id.clone(),
                    dispatch_id: Some(dispatch.dispatch_id.clone()),
                    task_id: Some(task_id.to_string()),
                    kind: "thread_interrupt".to_string(),
                    body: format!(
                        "任务 {task_id} 已被协调者取消（来源：{}）",
                        scope.thread_id.as_deref().unwrap_or("coordinator")
                    ),
                    answer: None,
                    answered_by: None,
                    parent_thread_id: Some(dispatch.thread_id.clone()),
                    delivery_state: Some("pending".to_string()),
                    delivery_attempts: None,
                    delivered_at: None,
                    revision: 0,
                },
            ) {
                // The cancellation itself already succeeded; surface the failure
                // to queue the interrupt rather than hiding it (not an Err so
                // the caller still observes the canceled task).
                crate::log_warn!("siduo-mcp", "task cancel interrupt not queued: {error}");
            }
        }
    }
    let reason = task.blocked_reason.clone().or_else(|| {
        (task.status == crate::orchestration::TaskStatus::Canceled).then(|| "cancelled".to_string())
    });
    Ok(json!({ "taskId": task.task_id, "status": task.status, "reason": reason }))
}

/// Dispatches one Siduo MCP tool call under `scope`. Permission approvals have
/// no tool here and are explicitly refused.
pub fn call_tool(
    context: &ServiceContext,
    scope: &CallerScope,
    tool: &str,
    args: &Value,
) -> Result<Value, String> {
    if tool.to_ascii_lowercase().contains("permission")
        || tool.to_ascii_lowercase().contains("approve")
    {
        return Err("权限审批只能由用户在 UI 回答，司舵 MCP 不提供代答工具".to_string());
    }
    match tool {
        "siduo_guide" => Ok(json!({
            "content": [{ "type": "text", "text": guide().markdown }],
            "version": GUIDE_VERSION
        })),
        "orchestrator_capabilities" => Ok(json!({
            "tools": TOOL_NAMES,
            "limits": {
                "maxChildren": context.limits.max_children,
                "maxDepth": context.limits.max_depth,
                "maxConcurrency": context.limits.max_concurrency
            },
            "asyncByDefault": true,
            "syncBudgetMaxSecs": MAX_SYNC_BUDGET_SECS,
            "crossBackendThreads": context.allow_cross_backend_threads,
            "permissionApprovalViaMcp": false
        })),
        "list_backends" => {
            let rows: Vec<Value> = context
                .targets
                .iter()
                .filter(|target| target.trusted && target.enabled && target.delegable)
                .map(|target| json!({ "backendId": target.backend_id, "models": target.models }))
                .collect();
            Ok(json!({ "backends": rows }))
        }
        "delegate_task" => tool_delegate_task(context, scope, args),
        "worker_done" => tool_worker_done(context, scope, args),
        "task_ask" => tool_task_ask(context, scope, args),
        "task_gate_create" => tool_task_gate_create(context, scope, args),
        "task_gate_resolve" => tool_task_gate_resolve(context, scope, args),
        "task_status" => tool_task_status(context, scope, args),
        "task_cancel" => tool_task_cancel(context, scope, args),
        "thread_list" => {
            let rows: Vec<Value> = visible_threads(context, scope)?
                .into_iter()
                .map(|thread| {
                    json!({
                        "threadId": thread.thread_id,
                        "backendId": thread.backend_id,
                        "title": thread.title,
                        "parentThreadId": thread.parent_thread_id
                    })
                })
                .collect();
            Ok(json!({ "threads": rows }))
        }
        "thread_read" => {
            let thread_id = arg_str(args, "threadId")?;
            let thread = authorize_thread(context, scope, thread_id)?;
            Ok(json!({
                "threadId": thread.thread_id,
                "backendId": thread.backend_id,
                "title": thread.title,
                "parentThreadId": thread.parent_thread_id
            }))
        }
        "thread_send" => {
            let thread_id = arg_str(args, "threadId")?;
            let message_id = arg_str(args, "messageId")?;
            if reserved_message_id(message_id) {
                return Err("messageId 使用了系统保留前缀".to_string());
            }
            let body = truncate_chars(arg_str(args, "body")?, MAX_BODY_CHARS);
            let thread = authorize_thread(context, scope, thread_id)?;
            if thread.backend_id != scope.backend_id && !cross_backend_allowed(context, scope) {
                return Err("线程不存在或无权访问".to_string());
            }
            crate::orchestration::record_message(
                &context.root,
                crate::orchestration::Message {
                    message_id: message_id.to_string(),
                    dispatch_id: None,
                    task_id: None,
                    kind: "thread_send".to_string(),
                    body: format!(
                        "[Siduo MCP thread message from {}]\n{body}",
                        scope.thread_id.as_deref().unwrap_or("unknown")
                    ),
                    answer: None,
                    answered_by: None,
                    parent_thread_id: Some(thread_id.to_string()),
                    delivery_state: Some("pending".to_string()),
                    delivery_attempts: None,
                    delivered_at: None,
                    revision: 0,
                },
            )?;
            Ok(json!({
                "threadId": thread_id,
                "messageId": message_id,
                "queued": true,
                "deliveryState": "pending"
            }))
        }
        "thread_interrupt" => {
            let thread_id = arg_str(args, "threadId")?;
            let thread = authorize_thread(context, scope, thread_id)?;
            if thread.backend_id != scope.backend_id && !cross_backend_allowed(context, scope) {
                return Err("线程不存在或无权访问".to_string());
            }
            let message_id = format!("interrupt-{}", crate::goose::generate_token());
            crate::orchestration::record_message(
                &context.root,
                crate::orchestration::Message {
                    message_id: message_id.clone(),
                    dispatch_id: None,
                    task_id: None,
                    kind: "thread_interrupt".to_string(),
                    body: format!(
                        "interrupt requested by {}",
                        scope.thread_id.as_deref().unwrap_or("unknown")
                    ),
                    answer: None,
                    answered_by: None,
                    parent_thread_id: Some(thread_id.to_string()),
                    delivery_state: Some("pending".to_string()),
                    delivery_attempts: None,
                    delivered_at: None,
                    revision: 0,
                },
            )?;
            Ok(json!({
                "threadId": thread_id,
                "messageId": message_id,
                "queued": true,
                "deliveryState": "pending"
            }))
        }
        other => Err(format!("未知工具：{other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(port: u16, ticket: &str, body: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let request = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Siduo-Ticket: {ticket}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(request.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    fn send_raw(port: u16, raw: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.write_all(raw.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    fn body_of(response: &str) -> &str {
        response.split("\r\n\r\n").nth(1).unwrap_or("")
    }

    #[test]
    fn tools_list_declares_descriptions_and_input_schemas() {
        let response = handle_rpc(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#).unwrap();
        let tools = response["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 14);
        assert_eq!(tools.len(), TOOL_NAMES.len());
        for tool in tools {
            let name = tool["name"].as_str().unwrap();
            let description = tool["description"].as_str().unwrap_or_default();
            assert!(
                !description.trim().is_empty(),
                "tool {name} must have a non-empty description"
            );
            let schema = &tool["inputSchema"];
            assert_eq!(schema["type"], "object", "tool {name}");
            let properties = schema["properties"]
                .as_object()
                .unwrap_or_else(|| panic!("tool {name} has no properties object"));
            if let Some(required) = schema["required"].as_array() {
                for key in required {
                    let key = key.as_str().unwrap();
                    assert!(
                        properties.contains_key(key),
                        "tool {name} requires undeclared property {key}"
                    );
                }
            }
        }
        let by_name = |name: &str| {
            tools
                .iter()
                .find(|tool| tool["name"] == name)
                .unwrap_or_else(|| panic!("missing tool {name}"))
        };
        let delegate = by_name("delegate_task");
        assert_eq!(
            delegate["inputSchema"]["required"],
            json!(["taskId", "dispatchId", "spec", "backendId"])
        );
        assert_eq!(
            delegate["inputSchema"]["properties"]["mode"]["enum"],
            json!(["async", "sync"])
        );
        assert_eq!(
            delegate["inputSchema"]["properties"]["waitBudgetSecs"]["maximum"],
            30
        );
        let worker_done = by_name("worker_done");
        assert_eq!(
            worker_done["inputSchema"]["properties"]["outcome"]["enum"],
            json!(["succeeded", "failed"])
        );
        let gate_create = by_name("task_gate_create");
        assert_eq!(
            gate_create["inputSchema"]["required"],
            json!(["taskId", "gateId", "question"])
        );
        for name in [
            "list_backends",
            "orchestrator_capabilities",
            "siduo_guide",
            "thread_list",
        ] {
            let schema = &by_name(name)["inputSchema"];
            assert_eq!(schema["properties"], json!({}), "tool {name}");
            assert_eq!(schema["additionalProperties"], false, "tool {name}");
            assert!(schema.get("required").is_none(), "tool {name}");
        }
    }

    #[test]
    fn business_failures_return_is_error_results_not_rpc_errors() {
        let root = service_root(
            "a5-protocol",
            &[test_thread("p1", "claude-code", None, "Parent")],
        );
        let context = ServiceContext::new(root.clone(), test_targets(), "50");
        let unauthorized = CallerScope {
            backend_id: "claude-code".to_string(),
            incarnation: 1,
            thread_id: None,
            cross_backend: false,
        };
        let response = handle_rpc_with_service(
            r#"{"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"task_status","arguments":{"taskId":"missing"}}}"#,
            &unauthorized,
            &context,
        )
        .unwrap();
        assert_eq!(response["result"]["isError"], true, "{response}");
        assert!(response["error"].is_null(), "{response}");
        assert!(response["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .contains("任务不存在"));

        let worker_error = handle_rpc_with_service(
            r#"{"jsonrpc":"2.0","id":12,"method":"tools/call","params":{"name":"worker_done","arguments":{"taskId":"t1","dispatchId":"d1","outcome":"succeeded"}}}"#,
            &unauthorized,
            &context,
        )
        .unwrap();
        assert_eq!(worker_error["result"]["isError"], true, "{worker_error}");
        assert!(worker_error["error"].is_null(), "{worker_error}");

        let missing_arg = handle_rpc_with_service(
            r#"{"jsonrpc":"2.0","id":13,"method":"tools/call","params":{"name":"task_status","arguments":{}}}"#,
            &parent_scope(),
            &context,
        )
        .unwrap();
        assert_eq!(missing_arg["result"]["isError"], true, "{missing_arg}");
        assert!(missing_arg["error"].is_null(), "{missing_arg}");

        let unknown_tool = handle_rpc_with_service(
            r#"{"jsonrpc":"2.0","id":14,"method":"tools/call","params":{"name":"not_a_tool","arguments":{}}}"#,
            &parent_scope(),
            &context,
        )
        .unwrap();
        assert_eq!(unknown_tool["error"]["code"], -32602, "{unknown_tool}");
        assert!(unknown_tool["result"].is_null(), "{unknown_tool}");
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn initialize_negotiates_supported_protocol_versions() {
        for version in ["2025-06-18", "2025-03-26", "2024-11-05"] {
            let request = format!(
                r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"{version}"}}}}"#
            );
            let response = handle_rpc(&request).unwrap();
            assert_eq!(response["result"]["protocolVersion"], version, "{response}");
            assert_eq!(response["result"]["serverInfo"]["name"], "siduo");
            assert!(response["result"]["capabilities"]["tools"].is_object());
        }
        let fallback = handle_rpc(
            r#"{"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"2099-01-01"}}"#,
        )
        .unwrap();
        assert_eq!(fallback["result"]["protocolVersion"], "2025-06-18");
        let missing = handle_rpc(r#"{"jsonrpc":"2.0","id":3,"method":"initialize"}"#).unwrap();
        assert_eq!(missing["result"]["protocolVersion"], "2025-06-18");
    }

    #[test]
    fn notifications_get_no_response_body_and_ping_returns_empty_object() {
        assert!(handle_rpc(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none());
        assert!(handle_rpc(
            r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}}"#
        )
        .is_none());
        assert!(handle_rpc(r#"{"jsonrpc":"2.0","method":"tools/list"}"#).is_none());
        let ping = handle_rpc(r#"{"jsonrpc":"2.0","id":7,"method":"ping"}"#).unwrap();
        assert_eq!(ping["result"], json!({}));
        assert_eq!(ping["id"], 7);
        let unknown = handle_rpc(r#"{"jsonrpc":"2.0","id":8,"method":"no/such"}"#).unwrap();
        assert_eq!(unknown["error"]["code"], -32601);
        let malformed = handle_rpc("not json").unwrap();
        assert_eq!(malformed["error"]["code"], -32700);
        assert!(malformed["id"].is_null());

        let server = SiduoMcpServer::start().unwrap();
        let reply = post(
            server.port,
            &server.ticket,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        );
        assert!(reply.starts_with("HTTP/1.1 202"), "{reply}");
        assert!(body_of(&reply).is_empty(), "{reply}");
        assert!(!reply.contains("jsonrpc"), "{reply}");

        let malformed_http = post(server.port, &server.ticket, "{not json");
        assert!(
            malformed_http.starts_with("HTTP/1.1 200"),
            "{malformed_http}"
        );
        let parsed: Value = serde_json::from_str(body_of(&malformed_http)).unwrap();
        assert_eq!(parsed["error"]["code"], -32700);
    }

    #[test]
    fn http_rejects_wrong_method_and_path_per_contract() {
        let server = SiduoMcpServer::start().unwrap();
        let get = send_raw(
            server.port,
            &format!(
                "GET /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Siduo-Ticket: {}\r\n\r\n",
                server.ticket
            ),
        );
        assert!(get.starts_with("HTTP/1.1 405"), "{get}");
        assert!(get.contains("Allow: POST"), "{get}");

        let body = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        let elsewhere = send_raw(
            server.port,
            &format!(
                "POST /elsewhere HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Siduo-Ticket: {}\r\nContent-Length: {}\r\n\r\n{body}",
                server.ticket,
                body.len()
            ),
        );
        assert!(elsewhere.starts_with("HTTP/1.1 404"), "{elsewhere}");

        // Authentication is checked before method/path routing.
        let unauthorized_get =
            send_raw(server.port, "GET /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
        assert!(
            unauthorized_get.starts_with("HTTP/1.1 401"),
            "{unauthorized_get}"
        );

        let ping = post(server.port, &server.ticket, body);
        assert!(ping.starts_with("HTTP/1.1 200"), "{ping}");
        let parsed: Value = serde_json::from_str(body_of(&ping)).unwrap();
        assert_eq!(parsed["result"], json!({}));
    }

    #[test]
    fn rejects_an_overflowing_content_length_without_panicking() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let writer = thread::spawn(move || {
            let mut stream = TcpStream::connect(address).unwrap();
            stream
                .write_all(
                    b"POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 18446744073709551615\r\n\r\n",
                )
                .unwrap();
            stream.flush().unwrap();
        });
        let (mut stream, _) = listener.accept().unwrap();
        assert!(read_request(&mut stream).is_none());
        writer.join().unwrap();
    }

    #[test]
    fn loopback_server_requires_ticket_and_serves_guide() {
        let server = SiduoMcpServer::start().unwrap();
        let unauthorized = post(
            server.port,
            "wrong",
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
        );
        assert!(unauthorized.starts_with("HTTP/1.1 401"));

        let tools = post(
            server.port,
            &server.ticket,
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
        );
        assert!(tools.contains(SIDUO_TOOL_NAME));

        let call = post(
            server.port,
            &server.ticket,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"siduo_guide"}}"#,
        );
        assert!(call.contains(GUIDE_VERSION));
        assert!(call.contains("siduo_guide"));
    }

    #[test]
    fn rpc_rejects_unknown_tools_and_methods() {
        let unknown_tool = handle_rpc(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"other"}}"#,
        )
        .unwrap();
        assert_eq!(unknown_tool["error"]["code"], -32602);
        let unknown_method = handle_rpc(r#"{"jsonrpc":"2.0","id":4,"method":"x"}"#).unwrap();
        assert_eq!(unknown_method["error"]["code"], -32601);
    }

    #[test]
    fn t038_default_no_injection_then_grant_and_short_lived_token_validation() {
        use crate::mcp_registry::{
            grant_clear, grant_set, load_grants, load_registry, upsert_entry,
        };
        let root = std::env::temp_dir().join(format!(
            "siduo-siduo-mcp-{}-{}",
            std::process::id(),
            now_secs()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let entry = builtin_siduo_entry();
        upsert_entry(&root, entry).unwrap();
        let registry = load_registry(&root).unwrap();
        let mut tokens = CallerTokens::default();
        // Default: nothing is injected.
        let grants = load_grants(&root).unwrap();
        assert!(injection_entry(
            &root,
            &registry,
            &grants,
            &mut tokens,
            4321,
            "local",
            "claude-code",
            3,
            None,
            None,
            100
        )
        .is_none());
        assert_eq!(tokens.len(), 0);

        grant_set(&root, "local", "claude-code", None, SIDUO_SERVER_ID, None).unwrap();
        let grants = load_grants(&root).unwrap();
        assert!(!siduo_grant_present(
            &registry,
            &grants,
            "remote",
            "claude-code",
            None
        ));
        assert!(!siduo_grant_present(
            &registry, &grants, "local", "codex", None
        ));
        let injected = injection_entry(
            &root,
            &registry,
            &grants,
            &mut tokens,
            4321,
            "local",
            "claude-code",
            3,
            None,
            Some("t1".to_string()),
            100,
        )
        .expect("granted backend receives an entry");
        assert_eq!(injected["name"], SIDUO_SERVER_ID);
        assert_eq!(injected["url"], "http://127.0.0.1:4321/mcp");
        let token = injected["headers"][0]["value"]
            .as_str()
            .unwrap()
            .to_string();

        let scope = runtime_ensure(
            &registry,
            &grants,
            &mut tokens,
            &token,
            "local",
            "claude-code",
            3,
            None,
            101,
        )
        .unwrap();
        assert_eq!(scope.backend_id, "claude-code");
        assert_eq!(scope.incarnation, 3);
        assert_eq!(scope.thread_id.as_deref(), Some("t1"));
        // Wrong incarnation and expired token are rejected.
        assert!(runtime_ensure(
            &registry,
            &grants,
            &mut tokens,
            &token,
            "local",
            "claude-code",
            4,
            None,
            101,
        )
        .is_err());
        assert!(runtime_ensure(
            &registry,
            &grants,
            &mut tokens,
            &token,
            "local",
            "claude-code",
            3,
            None,
            100 + CALLER_TOKEN_TTL_SECS + 1,
        )
        .is_err());

        // Re-issue, then revoke the grant: runtime_ensure rejects it.
        let injected = injection_entry(
            &root,
            &registry,
            &grants,
            &mut tokens,
            4321,
            "local",
            "claude-code",
            3,
            None,
            Some("t1".to_string()),
            200,
        )
        .unwrap();
        let token2 = injected["headers"][0]["value"]
            .as_str()
            .unwrap()
            .to_string();
        grant_clear(&root, "local", "claude-code", None, SIDUO_SERVER_ID).unwrap();
        let revoked = load_grants(&root).unwrap();
        assert!(runtime_ensure(
            &registry,
            &revoked,
            &mut tokens,
            &token2,
            "local",
            "claude-code",
            3,
            None,
            201,
        )
        .is_err());
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn t038_server_accepts_issued_caller_token_and_rejects_expired_or_unknown() {
        let server = SiduoMcpServer::start().unwrap();
        let token = server.issue_caller(
            CallerScope {
                backend_id: "claude-code".to_string(),
                incarnation: 2,
                thread_id: Some("t1".to_string()),
                cross_backend: false,
            },
            now_secs(),
            60,
        );
        let tools = post(
            server.port,
            &token,
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
        );
        assert!(tools.contains("delegate_task"));
        assert!(tools.contains(SIDUO_TOOL_NAME));
        let rejected = post(
            server.port,
            "unknown-token",
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
        );
        assert!(rejected.starts_with("HTTP/1.1 401"));
    }

    #[test]
    fn bound_caller_token_is_revalidated_against_grant_and_trusted_hash_per_request() {
        use crate::mcp_registry::{
            grant_clear, grant_set, load_grants, load_registry, upsert_entry,
        };
        let root = std::env::temp_dir().join(format!(
            "siduo-siduo-mcp-ensure-{}-{}",
            std::process::id(),
            now_secs()
        ));
        std::fs::create_dir_all(&root).unwrap();
        crate::thread_store::upsert(&root, test_thread("p1", "claude-code", None, "Parent"))
            .unwrap();
        let entry = builtin_siduo_entry();
        upsert_entry(&root, entry.clone()).unwrap();
        grant_set(&root, "local", "claude-code", None, SIDUO_SERVER_ID, None).unwrap();
        crate::features::set_flags(
            &root,
            std::collections::BTreeMap::from([(crate::features::SIDUO_MCP.to_string(), true)]),
        )
        .unwrap();
        let server = SiduoMcpServer::start_with_root(root.clone()).unwrap();
        let registry = load_registry(&root).unwrap();
        let grants = load_grants(&root).unwrap();
        let injected = server
            .injection_for(
                &root,
                &registry,
                &grants,
                "local",
                "claude-code",
                3,
                None,
                Some("p1".to_string()),
                now_secs(),
            )
            .expect("granted backend receives an entry");
        let token = injected["headers"][0]["value"]
            .as_str()
            .unwrap()
            .to_string();

        let body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"thread_list","arguments":{}}}"#;
        let allowed = post(server.port, &token, body);
        assert!(allowed.starts_with("HTTP/1.1 200"), "{allowed}");
        let parsed: Value =
            serde_json::from_str(allowed.split("\r\n\r\n").nth(1).unwrap_or("{}")).unwrap();
        assert_eq!(
            parsed["result"]["structuredContent"]["threads"][0]["threadId"],
            "p1"
        );

        // Simulate on-disk drift of the confirmed target (the builtin entry
        // itself is immutable through the API): the bound token fails closed.
        let mut changed = entry.clone();
        changed.url = "http://127.0.0.1:2/mcp".to_string();
        let mut file = load_registry(&root).unwrap();
        for item in &mut file.entries {
            if item.server_id == SIDUO_SERVER_ID {
                *item = changed.clone();
            }
        }
        crate::persist::save_json(
            &crate::mcp_registry::registry_path(&root),
            &file,
            crate::mcp_registry::MAX_BYTES,
        )
        .unwrap();
        let rejected = post(server.port, &token, body);
        assert!(rejected.starts_with("HTTP/1.1 401"), "{rejected}");

        // Restore the original target on disk, then revoke the grant.
        let mut file = load_registry(&root).unwrap();
        for item in &mut file.entries {
            if item.server_id == SIDUO_SERVER_ID {
                *item = entry.clone();
            }
        }
        crate::persist::save_json(
            &crate::mcp_registry::registry_path(&root),
            &file,
            crate::mcp_registry::MAX_BYTES,
        )
        .unwrap();
        // Restoring the original target makes the existing grant valid again.
        grant_set(&root, "local", "claude-code", None, SIDUO_SERVER_ID, None).unwrap();
        let registry = load_registry(&root).unwrap();
        let grants = load_grants(&root).unwrap();
        let injected = server
            .injection_for(
                &root,
                &registry,
                &grants,
                "local",
                "claude-code",
                3,
                None,
                Some("p1".to_string()),
                now_secs(),
            )
            .unwrap();
        let token2 = injected["headers"][0]["value"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(post(server.port, &token2, body).starts_with("HTTP/1.1 200"));
        // Turning the SiduoMcp feature off invalidates bound tokens immediately.
        crate::features::set_flags(
            &root,
            std::collections::BTreeMap::from([(crate::features::SIDUO_MCP.to_string(), false)]),
        )
        .unwrap();
        let feature_off = post(server.port, &token2, body);
        assert!(feature_off.starts_with("HTTP/1.1 401"), "{feature_off}");
        crate::features::set_flags(
            &root,
            std::collections::BTreeMap::from([(crate::features::SIDUO_MCP.to_string(), true)]),
        )
        .unwrap();
        let registry = load_registry(&root).unwrap();
        let grants = load_grants(&root).unwrap();
        let injected = server
            .injection_for(
                &root,
                &registry,
                &grants,
                "local",
                "claude-code",
                3,
                None,
                Some("p1".to_string()),
                now_secs(),
            )
            .unwrap();
        let token3 = injected["headers"][0]["value"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(post(server.port, &token3, body).starts_with("HTTP/1.1 200"));
        grant_clear(&root, "local", "claude-code", None, SIDUO_SERVER_ID).unwrap();
        let revoked = post(server.port, &token2, body);
        assert!(revoked.starts_with("HTTP/1.1 401"), "{revoked}");
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn policy_file_gates_delegate_task_until_explicitly_delegable() {
        let root = std::env::temp_dir().join(format!(
            "siduo-siduo-mcp-policy-{}-{}",
            std::process::id(),
            now_secs()
        ));
        std::fs::create_dir_all(&root).unwrap();
        crate::thread_store::upsert(&root, test_thread("p1", "claude-code", None, "Parent"))
            .unwrap();
        let policy_target = |delegable: bool| {
            vec![crate::orchestration::DelegatePolicyTarget {
                backend_id: "codex".to_string(),
                trusted: true,
                enabled: true,
                delegable,
                models: vec!["gpt-5".to_string()],
            }]
        };
        crate::orchestration::save_policy(&root, policy_target(false)).unwrap();
        let server = SiduoMcpServer::start_with_root(root.clone()).unwrap();
        let token = server.issue_caller(
            CallerScope {
                backend_id: "claude-code".to_string(),
                incarnation: 1,
                thread_id: Some("p1".to_string()),
                cross_backend: false,
            },
            now_secs(),
            300,
        );
        let call = |arguments: Value| -> Value {
            let body = serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": { "name": "delegate_task", "arguments": arguments }
            })
            .to_string();
            let reply = post(server.port, &token, &body);
            let json_body = reply.split("\r\n\r\n").nth(1).unwrap_or("{}");
            serde_json::from_str(json_body).unwrap_or_else(|_| serde_json::json!({}))
        };
        let denied = call(serde_json::json!({
            "taskId": "t1",
            "dispatchId": "d1",
            "spec": "Inspect the repo",
            "backendId": "codex",
            "model": "gpt-5"
        }));
        assert_eq!(
            denied["result"]["isError"], true,
            "undelegable target must be reported as a tool error: {denied}"
        );
        assert!(denied["error"].is_null(), "{denied}");

        // The policy file is read per request, so enabling delegation takes effect
        // on the running production server without restarting it.
        crate::orchestration::save_policy(&root, policy_target(true)).unwrap();
        let allowed = call(serde_json::json!({
            "taskId": "t2",
            "dispatchId": "d2",
            "spec": "Inspect the repo",
            "backendId": "codex",
            "model": "gpt-5"
        }));
        assert_eq!(
            allowed["result"]["structuredContent"]["status"], "dispatched",
            "policy update was not picked up by the running server: {allowed}"
        );
        assert!(crate::orchestration::load(&root)
            .unwrap()
            .dispatches
            .iter()
            .any(|dispatch| dispatch.dispatch_id == "d2"));
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn production_bridge_and_global_server_use_bound_root_and_live_policy() {
        let root = std::env::temp_dir().join(format!(
            "siduo-siduo-mcp-production-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        crate::thread_store::upsert(&root, test_thread("p1", "claude-code", None, "Parent"))
            .unwrap();
        let entry = builtin_siduo_entry();
        crate::mcp_registry::upsert_entry(&root, entry).unwrap();
        crate::mcp_registry::grant_set(&root, "local", "claude-code", None, SIDUO_SERVER_ID, None)
            .unwrap();
        crate::features::set_flags(
            &root,
            std::collections::BTreeMap::from([(crate::features::SIDUO_MCP.to_string(), true)]),
        )
        .unwrap();
        let policy_target = |delegable: bool| {
            vec![crate::orchestration::DelegatePolicyTarget {
                backend_id: "codex".to_string(),
                trusted: true,
                enabled: true,
                delegable,
                models: vec!["gpt-5".to_string()],
            }]
        };
        crate::orchestration::save_policy(&root, policy_target(false)).unwrap();

        let context = crate::acp_bridge::BridgeCredentialContext {
            root: root.clone(),
            backend_id: "claude-code".to_string(),
            host_id: "local".to_string(),
            workspace_id: None,
            incarnation: 4,
        };
        let request = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "session/new",
            "params": {
                "mcpServers": [],
                "_meta": { "siduo": { "threadId": "p1" } }
            }
        })
        .to_string();
        let injected = crate::acp_bridge::apply_bridge_credentials(&request, &context).unwrap();
        let parsed: Value = serde_json::from_str(&injected).unwrap();
        let siduo = parsed["params"]["mcpServers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|server| server["name"] == SIDUO_SERVER_ID)
            .expect("bridge injects the Siduo MCP entry");
        let url = siduo["url"].as_str().unwrap();
        let port: u16 = url
            .trim_start_matches("http://127.0.0.1:")
            .split('/')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let token = siduo["headers"][0]["value"].as_str().unwrap();

        let call = |name: &str, arguments: Value| -> Value {
            let body = serde_json::json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": { "name": name, "arguments": arguments }
            })
            .to_string();
            let reply = post(port, token, &body);
            let json_body = reply.split("\r\n\r\n").nth(1).unwrap_or("{}");
            serde_json::from_str(json_body).unwrap_or_else(|_| serde_json::json!({}))
        };

        // The global production server reads threads from the token's bound root
        // (the temp root), not from whatever root happened to start the process.
        let listed = call("thread_list", serde_json::json!({}));
        let listed_ids: Vec<&str> = listed["result"]["structuredContent"]["threads"]
            .as_array()
            .expect("thread_list returns rows")
            .iter()
            .map(|row| row["threadId"].as_str().unwrap_or_default())
            .collect();
        assert_eq!(listed_ids, vec!["p1"]);

        // Policy is loaded from the same bound root on every request.
        let denied = call(
            "delegate_task",
            serde_json::json!({
                "taskId": "t-prod-1",
                "dispatchId": "d-prod-1",
                "spec": "Inspect the repo",
                "backendId": "codex",
                "model": "gpt-5"
            }),
        );
        assert_eq!(denied["result"]["isError"], true, "{denied}");
        assert!(denied["error"].is_null(), "{denied}");
        crate::orchestration::save_policy(&root, policy_target(true)).unwrap();
        let allowed = call(
            "delegate_task",
            serde_json::json!({
                "taskId": "t-prod-2",
                "dispatchId": "d-prod-2",
                "spec": "Inspect the repo",
                "backendId": "codex",
                "model": "gpt-5"
            }),
        );
        assert_eq!(
            allowed["result"]["structuredContent"]["status"], "dispatched",
            "{allowed}"
        );
        assert!(crate::orchestration::load(&root)
            .unwrap()
            .dispatches
            .iter()
            .any(|dispatch| dispatch.dispatch_id == "d-prod-2"));
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn sync_delegate_task_waits_for_concurrent_worker_done_until_completion() {
        let root = std::env::temp_dir().join(format!(
            "siduo-siduo-mcp-sync-{}-{}",
            std::process::id(),
            now_secs()
        ));
        std::fs::create_dir_all(&root).unwrap();
        crate::thread_store::upsert(&root, test_thread("p1", "claude-code", None, "Parent"))
            .unwrap();
        crate::orchestration::save_policy(
            &root,
            vec![crate::orchestration::DelegatePolicyTarget {
                backend_id: "codex".to_string(),
                trusted: true,
                enabled: true,
                delegable: true,
                models: vec!["gpt-5".to_string()],
            }],
        )
        .unwrap();
        let server = SiduoMcpServer::start_with_root(root.clone()).unwrap();
        let parent_token = server.issue_caller(
            CallerScope {
                backend_id: "claude-code".to_string(),
                incarnation: 1,
                thread_id: Some("p1".to_string()),
                cross_backend: false,
            },
            now_secs(),
            300,
        );
        let worker_token = server.issue_caller(
            CallerScope {
                backend_id: "codex".to_string(),
                incarnation: 2,
                thread_id: Some("sync-child".to_string()),
                cross_backend: false,
            },
            now_secs(),
            300,
        );
        let worker_root = root.clone();
        let worker = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
            loop {
                let exists = crate::orchestration::load(&worker_root)
                    .map(|file| {
                        file.dispatches.iter().any(|dispatch| {
                            dispatch.dispatch_id == "d1" && dispatch.thread_id == "sync-child"
                        })
                    })
                    .unwrap_or(false);
                if exists || std::time::Instant::now() >= deadline {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            std::thread::sleep(std::time::Duration::from_millis(60));
            let body = serde_json::json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {
                    "name": "worker_done",
                    "arguments": {
                        "taskId": "t1",
                        "dispatchId": "d1",
                        "outcome": "succeeded",
                        "result": "finished in time"
                    }
                }
            })
            .to_string();
            post(server.port, &worker_token, &body)
        });
        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "delegate_task",
                "arguments": {
                    "taskId": "t1",
                    "dispatchId": "d1",
                    "spec": "Inspect the repo",
                    "backendId": "codex",
                    "model": "gpt-5",
                    "mode": "sync",
                    "waitBudgetSecs": 5,
                    "childThreadId": "sync-child"
                }
            }
        })
        .to_string();
        let reply = post(server.port, &parent_token, &body);
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
        let parsed: Value =
            serde_json::from_str(reply.split("\r\n\r\n").nth(1).unwrap_or("{}")).unwrap();
        let receipt = &parsed["result"]["structuredContent"];
        assert_eq!(receipt["status"], "completed", "{parsed}");
        assert_eq!(receipt["taskState"], "completed");
        assert_eq!(receipt["waitTimeout"], false);
        assert_eq!(receipt["result"], "finished in time");
        let worker_reply = worker.join().unwrap();
        assert!(worker_reply.starts_with("HTTP/1.1 200"), "{worker_reply}");
        std::fs::remove_dir_all(root).ok();
    }

    fn test_thread(
        thread_id: &str,
        backend_id: &str,
        parent: Option<&str>,
        title: &str,
    ) -> crate::thread_store::SiduoThread {
        crate::thread_store::SiduoThread {
            thread_id: thread_id.to_string(),
            backend_id: backend_id.to_string(),
            acp_session_id: None,
            workspace: "C:\\work".to_string(),
            workspace_scope: "local".to_string(),
            host_id: "local".to_string(),
            title: title.to_string(),
            relation: if parent.is_some() {
                crate::thread_store::ThreadRelation::Delegated
            } else {
                crate::thread_store::ThreadRelation::Main
            },
            parent_thread_id: parent.map(str::to_string),
            permission_mode: None,
            isolation: Some(crate::thread_store::ThreadIsolation::Shared),
            handoff: None,
            created_at: "1".to_string(),
            updated_at: "1".to_string(),
        }
    }

    fn service_root(
        label: &str,
        threads: &[crate::thread_store::SiduoThread],
    ) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!(
            "siduo-svc-{label}-{}-{}",
            std::process::id(),
            now_secs()
        ));
        std::fs::create_dir_all(&root).unwrap();
        for thread in threads {
            crate::thread_store::upsert(&root, thread.clone()).unwrap();
        }
        root
    }

    fn test_targets() -> Vec<DelegateTarget> {
        vec![
            DelegateTarget {
                backend_id: "codex".to_string(),
                trusted: true,
                enabled: true,
                delegable: true,
                models: vec!["gpt-5".to_string()],
            },
            DelegateTarget {
                backend_id: "untrusted".to_string(),
                trusted: false,
                enabled: true,
                delegable: true,
                models: vec!["m".to_string()],
            },
            DelegateTarget {
                backend_id: "not-delegable".to_string(),
                trusted: true,
                enabled: true,
                delegable: false,
                models: vec!["m".to_string()],
            },
        ]
    }

    fn parent_scope() -> CallerScope {
        CallerScope {
            backend_id: "claude-code".to_string(),
            incarnation: 1,
            thread_id: Some("p1".to_string()),
            cross_backend: false,
        }
    }

    #[test]
    fn t039_thread_scope_caps_backends_and_refuses_permission_tools() {
        let root = service_root(
            "scope",
            &[
                test_thread("p1", "claude-code", None, "Parent"),
                test_thread("c1", "codex", Some("p1"), "Secret child title"),
                test_thread("o1", "codex", None, "Hidden other"),
            ],
        );
        let context = ServiceContext::new(root.clone(), test_targets(), "10");
        let scope = parent_scope();

        let backend_rows = call_tool(&context, &scope, "list_backends", &json!({})).unwrap();
        let ids: Vec<&str> = backend_rows["backends"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["backendId"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec!["codex"]);

        let listed = call_tool(&context, &scope, "thread_list", &json!({})).unwrap();
        let listed_ids: Vec<&str> = listed["threads"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["threadId"].as_str().unwrap())
            .collect();
        assert_eq!(listed_ids, vec!["p1"]);

        let read_err =
            call_tool(&context, &scope, "thread_read", &json!({"threadId": "c1"})).unwrap_err();
        assert!(!read_err.contains("Secret child title"));
        assert!(call_tool(&context, &scope, "thread_read", &json!({"threadId": "o1"})).is_err());
        assert!(call_tool(
            &context,
            &scope,
            "thread_send",
            &json!({"threadId": "c1", "messageId": "m1", "body": "hi"})
        )
        .is_err());
        assert!(call_tool(
            &context,
            &scope,
            "thread_interrupt",
            &json!({"threadId": "c1"})
        )
        .is_err());

        let cross_scope = CallerScope {
            cross_backend: true,
            ..scope.clone()
        };
        assert!(call_tool(
            &context,
            &cross_scope,
            "thread_read",
            &json!({"threadId": "c1"})
        )
        .is_ok());
        assert!(call_tool(
            &context,
            &cross_scope,
            "thread_send",
            &json!({"threadId": "c1", "messageId": "m2", "body": "hi"})
        )
        .unwrap()["queued"]
            .as_bool()
            .unwrap());

        // A worker only sees its own subtree, not ancestors or siblings.
        let worker = CallerScope {
            backend_id: "codex".to_string(),
            incarnation: 2,
            thread_id: Some("c1".to_string()),
            cross_backend: true,
        };
        let worker_list = call_tool(&context, &worker, "thread_list", &json!({})).unwrap();
        let worker_ids: Vec<&str> = worker_list["threads"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["threadId"].as_str().unwrap())
            .collect();
        assert_eq!(worker_ids, vec!["c1"]);
        assert!(call_tool(&context, &worker, "thread_read", &json!({"threadId": "p1"})).is_err());

        let caps = call_tool(&context, &scope, "orchestrator_capabilities", &json!({})).unwrap();
        assert_eq!(caps["limits"]["maxChildren"], MAX_CHILDREN);
        assert_eq!(caps["permissionApprovalViaMcp"], false);
        assert!(TOOL_NAMES.contains(&"delegate_task"));
        assert!(!TOOL_NAMES.iter().any(|name| name.contains("permission")));
        assert!(call_tool(
            &context,
            &scope,
            "session/request_permission",
            &json!({"approve": true})
        )
        .is_err());
        assert!(call_tool(&context, &scope, "approve_permission", &json!({})).is_err());
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn cross_backend_thread_operations_require_explicit_policy_opt_in() {
        let root = service_root(
            "cross-thread-policy",
            &[
                test_thread("p1", "claude-code", None, "Parent"),
                test_thread("c1", "codex", Some("p1"), "Cross child"),
                test_thread("other", "codex", None, "Unrelated"),
            ],
        );
        let scope = parent_scope();
        let context = ServiceContext::new(root.clone(), test_targets(), "27");
        assert!(!context.allow_cross_backend_threads);
        let listed = call_tool(&context, &scope, "thread_list", &json!({})).unwrap();
        let ids: Vec<&str> = listed["threads"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["threadId"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec!["p1"]);
        assert!(call_tool(&context, &scope, "thread_read", &json!({"threadId": "c1"})).is_err());
        assert!(call_tool(
            &context,
            &scope,
            "thread_send",
            &json!({"threadId": "c1", "messageId": "m1", "body": "hi"})
        )
        .is_err());
        assert!(call_tool(
            &context,
            &scope,
            "thread_interrupt",
            &json!({"threadId": "c1"})
        )
        .is_err());

        crate::orchestration::save_policy_config(
            &root,
            Vec::new(),
            crate::orchestration::DelegateLimits::default(),
            true,
        )
        .unwrap();
        let granted = ServiceContext::new(root.clone(), test_targets(), "28");
        assert!(granted.allow_cross_backend_threads);
        let listed = call_tool(&granted, &scope, "thread_list", &json!({})).unwrap();
        let ids: Vec<&str> = listed["threads"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["threadId"].as_str().unwrap())
            .collect();
        assert!(ids.contains(&"c1"));
        // Policy grants descendant cross-backend threads only, never unrelated trees.
        assert!(!ids.contains(&"other"));
        assert!(call_tool(&granted, &scope, "thread_read", &json!({"threadId": "c1"})).is_ok());
        assert!(call_tool(
            &granted,
            &scope,
            "thread_send",
            &json!({"threadId": "c1", "messageId": "m2", "body": "hi"})
        )
        .is_ok());
        assert!(call_tool(
            &granted,
            &scope,
            "thread_interrupt",
            &json!({"threadId": "c1"})
        )
        .is_ok());
        let pending = crate::orchestration::pending_wakes(&root, Some("c1")).unwrap();
        assert_eq!(pending.len(), 2);
        assert!(pending.iter().any(|message| message.kind == "thread_send"
            && message.body.contains("Siduo MCP thread message from p1")
            && message.delivery_state.as_deref() == Some("pending")));
        assert!(pending
            .iter()
            .any(|message| message.kind == "thread_interrupt"));
        assert!(call_tool(
            &granted,
            &scope,
            "thread_read",
            &json!({"threadId": "other"})
        )
        .is_err());
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn delegation_limits_are_loaded_from_policy_and_enforced_per_request() {
        let root = service_root(
            "limits-policy",
            &[
                test_thread("p1", "claude-code", None, "Parent"),
                test_thread("c1", "codex", Some("p1"), "Child"),
            ],
        );
        let policy_targets = vec![crate::orchestration::DelegatePolicyTarget {
            backend_id: "codex".to_string(),
            trusted: true,
            enabled: true,
            delegable: true,
            models: vec!["gpt-5".to_string()],
        }];
        crate::orchestration::save_policy_with_limits(
            &root,
            policy_targets.clone(),
            crate::orchestration::DelegateLimits {
                max_children: 3,
                max_depth: 1,
                max_concurrency: 1,
            },
        )
        .unwrap();
        let context = ServiceContext::new(root.clone(), test_targets(), "25");
        assert_eq!(context.limits.max_children, 3);
        assert_eq!(context.limits.max_depth, 1);
        assert_eq!(context.limits.max_concurrency, 1);
        let caps = call_tool(
            &context,
            &parent_scope(),
            "orchestrator_capabilities",
            &json!({}),
        )
        .unwrap();
        assert_eq!(
            caps["limits"],
            json!({"maxChildren": 3, "maxDepth": 1, "maxConcurrency": 1})
        );

        call_tool(
            &context,
            &parent_scope(),
            "delegate_task",
            &delegate_args("t1", "d1", json!({"childThreadId": "child1"})),
        )
        .unwrap();
        let concurrency = call_tool(
            &context,
            &parent_scope(),
            "delegate_task",
            &delegate_args("t2", "d2", json!({"childThreadId": "child2"})),
        )
        .unwrap_err();
        assert!(concurrency.contains("并发委派上限（1）"), "{concurrency}");

        let child_scope = CallerScope {
            backend_id: "codex".to_string(),
            incarnation: 2,
            thread_id: Some("c1".to_string()),
            cross_backend: false,
        };
        let depth = call_tool(
            &context,
            &child_scope,
            "delegate_task",
            &delegate_args("t3", "d3", json!({"childThreadId": "child3"})),
        )
        .unwrap_err();
        assert!(depth.contains("委派深度上限（1）"), "{depth}");

        // The next production request context picks up an updated policy file.
        crate::orchestration::save_policy_with_limits(
            &root,
            policy_targets,
            crate::orchestration::DelegateLimits {
                max_children: 4,
                max_depth: 2,
                max_concurrency: 2,
            },
        )
        .unwrap();
        let updated = ServiceContext::new(root.clone(), test_targets(), "26");
        assert_eq!(updated.limits.max_children, 4);
        assert_eq!(updated.limits.max_depth, 2);
        assert_eq!(updated.limits.max_concurrency, 2);
        let caps = call_tool(
            &updated,
            &parent_scope(),
            "orchestrator_capabilities",
            &json!({}),
        )
        .unwrap();
        assert_eq!(
            caps["limits"],
            json!({"maxChildren": 4, "maxDepth": 2, "maxConcurrency": 2})
        );
        call_tool(
            &updated,
            &parent_scope(),
            "delegate_task",
            &delegate_args("t4", "d4", json!({"childThreadId": "child4"})),
        )
        .unwrap();
        std::fs::remove_dir_all(root).ok();
    }

    fn delegate_args(task_id: &str, dispatch_id: &str, extra: Value) -> Value {
        let mut args = json!({
            "taskId": task_id,
            "dispatchId": dispatch_id,
            "spec": "Inspect the repo",
            "backendId": "codex",
            "model": "gpt-5",
        });
        if let (Some(base), Some(extra_object)) = (args.as_object_mut(), extra.as_object()) {
            for (key, value) in extra_object {
                base.insert(key.clone(), value.clone());
            }
        }
        args
    }

    #[test]
    fn t042_delegation_receipts_validation_limits_and_cancel() {
        let root = service_root(
            "delegate",
            &[test_thread("p1", "claude-code", None, "Parent")],
        );
        let context = ServiceContext::new(root.clone(), test_targets(), "20");
        let scope = parent_scope();

        // Untrusted / not delegable / undeclared model are rejected.
        assert!(call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args(
                "t-bad1",
                "d-bad1",
                json!({"backendId": "untrusted", "model": "m"})
            )
        )
        .is_err());
        assert!(call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args(
                "t-bad2",
                "d-bad2",
                json!({"backendId": "not-delegable", "model": "m"})
            )
        )
        .is_err());
        assert!(call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args("t-bad3", "d-bad3", json!({"model": "not-declared"}))
        )
        .is_err());

        // Async delegate returns receipt and creates a delegated child thread.
        let receipt = call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args("t1", "d1", json!({"childThreadId": "child1"})),
        )
        .unwrap();
        assert_eq!(receipt["status"], "dispatched");
        assert_eq!(receipt["mode"], "async");
        assert_eq!(receipt["requested"]["model"], "gpt-5");
        assert_eq!(receipt["effective"]["model"], "gpt-5");
        let threads = crate::thread_store::load(&root).unwrap().threads;
        let child = threads.iter().find(|t| t.thread_id == "child1").unwrap();
        assert_eq!(child.parent_thread_id.as_deref(), Some("p1"));
        assert_eq!(child.backend_id, "codex");
        assert_eq!(
            child.relation,
            crate::thread_store::ThreadRelation::Delegated
        );

        // Sync budget > 30s rejected; within budget returns pending and keeps task dispatched.
        assert!(call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args(
                "t2",
                "d2",
                json!({"mode": "sync", "waitBudgetSecs": 31, "childThreadId": "child2"})
            )
        )
        .is_err());
        let sync_receipt = call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args(
                "t2",
                "d2",
                json!({"mode": "sync", "waitBudgetSecs": 0, "childThreadId": "child2"}),
            ),
        )
        .unwrap();
        assert_eq!(sync_receipt["status"], "pending");
        assert_eq!(sync_receipt["waitTimeout"], true);
        assert_eq!(sync_receipt["taskState"], "dispatched");

        // Status is visible to coordinator/worker but not an unrelated thread.
        assert!(call_tool(&context, &scope, "task_status", &json!({"taskId": "t1"})).is_ok());
        assert!(call_tool(
            &context,
            &CallerScope {
                backend_id: "codex".to_string(),
                incarnation: 2,
                thread_id: Some("child1".to_string()),
                cross_backend: false,
            },
            "task_status",
            &json!({"taskId": "t1"})
        )
        .is_ok());
        assert!(call_tool(
            &context,
            &CallerScope {
                backend_id: "codex".to_string(),
                incarnation: 2,
                thread_id: Some("other".to_string()),
                cross_backend: false,
            },
            "task_status",
            &json!({"taskId": "t1"})
        )
        .is_err());

        // Worker cannot cancel; coordinator cancels to blocked(cancelled).
        let worker = CallerScope {
            backend_id: "codex".to_string(),
            incarnation: 2,
            thread_id: Some("child1".to_string()),
            cross_backend: false,
        };
        assert!(call_tool(&context, &worker, "task_cancel", &json!({"taskId": "t1"})).is_err());
        let cancelled =
            call_tool(&context, &scope, "task_cancel", &json!({"taskId": "t1"})).unwrap();
        assert_eq!(cancelled["status"], "canceled");
        assert_eq!(cancelled["reason"], "cancelled");
        assert!(call_tool(&context, &scope, "task_cancel", &json!({"taskId": "t1"})).is_err());
        // A4: canceling also persists a thread_interrupt addressed to the
        // worker thread so its running turn gets stopped by the UI.
        let interrupt = crate::orchestration::load(&root)
            .unwrap()
            .messages
            .into_iter()
            .find(|message| message.message_id == "interrupt-t1")
            .expect("task_cancel queues a worker interrupt");
        assert_eq!(interrupt.kind, "thread_interrupt");
        assert_eq!(interrupt.parent_thread_id.as_deref(), Some("child1"));
        assert_eq!(interrupt.delivery_state.as_deref(), Some("pending"));

        // Concurrency limit: t2 active only; add three more active tasks then the fifth fails.
        for index in 3..=5 {
            call_tool(
                &context,
                &scope,
                "delegate_task",
                &delegate_args(
                    &format!("t{index}"),
                    &format!("d{index}"),
                    json!({"childThreadId": format!("child{index}")}),
                ),
            )
            .unwrap();
        }
        assert!(call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args("t6", "d6", json!({"childThreadId": "child6"}))
        )
        .is_err());
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn t042_permission_widening_child_limit_and_depth_limit() {
        let mut parent = test_thread("p1", "claude-code", None, "Parent");
        parent.permission_mode = Some("plan".to_string());
        let root = service_root("limits", &[parent]);
        let context = ServiceContext::new(root.clone(), test_targets(), "30");
        let scope = parent_scope();
        let widened = call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args(
                "t-wide",
                "d-wide",
                json!({"permissionMode": "full-access", "childThreadId": "child-wide"}),
            ),
        )
        .unwrap_err();
        assert!(widened.contains("权限不得宽于父线程"));
        let narrower = call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args(
                "t-narrow",
                "d-narrow",
                json!({"permissionMode": "read-only", "childThreadId": "child-narrow"}),
            ),
        )
        .unwrap();
        assert_eq!(narrower["requested"]["permissionMode"], "read-only");
        assert_eq!(narrower["effective"]["permissionMode"], "read-only");

        // Child count limit: 8 non-terminal child tasks already exist for the
        // parent (FR-029 counts active tasks, not historical threads).
        let root_children = service_root(
            "children",
            &[test_thread("p1", "claude-code", None, "Parent")],
        );
        for index in 0..8 {
            crate::orchestration::create_task(
                &root_children,
                &format!("tc{index}"),
                "existing child work",
                Some("p1".to_string()),
                "1",
            )
            .unwrap();
        }
        let context_children = ServiceContext::new(root_children.clone(), test_targets(), "31");
        let child_limit = call_tool(
            &context_children,
            &scope,
            "delegate_task",
            &delegate_args("t-many", "d-many", json!({"childThreadId": "child-many"})),
        )
        .unwrap_err();
        assert!(child_limit.contains("子线程数量上限"));

        // Depth limit: p1 -> d1 -> d2 cannot delegate a third level.
        let root_depth = service_root(
            "depth",
            &[
                test_thread("p1", "claude-code", None, "Parent"),
                test_thread("d1", "claude-code", Some("p1"), "L1"),
                test_thread("d2", "claude-code", Some("d1"), "L2"),
            ],
        );
        let context_depth = ServiceContext::new(root_depth.clone(), test_targets(), "32");
        let depth_scope = CallerScope {
            backend_id: "claude-code".to_string(),
            incarnation: 1,
            thread_id: Some("d2".to_string()),
            cross_backend: false,
        };
        let depth_err = call_tool(
            &context_depth,
            &depth_scope,
            "delegate_task",
            &delegate_args("t-deep", "d-deep", json!({"childThreadId": "child-deep"})),
        )
        .unwrap_err();
        assert!(depth_err.contains("委派深度上限"));
        std::fs::remove_dir_all(root).ok();
        std::fs::remove_dir_all(root_children).ok();
        std::fs::remove_dir_all(root_depth).ok();
    }

    #[test]
    fn delegate_task_rejects_existing_child_thread_id_without_mutating_it() {
        let mut victim = test_thread("victim", "claude-code", None, "Victim");
        victim.acp_session_id = Some("sess-victim".to_string());
        victim.workspace = "C:\\victim".to_string();
        victim.workspace_scope = "remote".to_string();
        victim.host_id = "victim-host".to_string();
        victim.permission_mode = Some("read-only".to_string());
        victim.isolation = Some(crate::thread_store::ThreadIsolation::Worktree {
            path: "C:\\victim-wt".to_string(),
        });
        let root = service_root(
            "child-collision",
            &[
                test_thread("p1", "claude-code", None, "Parent"),
                victim.clone(),
            ],
        );
        let before_threads = crate::thread_store::load(&root).unwrap();
        let before_orchestration = crate::orchestration::load(&root).unwrap();
        let context = ServiceContext::new(root.clone(), test_targets(), "33");
        let error = call_tool(
            &context,
            &parent_scope(),
            "delegate_task",
            &delegate_args("t-victim", "d-victim", json!({"childThreadId": "victim"})),
        )
        .unwrap_err();
        assert!(error.contains("线程已存在"), "{error}");
        let after_threads = crate::thread_store::load(&root).unwrap();
        assert_eq!(after_threads, before_threads);
        let stored = after_threads
            .threads
            .iter()
            .find(|thread| thread.thread_id == "victim")
            .unwrap();
        assert_eq!(stored, &victim);
        assert_eq!(stored.parent_thread_id, None);
        assert_eq!(stored.backend_id, "claude-code");
        assert_eq!(stored.acp_session_id.as_deref(), Some("sess-victim"));
        assert_eq!(stored.workspace, "C:\\victim");
        assert_eq!(stored.workspace_scope, "remote");
        assert_eq!(stored.host_id, "victim-host");
        assert_eq!(stored.permission_mode.as_deref(), Some("read-only"));
        assert_eq!(stored.isolation, victim.isolation);
        let after_orchestration = crate::orchestration::load(&root).unwrap();
        assert_eq!(after_orchestration, before_orchestration);
        assert!(after_orchestration.tasks.is_empty());
        assert!(after_orchestration.dispatches.is_empty());
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn delegate_task_rejects_reused_child_id_and_compensates_failed_task() {
        let root = service_root(
            "child-reuse",
            &[test_thread("p1", "claude-code", None, "Parent")],
        );
        let context = ServiceContext::new(root.clone(), test_targets(), "34");
        let scope = parent_scope();

        call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args("t1", "d1", json!({"childThreadId": "child1"})),
        )
        .unwrap();
        let threads_after_first = crate::thread_store::load(&root).unwrap();
        let orchestration_after_first = crate::orchestration::load(&root).unwrap();

        // A different task cannot reuse the existing child thread id.
        let error = call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args("t2", "d2", json!({"childThreadId": "child1"})),
        )
        .unwrap_err();
        assert!(error.contains("线程已存在：child1"), "{error}");
        assert_eq!(
            crate::thread_store::load(&root).unwrap(),
            threads_after_first
        );
        assert_eq!(
            crate::orchestration::load(&root).unwrap(),
            orchestration_after_first
        );

        // A task persist failure removes the child thread inserted just before it.
        let error = call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args("t1", "d3", json!({"childThreadId": "child-comp"})),
        )
        .unwrap_err();
        assert!(error.contains("任务已存在：t1"), "{error}");
        assert_eq!(
            crate::thread_store::load(&root).unwrap(),
            threads_after_first
        );
        let orchestration_after_failed_task = crate::orchestration::load(&root).unwrap();
        assert_eq!(
            orchestration_after_failed_task.tasks,
            orchestration_after_first.tasks
        );
        assert_eq!(
            orchestration_after_failed_task.dispatches,
            orchestration_after_first.dispatches
        );
        assert_eq!(
            orchestration_after_failed_task.messages,
            orchestration_after_first.messages
        );
        assert_eq!(
            orchestration_after_failed_task.gates,
            orchestration_after_first.gates
        );
        assert_eq!(
            orchestration_after_failed_task.tasks.len(),
            orchestration_after_first.tasks.len()
        );
        assert!(!orchestration_after_failed_task
            .dispatches
            .iter()
            .any(|dispatch| dispatch.dispatch_id == "d3"));
        assert!(!crate::thread_store::load(&root)
            .unwrap()
            .threads
            .iter()
            .any(|thread| thread.thread_id == "child-comp"));

        // Child ids longer than 64 chars are rejected without side effects.
        let error = call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args("t-long", "d-long", json!({"childThreadId": "x".repeat(65)})),
        )
        .unwrap_err();
        assert!(error.contains("线程 id"), "{error}");
        assert_eq!(
            crate::thread_store::load(&root).unwrap(),
            threads_after_first
        );
        assert_eq!(
            crate::orchestration::load(&root).unwrap(),
            orchestration_after_failed_task
        );
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn t041_worker_done_ask_gate_and_wake_delivery() {
        let root = service_root(
            "worker",
            &[test_thread("p1", "claude-code", None, "Parent")],
        );
        let context = ServiceContext::new(root.clone(), test_targets(), "40");
        let scope = parent_scope();
        call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args("t1", "d1", json!({"childThreadId": "child1"})),
        )
        .unwrap();
        let worker = CallerScope {
            backend_id: "codex".to_string(),
            incarnation: 2,
            thread_id: Some("child1".to_string()),
            cross_backend: false,
        };
        // Wrong worker or wrong task/dispatch pair is rejected.
        assert!(call_tool(
            &context,
            &scope,
            "worker_done",
            &json!({"taskId": "t1", "dispatchId": "d1", "outcome": "succeeded"})
        )
        .is_err());
        assert!(call_tool(
            &context,
            &worker,
            "worker_done",
            &json!({"taskId": "t1", "dispatchId": "other", "outcome": "succeeded"})
        )
        .is_err());
        assert!(call_tool(
            &context,
            &worker,
            "worker_done",
            &json!({"taskId": "t1", "dispatchId": "d1", "outcome": "maybe"})
        )
        .is_err());

        // task_ask routes to parent or UI card based on parent activity.
        let ask = call_tool(
            &context,
            &worker,
            "task_ask",
            &json!({
                "taskId": "t1",
                "dispatchId": "d1",
                "messageId": "m1",
                "body": "Which branch?"
            }),
        )
        .unwrap();
        assert_eq!(ask["delivery"], "parent_thread");
        assert!(call_tool(
            &context,
            &scope,
            "task_ask",
            &json!({"taskId": "t1", "dispatchId": "d1", "messageId": "m0", "body": "x"})
        )
        .is_err());
        let mut busy_context = context.clone();
        busy_context.parent_busy = true;
        let busy_ask = call_tool(
            &busy_context,
            &worker,
            "task_ask",
            &json!({
                "taskId": "t1",
                "dispatchId": "d1",
                "messageId": "m2",
                "body": "Need human?"
            }),
        )
        .unwrap();
        assert_eq!(busy_ask["delivery"], "ui_card");

        // Gates: worker cannot create; coordinator creates/resolves; first answer wins.
        assert!(call_tool(
            &context,
            &worker,
            "task_gate_create",
            &json!({"taskId": "t1", "gateId": "g1", "question": "A or B?", "options": ["A", "B"]})
        )
        .is_err());
        call_tool(
            &context,
            &scope,
            "task_gate_create",
            &json!({"taskId": "t1", "gateId": "g1", "question": "A or B?", "options": ["A", "B"]}),
        )
        .unwrap();
        let resolved = call_tool(
            &context,
            &scope,
            "task_gate_resolve",
            &json!({"gateId": "g1", "answer": "A"}),
        )
        .unwrap();
        assert_eq!(resolved["resolution"], "A");
        assert!(call_tool(
            &context,
            &worker,
            "task_gate_resolve",
            &json!({"gateId": "g1", "answer": "B"})
        )
        .is_err());
        assert_eq!(
            call_tool(
                &context,
                &scope,
                "task_gate_resolve",
                &json!({"gateId": "g1", "answer": "B"})
            )
            .unwrap_err(),
            "answer_conflict"
        );

        // worker_done persists then delivers an idle-parent wake prompt.
        let done = call_tool(
            &context,
            &worker,
            "worker_done",
            &json!({
                "taskId": "t1",
                "dispatchId": "d1",
                "outcome": "succeeded",
                "result": "all good"
            }),
        )
        .unwrap();
        assert_eq!(done["status"], "completed");
        assert_eq!(done["delivery"], "prompt");
        assert!(done["wakePrompt"]
            .as_str()
            .unwrap()
            .contains("委派任务回报"));
        assert!(done["wakePrompt"].as_str().unwrap().contains("all good"));
        let wake_file = crate::orchestration::load(&root).unwrap();
        let wake = wake_file
            .messages
            .iter()
            .find(|message| message.message_id == "wake-t1-d1")
            .expect("worker_done persists the wake before delivery");
        assert_eq!(wake.parent_thread_id.as_deref(), Some("p1"));
        assert_eq!(wake.delivery_state.as_deref(), Some("pending"));
        assert_eq!(wake.dispatch_id.as_deref(), Some("d1"));
        // Duplicate report is an idempotent replay: stored status and wake are
        // returned again, and no second wake message is appended.
        let replay = call_tool(
            &context,
            &worker,
            "worker_done",
            &json!({"taskId": "t1", "dispatchId": "d1", "outcome": "succeeded"}),
        )
        .unwrap();
        assert_eq!(replay["replayed"], true);
        assert_eq!(replay["status"], "completed");
        assert!(replay["wakePrompt"].as_str().unwrap().contains("all good"));
        assert_eq!(
            crate::orchestration::load(&root)
                .unwrap()
                .messages
                .iter()
                .filter(|m| m.message_id == "wake-t1-d1")
                .count(),
            1
        );

        // Busy parent queues the wake; deleted parent keeps result query-only.
        call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args("t2", "d2", json!({"childThreadId": "child2"})),
        )
        .unwrap();
        let worker2 = CallerScope {
            backend_id: "codex".to_string(),
            incarnation: 2,
            thread_id: Some("child2".to_string()),
            cross_backend: false,
        };
        let queued = call_tool(
            &busy_context,
            &worker2,
            "worker_done",
            &json!({"taskId": "t2", "dispatchId": "d2", "outcome": "failed"}),
        )
        .unwrap();
        assert_eq!(queued["delivery"], "queued");
        assert_eq!(queued["status"], "failed");

        call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args("t3", "d3", json!({"childThreadId": "child3"})),
        )
        .unwrap();
        let worker3 = CallerScope {
            backend_id: "codex".to_string(),
            incarnation: 2,
            thread_id: Some("child3".to_string()),
            cross_backend: false,
        };
        crate::thread_store::delete(&root, "p1").unwrap();
        let orphaned = call_tool(
            &context,
            &worker3,
            "worker_done",
            &json!({"taskId": "t3", "dispatchId": "d3", "outcome": "succeeded"}),
        )
        .unwrap();
        assert_eq!(orphaned["delivery"], "query_only");
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn t046_http_delegation_roundtrip_and_caller_scope_rejection() {
        let root = std::env::temp_dir().join(format!(
            "siduo-siduo-mcp-e2e-{}-{}",
            std::process::id(),
            now_secs()
        ));
        std::fs::create_dir_all(&root).unwrap();
        for thread in [
            test_thread("p1", "claude-code", None, "Parent"),
            test_thread("c1", "codex", Some("p1"), "Secret child title"),
            test_thread("o1", "codex", None, "Hidden other"),
        ] {
            crate::thread_store::upsert(&root, thread).unwrap();
        }
        crate::orchestration::save_policy(
            &root,
            vec![crate::orchestration::DelegatePolicyTarget {
                backend_id: "codex".to_string(),
                trusted: true,
                enabled: true,
                delegable: true,
                models: vec!["gpt-5".to_string()],
            }],
        )
        .unwrap();
        let server = SiduoMcpServer::start_with_root(root.clone()).unwrap();
        let parent_token = server.issue_caller(
            CallerScope {
                backend_id: "claude-code".to_string(),
                incarnation: 1,
                thread_id: Some("p1".to_string()),
                cross_backend: false,
            },
            now_secs(),
            300,
        );
        let child_token = server.issue_caller(
            CallerScope {
                backend_id: "codex".to_string(),
                incarnation: 2,
                thread_id: Some("c1".to_string()),
                cross_backend: true,
            },
            now_secs(),
            300,
        );
        let call = |token: &str, name: &str, arguments: serde_json::Value| -> serde_json::Value {
            let body = serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": { "name": name, "arguments": arguments }
            })
            .to_string();
            let reply = post(server.port, token, &body);
            let json_body = reply.split("\r\n\r\n").nth(1).unwrap_or("{}");
            serde_json::from_str(json_body).unwrap_or_else(|_| serde_json::json!({}))
        };

        // Caller-scope enforcement: parent only sees own subtree; reading a
        // cross-backend child is rejected without leaking its title.
        let listed = call(&parent_token, "thread_list", serde_json::json!({}));
        let listed_ids: Vec<&str> = listed["result"]["structuredContent"]["threads"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["threadId"].as_str().unwrap())
            .collect();
        assert_eq!(listed_ids, vec!["p1"]);
        let rejected = call(
            &parent_token,
            "thread_read",
            serde_json::json!({ "threadId": "c1" }),
        );
        let rejected_text = rejected.to_string();
        assert_eq!(rejected["result"]["isError"], true, "{rejected_text}");
        assert!(rejected["error"].is_null(), "{rejected_text}");
        assert!(!rejected_text.contains("Secret child title"));

        // Worker thread scope only sees its own subtree.
        let child_list = call(&child_token, "thread_list", serde_json::json!({}));
        let child_ids: Vec<&str> = child_list["result"]["structuredContent"]["threads"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["threadId"].as_str().unwrap())
            .collect();
        assert_eq!(child_ids, vec!["c1"]);
        let denied_child = call(
            &child_token,
            "thread_read",
            serde_json::json!({ "threadId": "p1" }),
        );
        assert_eq!(denied_child["result"]["isError"], true, "{denied_child}");
        assert!(denied_child["error"].is_null(), "{denied_child}");

        // delegate_task over HTTP: persisted task/dispatch + child thread.
        let delegated = call(
            &parent_token,
            "delegate_task",
            serde_json::json!({
                "taskId": "t1",
                "dispatchId": "d1",
                "spec": "Inspect the repo",
                "backendId": "codex",
                "model": "gpt-5",
                "childThreadId": "child1"
            }),
        );
        assert_eq!(
            delegated["result"]["structuredContent"]["status"], "dispatched",
            "{delegated}"
        );
        // Idempotent duplicate taskId is rejected.
        let duplicate = call(
            &parent_token,
            "delegate_task",
            serde_json::json!({
                "taskId": "t1",
                "dispatchId": "d1b",
                "spec": "Inspect again",
                "backendId": "codex",
                "model": "gpt-5"
            }),
        );
        assert_eq!(duplicate["result"]["isError"], true, "{duplicate}");
        assert!(duplicate["error"].is_null(), "{duplicate}");

        let worker_token = server.issue_caller(
            CallerScope {
                backend_id: "codex".to_string(),
                incarnation: 2,
                thread_id: Some("child1".to_string()),
                cross_backend: false,
            },
            now_secs(),
            300,
        );
        // Wrong worker cannot complete another dispatch.
        let wrong_worker = call(
            &child_token,
            "worker_done",
            serde_json::json!({"taskId": "t1", "dispatchId": "d1", "outcome": "succeeded"}),
        );
        assert_eq!(wrong_worker["result"]["isError"], true, "{wrong_worker}");
        assert!(wrong_worker["error"].is_null(), "{wrong_worker}");
        let done = call(
            &worker_token,
            "worker_done",
            serde_json::json!({
                "taskId": "t1",
                "dispatchId": "d1",
                "outcome": "succeeded",
                "result": "all good"
            }),
        );
        assert_eq!(
            done["result"]["structuredContent"]["status"], "completed",
            "{done}"
        );
        assert_eq!(done["result"]["structuredContent"]["delivery"], "prompt");
        assert!(done["result"]["structuredContent"]["wakePrompt"]
            .as_str()
            .unwrap()
            .contains("委派任务回报"));
        let persisted_wake = crate::orchestration::pending_wakes(&root, Some("p1"))
            .unwrap()
            .into_iter()
            .find(|message| message.message_id == "wake-t1-d1")
            .expect("HTTP worker_done persists a pending wake addressed to the parent");
        assert_eq!(persisted_wake.delivery_state.as_deref(), Some("pending"));
        // Duplicate worker_done report is an idempotent replay: the stored
        // status and wake are returned and no second wake is persisted.
        let duplicate_done = call(
            &worker_token,
            "worker_done",
            serde_json::json!({"taskId": "t1", "dispatchId": "d1", "outcome": "succeeded"}),
        );
        let duplicate = &duplicate_done["result"]["structuredContent"];
        assert_eq!(duplicate["replayed"], true, "{duplicate_done}");
        assert_eq!(duplicate["status"], "completed", "{duplicate_done}");
        assert!(duplicate["wakePrompt"]
            .as_str()
            .unwrap()
            .contains("all good"));
        assert!(duplicate_done["error"].is_null(), "{duplicate_done}");
        assert_eq!(
            crate::orchestration::pending_wakes(&root, Some("p1"))
                .unwrap()
                .into_iter()
                .filter(|m| m.message_id == "wake-t1-d1")
                .count(),
            1
        );

        // Gate first answer wins; a conflicting answer is rejected.
        let gate = call(
            &parent_token,
            "task_gate_create",
            serde_json::json!({
                "taskId": "t1",
                "gateId": "g1",
                "question": "Ship?",
                "options": ["yes", "no"]
            }),
        );
        assert_eq!(
            gate["result"]["structuredContent"]["gateId"], "g1",
            "{gate}"
        );
        let resolved = call(
            &parent_token,
            "task_gate_resolve",
            serde_json::json!({"gateId": "g1", "answer": "yes"}),
        );
        assert_eq!(resolved["result"]["structuredContent"]["resolution"], "yes");
        let conflict = call(
            &parent_token,
            "task_gate_resolve",
            serde_json::json!({"gateId": "g1", "answer": "no"}),
        );
        assert_eq!(conflict["result"]["isError"], true, "{conflict}");
        assert!(conflict["error"].is_null(), "{conflict}");
        assert!(
            conflict["result"]["content"][0]["text"]
                .as_str()
                .unwrap_or_default()
                .contains("answer_conflict"),
            "{conflict}"
        );
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn task_status_exposes_answers_and_gates_and_answers_wake_the_worker() {
        let root = service_root(
            "answer-relay",
            &[test_thread("p1", "claude-code", None, "Parent")],
        );
        let context = ServiceContext::new(root.clone(), test_targets(), "60");
        let scope = parent_scope();
        call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args("t1", "d1", json!({"childThreadId": "child1"})),
        )
        .unwrap();
        let worker = CallerScope {
            backend_id: "codex".to_string(),
            incarnation: 2,
            thread_id: Some("child1".to_string()),
            cross_backend: false,
        };
        call_tool(
            &context,
            &worker,
            "task_ask",
            &json!({"taskId": "t1", "dispatchId": "d1", "messageId": "m1", "body": "Which branch?"}),
        )
        .unwrap();
        crate::orchestration::answer_message(&root, "m1", "main", "user").unwrap();
        call_tool(
            &context,
            &scope,
            "task_gate_create",
            &json!({"taskId": "t1", "gateId": "g1", "question": "A or B?", "options": ["A", "B"]}),
        )
        .unwrap();
        call_tool(
            &context,
            &scope,
            "task_gate_resolve",
            &json!({"gateId": "g1", "answer": "A"}),
        )
        .unwrap();

        let status = call_tool(&context, &worker, "task_status", &json!({"taskId": "t1"})).unwrap();
        assert_eq!(status["gates"][0]["resolution"], "A");
        assert!(status["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["messageId"] == "m1" && m["answer"] == "main"));
        assert!(status["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["messageId"] == "answer-m1"));
        assert!(status["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["messageId"] == "gate-answer-g1"));

        let loaded = crate::orchestration::load(&root).unwrap();
        let answer_wake = loaded
            .messages
            .iter()
            .find(|m| m.message_id == "answer-m1")
            .expect("answer wake");
        assert_eq!(answer_wake.kind, "wake");
        assert_eq!(answer_wake.parent_thread_id.as_deref(), Some("child1"));
        assert_eq!(answer_wake.delivery_state.as_deref(), Some("pending"));
        assert!(answer_wake.body.contains("main"));
        let gate_wake = loaded
            .messages
            .iter()
            .find(|m| m.message_id == "gate-answer-g1")
            .expect("gate wake");
        assert_eq!(gate_wake.parent_thread_id.as_deref(), Some("child1"));

        let outsider = CallerScope {
            backend_id: "codex".to_string(),
            incarnation: 2,
            thread_id: Some("someone-else".to_string()),
            cross_backend: false,
        };
        assert!(call_tool(&context, &outsider, "task_status", &json!({"taskId": "t1"})).is_err());
        std::fs::remove_dir_all(root).ok();
    }

    fn init_git_workspace(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "siduo-git-{label}-{}-{}",
            std::process::id(),
            now_secs()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let run = |args: &[&str]| {
            let output = std::process::Command::new("git")
                .arg("-C")
                .arg(&dir)
                .args(args)
                .env("GIT_TERMINAL_PROMPT", "0")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "git {args:?} failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        run(&["init"]);
        run(&["config", "user.email", "siduo-test@example.com"]);
        run(&["config", "user.name", "Siduo Test"]);
        run(&["config", "commit.gpgsign", "false"]);
        std::fs::write(dir.join("README.md"), "delegation worktree fixture\n").unwrap();
        run(&["add", "README.md"]);
        run(&["commit", "-m", "init"]);
        dir
    }

    #[test]
    fn delegate_task_defaults_to_independent_worktrees_in_trusted_git_workspace() {
        let repo = init_git_workspace("delegate-worktree");
        let repo_text = repo.to_string_lossy().into_owned();
        let mut parent = test_thread("p1", "claude-code", None, "Parent");
        parent.workspace = repo_text.clone();
        let root = service_root("delegate-worktree", &[parent]);
        crate::workspace_trust::set(&root.join("goose-home"), &repo_text, true).unwrap();
        let context = ServiceContext::new(root.clone(), test_targets(), "70");
        let scope = parent_scope();
        call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args("t-wt1", "d-wt1", json!({"childThreadId": "child-wt1"})),
        )
        .unwrap();
        call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args("t-wt2", "d-wt2", json!({"childThreadId": "child-wt2"})),
        )
        .unwrap();
        let threads = crate::thread_store::load(&root).unwrap().threads;
        let first = threads
            .iter()
            .find(|thread| thread.thread_id == "child-wt1")
            .unwrap();
        let second = threads
            .iter()
            .find(|thread| thread.thread_id == "child-wt2")
            .unwrap();
        assert_ne!(first.workspace, second.workspace);
        assert_ne!(first.workspace, repo_text);
        assert!(std::path::Path::new(&first.workspace).join(".git").exists());
        assert_eq!(
            first.isolation,
            Some(crate::thread_store::ThreadIsolation::Worktree {
                path: first.workspace.clone()
            })
        );
        let parent = threads
            .iter()
            .find(|thread| thread.thread_id == "p1")
            .unwrap();
        assert_eq!(parent.workspace, repo_text);
        assert_eq!(
            parent.isolation,
            Some(crate::thread_store::ThreadIsolation::Shared)
        );
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn delegate_task_isolation_requires_git_and_honors_shared_opt_out() {
        // Non-git workspace: default falls back to shared; explicit worktree fails closed.
        let root = service_root(
            "delegate-isolation",
            &[test_thread("p1", "claude-code", None, "Parent")],
        );
        let context = ServiceContext::new(root.clone(), test_targets(), "71");
        let scope = parent_scope();
        call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args("t-s1", "d-s1", json!({"childThreadId": "child-s1"})),
        )
        .unwrap();
        let threads = crate::thread_store::load(&root).unwrap().threads;
        let child = threads
            .iter()
            .find(|thread| thread.thread_id == "child-s1")
            .unwrap();
        assert_eq!(child.workspace, "C:\\work");
        assert_eq!(
            child.isolation,
            Some(crate::thread_store::ThreadIsolation::Shared)
        );
        let error = call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args(
                "t-s2",
                "d-s2",
                json!({"childThreadId": "child-s2", "isolation": "worktree"}),
            ),
        )
        .unwrap_err();
        assert!(error.contains("不是 git 仓库"), "{error}");
        let invalid = call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args(
                "t-s3",
                "d-s3",
                json!({"childThreadId": "child-s3", "isolation": "bogus"}),
            ),
        )
        .unwrap_err();
        assert!(invalid.contains("isolation 只能是"), "{invalid}");
        let threads = crate::thread_store::load(&root).unwrap().threads;
        assert!(!threads
            .iter()
            .any(|thread| thread.thread_id == "child-s2" || thread.thread_id == "child-s3"));
        let _ = std::fs::remove_dir_all(&root);

        // Untrusted git workspace: default worktree fails closed, nothing persisted.
        let repo = init_git_workspace("delegate-untrusted");
        let repo_text = repo.to_string_lossy().into_owned();
        let mut parent = test_thread("p1", "claude-code", None, "Parent");
        parent.workspace = repo_text.clone();
        let root = service_root("delegate-untrusted", &[parent]);
        let context = ServiceContext::new(root.clone(), test_targets(), "72");
        let error = call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args("t-u1", "d-u1", json!({"childThreadId": "child-u1"})),
        )
        .unwrap_err();
        assert!(error.contains("工作区未被信任"), "{error}");
        let threads = crate::thread_store::load(&root).unwrap().threads;
        assert!(!threads.iter().any(|thread| thread.thread_id == "child-u1"));

        // Trusted git workspace with explicit shared opt-out: parent workspace, no worktree.
        crate::workspace_trust::set(&root.join("goose-home"), &repo_text, true).unwrap();
        let context = ServiceContext::new(root.clone(), test_targets(), "73");
        call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args(
                "t-sh1",
                "d-sh1",
                json!({"childThreadId": "child-sh1", "isolation": "shared"}),
            ),
        )
        .unwrap();
        let threads = crate::thread_store::load(&root).unwrap().threads;
        let child = threads
            .iter()
            .find(|thread| thread.thread_id == "child-sh1")
            .unwrap();
        assert_eq!(child.workspace, repo_text);
        assert_eq!(
            child.isolation,
            Some(crate::thread_store::ThreadIsolation::Shared)
        );
        assert!(!repo.join(".worktrees").exists());
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn siduo_injection_requires_thread_scope_and_unscoped_caller_is_denied() {
        use crate::mcp_registry::{grant_set, load_grants, load_registry, upsert_entry};
        let root = service_root(
            "unscoped-scope",
            &[test_thread("p1", "claude-code", None, "Parent")],
        );
        let entry = builtin_siduo_entry();
        upsert_entry(&root, entry).unwrap();
        grant_set(&root, "local", "claude-code", None, SIDUO_SERVER_ID, None).unwrap();
        crate::features::set_flags(
            &root,
            std::collections::BTreeMap::from([(crate::features::SIDUO_MCP.to_string(), true)]),
        )
        .unwrap();
        let registry = load_registry(&root).unwrap();
        let grants = load_grants(&root).unwrap();
        let mut tokens = CallerTokens::default();

        // A session without a thread scope gets no Siduo MCP injection.
        assert!(injection_entry(
            &root,
            &registry,
            &grants,
            &mut tokens,
            4321,
            "local",
            "claude-code",
            3,
            None,
            None,
            100
        )
        .is_none());
        assert_eq!(tokens.len(), 0);

        let injected = injection_entry(
            &root,
            &registry,
            &grants,
            &mut tokens,
            4321,
            "local",
            "claude-code",
            3,
            None,
            Some("p1".to_string()),
            100,
        )
        .expect("a scoped session receives the entry");
        let token = injected["headers"][0]["value"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            tokens
                .validate_request(&token, 101)
                .expect("scoped token validates")
                .0
                .thread_id
                .as_deref(),
            Some("p1")
        );

        // Even if an unscoped bound token exists in the table, validation rejects it.
        let bad = tokens.issue_bound(
            CallerScope {
                backend_id: "claude-code".to_string(),
                incarnation: 3,
                thread_id: None,
                cross_backend: false,
            },
            &root,
            "local",
            None,
            100,
            60,
        );
        assert!(tokens.validate_request(&bad, 101).is_none());

        // A non-master scope without a thread must not read or cancel a top-level task.
        crate::orchestration::create_dispatched_task_limited(
            &root,
            "t-top",
            "spec",
            None,
            None,
            Vec::new(),
            "d-top",
            "claude-code",
            "p1",
            "t-top:d-top",
            None,
            None,
            "1",
            &crate::orchestration::DelegateLimits::default(),
        )
        .unwrap();
        let context = ServiceContext::new(root.clone(), test_targets(), "2");
        let unscoped = CallerScope {
            backend_id: "claude-code".to_string(),
            incarnation: 1,
            thread_id: None,
            cross_backend: false,
        };
        let status = call_tool(
            &context,
            &unscoped,
            "task_status",
            &json!({"taskId": "t-top"}),
        )
        .unwrap_err();
        assert!(status.contains("无权访问"), "{status}");
        let cancel = call_tool(
            &context,
            &unscoped,
            "task_cancel",
            &json!({"taskId": "t-top"}),
        )
        .unwrap_err();
        assert!(cancel.contains("越权"), "{cancel}");

        // The explicit master ticket scope keeps access to top-level tasks.
        let master = CallerScope {
            backend_id: "master".to_string(),
            incarnation: 1,
            thread_id: None,
            cross_backend: true,
        };
        assert!(call_tool(
            &context,
            &master,
            "task_status",
            &json!({"taskId": "t-top"}),
        )
        .is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn siduo_tool_input_boundaries_reject_reserved_ids_oversized_text_and_unknown_modes() {
        let root = service_root(
            "tool-bounds",
            &[test_thread("p1", "claude-code", None, "Parent")],
        );
        let context = ServiceContext::new(root.clone(), test_targets(), "30");
        let scope = parent_scope();
        let task = call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args("t1", "d1", json!({"childThreadId": "c1"})),
        )
        .unwrap();
        assert_eq!(task["threadId"], "c1");

        let worker = CallerScope {
            backend_id: "codex".to_string(),
            incarnation: 1,
            thread_id: Some("c1".to_string()),
            cross_backend: false,
        };
        let reserved = call_tool(
            &context,
            &worker,
            "task_ask",
            &json!({
                "taskId": "t1",
                "dispatchId": "d1",
                "messageId": "wake-t1-d1",
                "body": "question"
            }),
        )
        .unwrap_err();
        assert!(reserved.contains("保留"), "{reserved}");
        assert!(call_tool(
            &context,
            &worker,
            "task_ask",
            &json!({
                "taskId": "t1",
                "dispatchId": "d1",
                "messageId": "ask-1",
                "body": "question"
            }),
        )
        .is_ok());

        let long_question = "q".repeat(MAX_GATE_QUESTION_CHARS + 1);
        assert!(call_tool(
            &context,
            &scope,
            "task_gate_create",
            &json!({"taskId": "t1", "gateId": "g1", "question": long_question}),
        )
        .is_err());
        let too_many_options: Vec<String> = (0..17).map(|index| format!("o{index}")).collect();
        assert!(call_tool(
            &context,
            &scope,
            "task_gate_create",
            &json!({
                "taskId": "t1",
                "gateId": "g1",
                "question": "choose",
                "options": too_many_options
            }),
        )
        .is_err());
        let long_option = "o".repeat(MAX_GATE_OPTION_CHARS + 1);
        assert!(call_tool(
            &context,
            &scope,
            "task_gate_create",
            &json!({
                "taskId": "t1",
                "gateId": "g1",
                "question": "choose",
                "options": [long_option]
            }),
        )
        .is_err());
        assert!(call_tool(
            &context,
            &scope,
            "task_gate_create",
            &json!({"taskId": "t1", "gateId": "g1", "question": "choose", "options": ["a", "b"]}),
        )
        .is_ok());
        let long_answer = "a".repeat(MAX_GATE_ANSWER_CHARS + 1);
        assert!(call_tool(
            &context,
            &scope,
            "task_gate_resolve",
            &json!({"gateId": "g1", "answer": long_answer}),
        )
        .is_err());

        let bad_mode = call_tool(
            &context,
            &scope,
            "delegate_task",
            &delegate_args(
                "t-bad-mode",
                "d-bad-mode",
                json!({"permissionMode": "bypass"}),
            ),
        )
        .unwrap_err();
        assert!(bad_mode.contains("permissionMode"), "{bad_mode}");

        // A 100-char taskId still yields a valid <=64-char default child id.
        let long_task_id = "t".repeat(100);
        let receipt = call_tool(
            &context,
            &scope,
            "delegate_task",
            &json!({
                "taskId": long_task_id,
                "dispatchId": "d-long",
                "spec": "long task",
                "backendId": "codex"
            }),
        )
        .unwrap();
        let child_id = receipt["threadId"].as_str().unwrap();
        assert!(child_id.len() <= 64, "{child_id}");
        assert!(child_id.ends_with("-child"), "{child_id}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn caller_tokens_prune_expired_entries_and_cap_map_growth() {
        let mut tokens = CallerTokens::default();
        let scope = CallerScope {
            backend_id: "claude-code".to_string(),
            incarnation: 1,
            thread_id: Some("p1".to_string()),
            cross_backend: false,
        };
        for _ in 0..(MAX_CALLER_TOKENS + 32) {
            tokens.issue(scope.clone(), 100, 60);
        }
        assert!(tokens.len() <= MAX_CALLER_TOKENS, "{}", tokens.len());
        // Once the old tokens expire, issuing a new one drops all of them.
        tokens.issue(scope, 1_000, 60);
        assert_eq!(tokens.len(), 1);
    }
}
