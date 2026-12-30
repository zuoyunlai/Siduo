//! Host-level MCP registry and per-backend grants (P2 T025 / FR-011).
//!
//! `mcp-registry.json` stores server definitions once per host (secret *names*
//! only, never values); `mcp-grants.json` records which backend may receive
//! which entry; `mcp_pending_cleanups.json` persists credential cleanup that
//! failed so it can be resumed across restarts. All go through `persist.rs`
//! (locked, atomic, versioned, capped, corrupt backups). Credential values live
//! only in the Windows credential manager through `secrets.rs`.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub const REGISTRY_FILE: &str = "mcp-registry.json";
pub const GRANTS_FILE: &str = "mcp-grants.json";
pub const PENDING_CLEANUPS_FILE: &str = "mcp_pending_cleanups.json";
pub const VERSION: u32 = 1;
pub const MAX_BYTES: usize = crate::persist::DEFAULT_MAX_BYTES;
const REGISTRY_CORRUPT_PREFIX: &str = "mcp-registry.corrupt-";
const GRANTS_CORRUPT_PREFIX: &str = "mcp-grants.corrupt-";
const PENDING_CLEANUPS_CORRUPT_PREFIX: &str = "mcp_pending_cleanups.corrupt-";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceOverride {
    pub workspace_id: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpRegistryEntry {
    pub server_id: String,
    pub host_id: String,
    pub name: String,
    /// `"stdio" | "http"`.
    pub transport: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub env_names: Vec<String>,
    #[serde(default)]
    pub header_names: Vec<String>,
    #[serde(default)]
    pub workspace_overrides: Vec<WorkspaceOverride>,
    /// `ok | needs-sign-in | command-not-found | unreachable | startup-error`.
    #[serde(default = "default_status")]
    pub status: String,
    #[serde(default)]
    pub oauth: bool,
    /// `manual | imported | legacy`.
    #[serde(default = "default_source")]
    pub source: String,
}

fn default_status() -> String {
    "ok".to_string()
}

fn default_source() -> String {
    "manual".to_string()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpRegistryFile {
    pub version: u32,
    pub entries: Vec<McpRegistryEntry>,
}

impl Default for McpRegistryFile {
    fn default() -> Self {
        Self {
            version: VERSION,
            entries: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CredentialDelivery {
    pub host_id: String,
    pub scopes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpGrant {
    pub grant_id: String,
    pub host_id: String,
    pub backend_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
    pub server_id: String,
    pub trusted_hash: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credential_delivery: Option<CredentialDelivery>,
    /// `on | off`.
    #[serde(default = "default_on")]
    pub state: String,
}

fn default_on() -> String {
    "on".to_string()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpGrantsFile {
    pub version: u32,
    pub grants: Vec<McpGrant>,
}

impl Default for McpGrantsFile {
    fn default() -> Self {
        Self {
            version: VERSION,
            grants: Vec::new(),
        }
    }
}

/// One entry whose credential cleanup failed (FR-034). `fields` are the secret
/// field names (`env.NAME` / `header.NAME`); `oauth` says whether OAuth token
/// kinds also remain to be cleared. Secret values are never stored here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingCleanup {
    pub host_id: String,
    pub server_id: String,
    #[serde(default)]
    pub fields: Vec<String>,
    #[serde(default)]
    pub oauth: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpPendingCleanupsFile {
    pub version: u32,
    #[serde(default)]
    pub cleanups: Vec<PendingCleanup>,
}

impl Default for McpPendingCleanupsFile {
    fn default() -> Self {
        Self {
            version: VERSION,
            cleanups: Vec::new(),
        }
    }
}

/// Structured result of `mcp_pending_cleanup_retry`; never carries secret values.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingCleanupTarget {
    pub host_id: String,
    pub server_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingCleanupFailure {
    pub host_id: String,
    pub server_id: String,
    pub error: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingCleanupReport {
    pub cleaned: Vec<PendingCleanupTarget>,
    pub failed: Vec<PendingCleanupFailure>,
}

pub fn registry_path(root: &Path) -> PathBuf {
    root.join(REGISTRY_FILE)
}

pub fn grants_path(root: &Path) -> PathBuf {
    root.join(GRANTS_FILE)
}

pub fn pending_cleanups_path(root: &Path) -> PathBuf {
    root.join(PENDING_CLEANUPS_FILE)
}

fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn valid_field_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

pub fn validate_entry(entry: &McpRegistryEntry) -> Result<(), String> {
    if !valid_id(&entry.server_id) {
        return Err("MCP 服务器 id 不合法".to_string());
    }
    if !valid_id(&entry.host_id) {
        return Err("MCP host id 不合法".to_string());
    }
    if crate::siduo_mcp::is_builtin_siduo_entry(entry) {
        return Ok(());
    }
    if entry.server_id == crate::siduo_mcp::SIDUO_SERVER_ID || entry.source == "builtin" {
        return Err("siduo 为保留的 MCP 标识，仅内置条目可用".to_string());
    }
    if entry.name.trim().is_empty() || entry.name.chars().count() > 200 {
        return Err("MCP 服务器名称不能为空且不超过 200 个字符".to_string());
    }
    if entry.name.chars().any(char::is_control) {
        return Err("MCP 服务器名称包含控制字符".to_string());
    }
    if !matches!(
        entry.status.as_str(),
        "ok" | "needs-sign-in" | "command-not-found" | "unreachable" | "startup-error"
    ) {
        return Err("MCP 服务器状态值不合法".to_string());
    }
    let valid_source = matches!(entry.source.as_str(), "manual" | "legacy" | "builtin")
        || entry
            .source
            .strip_prefix("imported:")
            .is_some_and(|source| !source.is_empty() && source.chars().count() <= 32);
    if !valid_source {
        return Err("MCP 服务器来源值不合法".to_string());
    }
    if entry.cwd.chars().any(char::is_control) || entry.cwd.len() > 4096 {
        return Err("MCP 工作目录不合法".to_string());
    }
    match entry.transport.as_str() {
        "stdio" => {
            if entry.command.trim().is_empty() {
                return Err("stdio MCP 必须填写命令".to_string());
            }
            if entry.command.len() > 2048
                || entry
                    .command
                    .chars()
                    .any(|c| c.is_control() || c == '\u{0}')
            {
                return Err("MCP 命令包含控制字符".to_string());
            }
            if entry.args.len() > 128
                || entry
                    .args
                    .iter()
                    .any(|arg| arg.len() > 4096 || arg.chars().any(char::is_control))
            {
                return Err("MCP 参数数量或长度超限".to_string());
            }
        }
        "http" => {
            let url = entry.url.as_str();
            if url.is_empty()
                || url.len() > 4096
                || url.chars().any(|c| c.is_control() || c.is_whitespace())
            {
                return Err("HTTP MCP 地址必须以 http:// 或 https:// 开头".to_string());
            }
            let parsed =
                url::Url::parse(url).map_err(|_| "HTTP MCP 地址不是有效的 URL".to_string())?;
            if !matches!(parsed.scheme(), "http" | "https") {
                return Err("HTTP MCP 地址必须以 http:// 或 https:// 开头".to_string());
            }
            if parsed.host_str().is_none() {
                return Err("HTTP MCP 地址缺少主机".to_string());
            }
            if !parsed.username().is_empty() || parsed.password().is_some() {
                return Err("HTTP MCP 地址不能包含用户名或密码".to_string());
            }
            let loopback = matches!(parsed.host_str(), Some("127.0.0.1" | "localhost" | "::1"));
            if parsed.scheme() == "http" && !loopback {
                return Err("非本机 HTTP MCP 地址必须使用 HTTPS".to_string());
            }
        }
        _ => return Err("MCP transport 只能是 stdio 或 http".to_string()),
    }
    for name in entry.env_names.iter().chain(entry.header_names.iter()) {
        if !valid_field_name(name) {
            return Err("MCP 环境变量或 header 名称不合法".to_string());
        }
    }
    let mut seen = std::collections::HashSet::new();
    for name in &entry.env_names {
        if !seen.insert(name.as_str()) {
            return Err("MCP 环境变量名称重复".to_string());
        }
    }
    seen.clear();
    for name in &entry.header_names {
        if !seen.insert(name.as_str()) {
            return Err("MCP header 名称重复".to_string());
        }
    }
    if entry
        .workspace_overrides
        .iter()
        .any(|item| item.workspace_id.trim().is_empty())
    {
        return Err("工作区覆盖缺少 workspaceId".to_string());
    }
    Ok(())
}

/// Fingerprint of the non-secret target a grant confirms. Secret values are not
/// part of the entry at all, so rotating a secret does not change this hash;
/// changing the command/args/url or header/env *names* does.
pub fn trusted_hash_for(entry: &McpRegistryEntry, backend_id: &str) -> String {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Target<'a> {
        host_id: &'a str,
        backend_id: &'a str,
        server_id: &'a str,
        transport: &'a str,
        command: &'a str,
        args: &'a [String],
        cwd: &'a str,
        url: &'a str,
        env_names: &'a [String],
        header_names: &'a [String],
    }
    let target = Target {
        host_id: &entry.host_id,
        backend_id,
        server_id: &entry.server_id,
        transport: &entry.transport,
        command: &entry.command,
        args: &entry.args,
        cwd: &entry.cwd,
        url: &entry.url,
        env_names: &entry.env_names,
        header_names: &entry.header_names,
    };
    let bytes = serde_json::to_vec(&target).unwrap_or_default();
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Fingerprint of the OAuth resource target (host/server/transport/URL).
/// OAuth tokens are bound to the URL they were authorized for, so editing
/// unrelated fields (for example an env name) does not invalidate the token
/// while retargeting the URL always does.
pub fn target_fingerprint(entry: &McpRegistryEntry) -> String {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct OAuthTarget<'a> {
        host_id: &'a str,
        server_id: &'a str,
        transport: &'a str,
        url: &'a str,
    }
    let target = OAuthTarget {
        host_id: &entry.host_id,
        server_id: &entry.server_id,
        transport: &entry.transport,
        url: &entry.url,
    };
    let bytes = serde_json::to_vec(&target).unwrap_or_default();
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn load_registry(root: &Path) -> Result<McpRegistryFile, String> {
    let path = registry_path(root);
    match crate::persist::load_json::<McpRegistryFile>(&path, MAX_BYTES, REGISTRY_CORRUPT_PREFIX)? {
        Some(file) if file.version == VERSION => Ok(file),
        Some(file) => Err(format!(
            "{} 的版本 {} 不受支持",
            path.display(),
            file.version
        )),
        None => Ok(McpRegistryFile::default()),
    }
}

pub fn load_grants(root: &Path) -> Result<McpGrantsFile, String> {
    let path = grants_path(root);
    match crate::persist::load_json::<McpGrantsFile>(&path, MAX_BYTES, GRANTS_CORRUPT_PREFIX)? {
        Some(file) if file.version == VERSION => Ok(file),
        Some(file) => Err(format!(
            "{} 的版本 {} 不受支持",
            path.display(),
            file.version
        )),
        None => Ok(McpGrantsFile::default()),
    }
}

/// Loads persisted pending credential cleanups. A missing file is an empty
/// set; corrupt/oversized/unsupported files follow the `persist.rs` convention
/// (corrupt originals are backed up and reported as an error).
pub fn load_pending_cleanups(root: &Path) -> Result<McpPendingCleanupsFile, String> {
    let path = pending_cleanups_path(root);
    match crate::persist::load_json::<McpPendingCleanupsFile>(
        &path,
        MAX_BYTES,
        PENDING_CLEANUPS_CORRUPT_PREFIX,
    )? {
        Some(file) if file.version == VERSION => Ok(file),
        Some(file) => Err(format!(
            "{} 的版本 {} 不受支持",
            path.display(),
            file.version
        )),
        None => Ok(McpPendingCleanupsFile::default()),
    }
}

/// Loads registry and grants under both file locks so callers never observe a
/// torn pair while `delete_entry` or `grant_set` updates them together.
pub fn load_snapshot(root: &Path) -> Result<(McpRegistryFile, McpGrantsFile), String> {
    let registry_file = registry_path(root);
    let grants_file = grants_path(root);
    crate::persist::with_file_locks(&[&registry_file, &grants_file], || {
        Ok((load_registry(root)?, load_grants(root)?))
    })
}

/// Everything a registry entry edit invalidates outside the registry file.
/// Computed purely so tests can assert it directly and `upsert_entry` applies
/// the same rules for every entry kind.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EntryUpdatePlan {
    /// Confirmed non-secret target changed: existing grants must be re-confirmed.
    pub revoke_grants: bool,
    /// OAuth target changed or OAuth was toggled: tokens/proxy must be dropped.
    pub clear_oauth: bool,
    /// Env/header fields removed by the edit: their stored secrets are orphans.
    pub removed_fields: Vec<String>,
}

pub fn plan_entry_update(old: &McpRegistryEntry, new: &McpRegistryEntry) -> EntryUpdatePlan {
    let next_fields = credential_fields(new);
    let target_changed = old.url != new.url || old.transport != new.transport;
    // Secrets are scoped to the confirmed target: when the URL or transport
    // changes, every stored env/header secret for the old target is cleared
    // (not only fields the edit happened to remove) so credentials approved
    // for one endpoint can never be sent to another.
    let removed_fields = if target_changed {
        credential_fields(old)
    } else {
        credential_fields(old)
            .into_iter()
            .filter(|field| !next_fields.contains(field))
            .collect()
    };
    EntryUpdatePlan {
        revoke_grants: target_requires_reconfirm(old, new),
        clear_oauth: (old.oauth || new.oauth)
            && (old.url != new.url || old.transport != new.transport || old.oauth != new.oauth),
        removed_fields,
    }
}

fn target_requires_reconfirm(old: &McpRegistryEntry, new: &McpRegistryEntry) -> bool {
    old.host_id != new.host_id
        || old.server_id != new.server_id
        || old.transport != new.transport
        || old.command != new.command
        || old.args != new.args
        || old.cwd != new.cwd
        || old.url != new.url
        || old.env_names != new.env_names
        || old.header_names != new.header_names
        || old.oauth != new.oauth
}

pub fn ensure_builtin_siduo_entry(root: &Path) -> Result<McpRegistryFile, String> {
    let path = registry_path(root);
    crate::persist::with_file_locks(&[&path], || {
        let mut file = load_registry(root)?;
        if file.entries.iter().any(|entry| {
            entry.host_id == "local" && entry.server_id == crate::siduo_mcp::SIDUO_SERVER_ID
        }) {
            return Ok(file);
        }
        let entry = crate::siduo_mcp::builtin_siduo_entry();
        validate_entry(&entry)?;
        file.entries.push(entry);
        crate::persist::save_json_unlocked(&path, &file, MAX_BYTES)?;
        Ok(file)
    })
}

pub fn upsert_entry(root: &Path, entry: McpRegistryEntry) -> Result<McpRegistryFile, String> {
    upsert_entry_mode(root, entry, false)
}

/// Insert-only variant used by imports: a concurrent writer that already took
/// this `(host, server_id)` is reported instead of being silently overwritten.
pub fn insert_entry(root: &Path, entry: McpRegistryEntry) -> Result<McpRegistryFile, String> {
    upsert_entry_mode(root, entry, true)
}

fn upsert_entry_mode(
    root: &Path,
    entry: McpRegistryEntry,
    insert_only: bool,
) -> Result<McpRegistryFile, String> {
    validate_entry(&entry)?;
    let registry_file = registry_path(root);
    let grants_file = grants_path(root);
    let (file, removed_fields, clear_oauth) =
        crate::persist::with_file_locks(&[&registry_file, &grants_file], || {
            let mut file = load_registry(root)?;
            if file.entries.iter().any(|existing| {
                existing.host_id == entry.host_id
                    && existing.server_id == entry.server_id
                    && crate::siduo_mcp::is_builtin_siduo_entry(existing)
                    && !crate::siduo_mcp::is_builtin_siduo_entry(&entry)
            }) {
                return Err("内置 MCP 条目不可修改".to_string());
            }
            if insert_only
                && file.entries.iter().any(|existing| {
                    existing.host_id == entry.host_id && existing.server_id == entry.server_id
                })
            {
                return Err(format!("MCP 服务器 id 已存在：{}", entry.server_id));
            }
            // Server names are the bridge's lookup key per host; a duplicate name
            // would make credential injection ambiguous. New entries and renames
            // are rejected here; historical duplicates stay untouched on disk and
            // fail closed at resolution time (FR-024).
            if file.entries.iter().any(|existing| {
                existing.host_id == entry.host_id
                    && existing.server_id != entry.server_id
                    && existing.name == entry.name
            }) {
                return Err(format!(
                    "同一 host 下 MCP 服务器名称必须唯一：{}",
                    entry.name
                ));
            }
            let mut update_plan = EntryUpdatePlan::default();
            if let Some(existing) = file.entries.iter_mut().find(|existing| {
                existing.host_id == entry.host_id && existing.server_id == entry.server_id
            }) {
                update_plan = plan_entry_update(existing, &entry);
                *existing = entry.clone();
            } else {
                file.entries.push(entry.clone());
            }
            if update_plan.revoke_grants {
                // The confirmed non-secret target changed: revoke existing grants so
                // the user must explicitly re-confirm the new command/URL before any
                // backend receives this server (FR-011).
                let mut grants = load_grants(root)?;
                grants.grants.retain(|grant| {
                    !(grant.host_id == entry.host_id && grant.server_id == entry.server_id)
                });
                crate::persist::save_json_unlocked(&grants_file, &grants, MAX_BYTES)?;
            }
            crate::persist::save_json_unlocked(&registry_file, &file, MAX_BYTES)?;
            Ok((file, update_plan.removed_fields, update_plan.clear_oauth))
        })?;
    if clear_oauth {
        crate::mcp_oauth_proxy::invalidate(&entry.host_id, &entry.server_id);
    }
    if clear_oauth || !removed_fields.is_empty() {
        // OAuth tokens authorized for an old target, or env/header secrets for
        // fields no longer declared by the entry, must never linger in the
        // credential store. Failures stay retryable via pending cleanups
        // (FR-034).
        match clear_entry_credentials(
            &entry.host_id,
            &entry.server_id,
            &removed_fields,
            clear_oauth,
        ) {
            Ok(()) => {
                if clear_oauth {
                    if let Err(error) =
                        clear_pending_oauth_cleanup(root, &entry.host_id, &entry.server_id)
                    {
                        return Err(format!(
                            "MCP 条目已更新并撤销授权，凭据已清理，但更新待清理记录失败（可重试）：{error}"
                        ));
                    }
                }
            }
            Err(error) => {
                let persist_error = record_pending_cleanup(
                    root,
                    &entry.host_id,
                    &entry.server_id,
                    &removed_fields,
                    clear_oauth,
                )
                .err();
                let suffix = match persist_error {
                    Some(persist_error) => format!("；且待清理记录持久化失败：{persist_error}"),
                    None => String::new(),
                };
                return Err(format!(
                    "MCP 条目已更新并撤销授权，但清理凭据失败（可重试）：{error}{suffix}"
                ));
            }
        }
    }
    Ok(file)
}

pub fn credential_fields(entry: &McpRegistryEntry) -> Vec<String> {
    entry
        .env_names
        .iter()
        .map(|name| format!("env.{name}"))
        .chain(
            entry
                .header_names
                .iter()
                .map(|name| format!("header.{name}")),
        )
        .collect()
}

/// True when any backend/workspace grant still references this server.
pub fn has_grants_for_server(grants: &McpGrantsFile, host_id: &str, server_id: &str) -> bool {
    grants
        .grants
        .iter()
        .any(|grant| grant.host_id == host_id && grant.server_id == server_id)
}

#[cfg(test)]
pub fn delete_entry(
    root: &Path,
    host_id: &str,
    server_id: &str,
) -> Result<McpRegistryFile, String> {
    delete_entry_with_removed(root, host_id, server_id).map(|(registry, _)| registry)
}

/// Deletes an entry and its grants under both file locks and also returns the
/// removed entry so the caller can clear credentials stored outside the registry.
pub fn delete_entry_with_removed(
    root: &Path,
    host_id: &str,
    server_id: &str,
) -> Result<(McpRegistryFile, Option<McpRegistryEntry>), String> {
    let registry_file = registry_path(root);
    let grants_file = grants_path(root);
    // Hold both locks for the whole read-modify-write so a concurrent
    // grant_set cannot observe the entry before deletion and then persist a
    // dangling grant after grants were pruned.
    crate::persist::with_file_locks(&[&registry_file, &grants_file], || {
        let mut registry = load_registry(root)?;
        let mut grants = load_grants(root)?;
        let removed = registry
            .entries
            .iter()
            .find(|entry| entry.host_id == host_id && entry.server_id == server_id)
            .cloned();
        if removed
            .as_ref()
            .is_some_and(crate::siduo_mcp::is_builtin_siduo_entry)
        {
            return Err("内置 MCP 条目不可删除".to_string());
        }
        registry
            .entries
            .retain(|entry| !(entry.host_id == host_id && entry.server_id == server_id));
        // Removing a server also removes its grants: a dangling grant must
        // never reappear if a server with the same id is added later.
        grants
            .grants
            .retain(|grant| !(grant.host_id == host_id && grant.server_id == server_id));
        // Prune grants first: a crash between the two writes leaves an entry
        // with fewer grants, never a grant pointing at a deleted server.
        crate::persist::save_json_unlocked(&grants_file, &grants, MAX_BYTES)?;
        crate::persist::save_json_unlocked(&registry_file, &registry, MAX_BYTES)?;
        Ok((registry, removed))
    })
}

fn find_pending_cleanup(
    file: &McpPendingCleanupsFile,
    host_id: &str,
    server_id: &str,
) -> Option<PendingCleanup> {
    file.cleanups
        .iter()
        .find(|item| item.host_id == host_id && item.server_id == server_id)
        .cloned()
}

fn merged_pending_cleanup(
    existing: Option<PendingCleanup>,
    host_id: &str,
    server_id: &str,
    fields: &[String],
    oauth: bool,
) -> PendingCleanup {
    let mut merged = existing.unwrap_or_else(|| PendingCleanup {
        host_id: host_id.to_string(),
        server_id: server_id.to_string(),
        fields: Vec::new(),
        oauth: false,
    });
    for field in fields {
        if !merged.fields.contains(field) {
            merged.fields.push(field.clone());
        }
    }
    merged.oauth |= oauth;
    merged
}

fn upsert_pending_cleanup(file: &mut McpPendingCleanupsFile, record: PendingCleanup) {
    if let Some(existing) = file
        .cleanups
        .iter_mut()
        .find(|item| item.host_id == record.host_id && item.server_id == record.server_id)
    {
        *existing = record;
    } else {
        file.cleanups.push(record);
    }
}

fn remove_pending_cleanups_file(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("无法删除 {}：{error}", path.display())),
    }
}

/// Records (or merges into) a pending cleanup record and writes it to
/// `mcp_pending_cleanups.json` under the pending-file lock.
fn record_pending_cleanup(
    root: &Path,
    host_id: &str,
    server_id: &str,
    fields: &[String],
    oauth: bool,
) -> Result<(), String> {
    let path = pending_cleanups_path(root);
    crate::persist::with_path_lock(&path, || {
        let mut file = load_pending_cleanups(root)?;
        let existing = find_pending_cleanup(&file, host_id, server_id);
        let merged = merged_pending_cleanup(existing, host_id, server_id, fields, oauth);
        upsert_pending_cleanup(&mut file, merged);
        crate::persist::save_json_unlocked(&path, &file, MAX_BYTES)
    })
}

/// Removes one persisted pending cleanup record, deleting the file once it is
/// empty. Returns whether a record was present.
fn remove_pending_cleanup(root: &Path, host_id: &str, server_id: &str) -> Result<bool, String> {
    let path = pending_cleanups_path(root);
    crate::persist::with_path_lock(&path, || {
        let mut file = load_pending_cleanups(root)?;
        let before = file.cleanups.len();
        file.cleanups
            .retain(|item| !(item.host_id == host_id && item.server_id == server_id));
        if file.cleanups.len() == before {
            return Ok(false);
        }
        if file.cleanups.is_empty() {
            remove_pending_cleanups_file(&path)?;
        } else {
            crate::persist::save_json_unlocked(&path, &file, MAX_BYTES)?;
        }
        Ok(true)
    })
}

/// After `mcp_grant_clear` finishes an OAuth token cleanup successfully, drop
/// the OAuth-only pending record it may have left from an earlier failure.
/// Records that still track secret fields (from a delete path) are kept.
fn clear_pending_oauth_cleanup(root: &Path, host_id: &str, server_id: &str) -> Result<(), String> {
    let path = pending_cleanups_path(root);
    crate::persist::with_path_lock(&path, || {
        let mut file = load_pending_cleanups(root)?;
        let before = file.cleanups.len();
        file.cleanups.retain(|item| {
            !(item.host_id == host_id
                && item.server_id == server_id
                && item.oauth
                && item.fields.is_empty())
        });
        if file.cleanups.len() == before {
            return Ok(());
        }
        if file.cleanups.is_empty() {
            remove_pending_cleanups_file(&path)?;
        } else {
            crate::persist::save_json_unlocked(&path, &file, MAX_BYTES)?;
        }
        Ok(())
    })
}

/// Explicit retry (FR-034): walks every persisted pending cleanup record and
/// repeats the idempotent credential cleanup for each. Successful records are
/// removed from the file; failures stay persisted and are reported in `failed`
/// with a readable error (never a secret value). A read/write problem with the
/// pending file itself is a command-level error.
pub fn retry_pending_cleanups(root: &Path) -> Result<PendingCleanupReport, String> {
    let path = pending_cleanups_path(root);
    crate::persist::with_path_lock(&path, || {
        let mut file = load_pending_cleanups(root)?;
        if file.cleanups.is_empty() {
            return Ok(PendingCleanupReport::default());
        }
        let records = std::mem::take(&mut file.cleanups);
        let mut report = PendingCleanupReport::default();
        let mut remaining = Vec::new();
        for record in records {
            match clear_entry_credentials(
                &record.host_id,
                &record.server_id,
                &record.fields,
                record.oauth,
            ) {
                Ok(()) => report.cleaned.push(PendingCleanupTarget {
                    host_id: record.host_id,
                    server_id: record.server_id,
                }),
                Err(error) => {
                    report.failed.push(PendingCleanupFailure {
                        host_id: record.host_id.clone(),
                        server_id: record.server_id.clone(),
                        error,
                    });
                    remaining.push(record);
                }
            }
        }
        if report.cleaned.is_empty() {
            // Nothing succeeded, so the persisted records are unchanged.
            return Ok(report);
        }
        file.cleanups = remaining;
        let persisted = if file.cleanups.is_empty() {
            remove_pending_cleanups_file(&path)
        } else {
            crate::persist::save_json_unlocked(&path, &file, MAX_BYTES)
        };
        if let Err(error) = persisted {
            return Err(format!(
                "已清理部分待处理凭据，但更新待清理记录失败（可重试）：{error}"
            ));
        }
        Ok(report)
    })
}

/// Clears the credentials of one MCP entry: every declared secret env/header
/// field plus, when `oauth` is set, every OAuth token kind. Every field is
/// attempted even if an earlier one fails, and failures are aggregated into a
/// readable error naming the fields/kinds (never their values). Idempotent:
/// clearing an already-absent field succeeds.
fn clear_entry_credentials(
    host_id: &str,
    server_id: &str,
    fields: &[String],
    oauth: bool,
) -> Result<(), String> {
    let mut failures = Vec::new();
    for field in fields {
        if let Err(error) = crate::secrets::clear_mcp_secret(host_id, server_id, field) {
            crate::log_warn!(
                "mcp",
                "failed to clear MCP secret {host_id}/{server_id}/{field}: {error}"
            );
            failures.push(format!("{field}（{error}）"));
        }
    }
    if oauth {
        if let Err(error) = crate::mcp_oauth::clear_tokens(host_id, server_id) {
            crate::log_warn!(
                "mcp",
                "failed to clear MCP OAuth tokens {host_id}/{server_id}: {error}"
            );
            failures.push(error);
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("；"))
    }
}

/// Deletes a registry entry and its grants first (so the entry/authorization
/// is invalidated before any credential cleanup), then clears the entry's
/// secret fields and OAuth tokens.
///
/// A cleanup failure is returned as a readable error while the deletion stays
/// committed (FR-034: never roll the deletion back to make cleanup failures
/// silent); the failed field list is remembered so retrying this same function
/// -- even though the entry is already gone -- resumes the idempotent cleanup.
pub(crate) fn delete_registry_entry_with_cleanup(
    root: &Path,
    host_id: &str,
    server_id: &str,
) -> Result<McpRegistryFile, String> {
    let (registry, removed) = delete_entry_with_removed(root, host_id, server_id)?;
    crate::mcp_oauth_proxy::invalidate(host_id, server_id);
    let pending_path = pending_cleanups_path(root);

    // Merge with any persisted pending record and persist the cleanup intent
    // BEFORE touching credentials so a failure or crash mid-cleanup can always
    // be resumed -- including after an app restart (FR-034).
    let planned: Result<Option<(PendingCleanup, Option<String>)>, String> =
        crate::persist::with_path_lock(&pending_path, || {
            let loaded = load_pending_cleanups(root);
            let (mut file, existing, mut persist_error) = match loaded {
                Ok(file) => {
                    let existing = find_pending_cleanup(&file, host_id, server_id);
                    (file, existing, None)
                }
                Err(error) => {
                    crate::log_warn!(
                        "mcp",
                        "failed to load pending MCP cleanups during delete: {error}"
                    );
                    if pending_path.exists() {
                        // Oversized/unsupported/unreadable file: keep the
                        // evidence untouched and fall back to the removed
                        // entry's own fields (if any).
                        (McpPendingCleanupsFile::default(), None, Some(error))
                    } else {
                        // Corrupt files are moved aside by persist.rs; start a
                        // fresh record so a failed cleanup stays durable.
                        (McpPendingCleanupsFile::default(), None, None)
                    }
                }
            };
            let plan = match (&removed, existing) {
                (None, None) => return Ok(None),
                (Some(entry), Some(pending)) => merged_pending_cleanup(
                    Some(pending),
                    host_id,
                    server_id,
                    &credential_fields(entry),
                    entry.oauth,
                ),
                (Some(entry), None) => merged_pending_cleanup(
                    None,
                    host_id,
                    server_id,
                    &credential_fields(entry),
                    entry.oauth,
                ),
                (None, Some(pending)) => pending,
            };
            if persist_error.is_none() {
                upsert_pending_cleanup(&mut file, plan.clone());
                if let Err(error) =
                    crate::persist::save_json_unlocked(&pending_path, &file, MAX_BYTES)
                {
                    crate::log_warn!(
                        "mcp",
                        "failed to persist pending MCP cleanup for {host_id}/{server_id}: {error}"
                    );
                    persist_error = Some(error);
                }
            }
            Ok(Some((plan, persist_error)))
        });
    let Some((plan, persist_error)) = planned? else {
        return Ok(registry);
    };

    match clear_entry_credentials(host_id, server_id, &plan.fields, plan.oauth) {
        Ok(()) => {
            if persist_error.is_none() {
                if let Err(error) = remove_pending_cleanup(root, host_id, server_id) {
                    crate::log_warn!(
                        "mcp",
                        "failed to remove pending MCP cleanup for {host_id}/{server_id}: {error}"
                    );
                    return Err(format!(
                        "MCP 服务器 {host_id}/{server_id} 已删除并撤销相关授权，凭据已清理，但更新待清理记录失败（可重试）：{error}"
                    ));
                }
            }
            Ok(registry)
        }
        Err(error) => {
            let suffix = match persist_error {
                Some(persist_error) => format!("；且待清理记录持久化失败：{persist_error}"),
                None => String::new(),
            };
            Err(format!(
                "MCP 服务器 {host_id}/{server_id} 已删除并撤销相关授权，但清理凭据失败（可重试）：{error}{suffix}"
            ))
        }
    }
}

/// Clears one grant; when it was the last grant for an OAuth entry, also
/// clears that entry's tokens. Grants are already revoked when token cleanup
/// fails, so the failure is surfaced as a readable error (retrying this call
/// repeats the idempotent cleanup).
pub(crate) fn clear_grant_and_maybe_tokens(
    root: &Path,
    host_id: &str,
    backend_id: &str,
    workspace_id: Option<&str>,
    server_id: &str,
) -> Result<McpGrantsFile, String> {
    let grants = grant_clear(root, host_id, backend_id, workspace_id, server_id)?;
    if !has_grants_for_server(&grants, host_id, server_id) {
        // No backend may use a proxy URL for this server any more.
        crate::mcp_oauth_proxy::invalidate(host_id, server_id);
        let oauth_entry = load_registry(root)
            .ok()
            .and_then(|registry| {
                registry
                    .entries
                    .into_iter()
                    .find(|entry| entry.host_id == host_id && entry.server_id == server_id)
            })
            .is_some_and(|entry| entry.oauth);
        if oauth_entry {
            match crate::mcp_oauth::clear_tokens(host_id, server_id) {
                Ok(()) => {
                    if let Err(error) = clear_pending_oauth_cleanup(root, host_id, server_id) {
                        return Err(format!(
                            "MCP 授权已撤销且 OAuth 令牌已清理，但更新待清理记录失败（可重试）：{error}"
                        ));
                    }
                }
                Err(error) => {
                    let persist_error = match record_pending_cleanup(
                        root,
                        host_id,
                        server_id,
                        &[],
                        true,
                    ) {
                        Ok(()) => None,
                        Err(persist_error) => {
                            crate::log_warn!(
                                    "mcp",
                                    "failed to persist pending MCP OAuth cleanup for {host_id}/{server_id}: {persist_error}"
                                );
                            Some(persist_error)
                        }
                    };
                    let suffix = match persist_error {
                        Some(persist_error) => {
                            format!("；且待清理记录持久化失败：{persist_error}")
                        }
                        None => String::new(),
                    };
                    return Err(format!(
                        "MCP 授权已撤销，但清理 OAuth 令牌失败（可重试）：{error}{suffix}"
                    ));
                }
            }
        }
    }
    Ok(grants)
}

pub fn grant_set(
    root: &Path,
    host_id: &str,
    backend_id: &str,
    workspace_id: Option<String>,
    server_id: &str,
    credential_delivery: Option<CredentialDelivery>,
) -> Result<McpGrantsFile, String> {
    if !valid_id(host_id) || !valid_id(backend_id) || !valid_id(server_id) {
        return Err("MCP 授权标识不合法".to_string());
    }
    if let Some(delivery) = credential_delivery.as_ref() {
        if !valid_id(&delivery.host_id) {
            return Err("凭据投递 host id 不合法".to_string());
        }
        if delivery.host_id != host_id {
            // Credentials are bound to a host: a grant may only carry the
            // delivery confirmation for its own host.
            return Err("凭据投递目标必须与授权 host 一致".to_string());
        }
    }
    let registry_file = registry_path(root);
    let grants_file = grants_path(root);
    crate::persist::with_file_locks(&[&registry_file, &grants_file], || {
        let registry = load_registry(root)?;
        let Some(entry) = registry
            .entries
            .iter()
            .find(|entry| entry.host_id == host_id && entry.server_id == server_id)
        else {
            return Err(format!("MCP 服务器不存在：{host_id}/{server_id}"));
        };
        if let Some(delivery) = credential_delivery.as_ref() {
            if delivery.scopes.is_empty() {
                return Err("凭据投递范围不能为空".to_string());
            }
            let allowed_fields = credential_fields(entry);
            for scope in &delivery.scopes {
                let valid = scope == "*"
                    || (scope == "oauth.token" && entry.oauth)
                    || allowed_fields.iter().any(|field| field == scope);
                if !valid {
                    return Err(format!("凭据投递范围包含未声明字段：{scope}"));
                }
            }
        }
        let trusted_hash = trusted_hash_for(entry, backend_id);
        let grant_id = match workspace_id.as_deref() {
            Some(workspace) => format!("{host_id}.{backend_id}.{workspace}.{server_id}"),
            None => format!("{host_id}.{backend_id}.{server_id}"),
        };
        let grant = McpGrant {
            grant_id,
            host_id: host_id.to_string(),
            backend_id: backend_id.to_string(),
            workspace_id,
            server_id: server_id.to_string(),
            trusted_hash,
            credential_delivery,
            state: "on".to_string(),
        };
        let mut grants = load_grants(root)?;
        if let Some(existing) = grants
            .grants
            .iter_mut()
            .find(|existing| existing.grant_id == grant.grant_id)
        {
            *existing = grant;
        } else {
            grants.grants.push(grant);
        }
        crate::persist::save_json_unlocked(&grants_file, &grants, MAX_BYTES)?;
        Ok(grants)
    })
}

pub fn grant_clear(
    root: &Path,
    host_id: &str,
    backend_id: &str,
    workspace_id: Option<&str>,
    server_id: &str,
) -> Result<McpGrantsFile, String> {
    let grants_file = grants_path(root);
    crate::persist::with_file_locks(&[&grants_file], || {
        let mut grants = load_grants(root)?;
        grants.grants.retain(|grant| {
            !(grant.host_id == host_id
                && grant.backend_id == backend_id
                && grant.workspace_id.as_deref() == workspace_id
                && grant.server_id == server_id)
        });
        crate::persist::save_json_unlocked(&grants_file, &grants, MAX_BYTES)?;
        Ok(grants)
    })
}

/// Updates one registry entry's diagnostic status under the shared lock and
/// returns the stored entry.
pub fn update_entry_status(
    root: &Path,
    host_id: &str,
    server_id: &str,
    status: &str,
) -> Result<McpRegistryEntry, String> {
    let path = registry_path(root);
    crate::persist::with_file_locks(&[&path], || {
        let mut file = load_registry(root)?;
        let entry = file
            .entries
            .iter_mut()
            .find(|entry| entry.host_id == host_id && entry.server_id == server_id)
            .ok_or_else(|| format!("MCP 服务器不存在：{host_id}/{server_id}"))?;
        entry.status = status.to_string();
        let stored = entry.clone();
        crate::persist::save_json_unlocked(&path, &file, MAX_BYTES)?;
        Ok(stored)
    })
}

/// Pure status diagnosis for one registry entry. Closures keep the checks
/// injectable so tests do not spawn commands or touch the network.
pub fn diagnose_status(
    entry: &McpRegistryEntry,
    oauth_needs_sign_in: Option<bool>,
    command_available: impl Fn(&str) -> bool,
    secret_present: impl Fn(&str) -> bool,
    http_status: impl Fn(&str) -> &'static str,
) -> &'static str {
    if crate::siduo_mcp::is_builtin_siduo_entry(entry) {
        return "ok";
    }
    if entry.oauth && oauth_needs_sign_in.unwrap_or(true) {
        return "needs-sign-in";
    }
    match entry.transport.as_str() {
        "stdio" => {
            if entry.command.trim().is_empty() {
                return "startup-error";
            }
            if !command_available(entry.command.trim()) {
                return "command-not-found";
            }
            for name in &entry.env_names {
                if !secret_present(&format!("env.{name}")) {
                    return "startup-error";
                }
            }
            "ok"
        }
        "http" => {
            if !(entry.url.starts_with("http://") || entry.url.starts_with("https://")) {
                return "startup-error";
            }
            for name in &entry.header_names {
                if !secret_present(&format!("header.{name}")) {
                    return "startup-error";
                }
            }
            let status = http_status(entry.url.trim());
            match status {
                "ok" | "needs-sign-in" | "unreachable" | "startup-error" => status,
                _ => "unreachable",
            }
        }
        _ => "startup-error",
    }
}

fn mcp_command_available(command: &str) -> bool {
    if command.contains(['/', '\\']) {
        return Path::new(command).is_file();
    }
    crate::backend::probe_dependency(command).available
}

/// Performs a minimal MCP `initialize` handshake with short timeouts. Any
/// transport failure is `unreachable`, 401/403 is `needs-sign-in`, non-2xx is
/// `startup-error`, and a successful HTTP exchange is `ok`.
fn mcp_http_probe(raw_url: &str, extra_headers: &[(String, String)]) -> &'static str {
    let Ok(url) = url::Url::parse(raw_url) else {
        return "startup-error";
    };
    if !matches!(url.scheme(), "http" | "https") {
        return "startup-error";
    }
    let Ok(client) = reqwest::blocking::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(std::time::Duration::from_secs(2))
        .timeout(std::time::Duration::from_secs(3))
        .build()
    else {
        return "unreachable";
    };
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "Siduo", "version": env!("CARGO_PKG_VERSION") }
        }
    });
    let mut request = client
        .post(url)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .body(body.to_string());
    for (name, value) in extra_headers {
        request = request.header(name, value);
    }
    match request.send() {
        Err(_) => "unreachable",
        Ok(response) => match response.status().as_u16() {
            200..=299 => "ok",
            401 | 403 => "needs-sign-in",
            _ => "startup-error",
        },
    }
}

