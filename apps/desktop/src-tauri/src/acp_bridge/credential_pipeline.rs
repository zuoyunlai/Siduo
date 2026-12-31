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
        // Human command rules are snapshotted per session (FR-004 rule 4): the
        // session-opening calls refresh the governance snapshot.
        crate::governance::policy::note_client_line(line);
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
    // `session/new` preallocates a thread id before the thread record exists;
    // for `load`/`resume` the Rust thread store is authoritative, so a client
    // cannot spoof another thread's id via `_meta`.
    let method = value.get("method").and_then(Value::as_str).unwrap_or("");
    let thread_id = match method {
        "session/load" | "session/resume" => value
            .pointer("/params/sessionId")
            .and_then(Value::as_str)
            .and_then(|session_id| {
                crate::thread_store::load(&context.root)
                    .ok()?
                    .threads
                    .into_iter()
                    .find(|thread| {
                        thread.acp_session_id.as_deref() == Some(session_id)
                            && thread.backend_id == context.backend_id
                            && thread.host_id == context.host_id
                    })
                    .map(|thread| thread.thread_id)
            }),
        _ => value
            .pointer("/params/_meta/siduo/threadId")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty() && value.len() <= 128)
            .map(str::to_string),
    };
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
        // Never overwrite a malformed `mcpServers` with only the Siduo entry:
        // the client sent something the bridge cannot validate, so refuse.
        return Err("mcpServers 必须是数组".to_string());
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

#[derive(Clone)]
struct CachedSnapshot {
    registry_sig: Option<(std::time::SystemTime, u64, u64)>,
    grants_sig: Option<(std::time::SystemTime, u64, u64)>,
    registry: crate::mcp_registry::McpRegistryFile,
    grants: crate::mcp_registry::McpGrantsFile,
}

static SNAPSHOT_CACHE: std::sync::LazyLock<
    Mutex<std::collections::HashMap<std::path::PathBuf, CachedSnapshot>>,
> = std::sync::LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));

fn file_signature(path: &std::path::Path) -> Option<(std::time::SystemTime, u64, u64)> {
    use std::hash::{Hash, Hasher};
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    let bytes = std::fs::read(path).ok()?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    Some((modified, meta.len(), hasher.finish()))
}

/// Loads registry + grants through a small in-process cache keyed by the two
/// files' mtime/len. Writes performed by this process change those signatures,
/// so the next session request still sees the new grants without every message
/// taking the global file locks.
fn cached_snapshot(
    root: &std::path::Path,
) -> Result<
    (
        crate::mcp_registry::McpRegistryFile,
        crate::mcp_registry::McpGrantsFile,
    ),
    String,
> {
    let registry_path = crate::mcp_registry::registry_path(root);
    let grants_path = crate::mcp_registry::grants_path(root);
    let registry_sig = file_signature(&registry_path);
    let grants_sig = file_signature(&grants_path);
    if let Ok(cache) = SNAPSHOT_CACHE.lock() {
        if let Some(entry) = cache.get(root) {
            if entry.registry_sig == registry_sig && entry.grants_sig == grants_sig {
                return Ok((entry.registry.clone(), entry.grants.clone()));
            }
        }
    }
    let (registry, grants) = crate::mcp_registry::load_snapshot(root)?;
    if let Ok(mut cache) = SNAPSHOT_CACHE.lock() {
        cache.insert(
            root.to_path_buf(),
            CachedSnapshot {
                registry_sig,
                grants_sig,
                registry: registry.clone(),
                grants: grants.clone(),
            },
        );
    }
    Ok((registry, grants))
}

