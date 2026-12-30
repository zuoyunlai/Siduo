//! Siduo Library skill projection (P2 T032/T033/T036).
//!
//! Canonical skills live under `<workspace>/.siduo/library/skills/<name>/SKILL.md`
//! and are projected by copy into verified target roots. Every target keeps a
//! `.siduo-manifest.json` recording the files Siduo wrote and their hashes:
//! updates are plan-first (digest + write-before recheck), backups go to
//! `.siduo/backups/library/`, and only untouched Siduo-owned copies are ever
//! rewritten or removed.

use crate::fsutil::{
    is_directory_metadata, is_link_like as is_link_path, is_regular_file,
    is_reparse_metadata as is_link_metadata,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const LIBRARY_SKILLS_DIR: &str = ".siduo/library/skills";
pub const MANIFEST_NAME: &str = ".siduo-manifest.json";
/// Projection targets verified against `docs/compatibility/acp-backends.md`.
/// Only these directories are ever written; adding a backend requires a
/// verified directory entry first. A backend claims a directory by the preset
/// declared on its profile — never by matching a runtime instance id.
/// Derived from the single adapter facts table (FR-035).
#[derive(Clone, Copy, Debug)]
pub struct ProjectionTarget {
    /// Verified directory, relative to the workspace root.
    pub dir: &'static str,
    /// Stable binding scope used by `.siduo/library/bindings.json`.
    #[allow(dead_code)]
    pub binding_id: &'static str,
    /// Backend preset that discovers this directory natively.
    #[allow(dead_code)]
    pub preset: Option<&'static str>,
    /// True when the backend exposes its own native on/off switch.
    #[allow(dead_code)]
    pub native_switch: bool,
}

/// The verified projection targets derived from `adapter_facts::ADAPTER_FACTS`.
pub fn verified_targets() -> Vec<ProjectionTarget> {
    crate::adapter_facts::ADAPTER_FACTS
        .iter()
        .filter_map(|fact| {
            fact.projection.map(|projection| ProjectionTarget {
                dir: fact.project_dir,
                binding_id: projection.binding_id,
                preset: Some(fact.preset),
                native_switch: projection.native_switch,
            })
        })
        .collect()
}

pub fn target_dirs() -> Vec<&'static str> {
    verified_targets()
        .into_iter()
        .map(|target| target.dir)
        .collect()
}

/// The verified directory for a declared backend preset, if one exists.
fn target_for_preset(preset: &str) -> Option<&'static str> {
    crate::adapter_facts::fact(preset)
        .filter(|fact| fact.projection.is_some())
        .map(|fact| fact.project_dir)
}

/// Binding scopes are stable ids (`shared`, or a preset id), never runtime
/// backend instance ids.
fn target_for_binding_scope(scope: &str) -> Option<&'static str> {
    crate::adapter_facts::ADAPTER_FACTS
        .iter()
        .filter(|fact| fact.projection.is_some())
        .find(|fact| {
            fact.projection
                .map(|projection| projection.binding_id == scope)
                .unwrap_or(false)
        })
        .map(|fact| fact.project_dir)
}

/// Serializes projection writes per process so two concurrent apply/remove
/// operations cannot interleave manifest read-modify-write cycles. Binding
/// writes use the shared persistence lock; this guards target trees/manifests.
static LIBRARY_WRITE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn lock_library_writes() -> std::sync::MutexGuard<'static, ()> {
    LIBRARY_WRITE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Per-backend/workspace projection binding (P2 T032). `junction` delivery is
/// local-only; a remote host binding must use copy delivery.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectionBinding {
    pub host_id: String,
    pub backend_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
    /// `"copy" | "junction"`.
    pub delivery: String,
    /// `"on" | "off"`.
    pub state: String,
}

pub const MAX_BINDINGS: usize = 128;
const MAX_SKILL_BYTES: usize = 512 * 1024;
/// Directory projection limits (FR-033). A skill directory is the projection
/// unit, so supporting files are bounded by count, per-file size, total size
/// and recursion depth before anything is planned or written.
const MAX_PROJECTION_FILES: usize = 256;
const MAX_PROJECTION_TOTAL_BYTES: u64 = 4 * 1024 * 1024;
const MAX_PROJECTION_DEPTH: usize = 8;

pub fn validate_binding(binding: &ProjectionBinding) -> Result<(), String> {
    if !valid_skill_name(&binding.host_id) || !valid_skill_name(&binding.backend_id) {
        return Err("投影绑定的 hostId 或 backendId 不合法".to_string());
    }
    if let Some(workspace) = binding.workspace_id.as_deref() {
        if workspace.trim().is_empty() {
            return Err("投影绑定的 workspaceId 不能为空".to_string());
        }
        if workspace.len() > 512 || workspace.chars().any(|c| c.is_control()) {
            return Err("投影绑定的 workspaceId 过长或包含控制字符".to_string());
        }
    }
    if !matches!(binding.delivery.as_str(), "copy" | "junction") {
        return Err("投影方式只能是 copy 或 junction".to_string());
    }
    if !matches!(binding.state.as_str(), "on" | "off") {
        return Err("投影绑定状态只能是 on 或 off".to_string());
    }
    if binding.host_id != "local" && binding.delivery == "junction" {
        return Err("远端 host 只能使用复制投影，不能使用链接".to_string());
    }
    Ok(())
}

fn bindings_path(workspace: &Path) -> PathBuf {
    workspace.join(".siduo/library/bindings.json")
}

#[derive(Serialize, Deserialize)]
struct BindingsFile {
    version: u32,
    #[serde(default)]
    bindings: Vec<ProjectionBinding>,
}

impl Default for BindingsFile {
    fn default() -> Self {
        Self {
            version: 1,
            bindings: Vec::new(),
        }
    }
}

const BINDINGS_VERSION: u32 = 1;
const BINDINGS_CORRUPT_PREFIX: &str = "library-bindings.corrupt-";

pub fn load_bindings(workspace: &Path) -> Result<Vec<ProjectionBinding>, String> {
    let path = bindings_path(workspace);
    match crate::persist::load_json::<BindingsFile>(
        &path,
        crate::persist::DEFAULT_MAX_BYTES,
        BINDINGS_CORRUPT_PREFIX,
    )? {
        Some(file) if file.version == BINDINGS_VERSION => Ok(file.bindings),
        Some(file) => Err(format!(
            "{} 的版本 {} 不受支持",
            path.display(),
            file.version
        )),
        None => Ok(Vec::new()),
    }
}

/// Serializes binding writes through the shared persistence lock (single
/// writer, atomic rename, corrupt backup, size cap) so concurrent toggles from
/// the UI cannot lose each other's updates (NFR-008).
pub fn set_binding(
    workspace: &Path,
    binding: ProjectionBinding,
) -> Result<Vec<ProjectionBinding>, String> {
    let _guard = lock_library_writes();
    validate_binding(&binding)?;
    let path = bindings_path(workspace);
    crate::persist::with_locked_file::<BindingsFile, Result<Vec<ProjectionBinding>, String>>(
        &path,
        crate::persist::DEFAULT_MAX_BYTES,
        BINDINGS_CORRUPT_PREFIX,
        |file| {
            if file.version != 0 && file.version != BINDINGS_VERSION {
                return Err(format!(
                    "{} 的版本 {} 不受支持",
                    path.display(),
                    file.version
                ));
            }
            file.version = BINDINGS_VERSION;
            if let Some(existing) = file.bindings.iter_mut().find(|existing| {
                existing.host_id == binding.host_id
                    && existing.backend_id == binding.backend_id
                    && existing.workspace_id == binding.workspace_id
            }) {
                *existing = binding.clone();
            } else {
                if file.bindings.len() >= MAX_BINDINGS {
                    return Err(format!("投影绑定数量超过上限（{MAX_BINDINGS}）"));
                }
                file.bindings.push(binding.clone());
            }
            Ok(file.bindings.clone())
        },
    )?
}

fn contains_secret_marker(content: &str) -> bool {
    content.contains("${secret:") || content.contains("PRIVATE KEY-----")
}