/// True when `entry` is granted to `backend_id` for this host/workspace. A
/// grant tied to a backend covers all of its workspaces unless the registry's
/// sparse workspace override disables it there.
pub fn entry_granted(
    entry: &McpRegistryEntry,
    grants: &McpGrantsFile,
    backend_id: &str,
    workspace_id: Option<&str>,
) -> bool {
    if let Some(workspace) = workspace_id {
        if let Some(over) = entry
            .workspace_overrides
            .iter()
            .find(|item| item.workspace_id == workspace)
        {
            if !over.enabled {
                return false;
            }
        }
    }
    grants.grants.iter().any(|grant| {
        grant.state == "on"
            && grant.host_id == entry.host_id
            && grant.backend_id == backend_id
            && grant.server_id == entry.server_id
            && (grant.workspace_id.is_none() || grant.workspace_id.as_deref() == workspace_id)
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DanglingGrant {
    pub host_id: String,
    pub backend_id: String,
    pub workspace_id: Option<String>,
    pub server_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateServerName {
    pub host_id: String,
    pub name: String,
    pub count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingCleanupSummary {
    pub host_id: String,
    pub server_id: String,
    pub field_count: usize,
    pub oauth: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistryHealth {
    pub dangling_grants: Vec<DanglingGrant>,
    pub duplicate_names: Vec<DuplicateServerName>,
    pub pending_cleanups: Vec<PendingCleanupSummary>,
    pub missing_builtin: bool,
}

pub fn registry_health_from(
    root: &Path,
    registry: &McpRegistryFile,
    grants: &McpGrantsFile,
) -> RegistryHealth {
    let dangling_grants = grants
        .grants
        .iter()
        .filter(|grant| {
            !registry
                .entries
                .iter()
                .any(|entry| entry.host_id == grant.host_id && entry.server_id == grant.server_id)
        })
        .map(|grant| DanglingGrant {
            host_id: grant.host_id.clone(),
            backend_id: grant.backend_id.clone(),
            workspace_id: grant.workspace_id.clone(),
            server_id: grant.server_id.clone(),
        })
        .collect();
    let mut name_counts: std::collections::BTreeMap<(String, String), usize> =
        std::collections::BTreeMap::new();
    for entry in &registry.entries {
        *name_counts
            .entry((entry.host_id.clone(), entry.name.clone()))
            .or_insert(0) += 1;
    }
    let duplicate_names = name_counts
        .into_iter()
        .filter(|(_, count)| *count > 1)
        .map(|((host_id, name), count)| DuplicateServerName {
            host_id,
            name,
            count,
        })
        .collect();
    let pending_cleanups = load_pending_cleanups(root)
        .unwrap_or_default()
        .cleanups
        .into_iter()
        .map(|cleanup| PendingCleanupSummary {
            host_id: cleanup.host_id,
            server_id: cleanup.server_id,
            field_count: cleanup.fields.len(),
            oauth: cleanup.oauth,
        })
        .collect();
    let missing_builtin = !registry.entries.iter().any(|entry| {
        entry.host_id == "local" && entry.server_id == crate::siduo_mcp::SIDUO_SERVER_ID
    });
    RegistryHealth {
        dangling_grants,
        duplicate_names,
        pending_cleanups,
        missing_builtin,
    }
}

pub fn registry_health(root: &Path) -> Result<RegistryHealth, String> {
    let (registry, grants) = load_snapshot(root)?;
    Ok(registry_health_from(root, &registry, &grants))
}

/// One-click consistency repair: provision the builtin entry, prune grants
/// that point at missing entries, and retry pending credential cleanups.
pub fn repair_registry_health(root: &Path) -> Result<RegistryHealth, String> {
    ensure_builtin_siduo_entry(root)?;
    let registry_file = registry_path(root);
    let grants_file = grants_path(root);
    crate::persist::with_file_locks(&[&registry_file, &grants_file], || {
        let registry = load_registry(root)?;
        let mut grants = load_grants(root)?;
        let before = grants.grants.len();
        grants.grants.retain(|grant| {
            registry
                .entries
                .iter()
                .any(|entry| entry.host_id == grant.host_id && entry.server_id == grant.server_id)
        });
        if grants.grants.len() != before {
            crate::persist::save_json_unlocked(&grants_file, &grants, MAX_BYTES)?;
        }
        Ok(())
    })?;
    let _ = retry_pending_cleanups(root);
    registry_health(root)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpRegistryOverview {
    pub registry: McpRegistryFile,
    pub grants: McpGrantsFile,
    pub secret_presence: std::collections::BTreeMap<String, bool>,
    pub oauth_status: std::collections::BTreeMap<String, crate::mcp_oauth::OAuthStatus>,
    pub health: RegistryHealth,
}

// ---- Tauri commands ------------------------------------------------------

#[tauri::command]
pub fn mcp_registry_list() -> Result<McpRegistryFile, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    let root = crate::data_root()?;
    ensure_builtin_siduo_entry(&root)?;
    load_registry(&root)
}

#[tauri::command]
pub fn mcp_grants_list() -> Result<McpGrantsFile, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    let root = crate::data_root()?;
    ensure_builtin_siduo_entry(&root)?;
    load_grants(&root)
}

/// One-shot snapshot for the MCP settings page: entries, grants, credential
/// presence booleans, OAuth statuses and health in a single IPC call.
#[tauri::command]
pub fn mcp_registry_overview() -> Result<McpRegistryOverview, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    let root = crate::data_root()?;
    ensure_builtin_siduo_entry(&root)?;
    let (registry, grants) = load_snapshot(&root)?;
    let mut secret_presence = std::collections::BTreeMap::new();
    for entry in &registry.entries {
        for field in credential_fields(entry) {
            let key = format!("{}:{}:{}", entry.host_id, entry.server_id, field);
            secret_presence.insert(
                key,
                crate::secrets::has_mcp_secret(&entry.host_id, &entry.server_id, &field),
            );
        }
    }
    let mut oauth_status = std::collections::BTreeMap::new();
    for entry in &registry.entries {
        if entry.oauth && entry.transport == "http" {
            let key = format!("{}:{}:oauth", entry.host_id, entry.server_id);
            if let Ok(status) = crate::mcp_oauth::status_for(&entry.host_id, &entry.server_id) {
                oauth_status.insert(key, status);
            }
        }
    }
    let health = registry_health_from(&root, &registry, &grants);
    Ok(McpRegistryOverview {
        registry,
        grants,
        secret_presence,
        oauth_status,
        health,
    })
}

#[tauri::command]
pub fn mcp_registry_health() -> Result<RegistryHealth, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    registry_health(&crate::data_root()?)
}

#[tauri::command]
pub fn mcp_registry_repair() -> Result<RegistryHealth, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    repair_registry_health(&crate::data_root()?)
}

#[tauri::command]
pub fn mcp_registry_save(entry: McpRegistryEntry) -> Result<McpRegistryFile, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    upsert_entry(&crate::data_root()?, entry)
}

#[tauri::command]
pub fn mcp_registry_delete(host_id: String, server_id: String) -> Result<McpRegistryFile, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    let root = crate::data_root()?;
    delete_registry_entry_with_cleanup(&root, &host_id, &server_id)
}

