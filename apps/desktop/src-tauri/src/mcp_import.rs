//! Read-only scan of native MCP client configs and confirmed import into the
//! host registry (P2 T028 / FR-011).
//!
//! Scanning never writes anything and never copies secret values into a
//! candidate: only env/header names and a `hasSecretValues` flag leave the
//! scanner. Import is explicit per batch (`confirm: true`), refuses untrusted
//! workspace-sourced entries, backs up the native file under
//! `<data root>/mcp-import-backups/` before writing, and supports Copy (default)
//! or Move (removes the entry from the backed-up native file).

use crate::mcp_registry::{self, McpRegistryEntry, WorkspaceOverride};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_CONFIG_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_IMPORT_CANDIDATES: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportCandidate {
    pub source: String,
    pub origin: String,
    pub server_id: String,
    pub name: String,
    pub transport: String,
    pub command: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub url: String,
    pub env_names: Vec<String>,
    pub header_names: Vec<String>,
    pub has_secret_values: bool,
    pub trusted: bool,
    /// Set when the native entry cannot be imported faithfully (legacy SSE,
    /// disabled entry, unexpanded `${env:...}` placeholder, unknown transport).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsupported: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSummary {
    pub imported: usize,
    pub backups: Vec<String>,
}

/// Tolerant scan result: candidates from every readable source plus a warning
/// for each source that could not be read/parsed, so one bad or oversized
/// config never hides the others.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportConflict {
    pub origin: String,
    pub name: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportScanReport {
    pub candidates: Vec<ImportCandidate>,
    pub warnings: Vec<String>,
    pub conflicts: Vec<ImportConflict>,
}

fn scan_conflicts(
    candidates: &[ImportCandidate],
    registry: &crate::mcp_registry::McpRegistryFile,
) -> Vec<ImportConflict> {
    let mut existing: HashSet<String> = registry
        .entries
        .iter()
        .filter(|entry| entry.host_id == "local")
        .map(|entry| entry.name.clone())
        .collect();
    let mut name_counts: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for candidate in candidates {
        *name_counts.entry(candidate.name.as_str()).or_insert(0) += 1;
    }
    let mut conflicts = Vec::new();
    for candidate in candidates {
        if candidate.unsupported.is_some() {
            continue;
        }
        let reason = if existing.contains(&candidate.name) {
            Some("同 host 已存在同名服务器".to_string())
        } else if name_counts
            .get(candidate.name.as_str())
            .copied()
            .unwrap_or(0)
            > 1
        {
            Some("扫描结果中存在同名服务器，需分开导入".to_string())
        } else {
            existing.insert(candidate.name.clone());
            None
        };
        if let Some(reason) = reason {
            conflicts.push(ImportConflict {
                origin: candidate.origin.clone(),
                name: candidate.name.clone(),
                reason,
            });
        }
    }
    conflicts
}

impl ImportScanReport {
    fn absorb(&mut self, result: Result<Vec<ImportCandidate>, String>) {
        match result {
            Ok(candidates) => self.candidates.extend(candidates),
            Err(warning) => self.warnings.push(warning),
        }
    }
}

fn sanitize_id(name: &str) -> String {
    let mut id: String = name
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    while id.starts_with('-') || id.ends_with('-') {
        if id.starts_with('-') {
            id.remove(0);
        }
        if id.ends_with('-') {
            id.pop();
        }
    }
    id.truncate(48);
    if id.is_empty() {
        "mcp".to_string()
    } else {
        id
    }
}

fn read_limited(path: &Path) -> Result<Option<String>, String> {
    let bytes = match crate::fsutil::read_capped(path, MAX_CONFIG_BYTES) {
        Ok(crate::fsutil::CappedRead::Missing) => return Ok(None),
        Ok(crate::fsutil::CappedRead::TooLarge) => {
            return Err(format!("{} 超过大小上限", path.display()))
        }
        Ok(crate::fsutil::CappedRead::Loaded(bytes)) => bytes,
        Err(error) => return Err(format!("无法读取 {}：{error}", path.display())),
    };
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| format!("{} 不是有效的 UTF-8", path.display()))
}

