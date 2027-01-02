//! Team asset package export/import (R4-2).
//!
//! A package is one versioned JSON document containing supported files under
//! the workspace `.siduo/` directory (command rules, shared skills, recipes,
//! context) and the non-secret structure of local-host MCP registry entries.
//! Credential values never enter the package: asset contents pass through the
//! existing token redaction patterns and MCP entries only keep names.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const VERSION: u32 = 1;
pub const MAX_BUNDLE_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_FILE_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_FILES: usize = 500;
const MAX_PATH_CHARS: usize = 512;

const SUPPORTED_FILES: [&str; 1] = ["command_rules.yaml"];
const SUPPORTED_DIRS: [&str; 3] = ["library/skills", "recipes", "context"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamAsset {
    pub path: String,
    pub content: String,
    #[serde(default)]
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamMcpEntry {
    pub host_id: String,
    pub server_id: String,
    pub name: String,
    pub transport: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub env_names: Vec<String>,
    #[serde(default)]
    pub header_names: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamAssetsBundle {
    pub version: u32,
    pub exported_at: u64,
    pub app_version: String,
    #[serde(default)]
    pub assets: Vec<TeamAsset>,
    #[serde(default)]
    pub mcp: Vec<TeamMcpEntry>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamAssetPlanItem {
    pub path: String,
    /// `added | replaced | conflict | skipped`.
    pub status: String,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamMcpPlanItem {
    pub server_id: String,
    pub name: String,
    /// `added | skipped`.
    pub status: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamAssetsPlan {
    pub assets: Vec<TeamAssetPlanItem>,
    pub mcp: Vec<TeamMcpPlanItem>,
    /// Executable frontmatter fields found in canonical skill assets.
    #[serde(default)]
    pub risky_fields: Vec<String>,
    /// SHA-256 of the bundle text this plan was built from; apply must echo it.
    #[serde(default)]
    pub bundle_digest: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamAssetsApplyResult {
    pub written: u32,
    pub replaced: u32,
    pub skipped: u32,
    pub backed_up: u32,
    pub mcp_added: u32,
    pub mcp_skipped: u32,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn unique_backup_stamp() -> String {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let sequence = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{nanos}-{sequence}")
}

fn hash_hex(content: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn is_supported_relative(path: &str) -> bool {
    if SUPPORTED_FILES.contains(&path) {
        return true;
    }
    SUPPORTED_DIRS
        .iter()
        .any(|dir| path.starts_with(&format!("{dir}/")))
}

/// Lexically validates a package-relative path and returns it as a relative
/// path with `/` separators. Rejects absolute paths, `..`, drive/ADS colons and
/// unsupported prefixes.
fn safe_relative_path(path: &str) -> Result<(String, PathBuf), String> {
    if path.is_empty() || path.len() > MAX_PATH_CHARS {
        return Err("资产路径为空或过长".to_string());
    }
    if path.starts_with('/') || path.starts_with('\\') || path.contains(':') {
        return Err(format!("资产路径不合法：{path}"));
    }
    let normalized = path.replace('\\', "/");
    if normalized.contains('\0') {
        return Err(format!("资产路径不合法：{path}"));
    }
    let mut out = PathBuf::new();
    for component in Path::new(&normalized).components() {
        match component {
            Component::Normal(part) => {
                let text = part
                    .to_str()
                    .ok_or_else(|| "资产路径不是 UTF-8".to_string())?;
                if text.is_empty() || text == "." || text == ".." {
                    return Err(format!("资产路径包含不允许的部分：{path}"));
                }
                out.push(part);
            }
            _ => return Err(format!("资产路径必须位于 .siduo 内：{path}")),
        }
    }
    if !is_supported_relative(&normalized) {
        return Err(format!("资产路径不在受支持范围：{path}"));
    }
    Ok((normalized, out))
}

fn collect_file(
    siduo_root: &Path,
    root_canonical: &Path,
    path: &Path,
    assets: &mut Vec<TeamAsset>,
) -> Result<(), String> {
    let _ = siduo_root;
    if assets.len() >= MAX_FILES {
        return Err(format!("资产文件数量超过上限 {MAX_FILES}"));
    }
    let metadata = fs::symlink_metadata(path).map_err(|error| error.to_string())?;
    if is_reparse_metadata(&metadata) || !metadata.is_file() {
        return Err(format!("资产文件必须是普通文件：{}", path.display()));
    }
    if metadata.len() > MAX_FILE_BYTES as u64 {
        return Err(format!("资产文件超过 2 MiB：{}", path.display()));
    }
    let canonical = path.canonicalize().map_err(|error| error.to_string())?;
    if !canonical.starts_with(root_canonical) {
        return Err(format!("资产文件逃出 .siduo 目录：{}", path.display()));
    }
    let bytes = fs::read(&canonical).map_err(|error| error.to_string())?;
    let text = String::from_utf8(bytes).map_err(|_| "资产文件不是 UTF-8".to_string())?;
    let relative = canonical
        .strip_prefix(root_canonical)
        .map_err(|_| "无法计算资产相对路径".to_string())?
        .to_string_lossy()
        .replace('\\', "/");
    let (normalized, _) = safe_relative_path(&relative)?;
    let content = crate::redaction::redact(&text);
    assets.push(TeamAsset {
        sha256: hash_hex(&content),
        path: normalized,
        content,
    });
    Ok(())
}

fn collect_dir(
    siduo_root: &Path,
    root_canonical: &Path,
    dir: &Path,
    depth: usize,
    assets: &mut Vec<TeamAsset>,
) -> Result<(), String> {
    let _ = siduo_root;
    if depth > 8 {
        return Err("资产目录层级过深".to_string());
    }
    let metadata = fs::symlink_metadata(dir).map_err(|error| error.to_string())?;
    if is_reparse_metadata(&metadata) {
        return Err(format!("资产目录不能是符号链接：{}", dir.display()));
    }
    if !metadata.is_dir() {
        return Ok(());
    }
    let canonical_dir = dir.canonicalize().map_err(|error| error.to_string())?;
    if !canonical_dir.starts_with(root_canonical) {
        return Err(format!("资产目录逃出 .siduo 目录：{}", dir.display()));
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(&canonical_dir)
        .map_err(|error| error.to_string())?
        .filter_map(|entry| entry.ok().map(|value| value.path()))
        .collect();
    entries.sort();
    for entry in entries {
        let metadata = fs::symlink_metadata(&entry).map_err(|error| error.to_string())?;
        if is_reparse_metadata(&metadata) {
            return Err(format!("资产目录内不允许符号链接：{}", entry.display()));
        }
        if metadata.is_dir() {
            collect_dir(siduo_root, root_canonical, &entry, depth + 1, assets)?;
        } else if metadata.is_file() {
            collect_file(siduo_root, root_canonical, &entry, assets)?;
        }
    }
    Ok(())
}

fn redact_field(value: &str) -> String {
    crate::redaction::redact(value)
}

pub(crate) fn export_bundle(workspace: &Path, data_root: &Path) -> Result<String, String> {
    let siduo_root = workspace.join(".siduo");
    let mut assets = Vec::new();
    if siduo_root.exists() {
        let root_canonical = siduo_root
            .canonicalize()
            .map_err(|error| error.to_string())?;
        for file in SUPPORTED_FILES {
            let path = siduo_root.join(file);
            if path.exists() {
                collect_file(&siduo_root, &root_canonical, &path, &mut assets)?;
            }
        }
        for dir in SUPPORTED_DIRS {
            let path = siduo_root.join(dir);
            if path.exists() {
                collect_dir(&siduo_root, &root_canonical, &path, 0, &mut assets)?;
            }
        }
    }
    // Two supported roots could alias through a junction; reject duplicates.
    let mut seen = BTreeSet::new();
    for asset in &assets {
        if !seen.insert(asset.path.clone()) {
            return Err(format!("资产路径重复：{}", asset.path));
        }
    }
    let registry = crate::mcp_registry::load_registry(data_root).unwrap_or_default();
    let mcp: Vec<TeamMcpEntry> = registry
        .entries
        .into_iter()
        .filter(|entry| entry.host_id == "local")
        .map(|entry| TeamMcpEntry {
            host_id: entry.host_id,
            server_id: entry.server_id,
            name: entry.name,
            transport: entry.transport,
            command: redact_field(&entry.command),
            args: entry.args.iter().map(|arg| redact_field(arg)).collect(),
            url: redact_field(&entry.url),
            env_names: entry.env_names,
            header_names: entry.header_names,
        })
        .collect();
    let bundle = TeamAssetsBundle {
        version: VERSION,
        exported_at: now_secs(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        assets,
        mcp,
    };
    let text = serde_json::to_string_pretty(&bundle).map_err(|error| error.to_string())?;
    if text.len() > MAX_BUNDLE_BYTES {
        return Err("团队资产包超过 16 MiB 上限".to_string());
    }
    Ok(text)
}

fn parse_bundle(bundle: &str) -> Result<TeamAssetsBundle, String> {
    if bundle.len() > MAX_BUNDLE_BYTES {
        return Err("团队资产包超过 16 MiB 上限".to_string());
    }
    let mut parsed: TeamAssetsBundle = serde_json::from_str(bundle)
        .map_err(|error| format!("团队资产包不是合法 JSON：{error}"))?;
    if parsed.version != VERSION {
        return Err(format!("不支持的团队资产包版本：{}", parsed.version));
    }
    if parsed.assets.len() > MAX_FILES {
        return Err(format!("资产文件数量超过上限 {MAX_FILES}"));
    }
    let mut seen = BTreeSet::new();
    for asset in &mut parsed.assets {
        let (path, _) = safe_relative_path(&asset.path)?;
        if !seen.insert(path.clone()) {
            return Err(format!("资产路径重复：{path}"));
        }
        asset.path = path;
        if asset.content.len() > MAX_FILE_BYTES {
            return Err(format!("资产文件超过 2 MiB：{}", asset.path));
        }
        let digest = hash_hex(&asset.content);
        if !asset.sha256.is_empty() && asset.sha256 != digest {
            return Err(format!("资产校验和不匹配：{}", asset.path));
        }
        asset.sha256 = digest;
    }
    for entry in &mut parsed.mcp {
        if entry.host_id.len() > 64
            || entry.server_id.is_empty()
            || entry.server_id.len() > 128
            || entry.name.len() > 200
            || !matches!(entry.transport.as_str(), "stdio" | "http")
            || entry.command.len() > 2048
            || entry.url.len() > 2048
            || entry.args.len() > 64
            || entry.args.iter().any(|arg| arg.len() > 1024)
            || entry.env_names.len() > 64
            || entry.header_names.len() > 64
        {
            return Err(format!("MCP 条目字段不合法：{}", entry.server_id));
        }
        // The package is remote input: never carry a literal credential-like token.
        entry.command = redact_field(&entry.command);
        entry.url = redact_field(&entry.url);
        entry.args = entry.args.iter().map(|arg| redact_field(arg)).collect();
    }
    Ok(parsed)
}

use crate::fsutil::is_reparse_metadata;

fn ensure_within_siduo(workspace: &Path, relative: &Path) -> Result<PathBuf, String> {
    let workspace_canonical = workspace
        .canonicalize()
        .map_err(|error| error.to_string())?;
    let siduo_root = workspace.join(".siduo");
    let mut siduo_canonical = None;
    match fs::symlink_metadata(&siduo_root) {
        Ok(metadata) => {
            if is_reparse_metadata(&metadata) {
                return Err(".siduo 目录不能是符号链接或 junction".to_string());
            }
            if !metadata.is_dir() {
                return Err(".siduo 不是目录".to_string());
            }
            let canonical_root = siduo_root
                .canonicalize()
                .map_err(|error| error.to_string())?;
            if !canonical_root.starts_with(&workspace_canonical) {
                return Err(".siduo 目录逃出工作区".to_string());
            }
            siduo_canonical = Some(canonical_root);
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.to_string()),
    }
    let target = siduo_root.join(relative);
    // Asset paths are relative to `.siduo/`, so the walk must start there
    // rather than at the workspace root. Every existing component below
    // `.siduo/` is checked for symlinks and Windows reparse points (junctions).
    let mut current = siduo_root;
    for component in relative.components() {
        match component {
            Component::Normal(part) => current.push(part),
            _ => return Err("资产路径必须位于 .siduo 内".to_string()),
        }
        match fs::symlink_metadata(&current) {
            Ok(metadata) => {
                if is_reparse_metadata(&metadata) {
                    return Err(format!(
                        "资产路径包含符号链接或 junction：{}",
                        current.display()
                    ));
                }
                if metadata.is_dir() || current == target {
                    let canonical = current.canonicalize().map_err(|error| error.to_string())?;
                    if !canonical.starts_with(&workspace_canonical)
                        || siduo_canonical
                            .as_ref()
                            .is_some_and(|root| !canonical.starts_with(root))
                    {
                        return Err("资产路径逃出工作区".to_string());
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
            Err(error) => return Err(error.to_string()),
        }
    }
    Ok(target)
}

fn build_plan(workspace: &Path, bundle: &TeamAssetsBundle) -> Result<TeamAssetsPlan, String> {
    let mut assets = Vec::new();
    for asset in &bundle.assets {
        let (_, relative) = safe_relative_path(&asset.path)?;
        let target = ensure_within_siduo(workspace, &relative)?;
        let item = match fs::read(&target) {
            Ok(bytes) => {
                let existing = String::from_utf8(bytes).unwrap_or_default();
                if existing == asset.content {
                    TeamAssetPlanItem {
                        path: asset.path.clone(),
                        status: "skipped".to_string(),
                        reason: Some("unchanged".to_string()),
                    }
                } else {
                    TeamAssetPlanItem {
                        path: asset.path.clone(),
                        status: "conflict".to_string(),
                        reason: Some("file differs".to_string()),
                    }
                }
            }
            Err(_) => TeamAssetPlanItem {
                path: asset.path.clone(),
                status: "added".to_string(),
                reason: None,
            },
        };
        assets.push(item);
    }
    let registry = crate::mcp_registry::load_registry(&crate::data_root()?).unwrap_or_default();
    let mut seen = BTreeSet::new();
    let mut mcp = Vec::new();
    for entry in &bundle.mcp {
        let exists = registry.entries.iter().any(|existing| {
            existing.host_id == entry.host_id && existing.server_id == entry.server_id
        });
        let duplicate = !seen.insert((entry.host_id.clone(), entry.server_id.clone()));
        mcp.push(TeamMcpPlanItem {
            server_id: entry.server_id.clone(),
            name: entry.name.clone(),
            status: if exists || duplicate {
                "skipped".to_string()
            } else {
                "added".to_string()
            },
        });
    }
    Ok(TeamAssetsPlan {
        assets,
        mcp,
        risky_fields: risky_skill_fields(bundle),
        bundle_digest: String::new(),
    })
}

fn collect_frontmatter_fields(content: &str, fields: &mut BTreeSet<String>) {
    let normalized = content.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    if lines.first().is_none_or(|line| line.trim() != "---") {
        return;
    }
    let Some(end_offset) = lines
        .iter()
        .skip(1)
        .position(|line| line.trim() == "---" || line.trim() == "...")
    else {
        return;
    };
    let yaml = lines[1..end_offset + 1].join("\n");
    let Ok(serde_yaml::Value::Mapping(map)) = serde_yaml::from_str::<serde_yaml::Value>(&yaml)
    else {
        return;
    };
    for key in map.keys().filter_map(|key| key.as_str()) {
        let normalized = key.trim().to_ascii_lowercase();
        if crate::native_skills::RISKY_FRONTMATTER_FIELDS.contains(&normalized.as_str()) {
            fields.insert(normalized);
        }
    }
}

fn risky_skill_fields(bundle: &TeamAssetsBundle) -> Vec<String> {
    let mut fields = BTreeSet::new();
    for asset in &bundle.assets {
        let parts: Vec<&str> = asset.path.split('/').collect();
        if parts.len() == 4
            && parts[0] == "library"
            && parts[1] == "skills"
            && parts[3].eq_ignore_ascii_case("SKILL.md")
        {
            collect_frontmatter_fields(&asset.content, &mut fields);
        }
    }
    fields.into_iter().collect()
}

// Only tests call the no-options helper; production passes allow_risky explicitly.
#[cfg_attr(not(test), allow(dead_code))]
fn apply_bundle(
    workspace: &Path,
    bundle: &TeamAssetsBundle,
    overwrite: &[String],
) -> Result<TeamAssetsApplyResult, String> {
    apply_bundle_with_options(workspace, bundle, overwrite, false)
}

fn apply_bundle_with_options(
    workspace: &Path,
    bundle: &TeamAssetsBundle,
    overwrite: &[String],
    allow_risky: bool,
) -> Result<TeamAssetsApplyResult, String> {
    let risky_fields = risky_skill_fields(bundle);
    if !risky_fields.is_empty() && !allow_risky {
        return Err(format!(
            "导入团队资产包含需要确认的可执行 frontmatter 字段：{}",
            risky_fields.join(", ")
        ));
    }
    let overwrite_set: BTreeSet<&str> = overwrite.iter().map(String::as_str).collect();
    let backup_stamp = unique_backup_stamp();
    let mut result = TeamAssetsApplyResult {
        written: 0,
        replaced: 0,
        skipped: 0,
        backed_up: 0,
        mcp_added: 0,
        mcp_skipped: 0,
    };
    for asset in &bundle.assets {
        let (_, relative) = safe_relative_path(&asset.path)?;
        let target = ensure_within_siduo(workspace, &relative)?;
        let existing = fs::read(&target)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok());
        match existing {
            Some(current) if current == asset.content => {
                result.skipped += 1;
            }
            Some(_) => {
                if !overwrite_set.contains(asset.path.as_str()) {
                    result.skipped += 1;
                    continue;
                }
                let backup_relative = Path::new(".team-assets-backup")
                    .join(&backup_stamp)
                    .join(&relative);
                let backup = ensure_within_siduo(workspace, &backup_relative)?;
                if let Some(parent) = backup.parent() {
                    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
                }
                // Re-check the backup path after creating its directories.
                let backup = ensure_within_siduo(workspace, &backup_relative)?;
                let target = ensure_within_siduo(workspace, &relative)?;
                fs::copy(&target, &backup).map_err(|error| format!("无法备份资产：{error}"))?;
                result.backed_up += 1;
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
                }
                // Re-check the target after creating directories and before writing.
                let target = ensure_within_siduo(workspace, &relative)?;
                crate::fsutil::atomic_write(&target, asset.content.as_bytes())
                    .map_err(|error| error.to_string())?;
                result.replaced += 1;
            }
            None => {
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
                }
                // Re-check containment after creating directories.
                let target = ensure_within_siduo(workspace, &relative)?;
                crate::fsutil::atomic_write(&target, asset.content.as_bytes())
                    .map_err(|error| error.to_string())?;
                result.written += 1;
            }
        }
    }
    let root = crate::data_root()?;
    let registry = crate::mcp_registry::load_registry(&root).unwrap_or_default();
    let mut seen = BTreeSet::new();
    for entry in &bundle.mcp {
        let key = (entry.host_id.clone(), entry.server_id.clone());
        if !seen.insert(key.clone())
            || registry.entries.iter().any(|existing| {
                existing.host_id == entry.host_id && existing.server_id == entry.server_id
            })
        {
            result.mcp_skipped += 1;
            continue;
        }
        let registry_entry = crate::mcp_registry::McpRegistryEntry {
            server_id: entry.server_id.clone(),
            host_id: entry.host_id.clone(),
            name: entry.name.clone(),
            transport: entry.transport.clone(),
            command: entry.command.clone(),
            args: entry.args.clone(),
            cwd: String::new(),
            url: entry.url.clone(),
            env_names: entry.env_names.clone(),
            header_names: entry.header_names.clone(),
            workspace_overrides: Vec::new(),
            status: "ok".to_string(),
            oauth: false,
            // validate_entry() accepts "manual" | "legacy" | "builtin" | "imported:<id>";
            // "imported" (bare, without an id suffix) is rejected as an illegal source.
            // The team bundle is a one-shot import with no persistent source id, so tag
            // it "legacy" — the same bucket the pre-import registry uses for entries
            // that came from an older config shape.
            source: "legacy".to_string(),
        };
        crate::mcp_registry::validate_entry(&registry_entry)?;
        crate::mcp_registry::upsert_entry(&root, registry_entry)?;
        result.mcp_added += 1;
    }
    Ok(result)
}

fn require_workspace_access(
    state: &crate::goose::BackendState,
    workspace: &str,
) -> Result<(), String> {
    crate::workspace_scope::require_local_scope(state)?;
    crate::workspace_trust::require_trusted(&state.home, workspace, "读写工作区团队资产")?;
    crate::workspace::require_active_workspace(state, workspace)
}

#[tauri::command]
pub fn team_assets_export(
    state: tauri::State<'_, crate::goose::BackendState>,
    workspace: String,
) -> Result<String, String> {
    require_workspace_access(&state, &workspace)?;
    export_bundle(Path::new(&workspace), &crate::data_root()?)
}

fn plan_team_bundle(workspace: &Path, bundle: &str) -> Result<TeamAssetsPlan, String> {
    let parsed = parse_bundle(bundle)?;
    let mut plan = build_plan(workspace, &parsed)?;
    plan.bundle_digest = hash_hex(bundle);
    Ok(plan)
}

fn apply_team_bundle(
    workspace: &Path,
    bundle: &str,
    overwrite: &[String],
    allow_risky: bool,
    expected_digest: &str,
) -> Result<TeamAssetsApplyResult, String> {
    if hash_hex(bundle) != expected_digest {
        return Err("团队资产包在预览后已变化，请重新预览".to_string());
    }
    let parsed = parse_bundle(bundle)?;
    apply_bundle_with_options(workspace, &parsed, overwrite, allow_risky)
}

#[tauri::command]
pub fn team_assets_import_plan(
    state: tauri::State<'_, crate::goose::BackendState>,
    workspace: String,
    bundle: String,
) -> Result<TeamAssetsPlan, String> {
    require_workspace_access(&state, &workspace)?;
    plan_team_bundle(Path::new(&workspace), &bundle)
}

#[tauri::command]
pub fn team_assets_import_apply(
    state: tauri::State<'_, crate::goose::BackendState>,
    workspace: String,
    bundle: String,
    overwrite: Option<Vec<String>>,
    allow_risky_properties: Option<bool>,
    expected_digest: String,
) -> Result<TeamAssetsApplyResult, String> {
    require_workspace_access(&state, &workspace)?;
    apply_team_bundle(
        Path::new(&workspace),
        &bundle,
        &overwrite.unwrap_or_default(),
        allow_risky_properties.unwrap_or(false),
        &expected_digest,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "siduo-team-assets-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn write_bundle(bundle: &TeamAssetsBundle) -> String {
        serde_json::to_string(bundle).unwrap()
    }

    fn sample_bundle() -> TeamAssetsBundle {
        let token = format!("sk-{}", "a".repeat(30));
        let rules = format!("version: 1\nrules:\n  - pattern: [\"git\", \"push\"]\n    decision: prompt\n# leaked {token}\n");
        TeamAssetsBundle {
            version: VERSION,
            exported_at: 1,
            app_version: "0.4.0".into(),
            assets: vec![
                TeamAsset {
                    path: "command_rules.yaml".into(),
                    sha256: hash_hex(&rules),
                    content: rules,
                },
                TeamAsset {
                    path: "library/skills/demo/SKILL.md".into(),
                    sha256: hash_hex("# Demo\n"),
                    content: "# Demo\n".into(),
                },
            ],
            mcp: vec![TeamMcpEntry {
                host_id: "local".into(),
                server_id: "demo".into(),
                name: "Demo".into(),
                transport: "stdio".into(),
                command: "node".into(),
                args: vec!["server.js".into()],
                url: String::new(),
                env_names: vec!["DEMO_KEY".into()],
                header_names: vec![],
            }],
        }
    }

    #[test]
    fn exports_redacted_supported_assets_and_plans_additions() {
        let workspace = temp_root("export");
        let data = temp_root("export-data");
        fs::create_dir_all(workspace.join(".siduo").join("library/skills/demo")).unwrap();
        let token = format!("sk-{}", "a".repeat(30));
        fs::write(
            workspace.join(".siduo/command_rules.yaml"),
            format!("rules: []\n# {token}\n"),
        )
        .unwrap();
        fs::write(
            workspace.join(".siduo/library/skills/demo/SKILL.md"),
            "# Demo\n",
        )
        .unwrap();
        // Unsupported file is not exported.
        fs::write(workspace.join(".siduo/secret.txt"), "ignore").unwrap();

        let exported = export_bundle(&workspace, &data).unwrap();
        assert!(!exported.contains(&token));
        let bundle: TeamAssetsBundle = serde_json::from_str(&exported).unwrap();
        assert_eq!(bundle.assets.len(), 2);
        assert!(bundle
            .assets
            .iter()
            .all(|asset| !asset.content.contains(&token)));

        let target = temp_root("import");
        fs::create_dir_all(&target).unwrap();
        let plan = build_plan(&target, &bundle).unwrap();
        assert!(plan.assets.iter().all(|item| item.status == "added"));
        let applied = apply_bundle(&target, &bundle, &[]).unwrap();
        assert_eq!(applied.written, 2);
        assert_eq!(
            fs::read_to_string(target.join(".siduo/library/skills/demo/SKILL.md")).unwrap(),
            "# Demo\n"
        );
        fs::remove_dir_all(workspace).ok();
        fs::remove_dir_all(data).ok();
        fs::remove_dir_all(target).ok();
    }

    #[test]
    fn preview_digest_binds_apply_to_the_reviewed_bundle() {
        let workspace = temp_root("digest");
        fs::create_dir_all(&workspace).unwrap();
        let bundle = sample_bundle();
        let text = write_bundle(&bundle);
        let plan = plan_team_bundle(&workspace, &text).unwrap();
        assert_eq!(plan.bundle_digest, hash_hex(&text));

        let changed = format!("{text}\n");
        let error =
            apply_team_bundle(&workspace, &changed, &[], false, &plan.bundle_digest).unwrap_err();
        assert!(error.contains("重新预览"), "unexpected error: {error}");
        assert!(!workspace
            .join(".siduo/library/skills/demo/SKILL.md")
            .exists());

        let applied =
            apply_team_bundle(&workspace, &text, &[], false, &plan.bundle_digest).unwrap();
        assert_eq!(applied.written, 2);
        fs::remove_dir_all(workspace).ok();
    }

    #[test]
    fn risky_skill_frontmatter_requires_explicit_opt_in() {
        let workspace = temp_root("risky-skill");
        fs::create_dir_all(&workspace).unwrap();
        let mut bundle = sample_bundle();
        let skill = bundle
            .assets
            .iter_mut()
            .find(|asset| asset.path == "library/skills/demo/SKILL.md")
            .unwrap();
        skill.content = "---\nname: demo\ndescription: d\nhooks:\n  PreToolUse: []\nallowed-tools: Read\n---\nbody\n".into();
        skill.sha256 = hash_hex(&skill.content);

        let plan = build_plan(&workspace, &bundle).unwrap();
        assert_eq!(plan.risky_fields, vec!["allowed-tools", "hooks"]);

        let error = apply_bundle(&workspace, &bundle, &[]).unwrap_err();
        assert!(error.contains("hooks"), "unexpected error: {error}");
        assert!(!workspace
            .join(".siduo/library/skills/demo/SKILL.md")
            .exists());

        let applied = apply_bundle_with_options(&workspace, &bundle, &[], true).unwrap();
        assert_eq!(applied.written, 2);
        assert!(workspace
            .join(".siduo/library/skills/demo/SKILL.md")
            .exists());
        fs::remove_dir_all(workspace).ok();
    }

    #[test]
    fn backup_stamps_are_unique_within_the_same_second() {
        assert_ne!(unique_backup_stamp(), unique_backup_stamp());
    }

    #[test]
    fn conflicts_keep_user_files_until_confirmed_and_back_up_replacements() {
        let workspace = temp_root("conflict");
        fs::create_dir_all(workspace.join(".siduo")).unwrap();
        fs::write(workspace.join(".siduo/command_rules.yaml"), "user file").unwrap();
        let bundle = sample_bundle();
        let plan = build_plan(&workspace, &bundle).unwrap();
        let rules = plan
            .assets
            .iter()
            .find(|item| item.path == "command_rules.yaml")
            .unwrap();
        assert_eq!(rules.status, "conflict");
        let applied = apply_bundle(&workspace, &bundle, &[]).unwrap();
        expect_user_file_kept(&workspace);
        assert_eq!(applied.skipped, 1);
        assert_eq!(applied.written, 1);

        let forced =
            apply_bundle(&workspace, &bundle, &["command_rules.yaml".to_string()]).unwrap();
        assert_eq!(forced.replaced, 1);
        assert_eq!(forced.backed_up, 1);
        let content = fs::read_to_string(workspace.join(".siduo/command_rules.yaml")).unwrap();
        assert!(content.contains("rules:"));
        assert!(workspace.join(".siduo/.team-assets-backup").is_dir());
        fs::remove_dir_all(workspace).ok();
    }

    fn expect_user_file_kept(workspace: &Path) {
        assert_eq!(
            fs::read_to_string(workspace.join(".siduo/command_rules.yaml")).unwrap(),
            "user file"
        );
    }

    #[test]
    fn rejects_bad_versions_paths_sizes_and_checksums() {
        let workspace = temp_root("reject");
        fs::create_dir_all(&workspace).unwrap();
        let mut bundle = sample_bundle();
        let good = write_bundle(&bundle);
        assert!(parse_bundle(&good).is_ok());

        let mut wrong = bundle.clone();
        wrong.version = 9;
        assert!(parse_bundle(&write_bundle(&wrong)).is_err());

        let mut traversal = bundle.clone();
        traversal.assets[0].path = "../outside.yaml".into();
        assert!(parse_bundle(&write_bundle(&traversal)).is_err());

        let mut absolute = bundle.clone();
        absolute.assets[0].path = "C:\\evil.yaml".into();
        assert!(parse_bundle(&write_bundle(&absolute)).is_err());

        let mut unsupported = bundle.clone();
        unsupported.assets[0].path = "secret.txt".into();
        assert!(parse_bundle(&write_bundle(&unsupported)).is_err());

        let mut bad_hash = bundle.clone();
        bad_hash.assets[0].sha256 = "deadbeef".into();
        assert!(parse_bundle(&write_bundle(&bad_hash)).is_err());

        let mut huge = bundle.clone();
        huge.assets[0].content = "x".repeat(MAX_FILE_BYTES + 1);
        assert!(parse_bundle(&write_bundle(&huge)).is_err());

        assert!(parse_bundle("not json").is_err());
        bundle.assets.clear();
        fs::remove_dir_all(workspace).ok();
    }

    #[cfg(windows)]
    fn create_junction(link: &Path, target: &Path) {
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .expect("failed to run mklink");
        assert!(status.success(), "failed to create a junction for the test");
    }

    #[cfg(windows)]
    fn remove_junction(link: &Path) {
        fs::remove_dir(link).ok();
    }

    #[cfg(windows)]
    #[test]
    fn rejects_junction_under_siduo_for_plan_and_apply() {
        let workspace = temp_root("junction-library");
        let outside = temp_root("junction-library-outside");
        fs::create_dir_all(workspace.join(".siduo")).unwrap();
        fs::create_dir_all(outside.join("skills/demo")).unwrap();
        fs::write(outside.join("skills/demo/SKILL.md"), "# Outside\n").unwrap();
        let junction = workspace.join(".siduo").join("library");
        create_junction(&junction, &outside);

        let bundle = TeamAssetsBundle {
            version: VERSION,
            exported_at: 1,
            app_version: "0.4.0".into(),
            assets: vec![TeamAsset {
                path: "library/skills/demo/SKILL.md".into(),
                sha256: hash_hex("# Demo\n"),
                content: "# Demo\n".into(),
            }],
            mcp: vec![],
        };

        let plan_error = build_plan(&workspace, &bundle).unwrap_err();
        assert!(
            plan_error.contains("链接") || plan_error.contains("junction"),
            "{plan_error}"
        );
        let apply_error = apply_bundle(
            &workspace,
            &bundle,
            &["library/skills/demo/SKILL.md".to_string()],
        )
        .unwrap_err();
        assert!(
            apply_error.contains("链接") || apply_error.contains("junction"),
            "{apply_error}"
        );

        // Nothing was written or overwritten outside the workspace.
        assert_eq!(
            fs::read_to_string(outside.join("skills/demo/SKILL.md")).unwrap(),
            "# Outside\n"
        );
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);

        remove_junction(&junction);
        fs::remove_dir_all(&workspace).ok();
        fs::remove_dir_all(&outside).ok();
    }

    #[cfg(windows)]
    #[test]
    fn export_rejects_junction_in_supported_asset_dirs() {
        let workspace = temp_root("export-junction");
        let outside = temp_root("export-junction-outside");
        let skins = workspace.join(".siduo").join("library").join("skills");
        fs::create_dir_all(&skins).unwrap();
        let junction = skins.join("linked");
        create_junction(&junction, &outside);
        let data = temp_root("export-junction-data");

        let error = export_bundle(&workspace, &data).unwrap_err();
        assert!(
            error.contains("符号链接") || error.contains("junction"),
            "unexpected error: {error}"
        );
        remove_junction(&junction);
        fs::remove_dir_all(&workspace).ok();
        fs::remove_dir_all(&outside).ok();
        fs::remove_dir_all(&data).ok();
    }

    #[cfg(windows)]
    #[test]
    fn rejects_junction_as_siduo_root() {
        let workspace = temp_root("junction-siduo-root");
        let outside = temp_root("junction-siduo-root-outside");
        let junction = workspace.join(".siduo");
        create_junction(&junction, &outside);

        let bundle = sample_bundle();
        assert!(build_plan(&workspace, &bundle).is_err());
        assert!(apply_bundle(&workspace, &bundle, &[]).is_err());
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);

        remove_junction(&junction);
        fs::remove_dir_all(&workspace).ok();
        fs::remove_dir_all(&outside).ok();
    }

    #[cfg(windows)]
    #[test]
    fn rejects_junction_in_backup_path() {
        let workspace = temp_root("junction-backup");
        let outside = temp_root("junction-backup-outside");
        fs::create_dir_all(workspace.join(".siduo")).unwrap();
        fs::write(
            workspace.join(".siduo").join("command_rules.yaml"),
            "user file",
        )
        .unwrap();
        let junction = workspace.join(".siduo").join(".team-assets-backup");
        create_junction(&junction, &outside);

        let bundle = sample_bundle();
        let error =
            apply_bundle(&workspace, &bundle, &["command_rules.yaml".to_string()]).unwrap_err();
        assert!(
            error.contains("链接") || error.contains("junction"),
            "{error}"
        );
        assert_eq!(
            fs::read_to_string(workspace.join(".siduo").join("command_rules.yaml")).unwrap(),
            "user file"
        );
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);

        remove_junction(&junction);
        fs::remove_dir_all(&workspace).ok();
        fs::remove_dir_all(&outside).ok();
    }
}