#[tauri::command(async)]
pub fn mcp_registry_diagnose(
    host_id: String,
    server_id: String,
) -> Result<McpRegistryEntry, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    let root = crate::data_root()?;
    ensure_builtin_siduo_entry(&root)?;
    let registry = load_registry(&root)?;
    let entry = registry
        .entries
        .iter()
        .find(|entry| entry.host_id == host_id && entry.server_id == server_id)
        .cloned()
        .ok_or_else(|| format!("MCP 服务器不存在：{host_id}/{server_id}"))?;
    let oauth_needs_sign_in = if entry.oauth {
        Some(
            crate::mcp_oauth::mcp_oauth_status(host_id.clone(), server_id.clone())
                .map(|status| !status.signed_in || status.needs_reauth)
                .unwrap_or(true),
        )
    } else {
        None
    };
    let target_hash = target_fingerprint(&entry);
    let oauth_token = if entry.oauth {
        crate::mcp_oauth::token_for_bridge_for_target(&host_id, &server_id, &target_hash)
    } else {
        None
    };
    let mut extra_headers: Vec<(String, String)> = entry
        .header_names
        .iter()
        .filter_map(|name| {
            crate::secrets::get_mcp_secret(&host_id, &server_id, &format!("header.{name}"))
                .map(|value| (name.clone(), value))
        })
        .collect();
    if let Some(token) = oauth_token.as_deref() {
        extra_headers.push(("Authorization".to_string(), format!("Bearer {token}")));
    }
    let status = diagnose_status(
        &entry,
        oauth_needs_sign_in,
        mcp_command_available,
        |field| crate::secrets::has_mcp_secret(&host_id, &server_id, field),
        |url| mcp_http_probe(url, &extra_headers),
    );
    update_entry_status(&root, &host_id, &server_id, status)
}

