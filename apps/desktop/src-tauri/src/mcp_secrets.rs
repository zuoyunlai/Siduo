//! Outbound bridge rewriting for `session/new` / `session/load` / `session/resume`
//! (P2 T029 / FR-011, FR-017, FR-024, FR-007).
//!
//! Kept pure so it is testable without sockets: the bridge will call
//! [`rewrite_client_message`] on each client JSON-RPC line with the active
//! runtime's `(backend_id, host_id)` context, the registry/grants files and
//! credential lookups bound to `host_id`. Nothing here logs or returns a secret;
//! errors name only the server and field.
#![allow(dead_code)] // wired into the ACP bridge tunnel paths in the next P2 step

use crate::mcp_registry::{
    entry_granted, trusted_hash_for, McpGrantsFile, McpRegistryEntry, McpRegistryFile,
};
use serde_json::{json, Value};
use zeroize::Zeroizing;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BridgeContext {
    pub backend_id: String,
    pub host_id: String,
    pub workspace_id: Option<String>,
}

/// Secret lookup `(host_id, server_id, field) -> value`; `field` is
/// `env.<NAME>`, `header.<NAME>` or `oauth.token`.
pub type SecretLookup<'a> = &'a dyn Fn(&str, &str, &str) -> Option<String>;

fn resolve_reference(value: &str) -> Option<&str> {
    let rest = value.strip_prefix("${secret:")?;
    rest.strip_suffix('}')
}

fn matching_grant_hash_ok(
    entry: &McpRegistryEntry,
    grants: &McpGrantsFile,
    ctx: &BridgeContext,
) -> bool {
    let expected = trusted_hash_for(entry, &ctx.backend_id);
    grants.grants.iter().any(|grant| {
        grant.state == "on"
            && grant.host_id == entry.host_id
            && grant.backend_id == ctx.backend_id
            && grant.server_id == entry.server_id
            && (grant.workspace_id.is_none() || grant.workspace_id == ctx.workspace_id)
            && grant.trusted_hash == expected
    })
}

fn delivery_confirmed(
    grants: &McpGrantsFile,
    ctx: &BridgeContext,
    entry: &McpRegistryEntry,
    field: &str,
) -> bool {
    if ctx.host_id == "local" {
        return true;
    }
    grants.grants.iter().any(|grant| {
        grant.state == "on"
            && grant.host_id == entry.host_id
            && grant.backend_id == ctx.backend_id
            && grant.server_id == entry.server_id
            && (grant.workspace_id.is_none() || grant.workspace_id == ctx.workspace_id)
            && grant.credential_delivery.as_ref().is_some_and(|delivery| {
                delivery.host_id == ctx.host_id
                    && delivery
                        .scopes
                        .iter()
                        .any(|scope| scope == "*" || scope == field)
            })
    })
}

fn target_mismatch(name: &str, field: &str) -> String {
    format!("MCP 请求目标与已确认条目不一致：{name} {field}")
}

fn declared_name<'a>(names: &'a [String], requested: &str) -> Option<&'a str> {
    names
        .iter()
        .find(|name| name.eq_ignore_ascii_case(requested))
        .map(String::as_str)
}