/// Copies the structural skill content (currently `SKILL.md`) to another
/// location such as a synced remote workspace. The copy carries no secrets:
/// content with secret references or private key blocks is refused rather than
/// silently redacted.
pub fn copy_skill_to_remote(
    workspace: &Path,
    name: &str,
    destination: &Path,
) -> Result<PathBuf, String> {
    if !valid_skill_name(name) {
        return Err("技能名称不合法".to_string());
    }
    let files = collect_canonical_files(workspace, name)?;
    for file in &files {
        let lossy = String::from_utf8_lossy(&file.bytes);
        if contains_secret_marker(&lossy) {
            return Err("技能内容包含秘密或秘密引用，不能复制到远端".to_string());
        }
    }
    let mut skill_target = destination.join(LIBRARY_SKILLS_DIR).join(name);
    for file in &files {
        let mut target = destination.join(LIBRARY_SKILLS_DIR).join(name);
        for part in file.relative.split('/') {
            target.push(part);
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        crate::fsutil::atomic_write(&target, &file.bytes).map_err(|error| error.to_string())?;
    }
    skill_target.push("SKILL.md");
    Ok(skill_target)
}

pub const MANIFEST_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectionManifest {
    pub version: u32,
    #[serde(default)]
    pub files: BTreeMap<String, String>,
    /// Skill name -> canonical relative directory recorded for Siduo-created
    /// directory links (junction/symlink). Empty for copy projections.
    #[serde(default)]
    pub links: BTreeMap<String, String>,
}

impl Default for ProjectionManifest {
    fn default() -> Self {
        Self {
            version: MANIFEST_VERSION,
            files: BTreeMap::new(),
            links: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PlanAction {
    NoChange,
    WillUpdate,
    WillLink,
    LeftAlone,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanEntry {
    pub target: String,
    pub relative_file: String,
    pub action: PlanAction,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePlan {
    pub skill: String,
    pub canonical_hash: String,
    pub entries: Vec<PlanEntry>,
    pub digest: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyOutcome {
    pub updated: usize,
    pub linked: usize,
    pub fallback_copied: usize,
    pub skipped: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoveOutcome {
    pub removed: usize,
    pub retained_modified: usize,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn valid_skill_name(name: &str) -> bool {
    if name.is_empty()
        || name.len() > 64
        || name == "."
        || name.ends_with('.')
        || name.contains("..")
    {
        return false;
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return false;
    }
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    !(matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit()))
}

pub fn canonical_skill_path(workspace: &Path, name: &str) -> PathBuf {
    workspace
        .join(LIBRARY_SKILLS_DIR)
        .join(name)
        .join("SKILL.md")
}

fn manifest_path(workspace: &Path, target: &str) -> PathBuf {
    workspace.join(target).join(MANIFEST_NAME)
}

fn quarantine_corrupt_manifest(path: &Path) {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let backup = path.with_file_name(format!(
        "{}.corrupt-{stamp}",
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| MANIFEST_NAME.to_string())
    ));
    let _ = fs::rename(path, backup);
}

/// Loads a target manifest. A corrupt or unsupported manifest degrades to an
/// empty one after being quarantined next to the original, so existing copies
/// are treated as foreign/Left alone rather than ever being overwritten.
fn load_manifest(path: &Path) -> Result<ProjectionManifest, String> {
    let bytes = match crate::fsutil::read_capped(path, crate::persist::DEFAULT_MAX_BYTES) {
        Ok(crate::fsutil::CappedRead::Missing) => return Ok(ProjectionManifest::default()),
        Ok(crate::fsutil::CappedRead::TooLarge) => return Err("技能投影 manifest 过大".to_string()),
        Ok(crate::fsutil::CappedRead::Loaded(bytes)) => bytes,
        Err(error) => return Err(format!("无法读取技能投影 manifest：{error}")),
    };
    let parsed = serde_json::from_slice::<ProjectionManifest>(&bytes)
        .ok()
        .filter(|manifest| manifest.version == MANIFEST_VERSION);
    match parsed {
        Some(manifest) => Ok(manifest),
        None => {
            quarantine_corrupt_manifest(path);
            Ok(ProjectionManifest::default())
        }
    }
}

/// True when any existing component below `workspace` on `relative` is a
/// symlink or reparse point (Windows junction), which could escape the
/// workspace or redirect a write somewhere the user never pointed at.
fn has_link_in_chain(workspace: &Path, relative: &Path) -> bool {
    let mut current = workspace.to_path_buf();
    for component in relative.components() {
        current.push(component);
        match fs::symlink_metadata(&current) {
            Ok(metadata) if is_link_metadata(&metadata) => return true,
            Ok(_) => {}
            Err(_) => break,
        }
    }
    false
}

fn save_manifest(path: &Path, manifest: &ProjectionManifest) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(manifest).map_err(|error| error.to_string())?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    crate::fsutil::atomic_write(path, &bytes).map_err(|error| error.to_string())
}

fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|metadata| metadata.file_type().is_symlink())
        .unwrap_or(false)
}

/// Builds the projection plan without writing anything. An untrusted workspace
/// is rejected before any path is inspected for projection.
pub fn plan_update(workspace: &Path, name: &str, trusted: bool) -> Result<UpdatePlan, String> {
    plan_update_with_options(workspace, name, trusted, false)
}

/// One regular file of the canonical skill directory (SKILL.md or a supporting
/// file), with its `/`-separated relative path, raw bytes and SHA-256.
#[derive(Clone, Debug)]
struct CanonicalFile {
    relative: String,
    bytes: Vec<u8>,
    hash: String,
}

/// Validates a relative skill file path: no absolute path, drive/ADS colon,
/// `..`, empty segment, backslash or control character.
fn validate_skill_relative(relative: &str) -> Result<(), String> {
    if relative.is_empty()
        || relative.starts_with('/')
        || relative.starts_with('\\')
        || relative.contains(':')
        || Path::new(relative).is_absolute()
    {
        return Err(format!(
            "技能文件路径必须是技能目录内的相对路径：{relative}"
        ));
    }
    for part in relative.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err(format!("技能文件路径不能包含 .. 或空路径段：{relative}"));
        }
        if part.contains('\\') || part.chars().any(char::is_control) {
            return Err(format!("技能文件路径不合法：{relative}"));
        }
    }
    Ok(())
}

/// Enumerates the whole canonical skill directory (`SKILL.md` plus ordinary
/// supporting files and subdirectories) without following links. Any
/// symlink/junction/reparse point, escaping path, non-regular entry or cap
/// overflow is rejected with a readable reason instead of being silently
/// dropped (FR-033).
fn collect_canonical_files_at(base: &Path, name: &str) -> Result<Vec<CanonicalFile>, String> {
    let workspace = base;
    let canonical_skill = canonical_skill_path(workspace, name);
    let canonical_dir = canonical_skill
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "规范技能不存在".to_string())?;
    let relative_dir = Path::new(LIBRARY_SKILLS_DIR).join(name);
    if has_link_in_chain(workspace, &relative_dir) {
        return Err("规范技能目录包含链接或 junction，拒绝投影".to_string());
    }
    let skill_meta = fs::symlink_metadata(canonical_dir.join("SKILL.md"))
        .map_err(|_| "规范技能不存在".to_string())?;
    if is_link_metadata(&skill_meta) || !skill_meta.is_file() {
        return Err("规范技能路径包含链接，拒绝投影".to_string());
    }
    let workspace_canonical = fs::canonicalize(workspace).map_err(|error| error.to_string())?;
    let root = canonical_dir
        .canonicalize()
        .map_err(|_| "规范技能不存在".to_string())?;
    if !root.starts_with(&workspace_canonical) {
        return Err("规范技能目录逃出了工作区".to_string());
    }
    let mut files = Vec::new();
    let mut total = 0u64;
    collect_canonical_walk(&root, &root, "", 0, &mut files, &mut total)?;
    if !files.iter().any(|file| file.relative == "SKILL.md") {
        return Err("规范技能不存在".to_string());
    }
    // SKILL.md always comes first so existing per-target lookups keep seeing
    // the primary manifest before supporting files.
    files.sort_by(|left, right| {
        let left_skill = left.relative == "SKILL.md";
        let right_skill = right.relative == "SKILL.md";
        right_skill
            .cmp(&left_skill)
            .then_with(|| left.relative.cmp(&right.relative))
    });
    Ok(files)
}

fn collect_canonical_files(workspace: &Path, name: &str) -> Result<Vec<CanonicalFile>, String> {
    collect_canonical_files_at(workspace, name)
}

fn collect_canonical_walk(
    root: &Path,
    dir: &Path,
    prefix: &str,
    depth: usize,
    files: &mut Vec<CanonicalFile>,
    total: &mut u64,
) -> Result<(), String> {
    if depth > MAX_PROJECTION_DEPTH {
        return Err(format!("技能目录深度超过上限（{MAX_PROJECTION_DEPTH} 层）"));
    }
    let read_dir = fs::read_dir(dir).map_err(|error| format!("无法读取规范技能目录：{error}"))?;
    let mut entries: Vec<fs::DirEntry> = read_dir
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("无法读取规范技能目录：{error}"))?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path)
            .map_err(|error| format!("无法读取规范技能文件：{error}"))?;
        let Some(file_name) = entry.file_name().to_str().map(str::to_string) else {
            return Err("规范技能目录包含非 UTF-8 文件名".to_string());
        };
        if file_name.is_empty()
            || file_name == "."
            || file_name == ".."
            || file_name.contains(['/', '\\', ':'])
            || file_name.chars().any(char::is_control)
        {
            return Err("规范技能目录包含不合法的文件名".to_string());
        }
        let relative = if prefix.is_empty() {
            file_name
        } else {
            format!("{prefix}/{file_name}")
        };
        validate_skill_relative(&relative)?;
        if is_link_metadata(&metadata) {
            return Err(format!(
                "规范技能目录包含符号链接或 junction（重解析点）：{relative}"
            ));
        }
        let resolved = path
            .canonicalize()
            .map_err(|error| format!("无法解析规范技能文件：{error}"))?;
        if !resolved.starts_with(root) {
            return Err(format!("规范技能文件越出了技能目录：{relative}"));
        }
        if metadata.is_dir() {
            if depth + 1 > MAX_PROJECTION_DEPTH {
                return Err(format!("技能目录深度超过上限（{MAX_PROJECTION_DEPTH} 层）"));
            }
            collect_canonical_walk(root, &path, &relative, depth + 1, files, total)?;
        } else if metadata.is_file() {
            if files.len() >= MAX_PROJECTION_FILES {
                return Err(format!(
                    "技能目录文件数量超过上限（{MAX_PROJECTION_FILES} 个）"
                ));
            }
            if metadata.len() > MAX_SKILL_BYTES as u64 {
                return Err(format!("技能文件超过 512 KiB 上限：{relative}"));
            }
            *total = total
                .checked_add(metadata.len())
                .ok_or_else(|| "技能目录总大小超过上限".to_string())?;
            if *total > MAX_PROJECTION_TOTAL_BYTES {
                return Err(format!(
                    "技能目录总大小超过上限（{} MiB）",
                    MAX_PROJECTION_TOTAL_BYTES / (1024 * 1024)
                ));
            }
            let bytes = match crate::fsutil::read_capped(&path, MAX_SKILL_BYTES) {
                Ok(crate::fsutil::CappedRead::Loaded(bytes)) => bytes,
                Ok(crate::fsutil::CappedRead::TooLarge) => {
                    return Err(format!("技能文件超过 512 KiB 上限：{relative}"))
                }
                Ok(crate::fsutil::CappedRead::Missing) => {
                    return Err(format!("无法读取规范技能文件：{relative}"))
                }
                Err(error) => return Err(format!("无法读取规范技能文件：{error}")),
            };
            let hash = sha256_hex(&bytes);
            files.push(CanonicalFile {
                relative,
                bytes,
                hash,
            });
        } else {
            return Err(format!("规范技能目录包含非普通文件：{relative}"));
        }
    }
    Ok(())
}

fn workspace_id_matches(binding: &ProjectionBinding, workspace: &Path) -> bool {
    let Some(id) = binding.workspace_id.as_deref() else {
        return true;
    };
    if id == workspace.to_string_lossy() {
        return true;
    }
    fs::canonicalize(workspace)
        .ok()
        .is_some_and(|canonical| id == canonical.to_string_lossy())
}

/// Most specific local binding for a target in this workspace (sparse
/// workspace override wins over the global host binding).
fn effective_binding<'a>(
    bindings: &'a [ProjectionBinding],
    workspace: &Path,
    target: &str,
) -> Option<&'a ProjectionBinding> {
    bindings
        .iter()
        .filter(|binding| {
            binding.host_id == "local"
                && target_for_binding_scope(&binding.backend_id) == Some(target)
                && workspace_id_matches(binding, workspace)
        })
        .max_by_key(|binding| binding.workspace_id.is_some())
}

/// Plans a projection update. When `link` is true, directory links
/// (junction/symlink) are planned for new targets; if creating a link fails at
/// apply time the target falls back to a copy. Existing non-link directories
/// and user links are always Left alone.
pub fn plan_update_with_options(
    workspace: &Path,
    name: &str,
    trusted: bool,
    link: bool,
) -> Result<UpdatePlan, String> {
    if !valid_skill_name(name) {
        return Err("技能名称不合法".to_string());
    }
    if !trusted {
        return Err("工作区未受信任，不能投影技能".to_string());
    }
    let files = collect_canonical_files(workspace, name)?;
    plan_from_files(workspace, name, link, &files)
}

fn plan_from_files(
    workspace: &Path,
    name: &str,
    link: bool,
    files: &[CanonicalFile],
) -> Result<UpdatePlan, String> {
    let canonical_hash = files
        .iter()
        .find(|file| file.relative == "SKILL.md")
        .map(|file| file.hash.clone())
        .ok_or_else(|| "规范技能不存在".to_string())?;
    let mut entries = Vec::new();
    let canonical_rel = format!("{LIBRARY_SKILLS_DIR}/{name}");
    let bindings = load_bindings(workspace)?;
    for target in target_dirs() {
        let manifest = load_manifest(&manifest_path(workspace, target))?;
        let binding = effective_binding(&bindings, workspace, target);
        if binding.is_some_and(|binding| binding.state == "off") {
            entries.push(PlanEntry {
                target: target.to_string(),
                relative_file: name.to_string(),
                action: PlanAction::LeftAlone,
                reason: Some("投影绑定已关闭该目标".to_string()),
            });
            continue;
        }
        let target_link = match binding.map(|binding| binding.delivery.as_str()) {
            Some("junction") => true,
            Some("copy") => false,
            _ => link,
        };
        if target_link {
            if has_link_in_chain(workspace, Path::new(target)) {
                entries.push(PlanEntry {
                    target: target.to_string(),
                    relative_file: name.to_string(),
                    action: PlanAction::LeftAlone,
                    reason: Some("目标路径位于符号链接或 junction 内".to_string()),
                });
                continue;
            }
            let target_dir = workspace.join(target).join(name);
            let (action, reason) = match fs::symlink_metadata(&target_dir) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    (PlanAction::WillLink, None)
                }
                Err(_) => (PlanAction::LeftAlone, Some("无法读取目标目录".to_string())),
                Ok(metadata) => {
                    if is_link_metadata(&metadata)
                        && manifest.links.get(name).map(String::as_str)
                            == Some(canonical_rel.as_str())
                        && link_points_to_canonical(workspace, &target_dir, name)
                    {
                        (PlanAction::NoChange, None)
                    } else if is_link_metadata(&metadata) {
                        (
                            PlanAction::LeftAlone,
                            Some("目标链接指向已变化或不是司舵管理的链接".to_string()),
                        )
                    } else {
                        (
                            PlanAction::LeftAlone,
                            Some("目标位置已有同名文件夹，保持原样".to_string()),
                        )
                    }
                }
            };
            entries.push(PlanEntry {
                target: target.to_string(),
                relative_file: name.to_string(),
                action,
                reason,
            });
            continue;
        }
        for file in files {
            let relative_file = format!("{name}/{}", file.relative);
            let target_file = workspace.join(target).join(&relative_file);
            let relative_path = Path::new(target).join(&relative_file);
            let (action, reason) =
                if is_link_path(&target_file) || has_link_in_chain(workspace, &relative_path) {
                    (
                        PlanAction::LeftAlone,
                        Some("目标路径是符号链接".to_string()),
                    )
                } else {
                    match crate::fsutil::read_capped(&target_file, MAX_SKILL_BYTES) {
                        Ok(crate::fsutil::CappedRead::Missing) => (PlanAction::WillUpdate, None),
                        Ok(crate::fsutil::CappedRead::TooLarge) => (
                            PlanAction::LeftAlone,
                            Some("目标文件超过 512 KiB 上限".to_string()),
                        ),
                        Ok(crate::fsutil::CappedRead::Loaded(current)) => {
                            let current_hash = sha256_hex(&current);
                            if current_hash == file.hash {
                                (PlanAction::NoChange, None)
                            } else if manifest.files.get(&relative_file) == Some(&current_hash) {
                                // The copy is still exactly what Siduo wrote last time:
                                // untouched and safe to refresh.
                                (PlanAction::WillUpdate, None)
                            } else {
                                (
                                    PlanAction::LeftAlone,
                                    Some("用户修改过该副本或该文件不是司舵写入的".to_string()),
                                )
                            }
                        }
                        Err(_) => (PlanAction::LeftAlone, Some("无法读取目标文件".to_string())),
                    }
                };
            entries.push(PlanEntry {
                target: target.to_string(),
                relative_file,
                action,
                reason,
            });
        }
    }
    let file_hashes: Vec<(&str, &str)> = files
        .iter()
        .map(|file| (file.relative.as_str(), file.hash.as_str()))
        .collect();
    let material = serde_json::to_vec(&(name, &canonical_hash, &file_hashes, &entries))
        .map_err(|error| error.to_string())?;
    let digest = sha256_hex(&material);
    Ok(UpdatePlan {
        skill: name.to_string(),
        canonical_hash,
        entries,
        digest,
    })
}

fn backup_root(workspace: &Path) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    workspace
        .join(".siduo/backups/library")
        .join(stamp.to_string())
}

/// Recomputes the plan and refuses to write anything when it no longer matches
/// `expected_digest` (the user reviewed a different plan), otherwise applies it.
pub fn apply_plan(
    workspace: &Path,
    name: &str,
    expected_digest: &str,
    trusted: bool,
) -> Result<ApplyOutcome, String> {
    apply_plan_with_options(workspace, name, expected_digest, trusted, false)
}

fn canonical_inside(workspace: &Path, path: &Path) -> bool {
    let Ok(root) = fs::canonicalize(workspace) else {
        return false;
    };
    let Ok(resolved) = fs::canonicalize(path) else {
        return false;
    };
    resolved.starts_with(root)
}

/// True when the recorded directory link still resolves to the canonical skill
/// directory for `name` (a retargeted junction/symlink was modified by the user
/// and must not be treated as Siduo-owned).
fn link_points_to_canonical(workspace: &Path, target_dir: &Path, name: &str) -> bool {
    let expected = workspace.join(LIBRARY_SKILLS_DIR).join(name);
    let (Ok(expected), Ok(actual)) = (fs::canonicalize(expected), fs::canonicalize(target_dir))
    else {
        return false;
    };
    expected == actual && canonical_inside(workspace, &expected)
}