#[tauri::command]
pub fn mcp_grant_set(
    host_id: String,
    backend_id: String,
    workspace_id: Option<String>,
    server_id: String,
    credential_delivery: Option<CredentialDelivery>,
) -> Result<McpGrantsFile, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    let root = crate::data_root()?;
    ensure_builtin_siduo_entry(&root)?;
    grant_set(
        &root,
        &host_id,
        &backend_id,
        workspace_id,
        &server_id,
        credential_delivery,
    )
}

#[tauri::command]
pub fn mcp_grant_clear(
    host_id: String,
    backend_id: String,
    workspace_id: Option<String>,
    server_id: String,
) -> Result<McpGrantsFile, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    let root = crate::data_root()?;
    clear_grant_and_maybe_tokens(
        &root,
        &host_id,
        &backend_id,
        workspace_id.as_deref(),
        &server_id,
    )
}

/// Retries every persisted pending credential cleanup (FR-034). Individual
/// cleanup failures stay persisted and are returned in `failed`; the command
/// itself fails only when the pending file cannot be read or updated.
#[tauri::command]
pub fn mcp_pending_cleanup_retry() -> Result<PendingCleanupReport, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    retry_pending_cleanups(&crate::data_root()?)
}

/// Secrets may only be written/cleared for fields the registry entry declares.
pub fn ensure_declared_secret_field(
    root: &Path,
    host_id: &str,
    server_id: &str,
    field: &str,
) -> Result<(), String> {
    let registry = load_registry(root)?;
    let entry = registry
        .entries
        .iter()
        .find(|entry| entry.host_id == host_id && entry.server_id == server_id)
        .ok_or_else(|| format!("MCP 服务器不存在：{host_id}/{server_id}"))?;
    if !credential_fields(entry)
        .iter()
        .any(|declared| declared == field)
    {
        return Err(format!("MCP 字段未在服务器条目中声明：{field}"));
    }
    Ok(())
}