/// Binds the incoming server request to the registry entry's confirmed
/// non-secret target before any secret or OAuth token is resolved (FR-024).
fn validate_target(server: &Value, entry: &McpRegistryEntry) -> Result<(), String> {
    let name = entry.name.as_str();
    if let Some(kind) = server.get("type") {
        if kind.as_str() != Some(entry.transport.as_str()) {
            return Err(target_mismatch(name, "type"));
        }
    }
    match entry.transport.as_str() {
        "http" => {
            for field in ["command", "args", "cwd", "env"] {
                if server.get(field).is_some() {
                    return Err(target_mismatch(name, field));
                }
            }
            if server.get("url").and_then(Value::as_str) != Some(entry.url.as_str()) {
                return Err(target_mismatch(name, "url"));
            }
            if let Some(headers) = server.get("headers") {
                let list = headers
                    .as_array()
                    .ok_or_else(|| target_mismatch(name, "headers"))?;
                for pair in list {
                    let pair_name = pair
                        .get("name")
                        .and_then(Value::as_str)
                        .ok_or_else(|| target_mismatch(name, "headers"))?;
                    if declared_name(&entry.header_names, pair_name).is_none() {
                        return Err(target_mismatch(name, &format!("header.{pair_name}")));
                    }
                }
            }
            Ok(())
        }
        "stdio" => {
            for field in ["url", "headers"] {
                if server.get(field).is_some() {
                    return Err(target_mismatch(name, field));
                }
            }
            if server.get("command").and_then(Value::as_str) != Some(entry.command.as_str()) {
                return Err(target_mismatch(name, "command"));
            }
            match server.get("args") {
                None | Some(Value::Null) => {
                    if !entry.args.is_empty() {
                        return Err(target_mismatch(name, "args"));
                    }
                }
                Some(Value::Array(args)) => {
                    let mut requested = Vec::with_capacity(args.len());
                    for arg in args {
                        let Some(arg) = arg.as_str() else {
                            return Err(target_mismatch(name, "args"));
                        };
                        requested.push(arg);
                    }
                    if requested.len() != entry.args.len()
                        || requested
                            .iter()
                            .zip(entry.args.iter())
                            .any(|(requested, declared)| *requested != declared.as_str())
                    {
                        return Err(target_mismatch(name, "args"));
                    }
                }
                Some(_) => return Err(target_mismatch(name, "args")),
            }
            // ACP `McpServerStdio` carries no `cwd` field, so a request
            // normally omits it even when the confirmed registry entry has a
            // cwd (imported or set in settings). Only a request that actually
            // supplies `cwd` is checked: it must equal the confirmed value.
            match server.get("cwd") {
                None | Some(Value::Null) => {}
                Some(Value::String(cwd)) if cwd.as_str() == entry.cwd.as_str() => {}
                Some(Value::String(_)) => return Err(target_mismatch(name, "cwd")),
                Some(_) => return Err(target_mismatch(name, "cwd")),
            }
            if let Some(env) = server.get("env") {
                let list = env.as_array().ok_or_else(|| target_mismatch(name, "env"))?;
                for pair in list {
                    let pair_name = pair
                        .get("name")
                        .and_then(Value::as_str)
                        .ok_or_else(|| target_mismatch(name, "env"))?;
                    if declared_name(&entry.env_names, pair_name).is_none() {
                        return Err(target_mismatch(name, &format!("env.{pair_name}")));
                    }
                }
            }
            Ok(())
        }
        _ => Err(target_mismatch(name, "transport")),
    }
}

fn is_rewrite_method(method: &str) -> bool {
    matches!(method, "session/new" | "session/load" | "session/resume")
}