#[cfg(windows)]
fn create_dir_link(source: &Path, destination: &Path) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{GetLastError, HANDLE};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    };
    use windows_sys::Win32::System::Ioctl::FSCTL_SET_REPARSE_POINT;
    use windows_sys::Win32::System::IO::DeviceIoControl;

    const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
    let source = fs::canonicalize(source)?;
    let canonical_text = source.to_string_lossy().into_owned();
    // `canonicalize` returns the `\\?\` Win32 prefix; NT mount points expect
    // the `\??\` prefix with the path already normalized.
    let target_text = if let Some(rest) = canonical_text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = canonical_text.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        canonical_text
    };
    let substitute: Vec<u16> = format!(r"\??\{target_text}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let print: Vec<u16> = target_text
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let substitute_bytes = substitute.len() * 2;
    let print_bytes = print.len() * 2;
    let data_len = 8 + substitute_bytes + print_bytes;
    if data_len > u16::MAX as usize {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "junction target path is too long",
        ));
    }

    fs::create_dir(destination)?;
    let cleanup = |error: std::io::Error| {
        let _ = fs::remove_dir(destination);
        error
    };

    let mut buffer = Vec::with_capacity(8 + data_len);
    buffer.extend_from_slice(&IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes());
    buffer.extend_from_slice(&(data_len as u16).to_le_bytes());
    buffer.extend_from_slice(&0u16.to_le_bytes());
    buffer.extend_from_slice(&0u16.to_le_bytes());
    buffer.extend_from_slice(&((substitute_bytes - 2) as u16).to_le_bytes());
    buffer.extend_from_slice(&(substitute_bytes as u16).to_le_bytes());
    buffer.extend_from_slice(&((print_bytes - 2) as u16).to_le_bytes());
    for unit in &substitute {
        buffer.extend_from_slice(&unit.to_le_bytes());
    }
    for unit in &print {
        buffer.extend_from_slice(&unit.to_le_bytes());
    }

    let handle = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(destination)
        .map_err(cleanup)?;
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle.as_raw_handle() as HANDLE,
            FSCTL_SET_REPARSE_POINT,
            buffer.as_ptr() as *const core::ffi::c_void,
            buffer.len() as u32,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        let error = std::io::Error::from_raw_os_error(unsafe { GetLastError() } as i32);
        return Err(cleanup(error));
    }
    // Flush the directory handle before closing so the reparse point is durable.
    let mut handle = handle;
    let _ = handle.flush();
    Ok(())
}

/// Non-Windows counterpart: a plain symlink to the canonical source directory.
/// The destination must not exist, matching `fs::create_dir` on the Windows path.
#[cfg(unix)]
fn create_dir_link(source: &Path, destination: &Path) -> std::io::Result<()> {
    let source = fs::canonicalize(source)?;
    std::os::unix::fs::symlink(source, destination)
}

pub fn apply_plan_with_options(
    workspace: &Path,
    name: &str,
    expected_digest: &str,
    trusted: bool,
    link: bool,
) -> Result<ApplyOutcome, String> {
    apply_plan_with_link(
        workspace,
        name,
        expected_digest,
        trusted,
        link,
        |source, destination| create_dir_link(source, destination).is_ok(),
    )
}

/// Applies a plan using `create_link` for directory links; tests pass a
/// failing linker to exercise the copy fallback deterministically.
fn apply_plan_with_link(
    workspace: &Path,
    name: &str,
    expected_digest: &str,
    trusted: bool,
    link: bool,
    create_link: fn(&Path, &Path) -> bool,
) -> Result<ApplyOutcome, String> {
    let _guard = lock_library_writes();
    if !valid_skill_name(name) {
        return Err("技能名称不合法".to_string());
    }
    if !trusted {
        return Err("工作区未受信任，不能投影技能".to_string());
    }
    // Enumerate once and plan from that snapshot so the digest the user
    // reviewed covers every file that is about to be written.
    let files = collect_canonical_files(workspace, name)?;
    let plan = plan_from_files(workspace, name, link, &files)?;
    if plan.digest != expected_digest {
        return Err("Changed since you reviewed it".to_string());
    }
    let file_by_relative: BTreeMap<&str, &CanonicalFile> = files
        .iter()
        .map(|file| (file.relative.as_str(), file))
        .collect();
    let mut updated = 0;
    let mut linked = 0;
    let mut fallback_copied = 0;
    let mut skipped = 0;
    let name_prefix = format!("{name}/");
    let canonical_rel = format!("{LIBRARY_SKILLS_DIR}/{name}");
    let backup_batch = backup_root(workspace);
    let mut index = 0;
    while index < plan.entries.len() {
        let target = plan.entries[index].target.clone();
        let start = index;
        while index < plan.entries.len() && plan.entries[index].target == target {
            index += 1;
        }
        let group = &plan.entries[start..index];
        if group
            .iter()
            .any(|entry| entry.action == PlanAction::WillLink)
        {
            for entry in group {
                let target_dir = workspace.join(&entry.target).join(name);
                let canonical_dir = workspace.join(LIBRARY_SKILLS_DIR).join(name);
                let manifest_file = manifest_path(workspace, &entry.target);
                let mut manifest = load_manifest(&manifest_file)?;
                let parent_ok =
                    crate::fsutil::ensure_dir_under(workspace, &entry.target, "技能投影")
                        .map(|parent| canonical_inside(workspace, &parent))
                        .unwrap_or(false);
                let link_ok = parent_ok
                    && canonical_inside(workspace, &canonical_dir)
                    && create_link(&canonical_dir, &target_dir)
                    && link_points_to_canonical(workspace, &target_dir, name);
                if link_ok {
                    manifest.version = MANIFEST_VERSION;
                    manifest
                        .links
                        .insert(name.to_string(), canonical_rel.clone());
                    manifest
                        .files
                        .retain(|key, _| !key.starts_with(&name_prefix));
                    save_manifest(&manifest_file, &manifest)?;
                    linked += 1;
                    continue;
                }
                // Junction creation unavailable (e.g. missing privilege): fall
                // back to the default copy projection and write every file.
                if has_link_in_chain(workspace, Path::new(&entry.target)) {
                    return Err("技能投影目标位于符号链接或 junction 内，拒绝写入".to_string());
                }
                let parent = crate::fsutil::ensure_dir_under(workspace, &entry.target, "技能投影")?;
                if !canonical_inside(workspace, &parent) {
                    return Err("技能投影目标逃出了工作区，拒绝写入".to_string());
                }
                for file in &files {
                    let relative_file = format!("{name}/{}", file.relative);
                    let target_file = workspace.join(&entry.target).join(&relative_file);
                    backup_projected_file(
                        &backup_batch,
                        &entry.target,
                        &relative_file,
                        &target_file,
                    )?;
                    if let Some(parent) = target_file.parent() {
                        fs::create_dir_all(parent)
                            .map_err(|error| format!("无法创建投影目录：{error}"))?;
                    }
                    crate::fsutil::atomic_write(&target_file, &file.bytes)
                        .map_err(|error| format!("无法写入技能投影：{error}"))?;
                }
                manifest.links.remove(name);
                manifest.version = MANIFEST_VERSION;
                manifest
                    .files
                    .retain(|key, _| !key.starts_with(&name_prefix));
                for file in &files {
                    manifest
                        .files
                        .insert(format!("{name}/{}", file.relative), file.hash.clone());
                }
                save_manifest(&manifest_file, &manifest)?;
                fallback_copied += 1;
            }
            continue;
        }
        let mut changed = false;
        for entry in group {
            match entry.action {
                PlanAction::WillUpdate => {
                    let Some(relative_in_skill) = entry.relative_file.strip_prefix(&name_prefix)
                    else {
                        return Err(format!(
                            "技能投影计划条目路径不合法：{}",
                            entry.relative_file
                        ));
                    };
                    let Some(file) = file_by_relative.get(relative_in_skill) else {
                        return Err(format!(
                            "技能投影计划引用了不存在的文件：{}",
                            entry.relative_file
                        ));
                    };
                    let target_file = workspace.join(&entry.target).join(&entry.relative_file);
                    let manifest_file = manifest_path(workspace, &entry.target);
                    let mut manifest = load_manifest(&manifest_file)?;
                    backup_projected_file(
                        &backup_batch,
                        &entry.target,
                        &entry.relative_file,
                        &target_file,
                    )?;
                    if let Some(parent) = target_file.parent() {
                        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
                    }
                    crate::fsutil::atomic_write(&target_file, &file.bytes)
                        .map_err(|error| format!("无法写入技能投影：{error}"))?;
                    manifest.version = MANIFEST_VERSION;
                    manifest
                        .files
                        .insert(entry.relative_file.clone(), file.hash.clone());
                    save_manifest(&manifest_file, &manifest)?;
                    changed = true;
                }
                PlanAction::NoChange | PlanAction::LeftAlone => {}
                PlanAction::WillLink => unreachable!("link entries are handled above"),
            }
        }
        if changed {
            updated += 1;
        } else {
            skipped += 1;
        }
    }
    prune_library_backups(workspace);
    Ok(ApplyOutcome {
        updated,
        linked,
        fallback_copied,
        skipped,
    })
}

fn backup_projected_file(
    backup_batch: &Path,
    target: &str,
    relative_file: &str,
    target_file: &Path,
) -> Result<(), String> {
    let exists = fs::symlink_metadata(target_file).is_ok();
    if exists && !is_link_path(target_file) {
        let backup = backup_batch.join(target).join(relative_file);
        if let Some(parent) = backup.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        fs::copy(target_file, &backup).map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// Audit A8-6: `.siduo/backups/library/` gained one timestamped batch per
/// apply and was never cleaned, so long-term growth was unbounded. Keep the
/// newest batches and drop the rest; best effort — a cleanup failure must not
/// fail an apply that already succeeded.
const LIBRARY_BACKUP_BATCHES_KEPT: usize = 10;

fn prune_library_backups(workspace: &Path) {
    let Ok(entries) = fs::read_dir(workspace.join(".siduo/backups/library")) else {
        return;
    };
    let mut batches: Vec<(std::time::SystemTime, std::path::PathBuf)> = entries
        .flatten()
        .map(|entry| {
            let path = entry.path();
            let modified = entry
                .metadata()
                .and_then(|meta| meta.modified())
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            (modified, path)
        })
        .collect();
    if batches.len() <= LIBRARY_BACKUP_BATCHES_KEPT {
        return;
    }
    batches.sort_by_key(|(modified, _)| *modified);
    let excess = batches.len() - LIBRARY_BACKUP_BATCHES_KEPT;
    for (_, path) in batches.into_iter().take(excess) {
        let _ = fs::remove_dir_all(path);
    }
}

/// Removes only files recorded in the manifest whose current hash still
/// matches what Siduo wrote. Foreign or user-modified copies (and directories)
/// are left alone and counted.
pub fn remove_skill(workspace: &Path, name: &str) -> Result<RemoveOutcome, String> {
    let _guard = lock_library_writes();
    if !valid_skill_name(name) {
        return Err("技能名称不合法".to_string());
    }
    let name_prefix = format!("{name}/");
    let mut removed = 0;
    let mut retained_modified = 0;
    for target in target_dirs() {
        let manifest_file = manifest_path(workspace, target);
        let mut manifest = load_manifest(&manifest_file)?;
        let target_dir = workspace.join(target).join(name);
        if let Some(recorded_dir) = manifest.links.get(name).cloned() {
            let expected = format!("{LIBRARY_SKILLS_DIR}/{name}");
            let inside = target_dir
                .parent()
                .map(|parent| canonical_inside(workspace, parent))
                .unwrap_or(false);
            if recorded_dir == expected
                && is_link_path(&target_dir)
                && inside
                && link_points_to_canonical(workspace, &target_dir, name)
            {
                let _ = fs::remove_dir(&target_dir);
                if fs::symlink_metadata(&target_dir).is_err() {
                    manifest.links.remove(name);
                    save_manifest(&manifest_file, &manifest)?;
                    removed += 1;
                } else {
                    retained_modified += 1;
                }
            } else if fs::symlink_metadata(&target_dir).is_ok() {
                retained_modified += 1;
            }
            continue;
        }
        let recorded_keys: Vec<String> = manifest
            .files
            .keys()
            .filter(|key| key.starts_with(&name_prefix))
            .cloned()
            .collect();
        if recorded_keys.is_empty() {
            continue;
        }
        // A copy projection whose folder was replaced by a link/junction is
        // never traversed; keep it and the manifest records as retained.
        if is_link_path(&target_dir) {
            retained_modified += 1;
            continue;
        }
        let mut manifest_dirty = false;
        for key in &recorded_keys {
            let Some(relative) = key.strip_prefix(&name_prefix) else {
                continue;
            };
            if validate_skill_relative(relative).is_err() {
                retained_modified += 1;
                continue;
            }
            let Some(recorded) = manifest.files.get(key).cloned() else {
                continue;
            };
            let target_file = workspace.join(target).join(key);
            let relative_path = Path::new(target).join(key);
            if is_link_path(&target_file) || has_link_in_chain(workspace, &relative_path) {
                retained_modified += 1;
                continue;
            }
            match crate::fsutil::read_capped(&target_file, MAX_SKILL_BYTES) {
                Ok(crate::fsutil::CappedRead::Loaded(bytes)) if sha256_hex(&bytes) == recorded => {
                    fs::remove_file(&target_file).map_err(|error| error.to_string())?;
                    manifest.files.remove(key);
                    manifest_dirty = true;
                    removed += 1;
                }
                Ok(crate::fsutil::CappedRead::Missing) => {
                    // Stale record for a file the user already removed.
                    manifest.files.remove(key);
                    manifest_dirty = true;
                }
                _ => {
                    // Modified or oversized copy: keep it and its record.
                    retained_modified += 1;
                }
            }
        }
        if manifest_dirty {
            manifest.version = MANIFEST_VERSION;
            save_manifest(&manifest_file, &manifest)?;
        }
        // Count files that are not recorded in the manifest (user-added) and
        // clean up directories emptied by the deletions above.
        prune_projected_tree(&target_dir, &name_prefix, &manifest, &mut retained_modified)?;
    }
    Ok(RemoveOutcome {
        removed,
        retained_modified,
    })
}

fn prune_projected_tree(
    target_dir: &Path,
    name_prefix: &str,
    manifest: &ProjectionManifest,
    retained_modified: &mut usize,
) -> Result<(), String> {
    let Ok(metadata) = fs::symlink_metadata(target_dir) else {
        return Ok(());
    };
    if is_link_metadata(&metadata) || !metadata.is_dir() {
        return Ok(());
    }
    let mut dirs: Vec<PathBuf> = Vec::new();
    collect_projection_tree(
        target_dir,
        "",
        name_prefix,
        manifest,
        retained_modified,
        &mut dirs,
    )?;
    for dir in dirs {
        let _ = fs::remove_dir(&dir);
    }
    let _ = fs::remove_dir(target_dir);
    Ok(())
}

fn collect_projection_tree(
    dir: &Path,
    prefix: &str,
    name_prefix: &str,
    manifest: &ProjectionManifest,
    retained_modified: &mut usize,
    dirs: &mut Vec<PathBuf>,
) -> Result<(), String> {
    let read_dir = match fs::read_dir(dir) {
        Ok(read_dir) => read_dir,
        Err(_) => return Ok(()),
    };
    for entry in read_dir.flatten() {
        let path = entry.path();
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        let file_name = entry.file_name().to_string_lossy().into_owned();
        let relative = if prefix.is_empty() {
            file_name
        } else {
            format!("{prefix}/{file_name}")
        };
        let key = format!("{name_prefix}{relative}");
        if is_link_metadata(&metadata) {
            // Never follow user links/junctions; count them as retained unless
            // they are a recorded entry already counted above.
            if is_directory_metadata(&metadata) {
                let dir_prefix = format!("{key}/");
                let has_recorded = manifest
                    .files
                    .keys()
                    .any(|record| record.starts_with(&dir_prefix));
                if !has_recorded {
                    *retained_modified += 1;
                }
            } else if !manifest.files.contains_key(&key) {
                *retained_modified += 1;
            }
            continue;
        }
        if metadata.is_dir() {
            collect_projection_tree(
                &path,
                &relative,
                name_prefix,
                manifest,
                retained_modified,
                dirs,
            )?;
            // Push after the children so the deepest directories are removed
            // first and empty parents can then be removed too.
            dirs.push(path);
        } else if metadata.is_file() && !manifest.files.contains_key(&key) {
            *retained_modified += 1;
        }
    }
    Ok(())
}

pub fn list_skills_at(base: &Path) -> Vec<String> {
    let root = base.join(LIBRARY_SKILLS_DIR);
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            (valid_skill_name(&name) && entry.path().join("SKILL.md").is_file()).then_some(name)
        })
        .collect();
    names.sort();
    names
}