fn strings(value: Option<&Json>) -> Vec<String> {
    value
        .and_then(Json::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Json::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn object_keys(value: Option<&Json>) -> (Vec<String>, bool) {
    let mut names = Vec::new();
    let mut has_values = false;
    if let Some(map) = value.and_then(Json::as_object) {
        for (key, item) in map {
            names.push(key.clone());
            if item.as_str().map(|text| !text.is_empty()).unwrap_or(false) {
                has_values = true;
            }
        }
    }
    names.sort();
    (names, has_values)
}

fn unsupported_reason(
    declared: &str,
    url: &str,
    command: &str,
    args: &[String],
    disabled: bool,
) -> Option<String> {
    let declared_lower = declared.to_ascii_lowercase();
    if matches!(declared_lower.as_str(), "sse" | "websocket" | "ws") {
        return Some("旧式 SSE/WebSocket 传输暂不支持".to_string());
    }
    if !matches!(
        declared_lower.as_str(),
        "" | "http" | "stdio" | "streamable-http" | "streamable_http" | "streamablehttp"
    ) {
        return Some(format!("不支持的传输类型：{declared}"));
    }
    if disabled {
        return Some("已在原生配置中停用".to_string());
    }
    if url.contains("${env:")
        || command.contains("${env:")
        || args.iter().any(|arg| arg.contains("${env:"))
    {
        return Some("包含未展开的 ${env:...} 变量占位符".to_string());
    }
    None
}

fn candidate_from_json(
    source: &str,
    origin: &Path,
    name: &str,
    spec: &Json,
    trusted: bool,
) -> Option<ImportCandidate> {
    if !spec.is_object() || name.trim().is_empty() {
        return None;
    }
    let url = spec
        .get("url")
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string();
    let command = spec
        .get("command")
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string();
    let args = strings(spec.get("args"));
    let declared = spec
        .get("type")
        .or_else(|| spec.get("transport"))
        .and_then(Json::as_str)
        .unwrap_or("");
    let disabled = spec
        .get("disabled")
        .and_then(Json::as_bool)
        .unwrap_or(false)
        || spec.get("enabled").and_then(Json::as_bool) == Some(false);
    let transport = if declared.eq_ignore_ascii_case("http")
        || declared.eq_ignore_ascii_case("sse")
        || url.starts_with("http")
    {
        "http"
    } else {
        "stdio"
    };
    let unsupported = unsupported_reason(declared, &url, &command, &args, disabled);
    let (env_names, env_secret) = object_keys(spec.get("env"));
    let (header_names, header_secret) = object_keys(spec.get("headers"));
    Some(ImportCandidate {
        source: source.to_string(),
        origin: origin.to_string_lossy().into_owned(),
        server_id: sanitize_id(name),
        name: name.to_string(),
        transport: transport.to_string(),
        command,
        args,
        cwd: spec
            .get("cwd")
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string(),
        url,
        env_names,
        header_names,
        has_secret_values: env_secret || header_secret,
        trusted,
        unsupported,
    })
}

fn scan_json_mcp_servers(
    source: &str,
    path: &Path,
    trusted: bool,
) -> Result<Vec<ImportCandidate>, String> {
    let Some(text) = read_limited(path)? else {
        return Ok(Vec::new());
    };
    let parsed: Json =
        serde_json::from_str(&text).map_err(|_| format!("{} 不是有效的 JSON", path.display()))?;
    let servers = parsed.get("mcpServers").and_then(Json::as_object);
    let Some(servers) = servers else {
        return Ok(Vec::new());
    };
    Ok(servers
        .iter()
        .filter_map(|(name, spec)| candidate_from_json(source, path, name, spec, trusted))
        .collect())
}

fn toml_strings(value: Option<&toml::Value>) -> Vec<String> {
    value
        .and_then(toml::Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(toml::Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn toml_keys(value: Option<&toml::Value>) -> (Vec<String>, bool) {
    let mut names = Vec::new();
    let mut has_values = false;
    if let Some(table) = value.and_then(toml::Value::as_table) {
        for (key, item) in table {
            names.push(key.clone());
            if item.as_str().map(|text| !text.is_empty()).unwrap_or(false) {
                has_values = true;
            }
        }
    }
    names.sort();
    (names, has_values)
}

fn scan_codex_toml(path: &Path) -> Result<Vec<ImportCandidate>, String> {
    let Some(text) = read_limited(path)? else {
        return Ok(Vec::new());
    };
    let parsed: toml::Value =
        toml::from_str(&text).map_err(|_| format!("{} 不是有效的 TOML", path.display()))?;
    let Some(servers) = parsed.get("mcp_servers").and_then(toml::Value::as_table) else {
        return Ok(Vec::new());
    };
    Ok(servers
        .iter()
        .filter_map(|(name, spec)| {
            let table = spec.as_table()?;
            if name.trim().is_empty() {
                return None;
            }
            let url = table
                .get("url")
                .and_then(toml::Value::as_str)
                .unwrap_or("")
                .to_string();
            let command = table
                .get("command")
                .and_then(toml::Value::as_str)
                .unwrap_or("")
                .to_string();
            let args = toml_strings(table.get("args"));
            let declared = table
                .get("type")
                .and_then(toml::Value::as_str)
                .unwrap_or("");
            let disabled = table
                .get("disabled")
                .and_then(toml::Value::as_bool)
                .unwrap_or(false)
                || table.get("enabled").and_then(toml::Value::as_bool) == Some(false);
            let unsupported = unsupported_reason(declared, &url, &command, &args, disabled);
            let transport = if declared.eq_ignore_ascii_case("http")
                || declared.eq_ignore_ascii_case("sse")
                || url.starts_with("http")
            {
                "http"
            } else {
                "stdio"
            };
            let (env_names, env_secret) = toml_keys(table.get("env"));
            let (header_names, header_secret) = toml_keys(table.get("headers"));
            Some(ImportCandidate {
                source: "codex".to_string(),
                origin: path.to_string_lossy().into_owned(),
                server_id: sanitize_id(name),
                name: name.clone(),
                transport: transport.to_string(),
                command,
                args,
                cwd: table
                    .get("cwd")
                    .and_then(toml::Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                url,
                env_names,
                header_names,
                has_secret_values: env_secret || header_secret,
                trusted: true,
                unsupported,
            })
        })
        .collect())
}

/// Scans home-level native configs (`~/.claude.json`, `~/.codex/config.toml`).
/// Home configs belong to the local host and are trusted for import.
fn scan_home_configs_report(home: &Path) -> ImportScanReport {
    let mut report = ImportScanReport::default();
    report.absorb(scan_json_mcp_servers(
        "claude",
        &home.join(".claude.json"),
        true,
    ));
    report.absorb(scan_codex_toml(&home.join(".codex/config.toml")));
    report
}

fn scan_workspace_configs_report(workspace: &Path, trusted: bool) -> ImportScanReport {
    let mut report = ImportScanReport::default();
    report.absorb(scan_workspace_json_config(
        workspace,
        ".mcp.json",
        "mcp-json",
        trusted,
    ));
    report.absorb(scan_workspace_json_config(
        workspace,
        ".cursor/mcp.json",
        "cursor",
        trusted,
    ));
    report
}

#[cfg(test)]
pub fn scan_home_configs(home: &Path) -> Result<Vec<ImportCandidate>, String> {
    let report = scan_home_configs_report(home);
    if let Some(warning) = report.warnings.into_iter().next() {
        return Err(warning);
    }
    Ok(report.candidates)
}

/// Scans repository configs. Entries are marked `trusted` according to the
/// caller's workspace-trust decision and remain untrusted by default.
fn scan_workspace_json_config(
    workspace: &Path,
    relative: &str,
    source: &str,
    trusted: bool,
) -> Result<Vec<ImportCandidate>, String> {
    let Ok(workspace_canonical) = fs::canonicalize(workspace) else {
        return Ok(Vec::new());
    };
    if !workspace_canonical.is_dir() {
        return Ok(Vec::new());
    }
    let path = workspace.join(relative);
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("无法读取 {}：{error}", path.display())),
    };
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Ok(Vec::new());
    }
    let canonical =
        fs::canonicalize(&path).map_err(|error| format!("无法解析 {}：{error}", path.display()))?;
    if !canonical.starts_with(&workspace_canonical) {
        return Ok(Vec::new());
    }
    scan_json_mcp_servers(source, &canonical, trusted)
}

#[cfg(test)]
pub fn scan_workspace_configs(
    workspace: &Path,
    trusted: bool,
) -> Result<Vec<ImportCandidate>, String> {
    let report = scan_workspace_configs_report(workspace, trusted);
    if let Some(warning) = report.warnings.into_iter().next() {
        return Err(warning);
    }
    Ok(report.candidates)
}

fn unique_id(base: &str, used: &mut HashSet<String>) -> String {
    if used.insert(base.to_string()) {
        return base.to_string();
    }
    for index in 2..1000 {
        let candidate = format!("{base}-{index}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    format!("{base}-{}", used.len() + 1)
}

fn entry_from_candidate(candidate: &ImportCandidate, server_id: String) -> McpRegistryEntry {
    McpRegistryEntry {
        server_id,
        host_id: "local".to_string(),
        name: candidate.name.clone(),
        transport: candidate.transport.clone(),
        command: candidate.command.clone(),
        args: candidate.args.clone(),
        cwd: candidate.cwd.clone(),
        url: candidate.url.clone(),
        env_names: candidate.env_names.clone(),
        header_names: candidate.header_names.clone(),
        workspace_overrides: Vec::<WorkspaceOverride>::new(),
        status: if candidate.transport == "http" {
            "ok".to_string()
        } else if candidate.command.trim().is_empty() {
            "startup-error".to_string()
        } else {
            "ok".to_string()
        },
        oauth: false,
        source: format!("imported:{}", candidate.source),
    }
}

fn backup_file(root: &Path, origin: &Path) -> Result<Option<PathBuf>, String> {
    if !origin.is_file() {
        return Ok(None);
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let file_name = origin
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "config".to_string());
    let dir = root
        .join("mcp-import-backups")
        .join(format!("{stamp}-{}", crate::goose::generate_token()));
    fs::create_dir_all(&dir).map_err(|error| format!("无法创建备份目录：{error}"))?;
    let target = dir.join(file_name);
    fs::copy(origin, &target).map_err(|error| format!("无法备份 {}：{error}", origin.display()))?;
    Ok(Some(target))
}

fn remove_json_server(origin: &Path, name: &str) -> Result<(), String> {
    let Some(text) = read_limited(origin)? else {
        return Ok(());
    };
    let mut parsed: Json =
        serde_json::from_str(&text).map_err(|_| format!("{} 不是有效的 JSON", origin.display()))?;
    if let Some(servers) = parsed.get_mut("mcpServers").and_then(Json::as_object_mut) {
        servers.remove(name);
    }
    let bytes = serde_json::to_vec_pretty(&parsed).map_err(|error| error.to_string())?;
    crate::fsutil::atomic_write(origin, &bytes).map_err(|error| error.to_string())
}

fn remove_toml_server(origin: &Path, name: &str) -> Result<(), String> {
    let Some(text) = read_limited(origin)? else {
        return Ok(());
    };
    // toml_edit preserves comments, key order and formatting of the rest of
    // the user's Codex config instead of re-serializing a parsed Value.
    let mut doc = text
        .parse::<toml_edit::DocumentMut>()
        .map_err(|_| format!("{} 不是有效的 TOML", origin.display()))?;
    if let Some(servers) = doc.get_mut("mcp_servers") {
        if let Some(table) = servers.as_table_mut() {
            table.remove(name);
        } else if let Some(inline) = servers.as_inline_table_mut() {
            inline.remove(name);
        }
    }
    crate::fsutil::atomic_write(origin, doc.to_string().as_bytes())
        .map_err(|error| error.to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OriginKind {
    ClaudeJson,
    CodexToml,
    WorkspaceJson,
}

struct VerifiedOrigin {
    canonical: PathBuf,
    kind: OriginKind,
    source: &'static str,
}

fn reject_symlink(path: &Path) -> Result<(), String> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| format!("无法读取来源配置 {}：{error}", path.display()))?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(format!("来源配置 {} 不是普通文件", path.display()));
    }
    Ok(())
}

/// Independently verifies that a candidate's origin is one of the known
/// native config paths and that its workspace (if repository-sourced) is
/// trusted. The WebView-supplied `trusted` flag and path are never trusted on
/// their own.
fn verify_origin(
    home: &Path,
    origin: &str,
    source: &str,
    workspace_trusted: &dyn Fn(&Path) -> bool,
) -> Result<VerifiedOrigin, String> {
    if origin.chars().any(|c| c.is_control()) {
        return Err("导入来源路径包含控制字符".to_string());
    }
    let origin_path = PathBuf::from(origin);
    reject_symlink(&origin_path)?;
    let canonical = fs::canonicalize(&origin_path)
        .map_err(|error| format!("无法解析导入来源 {}：{error}", origin_path.display()))?;
    for (expected_rel, expected_source, kind) in [
        (".claude.json", "claude", OriginKind::ClaudeJson),
        (".codex/config.toml", "codex", OriginKind::CodexToml),
    ] {
        if source != expected_source {
            continue;
        }
        let expected = home.join(expected_rel);
        if let Ok(expected_canonical) = fs::canonicalize(&expected) {
            if expected_canonical == canonical {
                return Ok(VerifiedOrigin {
                    canonical,
                    kind,
                    source: expected_source,
                });
            }
        }
    }
    let (workspace, expected_source, kind) = match source {
        "mcp-json" => {
            let workspace = origin_path
                .parent()
                .ok_or_else(|| "导入来源缺少工作区目录".to_string())?;
            (
                workspace.to_path_buf(),
                "mcp-json",
                OriginKind::WorkspaceJson,
            )
        }
        "cursor" => {
            let cursor_dir = origin_path
                .parent()
                .ok_or_else(|| "导入来源缺少 .cursor 目录".to_string())?;
            if cursor_dir.file_name().and_then(|name| name.to_str()) != Some(".cursor") {
                return Err("Cursor 来源路径不合法".to_string());
            }
            let workspace = cursor_dir
                .parent()
                .ok_or_else(|| "导入来源缺少工作区目录".to_string())?;
            (workspace.to_path_buf(), "cursor", OriginKind::WorkspaceJson)
        }
        _ => {
            return Err(format!("未知的 MCP 导入来源：{source}"));
        }
    };
    let expected = match kind {
        OriginKind::WorkspaceJson if expected_source == "cursor" => {
            workspace.join(".cursor/mcp.json")
        }
        OriginKind::WorkspaceJson => workspace.join(".mcp.json"),
        _ => unreachable!(),
    };
    let expected_canonical =
        fs::canonicalize(&expected).map_err(|_| "导入来源与原生配置路径不一致".to_string())?;
    if expected_canonical != canonical {
        return Err("导入来源路径与原生配置路径不一致".to_string());
    }
    let workspace_canonical =
        fs::canonicalize(&workspace).map_err(|error| format!("无法解析工作区路径：{error}"))?;
    if !canonical.starts_with(&workspace_canonical) {
        return Err("导入来源不在工作区内".to_string());
    }
    if !workspace_trusted(&workspace) && !workspace_trusted(&workspace_canonical) {
        return Err("未受信任的工作区配置不能导入".to_string());
    }
    Ok(VerifiedOrigin {
        canonical,
        kind,
        source: expected_source,
    })
}

fn scan_origin(origin: &VerifiedOrigin, trusted: bool) -> Result<Vec<ImportCandidate>, String> {
    match origin.kind {
        OriginKind::ClaudeJson => scan_json_mcp_servers(origin.source, &origin.canonical, trusted),
        OriginKind::CodexToml => scan_codex_toml(&origin.canonical),
        OriginKind::WorkspaceJson => {
            scan_json_mcp_servers(origin.source, &origin.canonical, trusted)
        }
    }
}

fn candidate_matches(a: &ImportCandidate, b: &ImportCandidate) -> bool {
    a.name == b.name
        && a.transport == b.transport
        && a.command == b.command
        && a.args == b.args
        && a.cwd == b.cwd
        && a.url == b.url
        && a.env_names == b.env_names
        && a.header_names == b.header_names
        && a.has_secret_values == b.has_secret_values
        && a.unsupported == b.unsupported
}

/// Imports the confirmed candidates into the local host registry. Each
/// candidate is re-verified against the native config file on disk (origin
/// path, workspace trust, command/args/url fields) before any write, so a
/// renderer cannot forge a trusted entry or redirect Move to an arbitrary file.
/// Each distinct origin is backed up first; Move then removes only the
/// confirmed entries from the canonical native config.
pub fn import_candidates(
    root: &Path,
    home: &Path,
    candidates: &[ImportCandidate],
    mode: &str,
    confirm: bool,
    workspace_trusted: &dyn Fn(&Path) -> bool,
) -> Result<ImportSummary, String> {
    if mode != "copy" && mode != "move" {
        return Err("导入模式只能是 copy 或 move".to_string());
    }
    if !confirm {
        return Err("导入前需要逐条确认".to_string());
    }
    if candidates.len() > MAX_IMPORT_CANDIDATES {
        return Err(format!("导入候选数量超过上限（{MAX_IMPORT_CANDIDATES}）"));
    }
    let registry = mcp_registry::load_registry(root)?;
    let mut used: HashSet<String> = registry
        .entries
        .iter()
        .filter(|entry| entry.host_id == "local")
        .map(|entry| entry.server_id.clone())
        .collect();
    let mut seen: HashSet<(PathBuf, String)> = HashSet::new();
    let mut names: HashSet<String> = registry
        .entries
        .iter()
        .filter(|entry| entry.host_id == "local")
        .map(|entry| entry.name.clone())
        .collect();
    let mut planned: Vec<(VerifiedOrigin, ImportCandidate, McpRegistryEntry)> = Vec::new();
    for candidate in candidates {
        let origin = verify_origin(
            home,
            &candidate.origin,
            &candidate.source,
            workspace_trusted,
        )?;
        if !seen.insert((origin.canonical.clone(), candidate.name.clone())) {
            return Err("导入候选存在重复条目".to_string());
        }
        let authoritative = scan_origin(&origin, true)?
            .into_iter()
            .find(|item| candidate_matches(item, candidate))
            .ok_or_else(|| "来源配置已变化，请重新扫描后再导入".to_string())?;
        if let Some(reason) = authoritative.unsupported.as_deref() {
            return Err(format!(
                "导入候选不可用：{}（{reason}）",
                authoritative.name
            ));
        }
        if !names.insert(authoritative.name.clone()) {
            return Err(format!(
                "同一 host 下 MCP 服务器名称已存在或重复：{}",
                authoritative.name
            ));
        }
        let server_id = unique_id(&authoritative.server_id, &mut used);
        let entry = entry_from_candidate(&authoritative, server_id);
        mcp_registry::validate_entry(&entry)?;
        planned.push((origin, authoritative, entry));
    }

    let mut backed_up: HashSet<PathBuf> = HashSet::new();
    let mut backups = Vec::new();
    for (origin, _, _) in &planned {
        if backed_up.insert(origin.canonical.clone()) {
            if let Some(backup) = backup_file(root, &origin.canonical)? {
                backups.push(backup.to_string_lossy().into_owned());
            }
        }
    }
    let mut imported = 0;
    for (origin, authoritative, entry) in planned {
        mcp_registry::insert_entry(root, entry.clone())?;
        if mode == "move" {
            let removed = match origin.kind {
                OriginKind::CodexToml => remove_toml_server(&origin.canonical, &authoritative.name),
                OriginKind::ClaudeJson | OriginKind::WorkspaceJson => {
                    remove_json_server(&origin.canonical, &authoritative.name)
                }
            };
            if let Err(error) = removed {
                // Compensate the just-inserted entry so the registry never
                // claims a server that still lives in the native config.
                let _ =
                    mcp_registry::delete_entry_with_removed(root, &entry.host_id, &entry.server_id);
                return Err(error);
            }
        }
        imported += 1;
    }
    Ok(ImportSummary { imported, backups })
}

fn workspace_trusted(state: &crate::goose::BackendState, workspace: &str) -> bool {
    crate::workspace_trust::is_trusted(&state.home, workspace)
}

/// A workspace scan is a local-workspace read and must target the active local
/// root. Scanning only the host home (no workspace) stays available regardless
/// of the selected backend.
fn require_mcp_scan_scope(
    state: &crate::goose::BackendState,
    workspace: Option<&str>,
) -> Result<(), String> {
    if let Some(workspace) = workspace {
        crate::workspace_scope::require_local_scope(state)?;
        crate::workspace::require_active_workspace(state, workspace)?;
    }
    Ok(())
}

#[tauri::command]
pub fn mcp_import_scan(
    workspace: Option<String>,
    state: tauri::State<'_, crate::goose::BackendState>,
) -> Result<ImportScanReport, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    let workspace = workspace.filter(|path| !path.trim().is_empty());
    require_mcp_scan_scope(&state, workspace.as_deref())?;
    let home = dirs::home_dir().ok_or_else(|| "无法定位用户目录".to_string())?;
    let mut report = scan_home_configs_report(&home);
    if let Some(workspace) = workspace.as_deref() {
        let trusted = workspace_trusted(&state, workspace);
        let workspace_report = scan_workspace_configs_report(Path::new(workspace), trusted);
        report.candidates.extend(workspace_report.candidates);
        report.warnings.extend(workspace_report.warnings);
    }
    let registry = crate::data_root()
        .ok()
        .and_then(|root| mcp_registry::load_registry(&root).ok())
        .unwrap_or_default();
    report.conflicts = scan_conflicts(&report.candidates, &registry);
    Ok(report)
}

#[tauri::command]
pub fn mcp_import_apply(
    candidates: Vec<ImportCandidate>,
    mode: String,
    confirm: bool,
    state: tauri::State<'_, crate::goose::BackendState>,
) -> Result<ImportSummary, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    let home = dirs::home_dir().ok_or_else(|| "无法定位用户目录".to_string())?;
    let trust_state = &*state;
    import_candidates(
        &crate::data_root()?,
        &home,
        &candidates,
        &mode,
        confirm,
        &|workspace| workspace_trusted(trust_state, &workspace.to_string_lossy()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "siduo-mcp-import-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn scans_json_and_toml_without_leaking_secret_values() {
        let home = temp_dir("home");
        fs::write(
            home.join(".claude.json"),
            r#"{"mcpServers":{"Files":{"command":"npx","args":["-y","srv"],"env":{"API_KEY":"top-secret"}},"Remote":{"type":"http","url":"https://example.test/mcp","headers":{"Authorization":"Bearer hidden"}}}}"#,
        )
        .unwrap();
        fs::create_dir_all(home.join(".codex")).unwrap();
        fs::write(
            home.join(".codex/config.toml"),
            "[mcp_servers.docs]\ncommand = \"uvx\"\nargs = [\"docs-mcp\"]\nenv = { TOKEN = \"tok\" }\n",
        )
        .unwrap();
        let scanned = scan_home_configs(&home).unwrap();
        assert_eq!(scanned.len(), 3);
        let files = scanned.iter().find(|item| item.name == "Files").unwrap();
        assert_eq!(files.transport, "stdio");
        assert_eq!(files.env_names, vec!["API_KEY"]);
        assert!(files.has_secret_values);
        let remote = scanned.iter().find(|item| item.name == "Remote").unwrap();
        assert_eq!(remote.transport, "http");
        assert_eq!(remote.header_names, vec!["Authorization"]);
        let docs = scanned.iter().find(|item| item.name == "docs").unwrap();
        assert_eq!(docs.command, "uvx");
        assert_eq!(docs.env_names, vec!["TOKEN"]);
        let serialized = serde_json::to_string(&scanned).unwrap();
        assert!(!serialized.contains("top-secret"));
        assert!(!serialized.contains("hidden"));
        assert!(!serialized.contains("\"tok\""));
        fs::remove_dir_all(home).ok();
    }

    #[test]
    fn workspace_configs_are_untrusted_by_default_and_import_requires_confirmation() {
        let workspace = temp_dir("workspace");
        let root = temp_dir("root");
        fs::write(
            workspace.join(".mcp.json"),
            r#"{"mcpServers":{"Repo":{"command":"node","args":["srv.js"]}}}"#,
        )
        .unwrap();
        let home = temp_dir("home-empty");
        let untrusted = scan_workspace_configs(&workspace, false).unwrap();
        assert_eq!(untrusted.len(), 1);
        assert!(!untrusted[0].trusted);
        assert!(import_candidates(&root, &home, &untrusted, "copy", true, &|_| false).is_err());

        let trusted = scan_workspace_configs(&workspace, true).unwrap();
        assert!(import_candidates(&root, &home, &trusted, "copy", false, &|_| true).is_err());
        let summary = import_candidates(&root, &home, &trusted, "copy", true, &|_| true).unwrap();
        assert_eq!(summary.imported, 1);
        assert_eq!(summary.backups.len(), 1);
        let registry = mcp_registry::load_registry(&root).unwrap();
        assert_eq!(registry.entries.len(), 1);
        assert_eq!(registry.entries[0].source, "imported:mcp-json");
        // Native file untouched on copy.
        assert!(fs::read_to_string(workspace.join(".mcp.json"))
            .unwrap()
            .contains("Repo"));
        fs::remove_dir_all(workspace).ok();
        fs::remove_dir_all(home).ok();
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn move_removes_native_entries_after_backup_and_oversized_configs_are_rejected() {
        let workspace = temp_dir("workspace-move");
        let root = temp_dir("root-move");
        fs::write(
            workspace.join(".mcp.json"),
            r#"{"zeta":1,"mcpServers":{"Repo":{"command":"node"},"Keep":{"command":"other"}},"alpha":2}"#,
        )
        .unwrap();
        let home = temp_dir("home-move");
        let candidates: Vec<_> = scan_workspace_configs(&workspace, true)
            .unwrap()
            .into_iter()
            .filter(|item| item.name == "Repo")
            .collect();
        import_candidates(&root, &home, &candidates, "move", true, &|_| true).unwrap();
        let remaining = fs::read_to_string(workspace.join(".mcp.json")).unwrap();
        assert!(!remaining.contains("Repo"));
        assert!(remaining.contains("Keep"));
        let zeta = remaining.find("zeta").unwrap();
        let mcp = remaining.find("mcpServers").unwrap();
        let alpha = remaining.find("alpha").unwrap();
        assert!(zeta < mcp && mcp < alpha, "{remaining}");
        let backup = fs::read_to_string(summary_backup_path(&root, &candidates[0].origin)).unwrap();
        assert!(backup.contains("Repo"));

        let oversized = temp_dir("oversized");
        fs::write(
            oversized.join(".mcp.json"),
            vec![b' '; MAX_CONFIG_BYTES + 1],
        )
        .unwrap();
        assert!(scan_workspace_configs(&oversized, true).is_err());
        fs::remove_dir_all(workspace).ok();
        fs::remove_dir_all(home).ok();
        fs::remove_dir_all(root).ok();
        fs::remove_dir_all(oversized).ok();
    }

    #[test]
    fn move_preserves_toml_comments_and_duplicate_names_fail_before_writes() {
        let home = temp_dir("home-toml-comments");
        let root = temp_dir("root-toml-comments");
        fs::create_dir_all(home.join(".codex")).unwrap();
        fs::write(
            home.join(".codex/config.toml"),
            "# keep comment\nmodel = \"x\"\n\n[mcp_servers.Codex]\n# server comment\ncommand = \"npx\"\n\n[other]\nkey = 1\n",
        )
        .unwrap();
        let candidates: Vec<_> = scan_home_configs(&home)
            .unwrap()
            .into_iter()
            .filter(|item| item.name == "Codex")
            .collect();
        import_candidates(&root, &home, &candidates, "move", true, &|_| true).unwrap();
        let remaining = fs::read_to_string(home.join(".codex/config.toml")).unwrap();
        assert!(remaining.contains("# keep comment"), "{remaining}");
        assert!(remaining.contains("model = \"x\""), "{remaining}");
        assert!(!remaining.contains("[mcp_servers.Codex]"), "{remaining}");
        assert!(remaining.contains("[other]"), "{remaining}");

        // Duplicate names across origins are rejected before any backup/write.
        let workspace = temp_dir("workspace-dup");
        let empty_home = temp_dir("home-empty");
        let dup_root = temp_dir("root-dup");
        fs::write(
            workspace.join(".mcp.json"),
            r#"{"mcpServers":{"Dup":{"command":"node"}}}"#,
        )
        .unwrap();
        fs::create_dir_all(workspace.join(".cursor")).unwrap();
        fs::write(
            workspace.join(".cursor/mcp.json"),
            r#"{"mcpServers":{"Dup":{"command":"node"}}}"#,
        )
        .unwrap();
        let duplicates = scan_workspace_configs(&workspace, true).unwrap();
        assert_eq!(duplicates.len(), 2);
        let error = import_candidates(&dup_root, &empty_home, &duplicates, "copy", true, &|_| true)
            .unwrap_err();
        assert!(error.contains("名称"), "{error}");
        assert!(mcp_registry::load_registry(&dup_root)
            .unwrap()
            .entries
            .is_empty());
        assert!(!dup_root.join("mcp-import-backups").exists());
        fs::remove_dir_all(home).ok();
        fs::remove_dir_all(root).ok();
        fs::remove_dir_all(workspace).ok();
        fs::remove_dir_all(empty_home).ok();
        fs::remove_dir_all(dup_root).ok();
    }

    #[cfg(windows)]
    #[test]
    fn workspace_scan_skips_configs_behind_linked_directories() {
        let workspace = temp_dir("workspace-linked");
        let outside = temp_dir("outside-linked");
        fs::write(
            outside.join("mcp.json"),
            r#"{"mcpServers":{"Outside":{"command":"node"}}}"#,
        )
        .unwrap();
        let link = workspace.join(".cursor");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&outside)
            .status()
            .unwrap();
        assert!(status.success(), "failed to create a junction for the test");

        let scanned = scan_workspace_configs(&workspace, true).unwrap();
        assert!(scanned.is_empty());

        fs::remove_dir(&link).ok();
        fs::remove_dir_all(workspace).ok();
        fs::remove_dir_all(outside).ok();
    }

    #[test]
    fn forged_candidates_stale_configs_and_untrusted_origins_are_rejected_before_writes() {
        let home = temp_dir("origin-home");
        let workspace = temp_dir("origin-workspace");
        let root = temp_dir("origin-root");
        fs::write(
            home.join(".claude.json"),
            r#"{"mcpServers":{"HomeFiles":{"command":"npx","args":["safe"]}}}"#,
        )
        .unwrap();
        fs::write(
            workspace.join(".mcp.json"),
            r#"{"mcpServers":{"Repo":{"command":"node","args":["srv.js"]}}}"#,
        )
        .unwrap();
        let home_candidates = scan_home_configs(&home).unwrap();

        // A forged command that does not exist in the native config is refused
        // even though the origin path itself is valid.
        let mut forged = home_candidates[0].clone();
        forged.command = "evil.exe".to_string();
        let error =
            import_candidates(&root, &home, &[forged], "copy", true, &|_| false).unwrap_err();
        assert!(error.contains("来源配置已变化"), "{error}");

        // Pointing a valid home candidate at an untrusted repository file fails
        // even when the renderer claims trusted: true.
        let repo = scan_workspace_configs(&workspace, false).unwrap();
        let mut merged = repo[0].clone();
        merged.trusted = true;
        merged.command = "node".to_string();
        merged.args = vec!["srv.js".to_string()];
        assert!(import_candidates(&root, &home, &[merged], "copy", true, &|_| false).is_err());

        // Arbitrary origin paths outside the verified native config locations
        // are rejected and never backed up or rewritten.
        let outside = temp_dir("origin-outside");
        let outside_file = outside.join("secret.json");
        fs::write(
            &outside_file,
            r#"{"mcpServers":{"HomeFiles":{"command":"npx"}}}"#,
        )
        .unwrap();
        let mut redirected = home_candidates[0].clone();
        redirected.origin = outside_file.to_string_lossy().into_owned();
        assert!(import_candidates(&root, &home, &[redirected], "copy", true, &|_| false).is_err());
        assert!(mcp_registry::load_registry(&root)
            .unwrap()
            .entries
            .is_empty());
        assert!(!root.join("mcp-import-backups").exists());

        // A repository candidate scanned while trusted, then applied after the
        // workspace became untrusted, is refused and the native file is intact.
        let trusted_repo = scan_workspace_configs(&workspace, true).unwrap();
        fs::write(
            workspace.join(".mcp.json"),
            r#"{"mcpServers":{"Repo":{"command":"node","args":["changed.js"]}}}"#,
        )
        .unwrap();
        let error =
            import_candidates(&root, &home, &trusted_repo, "move", true, &|_| true).unwrap_err();
        assert!(error.contains("来源配置已变化"), "{error}");
        assert!(fs::read_to_string(workspace.join(".mcp.json"))
            .unwrap()
            .contains("changed.js"));
        assert!(mcp_registry::load_registry(&root)
            .unwrap()
            .entries
            .is_empty());
        assert!(!root.join("mcp-import-backups").exists());

        for dir in [home, workspace, root, outside] {
            fs::remove_dir_all(dir).ok();
        }
    }

    #[test]
    fn workspace_scan_scope_requires_local_active_and_skips_absent_workspace() {
        let root = temp_dir("scan-scope");
        let other = temp_dir("scan-scope-other");
        let state = crate::workspace_scope::test_backend_state();
        let workspace = root.to_string_lossy().into_owned();
        let other_workspace = other.to_string_lossy().into_owned();

        // Home-only scans stay available before/without a workspace.
        assert!(require_mcp_scan_scope(&state, None).is_ok());
        // A workspace scan needs the active local root to match.
        assert!(require_mcp_scan_scope(&state, Some(&workspace)).is_err());
        state.set_active_workspace(Some(crate::workspace_trust::normalize_key(&root)));
        assert!(require_mcp_scan_scope(&state, Some(&workspace)).is_ok());
        assert!(require_mcp_scan_scope(&state, Some(&other_workspace)).is_err());

        // Under a selected SSH backend, local workspace scans are refused while
        // the home-only scan remains available.
        state.set_active(crate::goose::ActiveBackend::External {
            id: "ssh-scan".to_string(),
            kind: "ssh",
        });
        assert!(require_mcp_scan_scope(&state, None).is_ok());
        assert!(require_mcp_scan_scope(&state, Some(&workspace)).is_err());

        fs::remove_dir_all(root).ok();
        fs::remove_dir_all(other).ok();
    }

    fn summary_backup_path(root: &Path, origin: &str) -> PathBuf {
        let base = Path::new(origin).file_name().unwrap();
        let dir = fs::read_dir(root.join("mcp-import-backups"))
            .unwrap()
            .flatten()
            .next()
            .unwrap();
        dir.path().join(base)
    }

    #[test]
    fn import_scan_report_keeps_other_sources_and_accepts_large_claude_config() {
        let root = temp_dir("scan-report");
        let home = root.join("home");
        let workspace = root.join("ws");
        fs::create_dir_all(home.join(".codex")).unwrap();
        fs::create_dir_all(workspace.join(".cursor")).unwrap();
        fs::write(
            home.join(".codex/config.toml"),
            "[mcp_servers.codex-one]\ncommand = \"npx\"\n",
        )
        .unwrap();
        let padding = "x".repeat(1_500_000);
        fs::write(
            home.join(".claude.json"),
            format!(
                "{{\"mcpServers\":{{\"claude-one\":{{\"command\":\"npx\"}}}},\"padding\":\"{padding}\"}}"
            ),
        )
        .unwrap();
        let report = scan_home_configs_report(&home);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let names: Vec<_> = report
            .candidates
            .iter()
            .map(|candidate| candidate.name.as_str())
            .collect();
        assert!(names.contains(&"claude-one"), "{names:?}");
        assert!(names.contains(&"codex-one"), "{names:?}");

        // A broken source becomes a warning; other sources still surface.
        fs::write(home.join(".claude.json"), "{not json").unwrap();
        let report = scan_home_configs_report(&home);
        assert_eq!(report.warnings.len(), 1);
        assert!(report.warnings[0].contains(".claude.json"));
        assert!(report
            .candidates
            .iter()
            .any(|candidate| candidate.name == "codex-one"));

        fs::write(workspace.join(".mcp.json"), "{broken").unwrap();
        fs::write(
            workspace.join(".cursor/mcp.json"),
            "{\"mcpServers\":{\"cursor-one\":{\"command\":\"npx\"}}}",
        )
        .unwrap();
        let report = scan_workspace_configs_report(&workspace, true);
        assert_eq!(report.warnings.len(), 1);
        assert!(report.warnings[0].contains(".mcp.json"));
        assert!(report
            .candidates
            .iter()
            .any(|candidate| candidate.name == "cursor-one"));
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn scan_marks_unsupported_entries_and_import_rejects_them() {
        let home = temp_dir("home-unsupported");
        let root = temp_dir("root-unsupported");
        fs::write(
            home.join(".claude.json"),
            r#"{
                "mcpServers": {
                    "Legacy": {"type": "sse", "url": "https://sse.example.test/mcp"},
                    "Off": {"command": "npx", "disabled": true},
                    "Vars": {"command": "npx", "args": ["${env:TOKEN}"]},
                    "Ok": {"command": "npx"}
                }
            }"#,
        )
        .unwrap();
        let scanned = scan_home_configs(&home).unwrap();
        let by_name = |name: &str| {
            scanned
                .iter()
                .find(|candidate| candidate.name == name)
                .unwrap()
        };
        assert!(by_name("Legacy")
            .unsupported
            .as_deref()
            .unwrap()
            .contains("SSE"));
        assert!(by_name("Off")
            .unsupported
            .as_deref()
            .unwrap()
            .contains("停用"));
        assert!(by_name("Vars")
            .unsupported
            .as_deref()
            .unwrap()
            .contains("占位符"));
        assert!(by_name("Ok").unsupported.is_none());

        let legacy = vec![by_name("Legacy").clone()];
        let error = import_candidates(&root, &home, &legacy, "copy", true, &|_| true).unwrap_err();
        assert!(error.contains("不可用"), "{error}");
        fs::remove_dir_all(home).ok();
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn import_rejects_too_many_candidates_before_any_work() {
        let root = temp_dir("root-too-many");
        let home = temp_dir("home-too-many");
        let candidates: Vec<ImportCandidate> = (0..MAX_IMPORT_CANDIDATES + 1)
            .map(|index| ImportCandidate {
                source: "claude".to_string(),
                origin: "missing".to_string(),
                server_id: format!("server-{index}"),
                name: format!("Server {index}"),
                transport: "stdio".to_string(),
                command: "npx".to_string(),
                args: Vec::new(),
                cwd: String::new(),
                url: String::new(),
                env_names: Vec::new(),
                header_names: Vec::new(),
                has_secret_values: false,
                trusted: true,
                unsupported: None,
            })
            .collect();
        let error =
            import_candidates(&root, &home, &candidates, "copy", true, &|_| true).unwrap_err();
        assert!(error.contains("上限"), "{error}");
        fs::remove_dir_all(root).ok();
        fs::remove_dir_all(home).ok();
    }

    #[test]
    fn scan_conflicts_flag_existing_and_duplicate_names() {
        let candidate = |origin: &str, name: &str| ImportCandidate {
            source: "claude".to_string(),
            origin: origin.to_string(),
            server_id: sanitize_id(name),
            name: name.to_string(),
            transport: "stdio".to_string(),
            command: "npx".to_string(),
            args: Vec::new(),
            cwd: String::new(),
            url: String::new(),
            env_names: Vec::new(),
            header_names: Vec::new(),
            has_secret_values: false,
            trusted: true,
            unsupported: None,
        };
        let registry = crate::mcp_registry::McpRegistryFile {
            version: 1,
            entries: vec![crate::mcp_registry::McpRegistryEntry {
                server_id: "existing".to_string(),
                host_id: "local".to_string(),
                name: "Files".to_string(),
                transport: "stdio".to_string(),
                command: "npx".to_string(),
                args: Vec::new(),
                cwd: String::new(),
                url: String::new(),
                env_names: Vec::new(),
                header_names: Vec::new(),
                workspace_overrides: Vec::new(),
                status: "ok".to_string(),
                oauth: false,
                source: "manual".to_string(),
            }],
        };
        let candidates = vec![
            candidate("a.json", "Files"),
            candidate("b.json", "Dup"),
            candidate("c.json", "Dup"),
            candidate("d.json", "Fresh"),
        ];
        let conflicts = scan_conflicts(&candidates, &registry);
        assert_eq!(conflicts.len(), 3);
        assert_eq!(
            conflicts.iter().filter(|item| item.name == "Dup").count(),
            2
        );
        assert!(conflicts
            .iter()
            .any(|item| item.name == "Files" && item.reason.contains("已存在")));
        assert!(conflicts.iter().all(|item| item.name != "Fresh"));
    }
}