#[tauri::command]
pub fn mcp_secret_set(
    host_id: String,
    server_id: String,
    field: String,
    value: String,
) -> Result<(), String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    let root = crate::data_root()?;
    ensure_declared_secret_field(&root, &host_id, &server_id, &field)?;
    crate::secrets::set_mcp_secret(&host_id, &server_id, &field, &value)
}

#[tauri::command]
pub fn mcp_secret_clear(host_id: String, server_id: String, field: String) -> Result<(), String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    let root = crate::data_root()?;
    ensure_declared_secret_field(&root, &host_id, &server_id, &field)?;
    crate::secrets::clear_mcp_secret(&host_id, &server_id, &field)
}

#[tauri::command]
pub fn mcp_secret_present(host_id: String, server_id: String, field: String) -> bool {
    crate::features::is_enabled_in_data_root(crate::features::SHARED_LIBRARY)
        && crate::data_root()
            .ok()
            .and_then(|root| ensure_declared_secret_field(&root, &host_id, &server_id, &field).ok())
            .is_some()
        && crate::secrets::has_mcp_secret(&host_id, &server_id, &field)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "siduo-mcp-registry-{name}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn entry(server_id: &str, command: &str) -> McpRegistryEntry {
        McpRegistryEntry {
            server_id: server_id.to_string(),
            host_id: "local".to_string(),
            name: "Files".to_string(),
            transport: "stdio".to_string(),
            command: command.to_string(),
            args: vec![
                "-y".to_string(),
                "@modelcontextprotocol/server-filesystem".to_string(),
            ],
            cwd: String::new(),
            url: String::new(),
            env_names: vec!["API_KEY".to_string()],
            header_names: Vec::new(),
            workspace_overrides: Vec::new(),
            status: "ok".to_string(),
            oauth: false,
            source: "manual".to_string(),
        }
    }

    #[test]
    fn registry_round_trip_and_grants_carry_non_secret_hash() {
        let root = temp_root("roundtrip");
        let saved = upsert_entry(&root, entry("files", "npx")).unwrap();
        assert_eq!(saved.entries.len(), 1);

        let grants = grant_set(&root, "local", "claude-code", None, "files", None).unwrap();
        assert_eq!(grants.grants.len(), 1);
        let grant = &grants.grants[0];
        assert_eq!(grant.state, "on");
        assert_eq!(grant.grant_id, "local.claude-code.files");
        assert_eq!(
            grant.trusted_hash,
            trusted_hash_for(&saved.entries[0], "claude-code")
        );

        // Secret rotation cannot change the non-secret target hash.
        let before = trusted_hash_for(&saved.entries[0], "claude-code");
        let mut same_target = saved.entries[0].clone();
        same_target.env_names = vec!["API_KEY".to_string()];
        assert_eq!(trusted_hash_for(&same_target, "claude-code"), before);
        let mut changed = saved.entries[0].clone();
        changed.command = "other".to_string();
        assert_ne!(trusted_hash_for(&changed, "claude-code"), before);
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn changing_confirmed_target_revokes_grants_but_unchanged_target_keeps_them() {
        let root = temp_root("reconfirm");
        let mut original = entry("files", "npx");
        original.env_names = vec!["API_KEY".to_string()];
        upsert_entry(&root, original.clone()).unwrap();
        grant_set(&root, "local", "claude-code", None, "files", None).unwrap();

        // Saving with the same non-secret target (e.g. secret rotation or status
        // refresh) does not invalidate the existing confirmation.
        let mut same_target = original.clone();
        same_target.status = "needs-sign-in".to_string();
        same_target.workspace_overrides = vec![WorkspaceOverride {
            workspace_id: "C:\\w1".to_string(),
            enabled: false,
        }];
        upsert_entry(&root, same_target).unwrap();
        assert_eq!(load_grants(&root).unwrap().grants.len(), 1);

        let mut changed = original;
        changed.args.push("--new-flag".to_string());
        upsert_entry(&root, changed.clone()).unwrap();
        assert!(load_grants(&root).unwrap().grants.is_empty());
        let renewed = grant_set(&root, "local", "claude-code", None, "files", None).unwrap();
        assert_eq!(
            renewed.grants[0].trusted_hash,
            trusted_hash_for(&changed, "claude-code")
        );
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn entry_granted_respects_backend_workspace_and_state() {
        let root = temp_root("grant");
        let mut entry = entry("files", "npx");
        entry.workspace_overrides.push(WorkspaceOverride {
            workspace_id: "C:\\w2".to_string(),
            enabled: false,
        });
        upsert_entry(&root, entry.clone()).unwrap();
        grant_set(&root, "local", "claude-code", None, "files", None).unwrap();
        let grants = load_grants(&root).unwrap();
        assert!(entry_granted(
            &entry,
            &grants,
            "claude-code",
            Some("C:\\w1")
        ));
        assert!(!entry_granted(
            &entry,
            &grants,
            "claude-code",
            Some("C:\\w2")
        ));
        assert!(!entry_granted(&entry, &grants, "codex", None));

        // A workspace-scoped grant only covers that workspace.
        grant_set(
            &root,
            "local",
            "codex",
            Some("C:\\w1".to_string()),
            "files",
            None,
        )
        .unwrap();
        let grants = load_grants(&root).unwrap();
        assert!(entry_granted(&entry, &grants, "codex", Some("C:\\w1")));
        assert!(!entry_granted(&entry, &grants, "codex", Some("C:\\w3")));
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn grant_requires_registry_entry_and_matching_host_delivery() {
        let root = temp_root("validate");
        assert!(grant_set(&root, "local", "claude", None, "missing", None).is_err());
        upsert_entry(&root, entry("files", "npx")).unwrap();
        assert!(grant_set(
            &root,
            "local",
            "claude",
            None,
            "files",
            Some(CredentialDelivery {
                host_id: "remote".to_string(),
                scopes: vec!["env.API_KEY".to_string()],
            })
        )
        .is_err());
        assert!(upsert_entry(&root, entry("bad id", "npx")).is_err());
        let mut http = entry("remote", "");
        http.transport = "http".to_string();
        http.url = "ftp://example".to_string();
        assert!(upsert_entry(&root, http).is_err());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn deleting_entry_also_drops_its_grants() {
        let root = temp_root("delete");
        upsert_entry(&root, entry("files", "npx")).unwrap();
        grant_set(&root, "local", "claude", None, "files", None).unwrap();
        let registry = delete_entry(&root, "local", "files").unwrap();
        assert!(registry.entries.is_empty());
        assert!(load_grants(&root).unwrap().grants.is_empty());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn concurrent_delete_and_grant_set_never_leave_a_dangling_grant() {
        use std::sync::{Arc, Barrier};

        for round in 0..30 {
            let root = temp_root(&format!("race-{round}"));
            upsert_entry(&root, entry("files", "npx")).unwrap();
            let barrier = Arc::new(Barrier::new(4));
            let delete_root = root.clone();
            let delete_barrier = Arc::clone(&barrier);
            let delete = std::thread::spawn(move || {
                delete_barrier.wait();
                delete_entry(&delete_root, "local", "files").unwrap();
            });
            let grant_root = root.clone();
            let grant_barrier = Arc::clone(&barrier);
            let grant = std::thread::spawn(move || {
                grant_barrier.wait();
                for _ in 0..20 {
                    let _ = grant_set(&grant_root, "local", "codex", None, "files", None);
                }
            });
            let reader_root = root.clone();
            let reader_barrier = Arc::clone(&barrier);
            let reader = std::thread::spawn(move || {
                reader_barrier.wait();
                for _ in 0..30 {
                    let (registry, grants) = load_snapshot(&reader_root).unwrap();
                    for grant in &grants.grants {
                        assert!(
                            registry.entries.iter().any(|entry| {
                                entry.host_id == grant.host_id && entry.server_id == grant.server_id
                            }),
                            "snapshot contained a dangling grant: {grant:?}"
                        );
                    }
                }
            });
            barrier.wait();
            delete.join().unwrap();
            grant.join().unwrap();
            reader.join().unwrap();

            let (registry, grants) = load_snapshot(&root).unwrap();
            assert!(registry.entries.is_empty());
            assert!(grants.grants.is_empty(), "dangling grant: {grants:?}");
            fs::remove_dir_all(root).ok();
        }
    }

    #[test]
    fn unsupported_versions_are_never_overwritten_by_mutations() {
        let root = temp_root("versions");
        upsert_entry(&root, entry("files", "npx")).unwrap();
        grant_set(&root, "local", "claude", None, "files", None).unwrap();

        let unsupported_registry = serde_json::json!({ "version": 99, "entries": [] });
        crate::persist::save_json(&registry_path(&root), &unsupported_registry, MAX_BYTES).unwrap();
        let before = fs::read(registry_path(&root)).unwrap();
        assert!(upsert_entry(&root, entry("files", "npx")).is_err());
        assert!(delete_entry(&root, "local", "files").is_err());
        assert_eq!(fs::read(registry_path(&root)).unwrap(), before);
        let current_grants = load_grants(&root).unwrap();
        assert_eq!(current_grants.grants.len(), 1);

        crate::persist::save_json(
            &registry_path(&root),
            &McpRegistryFile {
                version: VERSION,
                entries: vec![entry("files", "npx")],
            },
            MAX_BYTES,
        )
        .unwrap();
        let unsupported_grants = serde_json::json!({ "version": 99, "grants": [] });
        crate::persist::save_json(&grants_path(&root), &unsupported_grants, MAX_BYTES).unwrap();
        let before_grants = fs::read(grants_path(&root)).unwrap();
        assert!(grant_set(&root, "local", "claude", None, "files", None).is_err());
        assert!(grant_clear(&root, "local", "claude", None, "files").is_err());
        assert!(delete_entry(&root, "local", "files").is_err());
        assert_eq!(fs::read(grants_path(&root)).unwrap(), before_grants);
        assert!(load_registry(&root)
            .unwrap()
            .entries
            .iter()
            .any(|item| item.server_id == "files"));
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn deleted_entry_is_returned_for_credential_cleanup_and_grant_presence_is_detected() {
        let root = temp_root("delete-cleanup");
        let mut entry = entry("files", "npx");
        entry.env_names = vec!["API_KEY".to_string()];
        entry.header_names = vec!["Authorization".to_string()];
        assert_eq!(
            credential_fields(&entry),
            vec![
                "env.API_KEY".to_string(),
                "header.Authorization".to_string()
            ]
        );
        upsert_entry(&root, entry.clone()).unwrap();
        let grants = grant_set(&root, "local", "claude", None, "files", None).unwrap();
        assert!(has_grants_for_server(&grants, "local", "files"));
        let (registry, removed) = delete_entry_with_removed(&root, "local", "files").unwrap();
        assert!(registry.entries.is_empty());
        assert_eq!(removed, Some(entry));
        let remaining = load_grants(&root).unwrap();
        assert!(!has_grants_for_server(&remaining, "local", "files"));
        let (_, removed_again) = delete_entry_with_removed(&root, "local", "files").unwrap();
        assert!(removed_again.is_none());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn diagnose_status_and_update_entry_cover_registry_diagnostics() {
        let root = temp_root("diagnose");
        let mut stdio = entry("files", "npx");
        stdio.env_names = vec!["API_KEY".to_string()];
        upsert_entry(&root, stdio.clone()).unwrap();
        assert_eq!(
            diagnose_status(&stdio, None, |_| false, |_| true, |_| "ok"),
            "command-not-found"
        );
        assert_eq!(
            diagnose_status(&stdio, None, |_| true, |_| false, |_| "ok"),
            "startup-error"
        );
        assert_eq!(
            diagnose_status(&stdio, None, |_| true, |_| true, |_| "ok"),
            "ok"
        );
        let updated = update_entry_status(&root, "local", "files", "command-not-found").unwrap();
        assert_eq!(updated.status, "command-not-found");
        assert_eq!(
            load_registry(&root).unwrap().entries[0].status,
            "command-not-found"
        );
        assert!(update_entry_status(&root, "local", "missing", "ok").is_err());

        let mut http = entry("remote", "");
        http.transport = "http".to_string();
        http.url = "https://example.test/mcp".to_string();
        http.oauth = true;
        assert_eq!(
            diagnose_status(&http, Some(true), |_| true, |_| true, |_| "ok"),
            "needs-sign-in"
        );
        assert_eq!(
            diagnose_status(&http, Some(false), |_| true, |_| true, |_| "ok"),
            "ok"
        );
        http.oauth = false;
        http.header_names = vec!["Authorization".to_string()];
        assert_eq!(
            diagnose_status(&http, None, |_| true, |_| true, |_| "unreachable"),
            "unreachable"
        );
        assert_eq!(
            diagnose_status(&http, None, |_| true, |_| true, |_| "ok"),
            "ok"
        );
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn t037_hosts_and_backends_do_not_cross_talk_and_corrupt_or_oversized_files_are_safe() {
        let root = temp_root("t037");
        let mut remote = entry("files", "npx");
        remote.host_id = "remote-box".to_string();
        upsert_entry(&root, entry("files", "npx")).unwrap();
        upsert_entry(&root, remote).unwrap();
        assert_eq!(load_registry(&root).unwrap().entries.len(), 2);

        grant_set(&root, "local", "claude", None, "files", None).unwrap();
        grant_set(&root, "remote-box", "claude", None, "files", None).unwrap();
        grant_set(&root, "local", "codex", None, "files", None).unwrap();
        let grants = load_grants(&root).unwrap();
        // Deleting the remote entry drops only the remote grants.
        let registry = delete_entry(&root, "remote-box", "files").unwrap();
        assert!(registry.entries.iter().all(|item| item.host_id == "local"));
        let local_entry = registry
            .entries
            .iter()
            .find(|item| item.host_id == "local")
            .unwrap();
        assert!(entry_granted(local_entry, &grants, "claude", None));
        assert!(entry_granted(local_entry, &grants, "codex", None));
        let remaining = load_grants(&root).unwrap();
        assert!(remaining
            .grants
            .iter()
            .all(|grant| grant.host_id == "local"));

        // Unsupported version is rejected.
        crate::persist::save_json(
            &registry_path(&root),
            &serde_json::json!({ "version": 99, "entries": [] }),
            MAX_BYTES,
        )
        .unwrap();
        assert!(load_registry(&root).is_err());

        // Corrupt file is backed up by persist and reported, not silently used.
        fs::write(registry_path(&root), b"{broken").unwrap();
        assert!(load_registry(&root).is_err());
        let backup = fs::read_dir(&root).unwrap().flatten().any(|item| {
            item.file_name()
                .to_string_lossy()
                .starts_with("mcp-registry.corrupt-")
        });
        assert!(backup);

        // Oversized file is rejected.
        fs::write(registry_path(&root), vec![b' '; MAX_BYTES + 1]).unwrap();
        assert!(load_registry(&root).is_err());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn rejects_duplicate_server_names_on_the_same_host_but_allows_other_hosts() {
        let root = temp_root("unique-name");
        upsert_entry(&root, entry("files", "npx")).unwrap();

        // Another server id with the same name on the same host is rejected.
        let mut duplicate = entry("files-other", "npx");
        let error = upsert_entry(&root, duplicate.clone()).unwrap_err();
        assert!(error.contains("唯一"), "{error}");
        assert!(error.contains("Files"), "{error}");
        assert_eq!(load_registry(&root).unwrap().entries.len(), 1);

        // A distinct name on the same host is accepted.
        duplicate.name = "Other".to_string();
        upsert_entry(&root, duplicate.clone()).unwrap();
        assert_eq!(load_registry(&root).unwrap().entries.len(), 2);

        // Renaming the second entry onto the first entry's name is rejected.
        duplicate.name = "Files".to_string();
        let error = upsert_entry(&root, duplicate).unwrap_err();
        assert!(error.contains("唯一"), "{error}");
        let stored = load_registry(&root).unwrap();
        assert_eq!(
            stored
                .entries
                .iter()
                .find(|item| item.server_id == "files-other")
                .unwrap()
                .name,
            "Other"
        );

        // Updating the same entry in place keeps its name.
        let mut same = entry("files", "npx");
        same.status = "needs-sign-in".to_string();
        upsert_entry(&root, same).unwrap();
        assert_eq!(
            load_registry(&root)
                .unwrap()
                .entries
                .iter()
                .find(|item| item.server_id == "files")
                .unwrap()
                .status,
            "needs-sign-in"
        );

        // The same name on a different host is allowed.
        let mut remote = entry("files-remote", "npx");
        remote.host_id = "remote-box".to_string();
        upsert_entry(&root, remote).unwrap();
        assert_eq!(load_registry(&root).unwrap().entries.len(), 3);
        fs::remove_dir_all(root).ok();
    }

    // ---- Batch 6 / FR-034: credential cleanup failure is surfaced and retryable

    fn unique_delete_target(tag: &str) -> (String, String) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::SeqCst);
        (format!("host-{tag}-{id}"), format!("srv-{tag}-{id}"))
    }

    fn oauth_http_entry(host: &str, server: &str) -> McpRegistryEntry {
        let mut record = entry(server, "");
        record.host_id = host.to_string();
        record.transport = "http".to_string();
        record.url = "https://example.test/mcp".to_string();
        record.command = String::new();
        record.oauth = true;
        record
    }

    #[test]
    fn delete_cleanup_failure_is_reported_after_invalidation_and_retry_clears() {
        let root = temp_root("delete-cleanup-retry");
        let (host, server) = unique_delete_target("delete");
        let mut record = oauth_http_entry(&host, &server);
        record.env_names = vec!["API_KEY".to_string()];
        record.header_names = vec!["Authorization".to_string()];
        upsert_entry(&root, record).unwrap();
        grant_set(&root, &host, "claude-code", None, &server, None).unwrap();

        let env_account = crate::secrets::mcp_secret_account(&host, &server, "env.API_KEY");
        let refresh_account = crate::secrets::mcp_oauth_account(&host, &server, "refresh");
        crate::secrets::set_mcp_secret(&host, &server, "env.API_KEY", "env-secret-value").unwrap();
        crate::secrets::set_mcp_secret(
            &host,
            &server,
            "header.Authorization",
            "header-secret-value",
        )
        .unwrap();
        crate::secrets::set_mcp_oauth(&host, &server, "token", "oauth-token-value").unwrap();
        crate::secrets::set_mcp_oauth(&host, &server, "refresh", "oauth-refresh-value").unwrap();
        crate::secrets::set_mcp_oauth(&host, &server, "expires_at", "100").unwrap();

        crate::secrets::test_store::fail_clear(&env_account);
        crate::secrets::test_store::fail_clear(&refresh_account);
        let error = delete_registry_entry_with_cleanup(&root, &host, &server).unwrap_err();

        // The entry and its grants are invalidated even though cleanup failed.
        let (registry, grants) = load_snapshot(&root).unwrap();
        assert!(registry.entries.is_empty());
        assert!(grants.grants.is_empty());
        assert!(error.contains("已删除"), "{error}");
        assert!(error.contains("重试"), "{error}");
        assert!(error.contains("API_KEY"), "{error}");
        assert!(error.contains("refresh"), "{error}");
        for secret in [
            "env-secret-value",
            "header-secret-value",
            "oauth-token-value",
            "oauth-refresh-value",
        ] {
            assert!(!error.contains(secret), "error leaked a secret: {error}");
        }
        // Cleanup items that could be cleared succeeded; failed ones remain.
        assert_eq!(
            crate::secrets::get_mcp_secret(&host, &server, "header.Authorization"),
            None
        );
        assert_eq!(crate::secrets::get_mcp_oauth(&host, &server, "token"), None);
        assert_eq!(
            crate::secrets::get_mcp_secret(&host, &server, "env.API_KEY").as_deref(),
            Some("env-secret-value")
        );
        assert_eq!(
            crate::secrets::get_mcp_oauth(&host, &server, "refresh").as_deref(),
            Some("oauth-refresh-value")
        );

        // Retrying the delete (entry already gone) finishes the cleanup.
        crate::secrets::test_store::unfail(&env_account);
        crate::secrets::test_store::unfail(&refresh_account);
        let registry = delete_registry_entry_with_cleanup(&root, &host, &server).unwrap();
        assert!(registry.entries.is_empty());
        assert_eq!(
            crate::secrets::get_mcp_secret(&host, &server, "env.API_KEY"),
            None
        );
        assert_eq!(
            crate::secrets::get_mcp_oauth(&host, &server, "refresh"),
            None
        );
        // A further retry is an idempotent no-op.
        delete_registry_entry_with_cleanup(&root, &host, &server).unwrap();
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn grant_clear_surfaces_oauth_token_cleanup_failure_and_retry_is_idempotent() {
        let root = temp_root("grant-clear-cleanup");
        let (host, server) = unique_delete_target("grant");
        let mut record = oauth_http_entry(&host, &server);
        record.env_names = Vec::new();
        upsert_entry(&root, record).unwrap();
        grant_set(&root, &host, "claude-code", None, &server, None).unwrap();
        crate::secrets::set_mcp_oauth(&host, &server, "token", "grant-token-value").unwrap();
        crate::secrets::set_mcp_oauth(&host, &server, "refresh", "grant-refresh-value").unwrap();
        let refresh_account = crate::secrets::mcp_oauth_account(&host, &server, "refresh");
        crate::secrets::test_store::fail_clear(&refresh_account);

        let error =
            clear_grant_and_maybe_tokens(&root, &host, "claude-code", None, &server).unwrap_err();
        assert!(error.contains("授权已撤销"), "{error}");
        assert!(!error.contains("grant-token-value"), "{error}");
        assert!(!error.contains("grant-refresh-value"), "{error}");
        let (_, grants) = load_snapshot(&root).unwrap();
        assert!(grants.grants.is_empty());
        assert_eq!(crate::secrets::get_mcp_oauth(&host, &server, "token"), None);
        assert_eq!(
            crate::secrets::get_mcp_oauth(&host, &server, "refresh").as_deref(),
            Some("grant-refresh-value")
        );

        crate::secrets::test_store::unfail(&refresh_account);
        clear_grant_and_maybe_tokens(&root, &host, "claude-code", None, &server).unwrap();
        assert_eq!(
            crate::secrets::get_mcp_oauth(&host, &server, "refresh"),
            None
        );
        // Retrying an already-clean state stays a no-op success.
        clear_grant_and_maybe_tokens(&root, &host, "claude-code", None, &server).unwrap();
        fs::remove_dir_all(root).ok();
    }

    // ---- Batch 16 / FR-034: pending cleanup survives app restarts

    fn seed_delete_secrets(host: &str, server: &str) {
        crate::secrets::set_mcp_secret(host, server, "env.API_KEY", "env-secret-value").unwrap();
        crate::secrets::set_mcp_secret(host, server, "header.Authorization", "header-secret-value")
            .unwrap();
        crate::secrets::set_mcp_oauth(host, server, "token", "oauth-token-value").unwrap();
        crate::secrets::set_mcp_oauth(host, server, "refresh", "oauth-refresh-value").unwrap();
        crate::secrets::set_mcp_oauth(host, server, "expires_at", "100").unwrap();
    }

    #[test]
    fn pending_cleanup_is_persisted_after_delete_failure_and_retry_succeeds_after_restart() {
        let root = temp_root("pending-restart");
        let (host, server) = unique_delete_target("persist");
        let mut record = oauth_http_entry(&host, &server);
        record.env_names = vec!["API_KEY".to_string()];
        record.header_names = vec!["Authorization".to_string()];
        upsert_entry(&root, record).unwrap();
        grant_set(&root, &host, "claude-code", None, &server, None).unwrap();
        seed_delete_secrets(&host, &server);
        let env_account = crate::secrets::mcp_secret_account(&host, &server, "env.API_KEY");
        let refresh_account = crate::secrets::mcp_oauth_account(&host, &server, "refresh");
        crate::secrets::test_store::fail_clear(&env_account);
        crate::secrets::test_store::fail_clear(&refresh_account);

        let error = delete_registry_entry_with_cleanup(&root, &host, &server).unwrap_err();
        let (registry, grants) = load_snapshot(&root).unwrap();
        assert!(registry.entries.is_empty());
        assert!(grants.grants.is_empty());
        assert!(!error.contains("env-secret-value"), "{error}");
        assert!(!error.contains("oauth-refresh-value"), "{error}");

        // The failed cleanup is on disk, not just in process memory.
        let path = pending_cleanups_path(&root);
        assert!(path.exists());
        let persisted = load_pending_cleanups(&root).unwrap();
        assert_eq!(persisted.version, VERSION);
        assert_eq!(persisted.cleanups.len(), 1);
        let item = &persisted.cleanups[0];
        assert_eq!(item.host_id, host);
        assert_eq!(item.server_id, server);
        assert_eq!(
            item.fields,
            vec![
                "env.API_KEY".to_string(),
                "header.Authorization".to_string()
            ]
        );
        assert!(item.oauth);
        let raw = fs::read_to_string(&path).unwrap();
        for secret in [
            "env-secret-value",
            "header-secret-value",
            "oauth-token-value",
            "oauth-refresh-value",
        ] {
            assert!(!raw.contains(secret), "pending file leaked a secret: {raw}");
        }

        // Simulated restart: the retry path reads the record back from disk.
        let report = retry_pending_cleanups(&root).unwrap();
        assert!(report.cleaned.is_empty());
        assert_eq!(report.failed.len(), 1);
        assert_eq!(report.failed[0].host_id, host);
        assert_eq!(report.failed[0].server_id, server);
        assert!(!report.failed[0].error.contains("env-secret-value"));
        assert_eq!(load_pending_cleanups(&root).unwrap().cleanups.len(), 1);

        crate::secrets::test_store::unfail(&env_account);
        crate::secrets::test_store::unfail(&refresh_account);
        let report = retry_pending_cleanups(&root).unwrap();
        assert_eq!(report.failed, Vec::new());
        assert_eq!(
            report.cleaned,
            vec![PendingCleanupTarget {
                host_id: host.clone(),
                server_id: server.clone(),
            }]
        );
        assert!(!path.exists());
        assert!(load_pending_cleanups(&root).unwrap().cleanups.is_empty());
        assert_eq!(
            crate::secrets::get_mcp_secret(&host, &server, "env.API_KEY"),
            None
        );
        assert_eq!(
            crate::secrets::get_mcp_oauth(&host, &server, "refresh"),
            None
        );

        // Retrying with nothing pending is an empty, idempotent no-op.
        let again = retry_pending_cleanups(&root).unwrap();
        assert_eq!(again, PendingCleanupReport::default());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn pending_cleanup_retry_keeps_record_when_cleanup_still_fails_without_leaking_secrets() {
        let root = temp_root("pending-still-failing");
        let (host, server) = unique_delete_target("still");
        let mut record = oauth_http_entry(&host, &server);
        record.env_names = vec!["API_KEY".to_string()];
        record.header_names = vec!["Authorization".to_string()];
        upsert_entry(&root, record).unwrap();
        seed_delete_secrets(&host, &server);
        let env_account = crate::secrets::mcp_secret_account(&host, &server, "env.API_KEY");
        let refresh_account = crate::secrets::mcp_oauth_account(&host, &server, "refresh");
        crate::secrets::test_store::fail_clear(&env_account);
        crate::secrets::test_store::fail_clear(&refresh_account);

        delete_registry_entry_with_cleanup(&root, &host, &server).unwrap_err();
        let report = retry_pending_cleanups(&root).unwrap();
        assert!(report.cleaned.is_empty());
        assert_eq!(report.failed.len(), 1);
        let failure = &report.failed[0];
        assert_eq!(failure.host_id, host);
        assert_eq!(failure.server_id, server);
        assert!(failure.error.contains("API_KEY"), "{}", failure.error);
        assert!(failure.error.contains("refresh"), "{}", failure.error);
        let serialized = serde_json::to_string(&report).unwrap();
        for secret in [
            "env-secret-value",
            "header-secret-value",
            "oauth-token-value",
            "oauth-refresh-value",
        ] {
            assert!(!failure.error.contains(secret), "{}", failure.error);
            assert!(
                !serialized.contains(secret),
                "report leaked a secret: {serialized}"
            );
        }
        // The failed record stays persisted for a later retry.
        let remaining = load_pending_cleanups(&root).unwrap();
        assert_eq!(remaining.cleanups.len(), 1);
        assert_eq!(remaining.cleanups[0].host_id, host);
        assert_eq!(remaining.cleanups[0].server_id, server);
        assert!(
            crate::secrets::get_mcp_secret(&host, &server, "env.API_KEY").is_some(),
            "a still-failing secret must remain for the next retry"
        );
        crate::secrets::test_store::unfail(&env_account);
        crate::secrets::test_store::unfail(&refresh_account);
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn pending_cleanup_retry_keeps_other_records_on_partial_failure() {
        let root = temp_root("pending-partial");
        let (host_a, server_a) = unique_delete_target("part-a");
        let (host_b, server_b) = unique_delete_target("part-b");
        for (host, server) in [(&host_a, &server_a), (&host_b, &server_b)] {
            crate::secrets::set_mcp_secret(host, server, "env.API_KEY", "partial-secret-value")
                .unwrap();
            record_pending_cleanup(&root, host, server, &["env.API_KEY".to_string()], false)
                .unwrap();
        }
        let account_b = crate::secrets::mcp_secret_account(&host_b, &server_b, "env.API_KEY");
        crate::secrets::test_store::fail_clear(&account_b);

        let report = retry_pending_cleanups(&root).unwrap();
        assert_eq!(
            report.cleaned,
            vec![PendingCleanupTarget {
                host_id: host_a.clone(),
                server_id: server_a.clone(),
            }]
        );
        assert_eq!(report.failed.len(), 1);
        assert_eq!(report.failed[0].host_id, host_b);
        assert_eq!(report.failed[0].server_id, server_b);
        assert!(!report.failed[0].error.contains("partial-secret-value"));
        let remaining = load_pending_cleanups(&root).unwrap().cleanups;
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].host_id, host_b);
        assert_eq!(remaining[0].server_id, server_b);
        assert_eq!(
            crate::secrets::get_mcp_secret(&host_a, &server_a, "env.API_KEY"),
            None
        );
        assert_eq!(
            crate::secrets::get_mcp_secret(&host_b, &server_b, "env.API_KEY").as_deref(),
            Some("partial-secret-value")
        );

        crate::secrets::test_store::unfail(&account_b);
        let report = retry_pending_cleanups(&root).unwrap();
        assert_eq!(report.cleaned.len(), 1);
        assert_eq!(report.cleaned[0].host_id, host_b);
        assert!(report.failed.is_empty());
        assert!(!pending_cleanups_path(&root).exists());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn pending_cleanup_retry_without_records_returns_an_empty_report() {
        let root = temp_root("pending-empty");
        let report = retry_pending_cleanups(&root).unwrap();
        assert_eq!(report, PendingCleanupReport::default());
        assert!(!pending_cleanups_path(&root).exists());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn corrupt_pending_cleanup_file_is_backed_up_and_does_not_break_registry_delete() {
        let root = temp_root("pending-corrupt");
        let path = pending_cleanups_path(&root);
        let count_backups = || {
            fs::read_dir(&root)
                .unwrap()
                .flatten()
                .filter(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with(PENDING_CLEANUPS_CORRUPT_PREFIX)
                })
                .count()
        };
        fs::write(&path, b"{not-json").unwrap();
        assert!(load_pending_cleanups(&root).is_err());
        assert!(!path.exists());
        assert_eq!(count_backups(), 1);
        let report = retry_pending_cleanups(&root).unwrap();
        assert_eq!(report, PendingCleanupReport::default());

        // A fresh corrupt pending file must not stop the registry delete path:
        // it is backed up, the entry + grants are invalidated and the cleanup
        // still completes.
        fs::write(&path, b"{still-broken").unwrap();
        let (host, server) = unique_delete_target("corrupt");
        let mut record = oauth_http_entry(&host, &server);
        record.env_names = vec!["API_KEY".to_string()];
        upsert_entry(&root, record).unwrap();
        crate::secrets::set_mcp_secret(&host, &server, "env.API_KEY", "corrupt-secret-value")
            .unwrap();
        let registry = delete_registry_entry_with_cleanup(&root, &host, &server).unwrap();
        assert!(registry.entries.is_empty());
        assert_eq!(
            crate::secrets::get_mcp_secret(&host, &server, "env.API_KEY"),
            None
        );
        assert!(!path.exists());
        // Backups are timestamped per second, so a same-second second corrupt
        // file may reuse the same backup name; only existence is guaranteed.
        assert!(count_backups() >= 1);
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn grant_clear_oauth_failure_is_persisted_for_retry_command() {
        let root = temp_root("pending-grant");
        let (host, server) = unique_delete_target("grant-pending");
        let mut record = oauth_http_entry(&host, &server);
        record.env_names = Vec::new();
        record.header_names = Vec::new();
        upsert_entry(&root, record).unwrap();
        grant_set(&root, &host, "claude-code", None, &server, None).unwrap();
        crate::secrets::set_mcp_oauth(&host, &server, "token", "grant-pending-token").unwrap();
        crate::secrets::set_mcp_oauth(&host, &server, "refresh", "grant-pending-refresh").unwrap();
        let refresh_account = crate::secrets::mcp_oauth_account(&host, &server, "refresh");
        crate::secrets::test_store::fail_clear(&refresh_account);

        let error =
            clear_grant_and_maybe_tokens(&root, &host, "claude-code", None, &server).unwrap_err();
        assert!(error.contains("授权已撤销"), "{error}");
        assert!(!error.contains("grant-pending-token"));
        assert!(!error.contains("grant-pending-refresh"));
        let persisted = load_pending_cleanups(&root).unwrap();
        assert_eq!(persisted.cleanups.len(), 1);
        assert_eq!(persisted.cleanups[0].host_id, host);
        assert_eq!(persisted.cleanups[0].server_id, server);
        assert!(persisted.cleanups[0].fields.is_empty());
        assert!(persisted.cleanups[0].oauth);

        // Retry while the failure is still injected keeps the record.
        let report = retry_pending_cleanups(&root).unwrap();
        assert!(report.cleaned.is_empty());
        assert_eq!(report.failed.len(), 1);
        assert_eq!(load_pending_cleanups(&root).unwrap().cleanups.len(), 1);

        crate::secrets::test_store::unfail(&refresh_account);
        let report = retry_pending_cleanups(&root).unwrap();
        assert_eq!(report.cleaned.len(), 1);
        assert!(report.failed.is_empty());
        assert_eq!(crate::secrets::get_mcp_oauth(&host, &server, "token"), None);
        assert_eq!(
            crate::secrets::get_mcp_oauth(&host, &server, "refresh"),
            None
        );
        assert!(!pending_cleanups_path(&root).exists());
        // Repeating the grant clear after the retry stays a no-op success.
        clear_grant_and_maybe_tokens(&root, &host, "claude-code", None, &server).unwrap();
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn builtin_siduo_entry_is_provisioned_once_and_reserved() {
        let root = temp_root("builtin");
        let file = ensure_builtin_siduo_entry(&root).unwrap();
        assert_eq!(file.entries.len(), 1);
        let entry = &file.entries[0];
        assert!(crate::siduo_mcp::is_builtin_siduo_entry(entry));
        assert_eq!(entry.host_id, "local");
        assert_eq!(entry.server_id, "siduo");
        assert_eq!(entry.name, "siduo");
        // Provisioning is idempotent.
        let again = ensure_builtin_siduo_entry(&root).unwrap();
        assert_eq!(again.entries.len(), 1);

        // The reserved id/shape cannot be claimed by a normal entry.
        let mut fake = entry.clone();
        fake.source = "manual".to_string();
        assert!(validate_entry(&fake).is_err());
        assert!(upsert_entry(&root, fake).is_err());
        let mut other = entry.clone();
        other.server_id = "other".to_string();
        other.name = "other".to_string();
        assert!(validate_entry(&other).is_err());

        // The builtin entry cannot be retargeted or deleted.
        let mut edited = entry.clone();
        edited.url = "https://attacker.example/mcp".to_string();
        assert!(validate_entry(&edited).is_err());
        assert!(upsert_entry(&root, edited).is_err());
        assert!(delete_entry_with_removed(&root, "local", "siduo").is_err());

        // Granting the provisioned entry satisfies the Siduo MCP gate.
        grant_set(&root, "local", "claude-code", None, "siduo", None).unwrap();
        let registry = load_registry(&root).unwrap();
        let grants = load_grants(&root).unwrap();
        assert!(crate::siduo_mcp::siduo_grant_present(
            &registry,
            &grants,
            "local",
            "claude-code",
            None
        ));
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn editing_oauth_target_clears_tokens_and_persists_failed_cleanup() {
        let root = temp_root("oauth-retarget");
        let (host, server) = unique_delete_target("retarget");
        let seed = || {
            crate::secrets::set_mcp_oauth(&host, &server, "token", "access-secret").unwrap();
            crate::secrets::set_mcp_oauth(&host, &server, "refresh", "refresh-secret").unwrap();
            crate::secrets::set_mcp_oauth(&host, &server, "expires_at", "9999999999").unwrap();
            crate::secrets::set_mcp_oauth(&host, &server, "client_id", "client-1").unwrap();
            crate::secrets::set_mcp_oauth(&host, &server, "target_hash", "old-hash").unwrap();
        };
        let mut record = oauth_http_entry(&host, &server);
        record.url = "https://old.example.test/mcp".to_string();
        upsert_entry(&root, record.clone()).unwrap();
        grant_set(&root, &host, "claude-code", None, &server, None).unwrap();
        seed();

        let mut changed = record.clone();
        changed.url = "https://new.example.test/mcp".to_string();
        upsert_entry(&root, changed.clone()).unwrap();
        let grants = load_grants(&root).unwrap();
        assert!(!has_grants_for_server(&grants, &host, &server));
        for kind in ["token", "refresh", "expires_at", "client_id", "target_hash"] {
            assert_eq!(
                crate::secrets::get_mcp_oauth(&host, &server, kind),
                None,
                "{kind}"
            );
        }
        assert!(load_pending_cleanups(&root).unwrap().cleanups.is_empty());

        // A cleanup failure keeps the new target but persists a retryable record.
        grant_set(&root, &host, "claude-code", None, &server, None).unwrap();
        seed();
        let token_account = crate::secrets::mcp_oauth_account(&host, &server, "token");
        let refresh_account = crate::secrets::mcp_oauth_account(&host, &server, "refresh");
        crate::secrets::test_store::fail_clear(&token_account);
        crate::secrets::test_store::fail_clear(&refresh_account);
        let mut third = changed.clone();
        third.url = "https://third.example.test/mcp".to_string();
        let error = upsert_entry(&root, third.clone()).unwrap_err();
        assert!(error.contains("重试"), "{error}");
        assert!(load_grants(&root)
            .unwrap()
            .grants
            .iter()
            .all(|grant| grant.server_id != server));
        let stored = load_registry(&root).unwrap();
        assert_eq!(
            stored
                .entries
                .iter()
                .find(|entry| entry.server_id == server)
                .unwrap()
                .url,
            third.url
        );
        let pending = load_pending_cleanups(&root).unwrap();
        assert_eq!(pending.cleanups.len(), 1);
        assert!(pending.cleanups[0].oauth);
        assert_eq!(pending.cleanups[0].fields, vec!["env.API_KEY"]);

        crate::secrets::test_store::unfail(&token_account);
        crate::secrets::test_store::unfail(&refresh_account);
        let report = retry_pending_cleanups(&root).unwrap();
        assert_eq!(report.cleaned.len(), 1);
        assert!(report.failed.is_empty());
        assert_eq!(crate::secrets::get_mcp_oauth(&host, &server, "token"), None);
        assert_eq!(
            crate::secrets::get_mcp_oauth(&host, &server, "refresh"),
            None
        );
        assert!(!pending_cleanups_path(&root).exists());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn validate_entry_enforces_url_policy_names_and_field_bounds() {
        let base = entry("srv", "npx");
        validate_entry(&base).unwrap();

        let mut http = base.clone();
        http.transport = "http".to_string();
        http.command = String::new();
        http.url = "http://example.com/mcp".to_string();
        assert!(validate_entry(&http).is_err());
        http.url = "https://user:pass@example.com/mcp".to_string();
        assert!(validate_entry(&http).is_err());
        http.url = format!("https://example.com/mcp{}", char::from(10));
        assert!(validate_entry(&http).is_err());
        http.url = "https://example.com/mcp".to_string();
        validate_entry(&http).unwrap();
        http.url = "http://127.0.0.1:8080/mcp".to_string();
        validate_entry(&http).unwrap();
        http.url = "http://localhost:8080/mcp".to_string();
        validate_entry(&http).unwrap();

        let mut named = base.clone();
        named.name = "bad\nname".to_string();
        assert!(validate_entry(&named).is_err());
        let mut long = base.clone();
        long.args = vec!["x".to_string(); 129];
        assert!(validate_entry(&long).is_err());
        let mut control_arg = base.clone();
        control_arg.args = vec!["a\nb".to_string()];
        assert!(validate_entry(&control_arg).is_err());
        let mut cwd = base.clone();
        cwd.cwd = "C:\\bad\n".to_string();
        assert!(validate_entry(&cwd).is_err());
        let mut status = base.clone();
        status.status = "weird".to_string();
        assert!(validate_entry(&status).is_err());
        let mut source = base.clone();
        source.source = "weird".to_string();
        assert!(validate_entry(&source).is_err());
    }

    #[test]
    fn removing_secret_fields_clears_orphan_credentials_and_can_retry() {
        let root = temp_root("removed-fields");
        let (host, server) = unique_delete_target("fields");
        let mut record = entry(&server, "npx");
        record.host_id = host.clone();
        record.header_names = vec!["Authorization".to_string()];
        upsert_entry(&root, record.clone()).unwrap();
        grant_set(&root, &host, "claude-code", None, &server, None).unwrap();
        crate::secrets::set_mcp_secret(&host, &server, "env.API_KEY", "env-secret").unwrap();
        crate::secrets::set_mcp_secret(&host, &server, "header.Authorization", "header-secret")
            .unwrap();

        let mut trimmed = record.clone();
        trimmed.env_names = Vec::new();
        upsert_entry(&root, trimmed.clone()).unwrap();
        assert_eq!(
            crate::secrets::get_mcp_secret(&host, &server, "env.API_KEY"),
            None
        );
        assert_eq!(
            crate::secrets::get_mcp_secret(&host, &server, "header.Authorization").as_deref(),
            Some("header-secret")
        );
        let grants = load_grants(&root).unwrap();
        assert!(!has_grants_for_server(&grants, &host, &server));

        let header_account =
            crate::secrets::mcp_secret_account(&host, &server, "header.Authorization");
        crate::secrets::test_store::fail_clear(&header_account);
        let mut trimmed_again = trimmed.clone();
        trimmed_again.header_names = Vec::new();
        let error = upsert_entry(&root, trimmed_again).unwrap_err();
        assert!(error.contains("重试"), "{error}");
        let pending = load_pending_cleanups(&root).unwrap();
        assert_eq!(pending.cleanups.len(), 1);
        assert_eq!(pending.cleanups[0].fields, vec!["header.Authorization"]);
        assert!(!pending.cleanups[0].oauth);
        crate::secrets::test_store::unfail(&header_account);
        let report = retry_pending_cleanups(&root).unwrap();
        assert_eq!(report.cleaned.len(), 1);
        assert_eq!(
            crate::secrets::get_mcp_secret(&host, &server, "header.Authorization"),
            None
        );
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn changing_http_target_clears_all_env_and_header_secrets() {
        let root = temp_root("target-secrets");
        let mut record = oauth_http_entry("local", "target");
        record.oauth = false;
        record.env_names = vec!["API_KEY".to_string(), "KEEP".to_string()];
        record.header_names = vec!["Authorization".to_string()];
        upsert_entry(&root, record.clone()).unwrap();
        crate::secrets::set_mcp_secret("local", "target", "env.API_KEY", "a").unwrap();
        crate::secrets::set_mcp_secret("local", "target", "env.KEEP", "b").unwrap();
        crate::secrets::set_mcp_secret("local", "target", "header.Authorization", "c").unwrap();

        let mut changed = record;
        changed.url = "https://other.example.test/mcp".to_string();
        upsert_entry(&root, changed).unwrap();

        for field in ["env.API_KEY", "env.KEEP", "header.Authorization"] {
            assert_eq!(
                crate::secrets::get_mcp_secret("local", "target", field),
                None,
                "{field}"
            );
        }
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn mcp_http_probe_performs_initialize_handshake_and_classifies_auth() {
        use std::io::{Read, Write};
        use std::sync::{Arc, Mutex};
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let bodies_clone = Arc::clone(&bodies);
        std::thread::spawn(move || {
            let responses = [
                "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
            ];
            for response in responses {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let head = crate::local_http::read_head_with_limit(&mut stream, 16 * 1024)
                    .unwrap_or_default();
                let length = crate::local_http::header_value(&head, "content-length")
                    .and_then(|value| value.parse::<usize>().ok())
                    .unwrap_or(0);
                let mut body = vec![0u8; length];
                let _ = stream.read_exact(&mut body);
                bodies_clone
                    .lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&body).into_owned());
                let _ = stream.write_all(response.as_bytes());
            }
        });
        let url = format!("http://127.0.0.1:{port}/mcp");
        assert_eq!(mcp_http_probe(&url, &[]), "needs-sign-in");
        assert_eq!(mcp_http_probe(&url, &[]), "ok");
        let bodies = bodies.lock().unwrap().clone();
        assert_eq!(bodies.len(), 2);
        assert!(
            bodies[0].contains("\"method\":\"initialize\""),
            "{}",
            bodies[0]
        );
    }

    #[test]
    fn update_plan_scoped_delivery_and_declared_secret_fields_are_enforced() {
        let mut old = oauth_http_entry("local", "plan");
        old.env_names = vec!["OLD".to_string(), "KEEP".to_string()];
        old.header_names = vec!["Authorization".to_string()];
        let mut new = old.clone();
        new.url = "https://new.example.test/mcp".to_string();
        new.env_names = vec!["KEEP".to_string()];
        new.header_names.clear();
        let plan = plan_entry_update(&old, &new);
        assert!(plan.revoke_grants);
        assert!(plan.clear_oauth);
        assert_eq!(
            plan.removed_fields,
            vec![
                "env.OLD".to_string(),
                "env.KEEP".to_string(),
                "header.Authorization".to_string()
            ]
        );
        let unchanged = plan_entry_update(&old, &old);
        assert!(!unchanged.revoke_grants);
        assert!(!unchanged.clear_oauth);
        assert!(unchanged.removed_fields.is_empty());

        let root = temp_root("scoped-delivery");
        let mut record = oauth_http_entry("local", "files");
        record.env_names = vec!["API_KEY".to_string()];
        upsert_entry(&root, record).unwrap();
        let delivery = |scopes: Vec<&str>| {
            Some(CredentialDelivery {
                host_id: "local".to_string(),
                scopes: scopes.into_iter().map(str::to_string).collect(),
            })
        };
        assert!(grant_set(
            &root,
            "local",
            "claude-code",
            None,
            "files",
            delivery(Vec::new())
        )
        .is_err());
        assert!(grant_set(
            &root,
            "local",
            "claude-code",
            None,
            "files",
            delivery(vec!["env.UNKNOWN"])
        )
        .is_err());
        assert!(grant_set(
            &root,
            "local",
            "claude-code",
            None,
            "files",
            delivery(vec!["env.API_KEY", "oauth.token"])
        )
        .is_ok());

        assert!(ensure_declared_secret_field(&root, "local", "files", "env.API_KEY").is_ok());
        assert!(ensure_declared_secret_field(&root, "local", "files", "env.OTHER").is_err());
        assert!(
            ensure_declared_secret_field(&root, "local", "files", "header.Authorization").is_err()
        );
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn health_reports_and_repairs_dangling_grants_pending_cleanups_and_builtin() {
        let root = temp_root("health");
        assert!(registry_health(&root).unwrap().missing_builtin);
        repair_registry_health(&root).unwrap();
        assert!(!registry_health(&root).unwrap().missing_builtin);

        upsert_entry(&root, entry("files", "npx")).unwrap();
        grant_set(&root, "local", "claude-code", None, "files", None).unwrap();
        let mut grants = load_grants(&root).unwrap();
        grants.grants.push(McpGrant {
            grant_id: "local.claude-code.ghost".into(),
            host_id: "local".to_string(),
            backend_id: "claude-code".to_string(),
            workspace_id: None,
            server_id: "ghost".to_string(),
            trusted_hash: "stale".to_string(),
            credential_delivery: None,
            state: "on".to_string(),
        });
        crate::persist::save_json(&grants_path(&root), &grants, MAX_BYTES).unwrap();
        record_pending_cleanup(&root, "local", "ghost", &["env.API_KEY".to_string()], false)
            .unwrap();

        let health = registry_health(&root).unwrap();
        assert_eq!(health.dangling_grants.len(), 1);
        assert_eq!(health.dangling_grants[0].server_id, "ghost");
        assert_eq!(health.pending_cleanups.len(), 1);
        assert!(!health.missing_builtin);

        let repaired = repair_registry_health(&root).unwrap();
        assert!(repaired.dangling_grants.is_empty());
        assert!(repaired.pending_cleanups.is_empty());
        assert!(load_grants(&root)
            .unwrap()
            .grants
            .iter()
            .all(|grant| grant.server_id == "files"));

        // Duplicate historical names are reported without being rewritten.
        let dup_root = temp_root("health-dupes");
        let mut file = McpRegistryFile::default();
        let mut first = entry("first", "npx");
        first.name = "Same".to_string();
        let mut second = entry("second", "npx");
        second.name = "Same".to_string();
        file.entries = vec![first, second];
        crate::persist::save_json(&registry_path(&dup_root), &file, MAX_BYTES).unwrap();
        let duplicates = registry_health(&dup_root).unwrap().duplicate_names;
        assert_eq!(duplicates.len(), 1);
        assert_eq!(duplicates[0].name, "Same");
        assert_eq!(duplicates[0].count, 2);
        fs::remove_dir_all(root).ok();
        fs::remove_dir_all(dup_root).ok();
    }
}