pub fn list_skills(workspace: &Path) -> Vec<String> {
    list_skills_at(workspace)
}

#[allow(dead_code)]
pub const SIDUO_STUB_SKILL: &str = "siduo-guide";

/// Stub skill content generated from the same guide as the `siduo_guide` MCP
/// tool, so the version always matches.
#[allow(dead_code)]
pub fn siduo_stub_markdown() -> String {
    format!(
        "---\nname: {SIDUO_STUB_SKILL}\ndescription: Siduo shared capabilities (v{})\n---\n\n{}\n",
        crate::siduo_mcp::GUIDE_VERSION,
        crate::siduo_mcp::guide().markdown
    )
}

/// Resolves a granted backend's preset: the bundled backend is goose; external
/// profiles use their declared preset, or the transport-based inference in
/// `backend::effective_preset` for legacy profiles saved before `preset` was
/// recorded. Arbitrary instance ids never map to a directory.
fn projection_preset(
    backend_id: &str,
    profiles: &[crate::backend::BackendProfile],
) -> Option<&'static str> {
    if backend_id == crate::backend::BUNDLED_ID {
        return Some("goose");
    }
    let profile = profiles.iter().find(|profile| profile.id == backend_id)?;
    crate::backend::effective_preset(profile)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
pub struct StubOutcome {
    pub projected: usize,
    pub removed: usize,
    pub retained_modified: usize,
}

/// Projects the Siduo capability stub only into targets of backends granted
/// the Siduo MCP server, resolved from each backend's declared preset, and
/// removes it when the grant is revoked. Like normal projections, only
/// untouched Siduo-owned copies are ever replaced/removed.
#[allow(dead_code)]
pub fn sync_siduo_stub(
    workspace: &Path,
    granted_backends: &[String],
    profiles: &[crate::backend::BackendProfile],
    trusted: bool,
) -> Result<StubOutcome, String> {
    let _guard = lock_library_writes();
    if !trusted {
        return Err("工作区未受信任，不能投影技能".to_string());
    }
    let granted: std::collections::BTreeSet<&'static str> = granted_backends
        .iter()
        .filter_map(|backend| projection_preset(backend, profiles))
        .filter_map(target_for_preset)
        .collect();
    let content = siduo_stub_markdown();
    let content_hash = sha256_hex(content.as_bytes());
    let relative_file = format!("{SIDUO_STUB_SKILL}/SKILL.md");
    let mut projected = 0;
    let mut removed = 0;
    let mut retained_modified = 0;
    for target in target_dirs() {
        let manifest_file = manifest_path(workspace, target);
        let mut manifest = load_manifest(&manifest_file)?;
        let target_file = workspace.join(target).join(&relative_file);
        let should_project = granted.contains(target);
        let recorded = manifest.files.get(&relative_file).cloned();
        if should_project {
            if is_symlink(&target_file)
                || has_link_in_chain(workspace, &Path::new(target).join(&relative_file))
            {
                continue;
            }
            let unchanged_owned = match crate::fsutil::read_capped(&target_file, MAX_SKILL_BYTES) {
                Ok(crate::fsutil::CappedRead::Missing) => true,
                Ok(crate::fsutil::CappedRead::Loaded(current)) => {
                    let current_hash = sha256_hex(&current);
                    current_hash == content_hash
                        || recorded.as_deref() == Some(current_hash.as_str())
                }
                Ok(crate::fsutil::CappedRead::TooLarge) | Err(_) => false,
            };
            if !unchanged_owned {
                continue;
            }
            if let Some(parent) = target_file.parent() {
                fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            }
            crate::fsutil::atomic_write(&target_file, content.as_bytes())
                .map_err(|error| error.to_string())?;
            manifest
                .files
                .insert(relative_file.clone(), content_hash.clone());
            save_manifest(&manifest_file, &manifest)?;
            projected += 1;
        } else if let Some(recorded_hash) = recorded {
            let untouched = matches!(
                crate::fsutil::read_capped(&target_file, MAX_SKILL_BYTES),
                Ok(crate::fsutil::CappedRead::Loaded(bytes))
                    if sha256_hex(&bytes) == recorded_hash
            );
            if untouched && !is_symlink(&target_file) {
                fs::remove_file(&target_file).map_err(|error| error.to_string())?;
                manifest.files.remove(&relative_file);
                save_manifest(&manifest_file, &manifest)?;
                removed += 1;
            } else if target_file.exists() {
                retained_modified += 1;
            }
        }
    }
    Ok(StubOutcome {
        projected,
        removed,
        retained_modified,
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySkillDetail {
    pub name: String,
    pub description: String,
    pub content: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySkillInput {
    pub name: String,
    pub description: String,
    pub content: String,
    #[serde(default)]
    pub create: bool,
}

fn validate_canonical_skill_input(
    name: &str,
    description: &str,
    content: &str,
) -> Result<(String, String, String), String> {
    if !valid_skill_name(name) {
        return Err("技能名称不合法".to_string());
    }
    let description = description.trim();
    if description.is_empty() {
        return Err("技能描述不能为空".to_string());
    }
    if description.chars().any(char::is_control) {
        return Err("技能描述不能包含控制字符".to_string());
    }
    if description.chars().count() > 2048 {
        return Err("技能描述过长".to_string());
    }
    let content = content.trim();
    if content.is_empty() {
        return Err("共享技能内容不能为空".to_string());
    }
    if content.len() > MAX_SKILL_BYTES {
        return Err("共享技能内容超过 512 KiB".to_string());
    }
    Ok((
        name.to_string(),
        description.to_string(),
        content.to_string(),
    ))
}

fn resolve_canonical_skill_dir_at(base: &Path, name: &str) -> Result<PathBuf, String> {
    if !valid_skill_name(name) {
        return Err("技能名称不合法".to_string());
    }
    let root = crate::fsutil::existing_dir_under(base, LIBRARY_SKILLS_DIR, "共享技能库")?
        .ok_or_else(|| "规范技能不存在".to_string())?;
    let dir = root.join(name);
    if is_link_path(&dir) {
        return Err("规范技能目录包含链接或 junction，拒绝访问".to_string());
    }
    if !dir.exists() {
        return Err("规范技能不存在".to_string());
    }
    let canonical_root = root
        .canonicalize()
        .map_err(|error| format!("无法读取规范技能目录：{error}"))?;
    let canonical_dir = dir
        .canonicalize()
        .map_err(|error| format!("无法读取规范技能目录：{error}"))?;
    if !canonical_dir.starts_with(&canonical_root)
        || canonical_dir.parent() != Some(canonical_root.as_path())
    {
        return Err("规范技能目录逃出了工作区".to_string());
    }
    if !canonical_dir.is_dir() || !is_regular_file(&canonical_dir.join("SKILL.md")) {
        return Err("规范技能不存在".to_string());
    }
    Ok(canonical_dir)
}

fn get_canonical_skill_at(base: &Path, name: &str) -> Result<LibrarySkillDetail, String> {
    let dir = resolve_canonical_skill_dir_at(base, name)?;
    let bytes = match crate::fsutil::read_capped(&dir.join("SKILL.md"), MAX_SKILL_BYTES) {
        Ok(crate::fsutil::CappedRead::Loaded(bytes)) => bytes,
        Ok(crate::fsutil::CappedRead::TooLarge) => {
            return Err("共享技能文件超过 512 KiB".to_string())
        }
        Ok(crate::fsutil::CappedRead::Missing) => return Err("规范技能不存在".to_string()),
        Err(error) => return Err(format!("无法读取规范技能文件：{error}")),
    };
    let raw = String::from_utf8(bytes).map_err(|_| "规范技能文件不是 UTF-8 文本".to_string())?;
    let (_, description, content, _) = crate::native_skills::parse_frontmatter(&raw, name);
    Ok(LibrarySkillDetail {
        name: name.to_string(),
        description,
        content,
    })
}

fn save_canonical_skill_at(
    base: &Path,
    name: &str,
    description: &str,
    content: &str,
    create: bool,
) -> Result<LibrarySkillDetail, String> {
    let (name, description, content) = validate_canonical_skill_input(name, description, content)?;
    let _guard = lock_library_writes();
    if create {
        let root = crate::fsutil::ensure_dir_under(base, LIBRARY_SKILLS_DIR, "共享技能库")?;
        let dir = root.join(&name);
        if is_link_path(&dir) {
            return Err("技能目录是符号链接或 junction".to_string());
        }
        if dir.exists() {
            return Err("同名共享技能已存在".to_string());
        }
        let text = crate::native_skills::render_markdown(
            &name,
            &description,
            &content,
            &serde_json::Map::new(),
        )?;
        if text.len() > MAX_SKILL_BYTES {
            return Err("共享技能文件超过 512 KiB".to_string());
        }
        fs::create_dir(&dir).map_err(|error| format!("无法创建共享技能目录：{error}"))?;
        let write_result = crate::fsutil::atomic_write(&dir.join("SKILL.md"), text.as_bytes())
            .map_err(|error| format!("无法写入共享技能：{error}"));
        if let Err(error) = write_result {
            let _ = fs::remove_dir(&dir);
            return Err(error);
        }
        return Ok(LibrarySkillDetail {
            name,
            description,
            content,
        });
    }
    let dir = resolve_canonical_skill_dir_at(base, &name)?;
    let bytes = match crate::fsutil::read_capped(&dir.join("SKILL.md"), MAX_SKILL_BYTES) {
        Ok(crate::fsutil::CappedRead::Loaded(bytes)) => bytes,
        Ok(crate::fsutil::CappedRead::TooLarge) => {
            return Err("共享技能文件超过 512 KiB".to_string())
        }
        Ok(crate::fsutil::CappedRead::Missing) => return Err("规范技能不存在".to_string()),
        Err(error) => return Err(format!("无法读取规范技能文件：{error}")),
    };
    let raw = String::from_utf8(bytes).map_err(|_| "规范技能文件不是 UTF-8 文本".to_string())?;
    let (_, _, _, properties) = crate::native_skills::parse_frontmatter(&raw, &name);
    let text = crate::native_skills::render_markdown(&name, &description, &content, &properties)?;
    if text.len() > MAX_SKILL_BYTES {
        return Err("共享技能文件超过 512 KiB".to_string());
    }
    crate::fsutil::atomic_write(&dir.join("SKILL.md"), text.as_bytes())
        .map_err(|error| format!("无法写入共享技能：{error}"))?;
    Ok(LibrarySkillDetail {
        name,
        description,
        content,
    })
}

fn remove_canonical_skill_tree_no_follow(dir: &Path) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|error| format!("无法删除共享技能目录：{error}"))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("无法删除共享技能目录：{error}"))?;
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path)
            .map_err(|error| format!("无法删除共享技能目录：{error}"))?;
        if is_link_metadata(&metadata) {
            if is_directory_metadata(&metadata) {
                fs::remove_dir(&path).map_err(|error| format!("无法删除共享技能目录：{error}"))?;
            } else {
                fs::remove_file(&path).map_err(|error| format!("无法删除共享技能目录：{error}"))?;
            }
        } else if metadata.is_dir() {
            remove_canonical_skill_tree_no_follow(&path)?;
        } else {
            fs::remove_file(&path).map_err(|error| format!("无法删除共享技能目录：{error}"))?;
        }
    }
    fs::remove_dir(dir).map_err(|error| format!("无法删除共享技能目录：{error}"))
}