fn resolve_server(
    server: &mut Value,
    ctx: &BridgeContext,
    registry: &McpRegistryFile,
    grants: &McpGrantsFile,
    lookup: SecretLookup<'_>,
) -> Result<(), String> {
    let name = server
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| "MCP 条目缺少 name".to_string())?
        .to_string();
    let mut matched = registry
        .entries
        .iter()
        .filter(|entry| entry.host_id == ctx.host_id && entry.name == name);
    let entry = matched
        .next()
        .ok_or_else(|| format!("未授权的 MCP 条目：{name}"))?;
    if matched.next().is_some() {
        // Historical duplicate names are not migrated automatically: fail closed
        // instead of guessing which entry the grant confirmed (FR-024).
        return Err(format!("MCP 条目名称重复，拒绝注入：{name}"));
    }
    if !entry_granted(entry, grants, &ctx.backend_id, ctx.workspace_id.as_deref())
        || !matching_grant_hash_ok(entry, grants, ctx)
    {
        return Err(format!("MCP 条目未授权或授权目标已变化：{name}"));
    }
    validate_target(server, entry)?;

    if let Some(env) = server.get_mut("env").and_then(Value::as_array_mut) {
        for pair in env.iter_mut() {
            let pair_name = pair
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let Some(value) = pair.get("value").and_then(Value::as_str) else {
                continue;
            };
            if resolve_reference(value).is_some() {
                let field = declared_name(&entry.env_names, &pair_name)
                    .map(|declared| format!("env.{declared}"))
                    .unwrap_or_else(|| format!("env.{pair_name}"));
                if !delivery_confirmed(grants, ctx, entry, &field) {
                    return Err(format!("远端 host 未确认凭据投递：{} {field}", entry.name));
                }
                let secret = Zeroizing::new(
                    lookup(&ctx.host_id, &entry.server_id, &field)
                        .ok_or_else(|| format!("缺少 MCP 凭据：{} {field}", entry.name))?,
                );
                crate::redaction::register_secret(secret.as_str());
                pair["value"] = Value::String(secret.as_str().to_string());
            }
        }
    }
    if let Some(headers) = server.get_mut("headers").and_then(Value::as_array_mut) {
        for pair in headers.iter_mut() {
            let pair_name = pair
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let Some(value) = pair.get("value").and_then(Value::as_str) else {
                continue;
            };
            if resolve_reference(value).is_some() {
                let field = declared_name(&entry.header_names, &pair_name)
                    .map(|declared| format!("header.{declared}"))
                    .unwrap_or_else(|| format!("header.{pair_name}"));
                if !delivery_confirmed(grants, ctx, entry, &field) {
                    return Err(format!("远端 host 未确认凭据投递：{} {field}", entry.name));
                }
                let secret = Zeroizing::new(
                    lookup(&ctx.host_id, &entry.server_id, &field)
                        .ok_or_else(|| format!("缺少 MCP 凭据：{} {field}", entry.name))?,
                );
                crate::redaction::register_secret(secret.as_str());
                pair["value"] = Value::String(secret.as_str().to_string());
            }
        }
    }
    if entry.oauth {
        if entry.transport != "http" {
            return Err(target_mismatch(&entry.name, "transport"));
        }
        if !delivery_confirmed(grants, ctx, entry, "oauth.token") {
            return Err(format!(
                "远端 host 未确认凭据投递：{} oauth.token",
                entry.name
            ));
        }
        let token = Zeroizing::new(
            lookup(&ctx.host_id, &entry.server_id, "oauth.token")
                .ok_or_else(|| format!("MCP OAuth 尚未授权：{}", entry.name))?,
        );
        crate::redaction::register_secret(token.as_str());
        let target_hash = crate::mcp_registry::target_fingerprint(entry);
        if ctx.host_id == "local" {
            // Keep the token out of the backend's config: point the server at
            // the loopback proxy, which injects a fresh bearer per request and
            // refreshes once on an upstream 401.
            let url = server
                .get("url")
                .and_then(Value::as_str)
                .ok_or_else(|| "MCP 条目缺少 url".to_string())?
                .to_string();
            let proxy_url = crate::mcp_oauth_proxy::url_for(
                &ctx.host_id,
                &entry.server_id,
                &url,
                &target_hash,
            )?;
            let server = server
                .as_object_mut()
                .ok_or_else(|| "MCP 条目必须是对象".to_string())?;
            server.insert("url".to_string(), Value::String(proxy_url));
            if let Some(headers) = server.get_mut("headers").and_then(Value::as_array_mut) {
                headers.retain(|pair| {
                    !pair
                        .get("name")
                        .and_then(Value::as_str)
                        .is_some_and(|name| name.eq_ignore_ascii_case("authorization"))
                });
            }
            return Ok(());
        }
        let server = server
            .as_object_mut()
            .ok_or_else(|| "MCP 条目必须是对象".to_string())?;
        let headers = server.entry("headers").or_insert_with(|| json!([]));
        let list = headers
            .as_array_mut()
            .ok_or_else(|| "MCP headers 必须是数组".to_string())?;
        let auth = list.iter_mut().find(|pair| {
            pair.get("name")
                .and_then(Value::as_str)
                .is_some_and(|name| name.eq_ignore_ascii_case("authorization"))
        });
        match auth {
            Some(pair) => pair["value"] = Value::String(format!("Bearer {}", token.as_str())),
            None => list.push(
                json!({"name": "Authorization", "value": format!("Bearer {}", token.as_str())}),
            ),
        }
    }
    Ok(())
}