/// Rewrites one client JSON-RPC line through `mcp_secrets`; unrelated lines
/// pass through unchanged. Errors name only the server/field.
pub(crate) fn apply_bridge_credentials(
    line: &str,
    context: &BridgeCredentialContext,
) -> Result<String, String> {
    // Only session creation/loading can carry MCP servers or receive the Siduo
    // entry. Everything else (prompts, cancels, permission answers) passes
    // through without touching the registry files: a malformed registry must
    // not reject unrelated traffic, and the common path should not do disk I/O.
    let value: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(_) => return Ok(line.to_string()),
    };
    let method = value.get("method").and_then(Value::as_str).unwrap_or("");
    if !matches!(method, "session/new" | "session/load" | "session/resume") {
        return Ok(line.to_string());
    }
    // The bridge context is per runtime, while the session request carries its
    // workspace as `cwd`. Use the request cwd when no fixed workspace was set
    // so workspace overrides and workspace-scoped grants actually apply.
    let mut effective_context = context.clone();
    if effective_context.workspace_id.is_none() {
        effective_context.workspace_id = value
            .pointer("/params/cwd")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|cwd| !cwd.is_empty())
            .map(str::to_string);
    }
    let context = &effective_context;
    if !crate::features::is_enabled(&context.root, crate::features::SHARED_LIBRARY) {
        // Shared library off: the client sends its legacy localStorage list
        // verbatim (plain env/header values for the bundled backend only). The
        // host registry is not the source of truth here, so registry target
        // validation must not reject those entries. Siduo MCP injection still
        // applies when that independent feature is enabled and grants exist.
        if crate::features::is_enabled(&context.root, crate::features::SIDUO_MCP) {
            if let Ok((registry, grants)) = cached_snapshot(&context.root) {
                return inject_siduo_server(line, context, &registry, &grants);
            }
        }
        return Ok(line.to_string());
    }
    let (registry, grants) = cached_snapshot(&context.root)?;
    let ctx = crate::mcp_secrets::BridgeContext {
        backend_id: context.backend_id.clone(),
        host_id: context.host_id.clone(),
        workspace_id: context.workspace_id.clone(),
    };
    let oauth_hashes: std::collections::HashMap<(String, String), String> = registry
        .entries
        .iter()
        .map(|entry| {
            (
                (entry.host_id.clone(), entry.server_id.clone()),
                crate::mcp_registry::target_fingerprint(entry),
            )
        })
        .collect();
    let lookup = |host: &str, server: &str, field: &str| -> Option<String> {
        // Host boundary: never resolve a credential stored for another host.
        if host != context.host_id {
            return None;
        }
        if field == "oauth.token" {
            // A token only flows to the exact registry target it was
            // authorized for; an edited URL/hash fails closed.
            let expected = oauth_hashes.get(&(host.to_string(), server.to_string()))?;
            crate::mcp_oauth::token_for_bridge_for_target(host, server, expected)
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
        let entry = crate::siduo_mcp::builtin_siduo_entry();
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
        let mut params = json!({
            "mcpServers": servers,
            "_meta": { "siduo": { "threadId": "t-resume" } }
        });
        if method != "session/new" {
            params["sessionId"] = json!("s-resume");
        }
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": params
        })
        .to_string()
    }

    fn seed_resume_thread(root: &std::path::Path) {
        crate::thread_store::upsert(
            root,
            crate::thread_store::SiduoThread {
                thread_id: "t-resume".to_string(),
                backend_id: "bundled".to_string(),
                acp_session_id: Some("s-resume".to_string()),
                workspace: "C:\\work".to_string(),
                workspace_scope: "local".to_string(),
                host_id: "local".to_string(),
                title: "Resume".to_string(),
                relation: crate::thread_store::ThreadRelation::Main,
                parent_thread_id: None,
                permission_mode: None,
                isolation: Some(crate::thread_store::ThreadIsolation::Shared),
                handoff: None,
                created_at: "1".to_string(),
                updated_at: "1".to_string(),
            },
        )
        .unwrap();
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
        assert_eq!(scope.backend_id(), "bundled");
        assert_eq!(scope.incarnation(), 9);
        assert_eq!(scope.thread_id(), Some("t-resume"));
    }

    #[test]
    fn cached_snapshot_sees_new_grants_after_a_write() {
        let root = temp_root("cache");
        siduo_registry(&root);
        let (_, before) = cached_snapshot(&root).unwrap();
        assert!(before.grants.is_empty());
        grant_set(
            &root,
            "local",
            "bundled",
            None,
            crate::siduo_mcp::SIDUO_SERVER_ID,
            None,
        )
        .unwrap();
        let (_, after) = cached_snapshot(&root).unwrap();
        assert_eq!(
            after.grants.len(),
            1,
            "stale snapshot survived a grant write"
        );
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn legacy_local_mcp_servers_pass_through_when_shared_library_is_off() {
        let root = temp_root("legacy-off");
        crate::features::set_flags(
            &root,
            std::collections::BTreeMap::from([(
                crate::features::SHARED_LIBRARY.to_string(),
                false,
            )]),
        )
        .unwrap();
        let line = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "session/new",
            "params": {
                "cwd": "C:\\work",
                "mcpServers": [{
                    "name": "files",
                    "command": "npx",
                    "args": ["-y", "srv"],
                    "env": [{"name": "API_KEY", "value": "legacy-plain"}]
                }]
            }
        })
        .to_string();
        let rewritten = apply_bridge_credentials(&line, &context(&root)).unwrap();
        assert_eq!(rewritten, line);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn injects_siduo_for_new_load_and_resume_only_when_granted() {
        let root = temp_root("methods");
        siduo_registry(&root);
        enable_siduo(&root);
        seed_resume_thread(&root);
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
        seed_resume_thread(&root);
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

    #[test]
    fn oauth_token_only_resolves_for_the_fingerprinted_target() {
        let root = temp_root("oauth-target");
        let server = format!("oauth-target-{}", std::process::id());
        let entry = McpRegistryEntry {
            server_id: server.clone(),
            host_id: "local".into(),
            name: "OAuth Target".into(),
            transport: "http".into(),
            command: String::new(),
            args: Vec::new(),
            cwd: String::new(),
            url: "https://mcp.example.test/mcp".into(),
            env_names: Vec::new(),
            header_names: Vec::new(),
            workspace_overrides: Vec::new(),
            status: "ok".into(),
            oauth: true,
            source: "manual".into(),
        };
        upsert_entry(&root, entry.clone()).unwrap();
        grant_set(&root, "local", "bundled", None, &server, None).unwrap();
        let future = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
            + 3600;
        crate::secrets::set_mcp_oauth("local", &server, "token", "access-live").unwrap();
        crate::secrets::set_mcp_oauth("local", &server, "expires_at", &future.to_string()).unwrap();
        crate::secrets::set_mcp_oauth("local", &server, "target_hash", "old-target-hash").unwrap();
        let line = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "session/new",
            "params": {
                "cwd": "C:\\work",
                "mcpServers": [{
                    "type": "http",
                    "name": "OAuth Target",
                    "url": entry.url,
                    "headers": []
                }]
            }
        })
        .to_string();
        let error = apply_bridge_credentials(&line, &context(&root)).unwrap_err();
        assert!(error.contains("尚未授权"), "{error}");

        let hash = crate::mcp_registry::target_fingerprint(&entry);
        crate::secrets::set_mcp_oauth("local", &server, "token", "access-live").unwrap();
        crate::secrets::set_mcp_oauth("local", &server, "expires_at", &future.to_string()).unwrap();
        crate::secrets::set_mcp_oauth("local", &server, "target_hash", &hash).unwrap();
        let out = apply_bridge_credentials(&line, &context(&root)).unwrap();
        let value: Value = serde_json::from_str(&out).unwrap();
        let url = value["params"]["mcpServers"][0]["url"].as_str().unwrap();
        assert!(url.starts_with("http://127.0.0.1:"), "{url}");
        assert!(value["params"]["mcpServers"][0]["headers"]
            .as_array()
            .unwrap()
            .is_empty());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn workspace_scoped_grants_and_overrides_follow_the_session_cwd() {
        let root = temp_root("workspace-scope");
        let stdio = |server_id: &str, name: &str| McpRegistryEntry {
            server_id: server_id.into(),
            host_id: "local".into(),
            name: name.into(),
            transport: "stdio".into(),
            command: "npx".into(),
            args: vec!["-y".into(), "srv".into()],
            cwd: String::new(),
            url: String::new(),
            env_names: Vec::new(),
            header_names: Vec::new(),
            workspace_overrides: Vec::new(),
            status: "ok".into(),
            oauth: false,
            source: "manual".into(),
        };
        upsert_entry(&root, stdio("ws-files", "Files")).unwrap();
        grant_set(
            &root,
            "local",
            "bundled",
            Some("C:\\ws-a".to_string()),
            "ws-files",
            None,
        )
        .unwrap();
        let line = |cwd: &str, name: &str| {
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "session/new",
                "params": {
                    "cwd": cwd,
                    "mcpServers": [{
                        "name": name,
                        "command": "npx",
                        "args": ["-y", "srv"],
                        "env": []
                    }]
                }
            })
            .to_string()
        };
        assert!(apply_bridge_credentials(&line("C:\\ws-a", "Files"), &context(&root)).is_ok());
        assert!(apply_bridge_credentials(&line("C:\\ws-b", "Files"), &context(&root)).is_err());

        let mut guarded = stdio("guarded", "Guarded");
        guarded.workspace_overrides = vec![crate::mcp_registry::WorkspaceOverride {
            workspace_id: "C:\\ws-a".into(),
            enabled: false,
        }];
        upsert_entry(&root, guarded).unwrap();
        grant_set(&root, "local", "bundled", None, "guarded", None).unwrap();
        assert!(apply_bridge_credentials(&line("C:\\ws-a", "Guarded"), &context(&root)).is_err());
        assert!(apply_bridge_credentials(&line("C:\\ws-b", "Guarded"), &context(&root)).is_ok());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn load_and_resume_thread_scope_comes_from_thread_store_not_client_meta() {
        let root = temp_root("thread-authority");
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
        seed_resume_thread(&root);
        let spoofed = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "session/load",
            "params": {
                "sessionId": "s-resume",
                "cwd": "C:\\work",
                "mcpServers": [],
                "_meta": { "siduo": { "threadId": "t-stolen" } }
            }
        })
        .to_string();
        let out = apply_bridge_credentials(&spoofed, &context(&root)).unwrap();
        let value: Value = serde_json::from_str(&out).unwrap();
        let entries = siduo_entries(&value);
        assert_eq!(entries.len(), 1);
        let token = entries[0]["headers"][0]["value"].as_str().unwrap();
        let scope = crate::siduo_mcp::global_server()
            .unwrap()
            .token_scope(token)
            .expect("injected token");
        assert_eq!(scope.thread_id(), Some("t-resume"));

        // Unknown session binding: client-supplied meta is not trusted.
        let unbound = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "session/resume",
            "params": {
                "sessionId": "s-unknown",
                "cwd": "C:\\work",
                "mcpServers": [],
                "_meta": { "siduo": { "threadId": "t-resume" } }
            }
        })
        .to_string();
        let out = apply_bridge_credentials(&unbound, &context(&root)).unwrap();
        let value: Value = serde_json::from_str(&out).unwrap();
        assert!(siduo_entries(&value).is_empty());
        fs::remove_dir_all(root).ok();
    }
}