fn delete_canonical_skill_at(base: &Path, name: &str) -> Result<(), String> {
    let dir = resolve_canonical_skill_dir_at(base, name)?;
    let dir = dir.canonicalize().map_err(|error| error.to_string())?;
    let _guard = lock_library_writes();
    remove_canonical_skill_tree_no_follow(&dir)
}

fn delete_canonical_skill(workspace: &Path, name: &str) -> Result<(), String> {
    let _ = resolve_canonical_skill_dir_at(workspace, name)?;
    remove_skill(workspace, name)?;
    delete_canonical_skill_at(workspace, name)
}

fn get_canonical_skill(workspace: &Path, name: &str) -> Result<LibrarySkillDetail, String> {
    get_canonical_skill_at(workspace, name)
}

fn save_canonical_skill(
    workspace: &Path,
    name: &str,
    description: &str,
    content: &str,
    create: bool,
) -> Result<LibrarySkillDetail, String> {
    save_canonical_skill_at(workspace, name, description, content, create)
}

fn copy_global_skill_to_workspace_at(
    global_base: &Path,
    workspace: &Path,
    name: &str,
) -> Result<(), String> {
    if !valid_skill_name(name) {
        return Err("技能名称不合法".to_string());
    }
    let files = collect_canonical_files_at(global_base, name)?;
    let _guard = lock_library_writes();
    let root = crate::fsutil::ensure_dir_under(workspace, LIBRARY_SKILLS_DIR, "共享技能库")?;
    let target_dir = root.join(name);
    if is_link_path(&target_dir) {
        return Err("技能目录是符号链接或 junction".to_string());
    }
    if target_dir.exists() {
        return Err("同名共享技能已存在".to_string());
    }
    fs::create_dir(&target_dir).map_err(|error| format!("无法创建共享技能目录：{error}"))?;
    let result = (|| -> Result<(), String> {
        for file in &files {
            validate_skill_relative(&file.relative)?;
            let mut target = target_dir.clone();
            for part in file.relative.split('/') {
                target.push(part);
            }
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)
                    .map_err(|error| format!("无法创建共享技能目录：{error}"))?;
            }
            crate::fsutil::atomic_write(&target, &file.bytes)
                .map_err(|error| format!("无法写入共享技能：{error}"))?;
        }
        Ok(())
    })();
    if let Err(error) = result {
        let _ = remove_canonical_skill_tree_no_follow(&target_dir);
        return Err(error);
    }
    Ok(())
}

fn user_home_base() -> Result<PathBuf, String> {
    dirs::home_dir().ok_or_else(|| "无法定位用户目录".to_string())
}

#[tauri::command]
pub fn library_skill_get(
    workspace: String,
    skill: String,
    state: tauri::State<'_, crate::goose::BackendState>,
) -> Result<LibrarySkillDetail, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    require_trusted_library_workspace(&state, &workspace, "读取共享技能")?;
    get_canonical_skill(Path::new(&workspace), &skill)
}

#[tauri::command]
pub fn library_skill_save(
    workspace: String,
    input: LibrarySkillInput,
    state: tauri::State<'_, crate::goose::BackendState>,
) -> Result<LibrarySkillDetail, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    require_trusted_library_workspace(&state, &workspace, "保存共享技能")?;
    save_canonical_skill(
        Path::new(&workspace),
        &input.name,
        &input.description,
        &input.content,
        input.create,
    )
}

#[tauri::command]
pub fn library_skill_delete(
    workspace: String,
    skill: String,
    state: tauri::State<'_, crate::goose::BackendState>,
) -> Result<(), String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    require_trusted_library_workspace(&state, &workspace, "删除共享技能")?;
    delete_canonical_skill(Path::new(&workspace), &skill)
}

#[tauri::command]
pub fn library_global_skill_list(
    state: tauri::State<'_, crate::goose::BackendState>,
) -> Result<Vec<String>, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    crate::workspace_scope::require_local_scope(&state)?;
    Ok(list_skills_at(&user_home_base()?))
}

#[tauri::command]
pub fn library_global_skill_get(
    skill: String,
    state: tauri::State<'_, crate::goose::BackendState>,
) -> Result<LibrarySkillDetail, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    crate::workspace_scope::require_local_scope(&state)?;
    get_canonical_skill_at(&user_home_base()?, &skill)
}

#[tauri::command]
pub fn library_global_skill_save(
    input: LibrarySkillInput,
    state: tauri::State<'_, crate::goose::BackendState>,
) -> Result<LibrarySkillDetail, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    crate::workspace_scope::require_local_scope(&state)?;
    save_canonical_skill_at(
        &user_home_base()?,
        &input.name,
        &input.description,
        &input.content,
        input.create,
    )
}

#[tauri::command]
pub fn library_global_skill_delete(
    skill: String,
    state: tauri::State<'_, crate::goose::BackendState>,
) -> Result<(), String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    crate::workspace_scope::require_local_scope(&state)?;
    delete_canonical_skill_at(&user_home_base()?, &skill)
}

#[tauri::command]
pub fn library_global_skill_copy_to_workspace(
    workspace: String,
    skill: String,
    state: tauri::State<'_, crate::goose::BackendState>,
) -> Result<(), String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    require_trusted_library_workspace(&state, &workspace, "复制全局共享技能")?;
    copy_global_skill_to_workspace_at(&user_home_base()?, Path::new(&workspace), &skill)
}

fn workspace_trusted(state: &crate::goose::BackendState, workspace: &str) -> bool {
    crate::workspace_trust::is_trusted(&state.home, workspace)
}

/// Shared workspace guard for library read/plan commands: the caller-supplied
/// workspace must be local (not an SSH/remote session) and must match the
/// active workspace root.
fn require_library_workspace(
    state: &crate::goose::BackendState,
    workspace: &str,
) -> Result<(), String> {
    crate::workspace_scope::require_local_scope(state)?;
    crate::workspace::require_active_workspace(state, workspace)
}

/// Guard for library commands that write or execute workspace-controlled
/// content: the workspace guard plus an explicit trusted-workspace decision
/// before any path inspection.
fn require_trusted_library_workspace(
    state: &crate::goose::BackendState,
    workspace: &str,
    action: &str,
) -> Result<(), String> {
    require_library_workspace(state, workspace)?;
    crate::workspace_trust::require_trusted(&state.home, workspace, action)
}

/// Backends on the local host whose Siduo MCP grant is currently on.
pub fn granted_siduo_backends(root: &Path) -> Vec<String> {
    crate::mcp_registry::load_grants(root)
        .map(|grants| {
            grants
                .grants
                .iter()
                .filter(|grant| {
                    grant.host_id == "local"
                        && grant.server_id == crate::siduo_mcp::SIDUO_SERVER_ID
                        && grant.state == "on"
                        && grant.workspace_id.is_none()
                })
                .map(|grant| grant.backend_id.clone())
                .collect()
        })
        .unwrap_or_default()
}

/// Syncs the `siduo-guide` stub skill for the current Siduo MCP grants.
/// Best-effort from the UI: untrusted workspaces are refused and unchanged.
#[tauri::command]
pub fn siduo_stub_sync(
    workspace: String,
    state: tauri::State<'_, crate::goose::BackendState>,
) -> Result<StubOutcome, String> {
    crate::features::require(crate::features::SIDUO_MCP)?;
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    require_trusted_library_workspace(&state, &workspace, "在工作区投影技能")?;
    let root = crate::data_root()?;
    let backends = crate::backend::load(&root).unwrap_or_default();
    sync_siduo_stub(
        Path::new(&workspace),
        &granted_siduo_backends(&root),
        &backends.profiles,
        true,
    )
}

#[tauri::command]
pub fn library_list(
    workspace: String,
    state: tauri::State<'_, crate::goose::BackendState>,
) -> Result<Vec<String>, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    require_library_workspace(&state, &workspace)?;
    Ok(list_skills(Path::new(&workspace)))
}

#[tauri::command]
pub fn library_plan(
    workspace: String,
    skill: String,
    junction: Option<bool>,
    state: tauri::State<'_, crate::goose::BackendState>,
) -> Result<UpdatePlan, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    require_library_workspace(&state, &workspace)?;
    let trusted = workspace_trusted(&state, &workspace);
    if junction.unwrap_or(false) {
        plan_update_with_options(Path::new(&workspace), &skill, trusted, true)
    } else {
        plan_update(Path::new(&workspace), &skill, trusted)
    }
}

#[tauri::command]
pub fn library_apply(
    workspace: String,
    skill: String,
    digest: String,
    junction: Option<bool>,
    state: tauri::State<'_, crate::goose::BackendState>,
) -> Result<ApplyOutcome, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    require_trusted_library_workspace(&state, &workspace, "在工作区投影技能")?;
    let trusted = workspace_trusted(&state, &workspace);
    if junction.unwrap_or(false) {
        apply_plan_with_options(Path::new(&workspace), &skill, &digest, trusted, true)
    } else {
        apply_plan(Path::new(&workspace), &skill, &digest, trusted)
    }
}

#[tauri::command]
pub fn library_remove(
    workspace: String,
    skill: String,
    state: tauri::State<'_, crate::goose::BackendState>,
) -> Result<RemoveOutcome, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    // Removal writes into the projection targets, so it requires the same
    // local-scope, active-root and workspace-trust gates as plan/apply/stub.
    require_trusted_library_workspace(&state, &workspace, "从工作区移除技能投影")?;
    remove_skill(Path::new(&workspace), &skill)
}

#[tauri::command]
pub fn library_bindings_list(
    workspace: String,
    state: tauri::State<'_, crate::goose::BackendState>,
) -> Result<Vec<ProjectionBinding>, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    require_library_workspace(&state, &workspace)?;
    load_bindings(Path::new(&workspace))
}

#[tauri::command]
pub fn library_binding_set(
    workspace: String,
    binding: ProjectionBinding,
    state: tauri::State<'_, crate::goose::BackendState>,
) -> Result<Vec<ProjectionBinding>, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    require_library_workspace(&state, &workspace)?;
    set_binding(Path::new(&workspace), binding)
}