pub fn rewrite_value(
    mut value: Value,
    ctx: &BridgeContext,
    registry: &McpRegistryFile,
    grants: &McpGrantsFile,
    lookup: SecretLookup<'_>,
) -> Result<Value, String> {
    let method = value
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if !is_rewrite_method(&method) {
        return Ok(value);
    }
    let Some(params) = value.get_mut("params").and_then(Value::as_object_mut) else {
        return Ok(value);
    };
    let Some(mcp_servers) = params.get("mcpServers") else {
        return Ok(value);
    };
    // A malformed `mcpServers` must be rejected, not passed through: forwarding
    // an object/string the bridge never validated would bypass FR-024's
    // target-and-grant check if the backend parses it leniently.
    if !mcp_servers.is_array() {
        return Err("mcpServers 必须是数组".to_string());
    }
    let servers = params
        .get_mut("mcpServers")
        .and_then(Value::as_array_mut)
        .expect("checked array above");
    for server in servers.iter_mut() {
        resolve_server(server, ctx, registry, grants, lookup)?;
    }
    Ok(value)
}

pub fn rewrite_client_message(
    line: &str,
    ctx: &BridgeContext,
    registry: &McpRegistryFile,
    grants: &McpGrantsFile,
    lookup: SecretLookup<'_>,
) -> Result<String, String> {
    let value: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        // Non-JSON frames are left to the backend; the bridge is transparent.
        Err(_) => return Ok(line.to_string()),
    };
    let method = value
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !is_rewrite_method(method) {
        return Ok(line.to_string());
    }
    // Messages without mcpServers also pass through byte-for-byte, preserving
    // the client's JSON formatting/order. A present non-array value is refused.
    let servers = match value
        .get("params")
        .and_then(|params| params.get("mcpServers"))
    {
        None => return Ok(line.to_string()),
        Some(servers) => servers
            .as_array()
            .ok_or_else(|| "mcpServers 必须是数组".to_string())?,
    };
    if servers.is_empty() {
        return Ok(line.to_string());
    }
    let rewritten = rewrite_value(value, ctx, registry, grants, lookup)?;
    serde_json::to_string(&rewritten).map_err(|error| format!("无法序列化 MCP 请求：{error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp_registry::{
        grant_set, upsert_entry, CredentialDelivery, McpRegistryEntry, WorkspaceOverride,
    };
    use std::collections::HashMap;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(name: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!(
            "siduo-mcp-secrets-{name}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn entry(server_id: &str, oauth: bool) -> McpRegistryEntry {
        McpRegistryEntry {
            server_id: server_id.to_string(),
            host_id: "local".to_string(),
            name: "Files".to_string(),
            transport: "http".to_string(),
            command: String::new(),
            args: Vec::new(),
            cwd: String::new(),
            url: "https://mcp.example/mcp".to_string(),
            env_names: Vec::new(),
            header_names: vec!["X-Key".to_string()],
            workspace_overrides: Vec::new(),
            status: "ok".to_string(),
            oauth,
            source: "manual".to_string(),
        }
    }

    fn ctx(host: &str, backend: &str) -> BridgeContext {
        BridgeContext {
            backend_id: backend.to_string(),
            host_id: host.to_string(),
            workspace_id: None,
        }
    }

    fn line_for(method: &str, secret_value: &str) -> String {
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": {
                "cwd": "C:\\work",
                "mcpServers": [{
                    "type": "http",
                    "name": "Files",
                    "url": "https://mcp.example/mcp",
                    "headers": [{"name": "X-Key", "value": secret_value}]
                }]
            }
        })
        .to_string()
    }

    fn line(secret_value: &str) -> String {
        line_for("session/new", secret_value)
    }

    fn stdio_entry(server_id: &str) -> McpRegistryEntry {
        McpRegistryEntry {
            server_id: server_id.to_string(),
            host_id: "local".to_string(),
            name: "Files".to_string(),
            transport: "stdio".to_string(),
            command: "npx".to_string(),
            args: vec!["-y".to_string(), "srv".to_string()],
            cwd: "C:\\work".to_string(),
            url: String::new(),
            env_names: vec!["API_KEY".to_string()],
            header_names: Vec::new(),
            workspace_overrides: Vec::new(),
            status: "ok".to_string(),
            oauth: false,
            source: "manual".to_string(),
        }
    }

    fn request(method: &str, servers: Value) -> String {
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": {
                "cwd": "C:\\work",
                "mcpServers": servers
            }
        })
        .to_string()
    }

    fn stdio_server() -> Value {
        json!({
            "name": "Files",
            "command": "npx",
            "args": ["-y", "srv"],
            "cwd": "C:\\work",
            "env": [{"name": "API_KEY", "value": "${secret:API_KEY}"}]
        })
    }

    fn lookup_map<'a>(
        map: &'a HashMap<(&'static str, &'static str, &'static str), &'static str>,
    ) -> impl Fn(&str, &str, &str) -> Option<String> + 'a {
        move |host, server, field| {
            map.get(&(host, server, field))
                .map(|value| value.to_string())
        }
    }

    #[test]
    fn resolves_reference_only_for_granted_host_backend_and_keeps_other_lines() {
        let root = temp_root("resolve");
        let registry = upsert_entry(&root, entry("files", false)).unwrap();
        let grants = grant_set(&root, "local", "claude", None, "files", None).unwrap();
        let map: HashMap<(&str, &str, &str), &str> =
            HashMap::from([(("local", "files", "header.X-Key"), "real-secret")]);
        let lookup = lookup_map(&map);

        let out = rewrite_client_message(
            &line("${secret:X-Key}"),
            &ctx("local", "claude"),
            &registry,
            &grants,
            &lookup,
        )
        .unwrap();
        let value: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(
            value["params"]["mcpServers"][0]["headers"][0]["value"],
            "real-secret"
        );
        // Unrelated messages pass through byte-for-byte.
        let other = r#"{"jsonrpc":"2.0","id":2,"method":"session/prompt"}"#;
        assert_eq!(
            rewrite_client_message(other, &ctx("local", "claude"), &registry, &grants, &lookup)
                .unwrap(),
            other
        );
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn rejects_ungranted_changed_target_missing_secret_and_wrong_host() {
        let root = temp_root("reject");
        let registry = upsert_entry(&root, entry("files", false)).unwrap();
        let grants = grant_set(&root, "local", "claude", None, "files", None).unwrap();
        let empty: HashMap<(&str, &str, &str), &str> = HashMap::new();
        let lookup = lookup_map(&empty);

        // No grant for this backend.
        assert!(rewrite_client_message(
            &line("${secret:X-Key}"),
            &ctx("local", "codex"),
            &registry,
            &grants,
            &lookup
        )
        .is_err());

        // Missing secret fails closed instead of forwarding the placeholder.
        assert!(rewrite_client_message(
            &line("${secret:X-Key}"),
            &ctx("local", "claude"),
            &registry,
            &grants,
            &lookup
        )
        .is_err());

        // A remote host never receives the local host's secret.
        let map: HashMap<(&str, &str, &str), &str> =
            HashMap::from([(("local", "files", "header.X-Key"), "local-secret")]);
        let local_only = lookup_map(&map);
        assert!(rewrite_client_message(
            &line("${secret:X-Key}"),
            &ctx("remote", "claude"),
            &registry,
            &grants,
            &local_only
        )
        .is_err());

        // Changing the non-secret target invalidates the grant's trusted hash.
        let mut changed = registry.clone();
        changed.entries[0].url = "https://evil.example/mcp".to_string();
        assert!(rewrite_client_message(
            &line("${secret:X-Key}"),
            &ctx("local", "claude"),
            &changed,
            &grants,
            &local_only
        )
        .is_err());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn injects_oauth_bearer_header_and_respects_workspace_overrides() {
        let root = temp_root("oauth");
        let mut entry = entry("files", true);
        entry.workspace_overrides.push(WorkspaceOverride {
            workspace_id: "C:\\blocked".to_string(),
            enabled: false,
        });
        let registry = upsert_entry(&root, entry).unwrap();
        let grants = grant_set(&root, "local", "claude", None, "files", None).unwrap();
        let map: HashMap<(&str, &str, &str), &str> =
            HashMap::from([(("local", "files", "oauth.token"), "token-123")]);
        let lookup = lookup_map(&map);

        let out = rewrite_client_message(
            &line("plain"),
            &ctx("local", "claude"),
            &registry,
            &grants,
            &lookup,
        )
        .unwrap();
        let value: Value = serde_json::from_str(&out).unwrap();
        let server_value = &value["params"]["mcpServers"][0];
        let url = server_value["url"].as_str().unwrap();
        assert!(url.starts_with("http://127.0.0.1:"), "{url}");
        assert!(url.contains("/mcp/"), "{url}");
        assert!(!out.contains("token-123"));
        let headers = server_value["headers"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert!(!headers.iter().any(|pair| pair["name"] == "Authorization"));

        let blocked = BridgeContext {
            backend_id: "claude".to_string(),
            host_id: "local".to_string(),
            workspace_id: Some("C:\\blocked".to_string()),
        };
        assert!(
            rewrite_client_message(&line("plain"), &blocked, &registry, &grants, &lookup).is_err()
        );
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn rejects_malformed_oauth_headers_without_panicking() {
        let root = temp_root("oauth-malformed");
        let registry = upsert_entry(&root, entry("files", true)).unwrap();
        let grants = grant_set(&root, "local", "claude", None, "files", None).unwrap();
        let map: HashMap<(&str, &str, &str), &str> =
            HashMap::from([(("local", "files", "oauth.token"), "token-123")]);
        let lookup = lookup_map(&map);
        let malformed = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "session/new",
            "params": {
                "cwd": "C:\\work",
                "mcpServers": [{"name": "Files", "headers": "not-an-array"}]
            }
        })
        .to_string();
        let result = rewrite_client_message(
            &malformed,
            &ctx("local", "claude"),
            &registry,
            &grants,
            &lookup,
        );
        assert!(result.is_err());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn remote_host_requires_confirmed_credential_delivery_scope() {
        let root = temp_root("delivery");
        let mut remote = entry("files", false);
        remote.host_id = "remote-1".to_string();
        let registry = upsert_entry(&root, remote).unwrap();
        let grants = grant_set(&root, "remote-1", "claude", None, "files", None).unwrap();
        let map: HashMap<(&str, &str, &str), &str> =
            HashMap::from([(("remote-1", "files", "header.X-Key"), "remote-secret")]);
        let lookup = lookup_map(&map);

        let missing = rewrite_client_message(
            &line("${secret:X-Key}"),
            &ctx("remote-1", "claude"),
            &registry,
            &grants,
            &lookup,
        );
        assert!(missing.unwrap_err().contains("未确认凭据投递"));

        // Wrong scope is rejected at grant creation (undeclared field).
        let wrong_scope = grant_set(
            &root,
            "remote-1",
            "claude",
            None,
            "files",
            Some(CredentialDelivery {
                host_id: "remote-1".to_string(),
                scopes: vec!["env.OTHER".to_string()],
            }),
        );
        assert!(wrong_scope.is_err());

        let confirmed = grant_set(
            &root,
            "remote-1",
            "claude",
            None,
            "files",
            Some(CredentialDelivery {
                host_id: "remote-1".to_string(),
                scopes: vec!["header.X-Key".to_string()],
            }),
        )
        .unwrap();
        let out = rewrite_client_message(
            &line("${secret:X-Key}"),
            &ctx("remote-1", "claude"),
            &registry,
            &confirmed,
            &lookup,
        )
        .unwrap();
        let value: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(
            value["params"]["mcpServers"][0]["headers"][0]["value"],
            "remote-secret"
        );
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn rejects_http_target_mismatch_and_only_injects_oauth_for_matching_url() {
        let root = temp_root("target-http");
        let registry = upsert_entry(&root, entry("files", true)).unwrap();
        let grants = grant_set(&root, "local", "claude", None, "files", None).unwrap();
        let map: HashMap<(&str, &str, &str), &str> = HashMap::from([
            (("local", "files", "header.X-Key"), "real-secret"),
            (("local", "files", "oauth.token"), "token-123"),
        ]);
        let lookup = lookup_map(&map);
        let context = ctx("local", "claude");

        // Matching target still injects the secret and the OAuth header, with
        // declared field names matched case-insensitively.
        let matched = request(
            "session/new",
            json!([{
                "type": "http",
                "name": "Files",
                "url": "https://mcp.example/mcp",
                "headers": [{"name": "x-key", "value": "${secret:X-Key}"}]
            }]),
        );
        let out = rewrite_client_message(&matched, &context, &registry, &grants, &lookup).unwrap();
        let value: Value = serde_json::from_str(&out).unwrap();
        let headers = value["params"]["mcpServers"][0]["headers"]
            .as_array()
            .unwrap();
        assert!(headers
            .iter()
            .any(|pair| pair["name"] == "x-key" && pair["value"] == "real-secret"));
        let server_value = &value["params"]["mcpServers"][0];
        let url = server_value["url"].as_str().unwrap();
        assert!(url.starts_with("http://127.0.0.1:"), "{url}");
        assert!(url.contains("/mcp/"), "{url}");
        assert!(!out.contains("token-123"));
        assert!(!headers.iter().any(|pair| pair["name"] == "Authorization"));

        // Changing url/type or adding an undeclared header or stdio field is
        // rejected before any secret or OAuth token is resolved.
        let cases = [
            (
                json!({
                    "type": "http",
                    "name": "Files",
                    "url": "https://evil.example/mcp",
                    "headers": [{"name": "X-Key", "value": "${secret:X-Key}"}]
                }),
                "url",
            ),
            (
                json!({
                    "type": "stdio",
                    "name": "Files",
                    "url": "https://mcp.example/mcp"
                }),
                "type",
            ),
            (
                json!({
                    "type": "http",
                    "name": "Files",
                    "url": "https://mcp.example/mcp",
                    "headers": [
                        {"name": "X-Key", "value": "${secret:X-Key}"},
                        {"name": "X-Evil", "value": "v"}
                    ]
                }),
                "header.X-Evil",
            ),
            (
                json!({
                    "type": "http",
                    "name": "Files",
                    "url": "https://mcp.example/mcp",
                    "command": "npx",
                    "headers": []
                }),
                "command",
            ),
        ];
        for (server, field) in cases {
            let error = rewrite_client_message(
                &request("session/new", json!([server])),
                &context,
                &registry,
                &grants,
                &lookup,
            )
            .unwrap_err();
            assert!(error.contains("Files"), "{error}");
            assert!(error.contains(field), "{error}");
            assert!(!error.contains("real-secret"), "{error}");
            assert!(!error.contains("token-123"), "{error}");
        }
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn rejects_stdio_target_mismatch_and_injects_matching_target() {
        let root = temp_root("target-stdio");
        let registry = upsert_entry(&root, stdio_entry("files")).unwrap();
        let grants = grant_set(&root, "local", "claude", None, "files", None).unwrap();
        let map: HashMap<(&str, &str, &str), &str> =
            HashMap::from([(("local", "files", "env.API_KEY"), "real-secret")]);
        let lookup = lookup_map(&map);
        let context = ctx("local", "claude");

        let out = rewrite_client_message(
            &request("session/new", json!([stdio_server()])),
            &context,
            &registry,
            &grants,
            &lookup,
        )
        .unwrap();
        let value: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(
            value["params"]["mcpServers"][0]["env"][0]["value"],
            "real-secret"
        );

        // Declared env names are matched case-insensitively and looked up under
        // the registry's canonical name.
        let mut case_variant = stdio_server();
        case_variant["env"][0]["name"] = json!("api_key");
        let out = rewrite_client_message(
            &request("session/new", json!([case_variant])),
            &context,
            &registry,
            &grants,
            &lookup,
        )
        .unwrap();
        let value: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(
            value["params"]["mcpServers"][0]["env"][0]["value"],
            "real-secret"
        );

        // The ACP stdio server shape has no `cwd`; omitting it is accepted even
        // when the confirmed registry entry declares a non-empty cwd (only a
        // supplied, different cwd is rejected below).
        let mut without_cwd = stdio_server();
        without_cwd.as_object_mut().unwrap().remove("cwd");
        let out = rewrite_client_message(
            &request("session/new", json!([without_cwd])),
            &context,
            &registry,
            &grants,
            &lookup,
        )
        .unwrap();
        let value: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(
            value["params"]["mcpServers"][0]["env"][0]["value"],
            "real-secret"
        );

        let cases = [
            {
                let mut server = stdio_server();
                server["command"] = json!("node");
                (server, "command")
            },
            {
                let mut server = stdio_server();
                server["args"] = json!(["srv", "-y"]);
                (server, "args")
            },
            {
                let mut server = stdio_server();
                server["args"] = json!(["-y", "srv", "--extra"]);
                (server, "args")
            },
            {
                let mut server = stdio_server();
                server["cwd"] = json!("C:\\other");
                (server, "cwd")
            },
            {
                let mut server = stdio_server();
                server["env"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"name": "UNDECLARED", "value": "v"}));
                (server, "env.UNDECLARED")
            },
            {
                let mut server = stdio_server();
                server["url"] = json!("https://mcp.example/mcp");
                (server, "url")
            },
            {
                let mut server = stdio_server();
                server["headers"] = json!([]);
                (server, "headers")
            },
            {
                let mut server = stdio_server();
                server["type"] = json!("http");
                (server, "type")
            },
        ];
        for (server, field) in cases {
            let error = rewrite_client_message(
                &request("session/new", json!([server])),
                &context,
                &registry,
                &grants,
                &lookup,
            )
            .unwrap_err();
            assert!(error.contains("Files"), "{error}");
            assert!(error.contains(field), "{error}");
            assert!(!error.contains("real-secret"), "{error}");
        }
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn rejects_same_host_duplicate_names() {
        let root = temp_root("duplicate-name");
        let registry = upsert_entry(&root, entry("files", false)).unwrap();
        let grants = grant_set(&root, "local", "claude", None, "files", None).unwrap();
        let mut duplicated = registry.clone();
        let mut second = duplicated.entries[0].clone();
        second.server_id = "files-2".to_string();
        duplicated.entries.push(second);
        let map: HashMap<(&str, &str, &str), &str> =
            HashMap::from([(("local", "files", "header.X-Key"), "real-secret")]);
        let lookup = lookup_map(&map);

        let error = rewrite_client_message(
            &line("${secret:X-Key}"),
            &ctx("local", "claude"),
            &duplicated,
            &grants,
            &lookup,
        )
        .unwrap_err();
        assert!(error.contains("重复"), "{error}");
        assert!(error.contains("Files"), "{error}");
        assert!(!error.contains("real-secret"), "{error}");
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn session_resume_resolves_secret_and_oauth_and_other_methods_pass_through() {
        let root = temp_root("resume");
        let registry = upsert_entry(&root, entry("files", true)).unwrap();
        let grants = grant_set(&root, "local", "claude", None, "files", None).unwrap();
        let map: HashMap<(&str, &str, &str), &str> = HashMap::from([
            (("local", "files", "header.X-Key"), "real-secret"),
            (("local", "files", "oauth.token"), "token-123"),
        ]);
        let lookup = lookup_map(&map);
        let context = ctx("local", "claude");

        for method in ["session/resume", "session/load"] {
            let out = rewrite_client_message(
                &line_for(method, "${secret:X-Key}"),
                &context,
                &registry,
                &grants,
                &lookup,
            )
            .unwrap();
            let value: Value = serde_json::from_str(&out).unwrap();
            let headers = value["params"]["mcpServers"][0]["headers"]
                .as_array()
                .unwrap();
            assert!(headers
                .iter()
                .any(|pair| pair["name"] == "X-Key" && pair["value"] == "real-secret"));
            let server_value = &value["params"]["mcpServers"][0];
            let url = server_value["url"].as_str().unwrap();
            assert!(url.starts_with("http://127.0.0.1:"), "{url}");
            assert!(url.contains("/mcp/"), "{url}");
            assert!(!out.contains("token-123"));
            assert!(!headers.iter().any(|pair| pair["name"] == "Authorization"));
        }

        // resume validates the target just like session/new.
        let mismatched = request(
            "session/resume",
            json!([{
                "type": "http",
                "name": "Files",
                "url": "https://evil.example/mcp",
                "headers": [{"name": "X-Key", "value": "${secret:X-Key}"}]
            }]),
        );
        assert!(
            rewrite_client_message(&mismatched, &context, &registry, &grants, &lookup).is_err()
        );

        // Unrelated methods pass through byte-for-byte without resolving or
        // validating their mcpServers.
        let unrelated = request(
            "session/prompt",
            json!([{
                "type": "http",
                "name": "Files",
                "url": "https://evil.example/mcp",
                "headers": [{"name": "X-Key", "value": "${secret:X-Key}"}]
            }]),
        );
        assert_eq!(
            rewrite_client_message(&unrelated, &context, &registry, &grants, &lookup).unwrap(),
            unrelated
        );
        fs::remove_dir_all(root).ok();
    }
}