/// Copies a canonical skill to the active trusted local workspace root.
///
/// Until a destination-root approval flow exists for synced remote folders,
/// `destination` is intentionally restricted to the active workspace root:
/// this command has no UI caller today, and accepting an arbitrary write root
/// from the renderer would let it write outside the workspace. A future remote
/// copy flow must add an explicit, user-confirmed destination root first.
#[tauri::command]
pub fn library_copy_remote(
    workspace: String,
    skill: String,
    destination: String,
    state: tauri::State<'_, crate::goose::BackendState>,
) -> Result<String, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    require_trusted_library_workspace(&state, &workspace, "复制工作区技能")?;
    crate::workspace::require_active_workspace(&state, &destination)?;
    copy_skill_to_remote(Path::new(&workspace), &skill, Path::new(&destination))
        .map(|path| path.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_workspace(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "siduo-library-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(canonical_skill_path(&root, "demo").parent().unwrap()).unwrap();
        fs::write(canonical_skill_path(&root, "demo"), "first version").unwrap();
        root
    }

    #[test]
    fn plan_apply_no_change_update_backup_and_digest_mismatch() {
        let root = temp_workspace("plan");
        let plan = plan_update(&root, "demo", true).unwrap();
        assert_eq!(plan.entries.len(), 2);
        assert!(plan
            .entries
            .iter()
            .all(|entry| entry.action == PlanAction::WillUpdate));
        assert!(apply_plan(&root, "demo", "wrong", true).is_err());

        let outcome = apply_plan(&root, "demo", &plan.digest, true).unwrap();
        assert_eq!(outcome.updated, 2);
        for target in target_dirs() {
            let target_file = root.join(target).join("demo/SKILL.md");
            assert_eq!(fs::read_to_string(&target_file).unwrap(), "first version");
            let manifest = load_manifest(&manifest_path(&root, target)).unwrap();
            assert!(manifest.files.contains_key("demo/SKILL.md"));
        }
        let again = plan_update(&root, "demo", true).unwrap();
        assert!(again
            .entries
            .iter()
            .all(|entry| entry.action == PlanAction::NoChange));

        // Updating the canonical skill refreshes untouched copies, backs them up.
        fs::write(canonical_skill_path(&root, "demo"), "second version").unwrap();
        let update = plan_update(&root, "demo", true).unwrap();
        assert!(update
            .entries
            .iter()
            .all(|entry| entry.action == PlanAction::WillUpdate));
        let outcome = apply_plan(&root, "demo", &update.digest, true).unwrap();
        assert_eq!(outcome.updated, 2);
        assert_eq!(
            fs::read_to_string(root.join(".agents/skills/demo/SKILL.md")).unwrap(),
            "second version"
        );
        let backup_batches: Vec<PathBuf> = fs::read_dir(root.join(".siduo/backups/library"))
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .collect();
        assert_eq!(backup_batches.len(), 1, "one apply uses one backup batch");
        let batch = &backup_batches[0];
        assert_eq!(
            fs::read_to_string(batch.join(".agents/skills/demo/SKILL.md")).unwrap(),
            "first version"
        );
        assert_eq!(
            fs::read_to_string(batch.join(".claude/skills/demo/SKILL.md")).unwrap(),
            "first version"
        );
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn user_modified_or_foreign_copies_are_left_alone_and_kept_on_remove() {
        let root = temp_workspace("left-alone");
        let plan = plan_update(&root, "demo", true).unwrap();
        apply_plan(&root, "demo", &plan.digest, true).unwrap();
        let foreign = root.join(".claude/skills/demo/SKILL.md");
        fs::write(&foreign, "my own edit").unwrap();

        // Canonical change: untouched .agents copy updates, edited .claude copy stays.
        fs::write(canonical_skill_path(&root, "demo"), "v2").unwrap();
        let update = plan_update(&root, "demo", true).unwrap();
        let claude = update
            .entries
            .iter()
            .find(|entry| entry.target == ".claude/skills")
            .unwrap();
        assert_eq!(claude.action, PlanAction::LeftAlone);
        apply_plan(&root, "demo", &update.digest, true).unwrap();
        assert_eq!(fs::read_to_string(&foreign).unwrap(), "my own edit");

        // Remove deletes the untouched copy and keeps the modified one.
        let outcome = remove_skill(&root, "demo").unwrap();
        assert_eq!(outcome.removed, 1);
        assert_eq!(outcome.retained_modified, 1);
        assert!(!root.join(".agents/skills/demo/SKILL.md").exists());
        assert_eq!(fs::read_to_string(&foreign).unwrap(), "my own edit");
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn siduo_stub_matches_guide_version_and_follows_mcp_grant() {
        let root = temp_workspace("stub");
        let markdown = siduo_stub_markdown();
        assert!(markdown.contains(crate::siduo_mcp::GUIDE_VERSION));
        assert!(markdown.contains("siduo_guide"));

        let claude_profile = crate::backend::BackendProfile {
            id: "my-claude".to_string(),
            name: "Claude Code".to_string(),
            transport: crate::backend::BackendTransport::Stdio {
                command: "claude".to_string(),
                args: Vec::new(),
                cwd: String::new(),
                env_names: Vec::new(),
            },
            trusted_hash: None,
            preset: Some("claude-code".to_string()),
        };
        let unknown_profile = crate::backend::BackendProfile {
            id: "custom".to_string(),
            name: "Custom".to_string(),
            transport: crate::backend::BackendTransport::Stdio {
                command: "custom".to_string(),
                args: Vec::new(),
                cwd: String::new(),
                env_names: Vec::new(),
            },
            trusted_hash: None,
            preset: None,
        };
        let profiles = vec![claude_profile, unknown_profile];

        // A profile id that is not the preset id still projects via its
        // declared preset (claude-code -> .claude/skills).
        let outcome = sync_siduo_stub(&root, &["my-claude".to_string()], &profiles, true).unwrap();
        assert_eq!(outcome.projected, 1);
        let claude_stub = root.join(".claude/skills/siduo-guide/SKILL.md");
        assert!(claude_stub.exists());
        assert!(!root.join(".agents/skills/siduo-guide/SKILL.md").exists());

        // An undeclared preset maps to no verified directory, even if granted.
        let outcome = sync_siduo_stub(&root, &["custom".to_string()], &profiles, true).unwrap();
        assert_eq!(outcome.projected, 0);
        assert_eq!(outcome.removed, 1);
        assert!(!claude_stub.exists());

        // The bundled backend declares the goose preset -> .agents/skills.
        let outcome = sync_siduo_stub(&root, &["bundled".to_string()], &profiles, true).unwrap();
        assert_eq!(outcome.projected, 1);
        assert!(root.join(".agents/skills/siduo-guide/SKILL.md").exists());

        // A user-modified stub is kept after revocation.
        let agents_stub = root.join(".agents/skills/siduo-guide/SKILL.md");
        fs::write(&agents_stub, "edited by user").unwrap();
        let outcome = sync_siduo_stub(&root, &[], &profiles, true).unwrap();
        assert_eq!(outcome.removed, 0);
        assert_eq!(outcome.retained_modified, 1);
        assert_eq!(fs::read_to_string(&agents_stub).unwrap(), "edited by user");
        assert!(sync_siduo_stub(&root, &["my-claude".to_string()], &profiles, false).is_err());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn legacy_profile_without_preset_projects_through_transport_inference() {
        let root = temp_workspace("stub-legacy");
        let claude_args = crate::backend_presets::BACKEND_PRESETS
            .iter()
            .find(|preset| preset.id == "claude-code")
            .unwrap()
            .args;
        let legacy = crate::backend::BackendProfile {
            id: "my-claude".to_string(),
            name: "Claude Code".to_string(),
            transport: crate::backend::BackendTransport::Stdio {
                command: "C:\\node.exe".to_string(),
                args: claude_args.iter().map(|arg| arg.to_string()).collect(),
                cwd: String::new(),
                env_names: Vec::new(),
            },
            trusted_hash: None,
            preset: None,
        };
        let outcome = sync_siduo_stub(&root, &["my-claude".to_string()], &[legacy], true).unwrap();
        assert_eq!(outcome.projected, 1);
        assert!(root.join(".claude/skills/siduo-guide/SKILL.md").exists());
        assert!(!root.join(".agents/skills/siduo-guide/SKILL.md").exists());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn granted_siduo_backends_only_lists_active_local_host_grants() {
        let root = temp_workspace("granted-siduo");
        assert!(granted_siduo_backends(&root).is_empty());
        let entry = crate::siduo_mcp::builtin_siduo_entry();
        crate::mcp_registry::upsert_entry(&root, entry).unwrap();
        crate::mcp_registry::grant_set(
            &root,
            "local",
            "claude-code",
            None,
            crate::siduo_mcp::SIDUO_SERVER_ID,
            None,
        )
        .unwrap();
        // Workspace-scoped grants are not projected into every workspace.
        crate::mcp_registry::grant_set(
            &root,
            "local",
            "bundled",
            Some("ws-1".to_string()),
            crate::siduo_mcp::SIDUO_SERVER_ID,
            None,
        )
        .unwrap();
        assert_eq!(
            granted_siduo_backends(&root),
            vec!["claude-code".to_string()]
        );
        crate::mcp_registry::grant_clear(
            &root,
            "local",
            "claude-code",
            None,
            crate::siduo_mcp::SIDUO_SERVER_ID,
        )
        .unwrap();
        assert!(granted_siduo_backends(&root).is_empty());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn canonical_library_skill_crud_preserves_frontmatter_and_cleans_projections() {
        let root = temp_workspace("canonical-crud");
        let created =
            save_canonical_skill(&root, "review", "当审查时使用", "first body", true).unwrap();
        assert_eq!(created.name, "review");
        let path = canonical_skill_path(&root, "review");
        assert!(fs::read_to_string(&path).unwrap().contains("first body"));

        fs::write(
            &path,
            "---\nname: review\ndescription: old\nmodel: haiku\n---\n\nold body\n",
        )
        .unwrap();
        let updated =
            save_canonical_skill(&root, "review", "new description", "new body", false).unwrap();
        assert_eq!(updated.description, "new description");
        let raw = fs::read_to_string(&path).unwrap();
        assert!(
            raw.contains("model: haiku"),
            "unknown frontmatter was lost: {raw}"
        );
        assert!(raw.contains("new description"));
        assert!(raw.contains("new body"));
        let detail = get_canonical_skill(&root, "review").unwrap();
        assert_eq!(detail.content, "new body");

        assert!(save_canonical_skill(&root, "review", "d", "c", true).is_err());
        assert!(save_canonical_skill(&root, "bad name", "d", "c", true).is_err());
        assert!(save_canonical_skill(&root, "ok", " ", "c", true).is_err());
        assert!(save_canonical_skill(&root, "ok", "d", " ", true).is_err());

        let plan = plan_update(&root, "demo", true).unwrap();
        apply_plan(&root, "demo", &plan.digest, true).unwrap();
        let projected = root.join(".agents/skills/demo/SKILL.md");
        assert!(projected.exists());
        delete_canonical_skill(&root, "demo").unwrap();
        assert!(!projected.exists());
        assert!(!canonical_skill_path(&root, "demo").exists());

        delete_canonical_skill(&root, "review").unwrap();
        assert!(!canonical_skill_path(&root, "review").exists());
        fs::remove_dir_all(root).ok();
    }

    #[cfg(windows)]
    #[test]
    fn canonical_skill_links_are_rejected_for_get_save_and_delete() {
        let root = temp_workspace("canonical-link");
        let outside = std::env::temp_dir().join(format!(
            "siduo-library-canonical-link-outside-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&outside).unwrap();
        fs::write(
            outside.join("SKILL.md"),
            "---\nname: demo\ndescription: outside\n---\n\noutside\n",
        )
        .unwrap();
        let skill_dir = root.join(LIBRARY_SKILLS_DIR).join("demo");
        fs::remove_dir_all(&skill_dir).unwrap();
        if create_dir_link(&outside, &skill_dir).is_err() {
            fs::remove_dir_all(&root).ok();
            fs::remove_dir_all(&outside).ok();
            return;
        }
        assert!(get_canonical_skill(&root, "demo").is_err());
        assert!(save_canonical_skill(&root, "demo", "d", "body", false).is_err());
        assert!(delete_canonical_skill(&root, "demo").is_err());
        assert!(fs::read_to_string(outside.join("SKILL.md"))
            .unwrap()
            .contains("outside"));

        fs::remove_dir(&skill_dir).ok();
        fs::remove_dir_all(&root).ok();
        fs::remove_dir_all(&outside).ok();
    }

    #[test]
    fn global_library_skill_crud_and_copy_into_workspace() {
        let home = temp_workspace("global-home");
        let workspace = temp_workspace("global-workspace");
        fs::remove_dir_all(home.join(LIBRARY_SKILLS_DIR)).ok();

        let created =
            save_canonical_skill_at(&home, "shared", "当需要共享时使用", "shared body", true)
                .unwrap();
        assert_eq!(created.name, "shared");
        assert_eq!(list_skills_at(&home), vec!["shared".to_string()]);
        let global_dir = home.join(LIBRARY_SKILLS_DIR).join("shared");
        fs::create_dir_all(global_dir.join("references")).unwrap();
        fs::write(global_dir.join("references/a.md"), "guide").unwrap();

        copy_global_skill_to_workspace_at(&home, &workspace, "shared").unwrap();
        let copied = workspace.join(LIBRARY_SKILLS_DIR).join("shared");
        assert!(copied.join("SKILL.md").exists());
        assert_eq!(
            fs::read_to_string(copied.join("references/a.md")).unwrap(),
            "guide"
        );
        assert!(list_skills(&workspace).contains(&"shared".to_string()));
        assert!(copy_global_skill_to_workspace_at(&home, &workspace, "shared").is_err());

        save_canonical_skill_at(&home, "shared", "updated desc", "updated body", false).unwrap();
        assert_eq!(
            get_canonical_skill_at(&home, "shared").unwrap().description,
            "updated desc"
        );
        delete_canonical_skill_at(&home, "shared").unwrap();
        assert!(!global_dir.exists());
        assert!(copied.join("SKILL.md").exists());

        fs::remove_dir_all(home).ok();
        fs::remove_dir_all(workspace).ok();
    }

    #[test]
    fn untrusted_workspace_is_refused_and_invalid_names_are_rejected() {
        let root = temp_workspace("trust");
        assert!(plan_update(&root, "demo", false).is_err());
        assert!(plan_update(&root, "../escape", true).is_err());
        assert!(plan_update(&root, "missing", true).is_err());
        assert!(!valid_skill_name("."));
        assert!(!valid_skill_name("demo."));
        assert!(!valid_skill_name("CON"));
        assert!(valid_skill_name("demo"));
        assert_eq!(list_skills(&root), vec!["demo".to_string()]);
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn corrupt_manifest_degrades_and_foreign_same_name_files_are_not_overwritten() {
        let root = temp_workspace("corrupt");
        let target_dir = root.join(".agents/skills");
        fs::create_dir_all(target_dir.join("demo")).unwrap();
        fs::write(target_dir.join("demo/SKILL.md"), "user file").unwrap();
        fs::write(target_dir.join(MANIFEST_NAME), "{ not json").unwrap();
        let plan = plan_update(&root, "demo", true).unwrap();
        let agents = plan
            .entries
            .iter()
            .find(|entry| entry.target == ".agents/skills")
            .unwrap();
        assert_eq!(agents.action, PlanAction::LeftAlone);
        let quarantined = fs::read_dir(&target_dir)
            .unwrap()
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().contains(".corrupt-"));
        assert!(quarantined);
        apply_plan(&root, "demo", &plan.digest, true).unwrap();
        assert_eq!(
            fs::read_to_string(target_dir.join("demo/SKILL.md")).unwrap(),
            "user file"
        );
        fs::remove_dir_all(root).ok();
    }

    #[cfg(windows)]
    #[test]
    fn junction_in_target_chain_is_left_alone() {
        use std::os::windows::fs::symlink_dir;
        let root = temp_workspace("junction");
        let outside = std::env::temp_dir().join(format!(
            "siduo-library-outside-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(outside.join("demo")).unwrap();
        fs::create_dir_all(root.join(".agents/skills")).unwrap();
        if symlink_dir(&outside, root.join(".agents/skills/demo")).is_err() {
            // Creating junctions may require privilege on some runners;
            // containment still holds via has_link_in_chain unit coverage.
            fs::remove_dir_all(&root).ok();
            fs::remove_dir_all(&outside).ok();
            return;
        }
        let plan = plan_update(&root, "demo", true).unwrap();
        let agents = plan
            .entries
            .iter()
            .find(|entry| entry.target == ".agents/skills")
            .unwrap();
        assert_eq!(agents.action, PlanAction::LeftAlone);
        apply_plan(&root, "demo", &plan.digest, true).unwrap();
        assert!(!outside.join("demo/SKILL.md").exists());
        fs::remove_dir_all(&root).ok();
        fs::remove_dir_all(&outside).ok();
    }

    #[cfg(windows)]
    #[test]
    fn link_projection_rejects_ancestor_junction_and_fallback_never_writes_outside() {
        let root = temp_workspace("link-ancestor-junction");
        let outside = std::env::temp_dir().join(format!(
            "siduo-library-link-ancestor-outside-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&outside).unwrap();
        fs::create_dir_all(root.join(".agents")).unwrap();
        if create_dir_link(&outside, &root.join(".agents/skills")).is_err() {
            fs::remove_dir_all(&root).ok();
            fs::remove_dir_all(&outside).ok();
            return;
        }

        let plan = plan_update_with_options(&root, "demo", true, true).unwrap();
        let agents = plan
            .entries
            .iter()
            .find(|entry| entry.target == ".agents/skills")
            .unwrap();
        assert_eq!(agents.action, PlanAction::LeftAlone);

        apply_plan_with_link(&root, "demo", &plan.digest, true, true, |_, _| false).unwrap();
        assert!(!outside.join("demo/SKILL.md").exists());
        fs::remove_dir(root.join(".agents/skills")).ok();
        fs::remove_dir_all(&root).ok();
        fs::remove_dir_all(&outside).ok();
    }

    #[test]
    fn junction_mode_plans_will_link_records_manifest_and_falls_back_to_copy() {
        let root = temp_workspace("link");
        let plan = plan_update_with_options(&root, "demo", true, true).unwrap();
        assert!(plan
            .entries
            .iter()
            .all(|entry| entry.action == PlanAction::WillLink));
        let outcome = apply_plan_with_options(&root, "demo", &plan.digest, true, true).unwrap();
        assert_eq!(outcome.linked + outcome.fallback_copied, 2);
        for target in target_dirs() {
            let manifest = load_manifest(&manifest_path(&root, target)).unwrap();
            if outcome.linked > 0 {
                assert!(
                    manifest.links.contains_key("demo")
                        || manifest.files.contains_key("demo/SKILL.md")
                );
            }
            assert_eq!(
                fs::read_to_string(root.join(target).join("demo/SKILL.md")).unwrap(),
                "first version"
            );
        }
        if outcome.linked > 0 {
            let again = plan_update_with_options(&root, "demo", true, true).unwrap();
            assert!(again
                .entries
                .iter()
                .all(|entry| entry.action == PlanAction::NoChange
                    || entry.action == PlanAction::LeftAlone));
            let removed = remove_skill(&root, "demo").unwrap();
            assert_eq!(removed.removed, outcome.linked);
        }
        let foreign_root = temp_workspace("link-foreign");
        fs::create_dir_all(foreign_root.join(".agents/skills/demo")).unwrap();
        fs::write(foreign_root.join(".agents/skills/demo/user.txt"), "user").unwrap();
        let plan = plan_update_with_options(&foreign_root, "demo", true, true).unwrap();
        let agents = plan
            .entries
            .iter()
            .find(|entry| entry.target == ".agents/skills")
            .unwrap();
        assert_eq!(agents.action, PlanAction::LeftAlone);
        apply_plan_with_options(&foreign_root, "demo", &plan.digest, true, true).unwrap();
        assert_eq!(
            fs::read_to_string(foreign_root.join(".agents/skills/demo/user.txt")).unwrap(),
            "user"
        );
        fs::remove_dir_all(root).ok();
        fs::remove_dir_all(foreign_root).ok();
    }

    #[test]
    fn bindings_validate_host_and_remote_copy_refuses_secrets() {
        let root = temp_workspace("binding");
        let binding = ProjectionBinding {
            host_id: "local".to_string(),
            backend_id: "claude-code".to_string(),
            workspace_id: Some("C:\\work".to_string()),
            delivery: "junction".to_string(),
            state: "on".to_string(),
        };
        validate_binding(&binding).unwrap();
        let remote_junction = ProjectionBinding {
            host_id: "remote-box".to_string(),
            delivery: "junction".to_string(),
            ..binding.clone()
        };
        assert!(validate_binding(&remote_junction).is_err());
        let remote_copy = ProjectionBinding {
            host_id: "remote-box".to_string(),
            delivery: "copy".to_string(),
            ..binding.clone()
        };
        validate_binding(&remote_copy).unwrap();
        let saved = set_binding(&root, binding.clone()).unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(load_bindings(&root).unwrap(), vec![binding]);

        let destination = std::env::temp_dir().join(format!(
            "siduo-library-remote-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let copied = copy_skill_to_remote(&root, "demo", &destination).unwrap();
        assert_eq!(fs::read_to_string(copied).unwrap(), "first version");
        fs::write(
            canonical_skill_path(&root, "demo"),
            "token=${secret:API_KEY}",
        )
        .unwrap();
        assert!(copy_skill_to_remote(&root, "demo", &destination).is_err());
        fs::remove_dir_all(root).ok();
        fs::remove_dir_all(destination).ok();
    }

    #[test]
    fn bindings_gate_targets_override_delivery_and_respect_workspace_scope() {
        let root = temp_workspace("binding-plan");
        // Disable the shared target through a binding: it must stay LeftAlone.
        set_binding(
            &root,
            ProjectionBinding {
                host_id: "local".to_string(),
                backend_id: "shared".to_string(),
                workspace_id: None,
                delivery: "copy".to_string(),
                state: "off".to_string(),
            },
        )
        .unwrap();
        let plan = plan_update(&root, "demo", true).unwrap();
        let agents = plan
            .entries
            .iter()
            .find(|entry| entry.target == ".agents/skills")
            .unwrap();
        assert_eq!(agents.action, PlanAction::LeftAlone);
        assert!(agents.reason.as_deref().unwrap().contains("绑定"));
        let claude = plan
            .entries
            .iter()
            .find(|entry| entry.target == ".claude/skills")
            .unwrap();
        assert_eq!(claude.action, PlanAction::WillUpdate);
        apply_plan(&root, "demo", &plan.digest, true).unwrap();
        assert!(!root.join(".agents/skills/demo/SKILL.md").exists());
        assert!(root.join(".claude/skills/demo/SKILL.md").exists());

        // Binding delivery overrides the global link flag: junction on, copy off.
        set_binding(
            &root,
            ProjectionBinding {
                host_id: "local".to_string(),
                backend_id: "shared".to_string(),
                workspace_id: None,
                delivery: "junction".to_string(),
                state: "on".to_string(),
            },
        )
        .unwrap();
        let link_plan = plan_update(&root, "demo", true).unwrap();
        let agents = link_plan
            .entries
            .iter()
            .find(|entry| entry.target == ".agents/skills")
            .unwrap();
        assert_eq!(agents.action, PlanAction::WillLink);
        let outcome = apply_plan(&root, "demo", &link_plan.digest, true).unwrap();
        assert_eq!(outcome.linked, 1);

        // A sparse workspace binding (state off) overrides the global on binding.
        let workspace_id = fs::canonicalize(&root)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        set_binding(
            &root,
            ProjectionBinding {
                host_id: "local".to_string(),
                backend_id: "shared".to_string(),
                workspace_id: Some(workspace_id),
                delivery: "copy".to_string(),
                state: "off".to_string(),
            },
        )
        .unwrap();
        let scoped = plan_update(&root, "demo", true).unwrap();
        let agents = scoped
            .entries
            .iter()
            .find(|entry| entry.target == ".agents/skills")
            .unwrap();
        assert_eq!(agents.action, PlanAction::LeftAlone);
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn binding_store_is_locked_versioned_and_recovers_corrupt_files() {
        let root = temp_workspace("binding-store");
        let mut handles = Vec::new();
        for index in 0..8 {
            let workspace = root.clone();
            handles.push(std::thread::spawn(move || {
                set_binding(
                    &workspace,
                    ProjectionBinding {
                        host_id: "local".to_string(),
                        backend_id: format!("backend-{index}"),
                        workspace_id: None,
                        delivery: "copy".to_string(),
                        state: "on".to_string(),
                    },
                )
                .unwrap();
            }));
        }
        for handle in handles {
            handle.join().unwrap();
        }
        assert_eq!(load_bindings(&root).unwrap().len(), 8);

        fs::write(bindings_path(&root), b"{bad json").unwrap();
        assert!(load_bindings(&root).is_err());
        assert!(fs::read_dir(root.join(".siduo/library"))
            .unwrap()
            .flatten()
            .any(|entry| entry
                .file_name()
                .to_string_lossy()
                .starts_with(BINDINGS_CORRUPT_PREFIX)));

        fs::write(bindings_path(&root), br#"{"version":99,"bindings":[]}"#).unwrap();
        assert!(load_bindings(&root).is_err());

        // Invalid bindings never reach the file.
        assert!(set_binding(
            &root,
            ProjectionBinding {
                host_id: "remote".to_string(),
                backend_id: "claude-code".to_string(),
                workspace_id: None,
                delivery: "junction".to_string(),
                state: "on".to_string(),
            },
        )
        .is_err());
        fs::remove_dir_all(root).ok();
    }

    #[cfg(windows)]
    #[test]
    fn junction_projection_uses_real_windows_junction_and_remove_keeps_canonical() {
        let root = temp_workspace("real-junction");
        let plan = plan_update_with_options(&root, "demo", true, true).unwrap();
        let outcome = apply_plan_with_options(&root, "demo", &plan.digest, true, true).unwrap();
        assert_eq!(
            outcome.linked, 2,
            "Windows junction creation should succeed"
        );
        assert_eq!(outcome.fallback_copied, 0);
        use std::os::windows::fs::MetadataExt;
        for target in target_dirs() {
            let target_dir = root.join(target).join("demo");
            let metadata = fs::symlink_metadata(&target_dir).unwrap();
            assert!(
                metadata.file_attributes() & 0x400 != 0,
                "{target}: expected a reparse point"
            );
            assert_eq!(
                fs::read_to_string(target_dir.join("SKILL.md")).unwrap(),
                "first version"
            );
        }
        let removed = remove_skill(&root, "demo").unwrap();
        assert_eq!(removed.removed, 2);
        assert_eq!(
            fs::read_to_string(canonical_skill_path(&root, "demo")).unwrap(),
            "first version"
        );
        assert!(!root.join(".agents/skills/demo").exists());
        assert!(!root.join(".claude/skills/demo").exists());
        fs::remove_dir_all(root).ok();
    }

    #[cfg(windows)]
    #[test]
    fn retargeted_or_user_junction_is_left_alone_and_never_removed() {
        let root = temp_workspace("retarget-link");
        let plan = plan_update_with_options(&root, "demo", true, true).unwrap();
        apply_plan_with_options(&root, "demo", &plan.digest, true, true).unwrap();
        let agents_link = root.join(".agents/skills/demo");
        assert!(is_link_path(&agents_link));

        // Replace the Siduo junction with a user junction pointing elsewhere.
        fs::remove_dir(&agents_link).unwrap();
        let outside = root.join("outside-target");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("SKILL.md"), "outside").unwrap();
        create_dir_link(&outside, &agents_link).unwrap();

        let again = plan_update_with_options(&root, "demo", true, true).unwrap();
        let agents = again
            .entries
            .iter()
            .find(|entry| entry.target == ".agents/skills")
            .unwrap();
        assert_eq!(agents.action, PlanAction::LeftAlone);
        assert!(agents.reason.as_deref().unwrap().contains("指向已变化"));
        let removed = remove_skill(&root, "demo").unwrap();
        // .claude link is still ours and removed; the retargeted link is kept.
        assert_eq!(removed.removed, 1);
        assert_eq!(removed.retained_modified, 1);
        assert!(is_link_path(&agents_link));
        assert_eq!(
            fs::read_to_string(outside.join("SKILL.md")).unwrap(),
            "outside"
        );
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn rejects_and_leaves_alone_oversized_skill_files() {
        let root = temp_workspace("oversized-canonical");
        fs::write(
            canonical_skill_path(&root, "demo"),
            vec![b'x'; MAX_SKILL_BYTES + 1],
        )
        .unwrap();
        assert!(plan_update(&root, "demo", true)
            .unwrap_err()
            .contains("512 KiB"));
        assert!(copy_skill_to_remote(&root, "demo", &root.join("remote")).is_err());
        fs::remove_dir_all(root).ok();

        let root = temp_workspace("oversized-target");
        let target_file = root.join(".agents/skills/demo/SKILL.md");
        fs::create_dir_all(target_file.parent().unwrap()).unwrap();
        fs::write(&target_file, vec![b'y'; MAX_SKILL_BYTES + 1]).unwrap();
        let plan = plan_update(&root, "demo", true).unwrap();
        let agents = plan
            .entries
            .iter()
            .find(|entry| entry.target == ".agents/skills")
            .unwrap();
        assert_eq!(agents.action, PlanAction::LeftAlone);
        assert!(agents.reason.as_deref().unwrap().contains("512 KiB"));
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn command_workspace_guard_requires_local_active_and_trust() {
        let root = temp_workspace("guard");
        let other = temp_workspace("guard-other");
        let home = root.join("home");
        fs::create_dir_all(&home).unwrap();
        let mut state = crate::workspace_scope::test_backend_state();
        state.home = home.clone();
        let workspace = root.to_string_lossy().into_owned();
        let other_workspace = other.to_string_lossy().into_owned();
        state.set_active_workspace(Some(crate::workspace_trust::normalize_key(&root)));

        // Wrong active workspace is refused even for a read-only caller.
        assert!(require_library_workspace(&state, &other_workspace).is_err());
        assert!(require_library_workspace(&state, &workspace).is_ok());
        // Writes additionally need a trusted workspace.
        assert!(require_trusted_library_workspace(&state, &workspace, "在工作区投影技能").is_err());
        crate::workspace_trust::set(&home, &workspace, true).unwrap();
        assert!(require_trusted_library_workspace(&state, &workspace, "在工作区投影技能").is_ok());
        // `library_copy_remote` restricts its write destination to the active
        // workspace root until a destination-root approval flow exists.
        assert!(crate::workspace::require_active_workspace(&state, &workspace).is_ok());
        assert!(crate::workspace::require_active_workspace(&state, &other_workspace).is_err());

        // A selected SSH backend declares remote scope; local library commands
        // must refuse even though the active local root is still remembered.
        state.set_active(crate::goose::ActiveBackend::External {
            id: "ssh-library".to_string(),
            kind: "ssh",
        });
        assert!(require_library_workspace(&state, &workspace).is_err());
        assert!(require_trusted_library_workspace(&state, &workspace, "在工作区投影技能").is_err());

        fs::remove_dir_all(root).ok();
        fs::remove_dir_all(other).ok();
    }

    fn write_supporting(workspace: &Path, name: &str, relative: &str, content: &str) {
        let path = workspace.join(LIBRARY_SKILLS_DIR).join(name).join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    #[test]
    fn supporting_files_are_planned_projected_updated_and_removed() {
        let root = temp_workspace("supporting");
        write_supporting(&root, "demo", "references/a.md", "guide v1");
        write_supporting(&root, "demo", "scripts/run.ps1", "Write-Host v1");

        let plan = plan_update(&root, "demo", true).unwrap();
        assert_eq!(plan.entries.len(), 6);
        for target in target_dirs() {
            let relative: Vec<String> = plan
                .entries
                .iter()
                .filter(|entry| entry.target == target)
                .map(|entry| entry.relative_file.clone())
                .collect();
            assert_eq!(
                relative,
                vec![
                    "demo/SKILL.md".to_string(),
                    "demo/references/a.md".to_string(),
                    "demo/scripts/run.ps1".to_string(),
                ]
            );
        }
        assert!(plan
            .entries
            .iter()
            .all(|entry| entry.action == PlanAction::WillUpdate));
        let outcome = apply_plan(&root, "demo", &plan.digest, true).unwrap();
        assert_eq!(outcome.updated, 2);
        for target in target_dirs() {
            assert_eq!(
                fs::read_to_string(root.join(target).join("demo/SKILL.md")).unwrap(),
                "first version"
            );
            assert_eq!(
                fs::read_to_string(root.join(target).join("demo/references/a.md")).unwrap(),
                "guide v1"
            );
            assert_eq!(
                fs::read_to_string(root.join(target).join("demo/scripts/run.ps1")).unwrap(),
                "Write-Host v1"
            );
            let manifest = load_manifest(&manifest_path(&root, target)).unwrap();
            assert_eq!(manifest.files.len(), 3);
            assert_eq!(
                manifest
                    .files
                    .get("demo/references/a.md")
                    .map(String::as_str),
                Some(sha256_hex(b"guide v1").as_str())
            );
            assert_eq!(
                manifest
                    .files
                    .get("demo/scripts/run.ps1")
                    .map(String::as_str),
                Some(sha256_hex(b"Write-Host v1").as_str())
            );
        }
        let again = plan_update(&root, "demo", true).unwrap();
        assert!(again
            .entries
            .iter()
            .all(|entry| entry.action == PlanAction::NoChange));

        // Changing one supporting file refreshes only that file and backs up
        // the previous copies of every touched target.
        write_supporting(&root, "demo", "references/a.md", "guide v2");
        let update = plan_update(&root, "demo", true).unwrap();
        let changed = update
            .entries
            .iter()
            .find(|entry| {
                entry.target == ".agents/skills" && entry.relative_file == "demo/references/a.md"
            })
            .unwrap();
        assert_eq!(changed.action, PlanAction::WillUpdate);
        let unchanged = update
            .entries
            .iter()
            .find(|entry| {
                entry.target == ".agents/skills" && entry.relative_file == "demo/SKILL.md"
            })
            .unwrap();
        assert_eq!(unchanged.action, PlanAction::NoChange);
        let outcome = apply_plan(&root, "demo", &update.digest, true).unwrap();
        assert_eq!(outcome.updated, 2);
        let batch = fs::read_dir(root.join(".siduo/backups/library"))
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .next()
            .unwrap();
        assert_eq!(
            fs::read_to_string(batch.join(".agents/skills/demo/references/a.md")).unwrap(),
            "guide v1"
        );
        assert_eq!(
            fs::read_to_string(batch.join(".claude/skills/demo/references/a.md")).unwrap(),
            "guide v1"
        );

        // Remove deletes untouched supporting files and prunes emptied
        // directories; a user-modified file and a user-added file stay and
        // are both counted.
        fs::write(
            root.join(".claude/skills/demo/references/a.md"),
            "user edit",
        )
        .unwrap();
        fs::create_dir_all(root.join(".agents/skills/demo/extra")).unwrap();
        fs::write(
            root.join(".agents/skills/demo/extra/notes.txt"),
            "user note",
        )
        .unwrap();
        let removed = remove_skill(&root, "demo").unwrap();
        assert_eq!(removed.removed, 5);
        assert_eq!(removed.retained_modified, 2);
        assert_eq!(
            fs::read_to_string(root.join(".claude/skills/demo/references/a.md")).unwrap(),
            "user edit"
        );
        assert_eq!(
            fs::read_to_string(root.join(".agents/skills/demo/extra/notes.txt")).unwrap(),
            "user note"
        );
        assert!(!root.join(".claude/skills/demo/SKILL.md").exists());
        assert!(!root.join(".claude/skills/demo/scripts").exists());
        assert!(!root.join(".agents/skills/demo/SKILL.md").exists());
        assert!(!root.join(".agents/skills/demo/references").exists());
        assert!(!root.join(".agents/skills/demo/scripts").exists());
        let claude_manifest = load_manifest(&manifest_path(&root, ".claude/skills")).unwrap();
        assert_eq!(
            claude_manifest.files.keys().cloned().collect::<Vec<_>>(),
            vec!["demo/references/a.md".to_string()]
        );
        let agents_manifest = load_manifest(&manifest_path(&root, ".agents/skills")).unwrap();
        assert!(agents_manifest.files.is_empty());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn link_projection_and_fallback_copy_include_all_supporting_files() {
        let root = temp_workspace("link-supporting");
        write_supporting(&root, "demo", "references/a.md", "guide");
        write_supporting(&root, "demo", "scripts/run.ps1", "run");
        let plan = plan_update_with_options(&root, "demo", true, true).unwrap();
        assert_eq!(plan.entries.len(), 2);
        assert!(plan
            .entries
            .iter()
            .all(|entry| entry.action == PlanAction::WillLink));
        let outcome = apply_plan_with_options(&root, "demo", &plan.digest, true, true).unwrap();
        assert_eq!(outcome.linked + outcome.fallback_copied, 2);
        for target in target_dirs() {
            assert_eq!(
                fs::read_to_string(root.join(target).join("demo/references/a.md")).unwrap(),
                "guide"
            );
            assert_eq!(
                fs::read_to_string(root.join(target).join("demo/scripts/run.ps1")).unwrap(),
                "run"
            );
            let manifest = load_manifest(&manifest_path(&root, target)).unwrap();
            if outcome.linked == 2 {
                assert!(manifest.links.contains_key("demo"));
            } else {
                assert_eq!(manifest.files.len(), 3);
            }
        }
        if outcome.linked == 2 {
            let removed = remove_skill(&root, "demo").unwrap();
            assert_eq!(removed.removed, 2);
            assert_eq!(
                fs::read_to_string(root.join(LIBRARY_SKILLS_DIR).join("demo/references/a.md"))
                    .unwrap(),
                "guide"
            );
        }
        fs::remove_dir_all(root).ok();

        // Junction creation unavailable: the fallback still copies the whole
        // skill directory and records every hash.
        let root = temp_workspace("link-fallback");
        write_supporting(&root, "demo", "references/a.md", "guide");
        write_supporting(&root, "demo", "scripts/run.ps1", "run");
        let plan = plan_update_with_options(&root, "demo", true, true).unwrap();
        assert!(plan
            .entries
            .iter()
            .all(|entry| entry.action == PlanAction::WillLink));
        let outcome =
            apply_plan_with_link(&root, "demo", &plan.digest, true, true, |_, _| false).unwrap();
        assert_eq!(outcome.linked, 0);
        assert_eq!(outcome.fallback_copied, 2);
        for target in target_dirs() {
            let manifest = load_manifest(&manifest_path(&root, target)).unwrap();
            assert!(manifest.links.is_empty());
            assert_eq!(manifest.files.len(), 3);
            assert_eq!(
                fs::read_to_string(root.join(target).join("demo/references/a.md")).unwrap(),
                "guide"
            );
            assert_eq!(
                fs::read_to_string(root.join(target).join("demo/scripts/run.ps1")).unwrap(),
                "run"
            );
            assert_eq!(
                fs::read_to_string(root.join(target).join("demo/SKILL.md")).unwrap(),
                "first version"
            );
        }
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn canonical_directory_links_and_limits_are_rejected() {
        assert!(validate_skill_relative("../x").is_err());
        assert!(validate_skill_relative("/abs/path").is_err());
        assert!(validate_skill_relative("C:/abs/path").is_err());
        assert!(validate_skill_relative("a/../../b").is_err());
        assert!(validate_skill_relative("a\\b").is_err());
        assert!(validate_skill_relative("ok/file.md").is_ok());

        let root = temp_workspace("oversized-supporting");
        write_supporting(
            &root,
            "demo",
            "references/big.bin",
            &"x".repeat(MAX_SKILL_BYTES + 1),
        );
        let error = plan_update(&root, "demo", true).unwrap_err();
        assert!(error.contains("512 KiB"), "unexpected error: {error}");
        fs::remove_dir_all(root).ok();

        let root = temp_workspace("too-many");
        for index in 0..MAX_PROJECTION_FILES {
            write_supporting(&root, "demo", &format!("files/{index}.txt"), "x");
        }
        let error = plan_update(&root, "demo", true).unwrap_err();
        assert!(error.contains("数量超过上限"), "unexpected error: {error}");
        fs::remove_dir_all(root).ok();

        let root = temp_workspace("too-deep");
        let mut deep_dir = root.join(LIBRARY_SKILLS_DIR).join("demo");
        for index in 0..=MAX_PROJECTION_DEPTH {
            deep_dir.push(format!("d{index}"));
        }
        fs::create_dir_all(&deep_dir).unwrap();
        fs::write(deep_dir.join("deep.txt"), "x").unwrap();
        let error = plan_update(&root, "demo", true).unwrap_err();
        assert!(error.contains("深度超过上限"), "unexpected error: {error}");
        fs::remove_dir_all(root).ok();

        let root = temp_workspace("too-large-total");
        let chunk = "x".repeat(MAX_SKILL_BYTES);
        for index in 0..10 {
            write_supporting(&root, "demo", &format!("files/{index}.txt"), &chunk);
        }
        let error = plan_update(&root, "demo", true).unwrap_err();
        assert!(
            error.contains("总大小超过上限"),
            "unexpected error: {error}"
        );
        fs::remove_dir_all(root).ok();
    }

    #[cfg(windows)]
    #[test]
    fn junction_inside_canonical_skill_dir_is_rejected_without_following() {
        let root = temp_workspace("canonical-junction");
        let outside = std::env::temp_dir().join(format!(
            "siduo-library-canonical-outside-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret.txt"), "outside").unwrap();
        let link = root.join(LIBRARY_SKILLS_DIR).join("demo/references-link");
        if create_dir_link(&outside, &link).is_err() {
            fs::remove_dir_all(&root).ok();
            fs::remove_dir_all(&outside).ok();
            return;
        }
        let error = plan_update(&root, "demo", true).unwrap_err();
        assert!(
            error.contains("符号链接或 junction") || error.contains("重解析点"),
            "unexpected error: {error}"
        );
        assert!(!root.join(".agents/skills/demo").exists());
        assert_eq!(
            fs::read_to_string(outside.join("secret.txt")).unwrap(),
            "outside"
        );
        fs::remove_dir(&link).ok();
        fs::remove_dir_all(root).ok();
        fs::remove_dir_all(outside).ok();
    }

    #[test]
    fn remote_copy_copies_supporting_files_and_refuses_secrets_in_any_file() {
        let root = temp_workspace("remote-support");
        write_supporting(&root, "demo", "references/a.md", "guide");
        let destination = std::env::temp_dir().join(format!(
            "siduo-library-remote-support-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let copied = copy_skill_to_remote(&root, "demo", &destination).unwrap();
        assert_eq!(fs::read_to_string(copied).unwrap(), "first version");
        assert_eq!(
            fs::read_to_string(
                destination
                    .join(LIBRARY_SKILLS_DIR)
                    .join("demo/references/a.md")
            )
            .unwrap(),
            "guide"
        );
        write_supporting(
            &root,
            "demo",
            "references/secret.md",
            "token=${secret:API_KEY}",
        );
        assert!(copy_skill_to_remote(&root, "demo", &destination).is_err());
        fs::remove_dir_all(root).ok();
        fs::remove_dir_all(destination).ok();
    }
}
