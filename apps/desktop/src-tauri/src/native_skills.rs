//! Host-owned skill management for backends with a verified native skill
//! directory. The first backend is Claude Code (`claude-code` preset), whose
//! project and user skills live in `.claude/skills` / `~/.claude/skills`.
//!
//! This is deliberately a filesystem layer, not a reimplementation of goose's
//! `sources/*` protocol: the backend loads its own native `SKILL.md` files.

use crate::fsutil::{is_directory_metadata, is_link_like, is_regular_file, is_reparse_metadata};
use crate::goose::BackendState;
use serde::Deserialize;
use serde_json::{Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

const MAX_SKILL_BYTES: usize = 1024 * 1024;
const MAX_NAME_CHARS: usize = 128;
const MAX_DESCRIPTION_CHARS: usize = 2048;
/// Supporting-file caps (FR-010): bounded listing/export/import so a skill
/// directory cannot be used to read or write unbounded data.
const MAX_SUPPORTING_FILES: usize = 200;
const MAX_SUPPORTING_FILE_BYTES: usize = 1024 * 1024;
const MAX_SUPPORTING_TOTAL_BYTES: usize = 8 * 1024 * 1024;
const MAX_SUPPORTING_DEPTH: usize = 8;
const SKILL_FILE: &str = "SKILL.md";
/// Frontmatter fields that can execute commands or widen tool approvals when a
/// skill is loaded. Imports carry them only after the user explicitly confirms.
pub(crate) const RISKY_FRONTMATTER_FIELDS: &[&str] = &[
    "hooks",
    "allowed-tools",
    "disallowed-tools",
    "model",
    "effort",
    "context",
    "agent",
    "shell",
    "background",
];

/// Presets whose backend natively loads `SKILL.md` from a verified directory
/// layout, derived from the single adapter facts table (FR-035).
fn host_skill_targets(preset: &str) -> Option<(&'static str, &'static str)> {
    crate::adapter_facts::fact(preset).map(|fact| (fact.project_dir, fact.global_dir))
}

fn active_host_preset(state: &BackendState) -> Result<Option<&'static str>, String> {
    let active_id = state.active_backend().id().to_string();
    if active_id == crate::backend::BUNDLED_ID {
        return Ok(host_skill_targets("goose").map(|_| "goose"));
    }
    let root = crate::data_root()?;
    let file = crate::backend::load(&root)?;
    let Some(profile) = file.profiles.iter().find(|profile| profile.id == active_id) else {
        return Ok(None);
    };
    let preset = crate::backend::effective_preset(profile);
    Ok(preset.filter(|preset| host_skill_targets(preset).is_some()))
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeSkillScope {
    pub preset: String,
    pub display_name: String,
    pub project_dir: String,
    pub global_dir: String,
}

/// One exported adapter preset: its display name, skill directories and
/// verified Library projection facts. Derived from `adapter_facts::ADAPTER_FACTS`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeSkillTarget {
    pub preset: String,
    pub display_name: String,
    pub project_dir: String,
    pub global_dir: String,
    pub projectable: bool,
    pub projection_dir: Option<String>,
    pub binding_id: Option<String>,
    pub native_switch: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeSkillEntry {
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    pub description: String,
    pub content: String,
    pub path: String,
    pub global: bool,
    pub writable: bool,
    pub supporting_files: Vec<String>,
    pub properties: Map<String, Value>,
}

#[derive(Debug, Deserialize)]
pub struct NativeSkillInput {
    pub name: String,
    pub description: String,
    pub content: String,
    pub global: bool,
}

#[derive(Debug, Deserialize)]
struct NativeSkillExport {
    #[serde(default)]
    version: Option<u32>,
    #[serde(rename = "type", default = "default_export_type")]
    kind: String,
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    content: String,
    #[serde(default)]
    properties: Option<Map<String, Value>>,
    #[serde(default, rename = "supportingFiles")]
    supporting_files: Vec<NativeSkillSupportingFile>,
}

/// One supporting file carried by the version 1 export/import JSON and by the
/// `native_skill_supporting_files` read command.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeSkillSupportingFile {
    pub path: String,
    #[serde(default)]
    pub content: String,
}

#[derive(Clone, Debug)]
struct SupportingFileRef {
    relative: String,
    path: PathBuf,
    size: u64,
}

fn default_export_type() -> String {
    "skill".to_string()
}

fn existing_root(base: &Path, relative: &str) -> Result<Option<PathBuf>, String> {
    crate::fsutil::existing_dir_under(base, relative, "技能")
}

fn ensure_root(base: &Path, relative: &str) -> Result<PathBuf, String> {
    crate::fsutil::ensure_dir_under(base, relative, "技能")
}

fn workspace_root(workspace: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(workspace);
    let canonical = path.canonicalize().map_err(|error| error.to_string())?;
    if !canonical.is_dir() {
        return Err("工作区不是文件夹".to_string());
    }
    Ok(canonical)
}

fn global_base() -> Result<PathBuf, String> {
    dirs::home_dir().ok_or_else(|| "无法定位用户目录".to_string())
}

fn project_root(workspace: &str, preset: &str) -> Result<PathBuf, String> {
    let (project_dir, _) =
        host_skill_targets(preset).ok_or_else(|| "当前后端没有原生技能目录".to_string())?;
    ensure_root(&workspace_root(workspace)?, project_dir)
}

fn global_root(preset: &str) -> Result<PathBuf, String> {
    let (_, global_dir) =
        host_skill_targets(preset).ok_or_else(|| "当前后端没有原生技能目录".to_string())?;
    ensure_root(&global_base()?, global_dir)
}

fn existing_project_root(workspace: &str, preset: &str) -> Result<Option<PathBuf>, String> {
    let (project_dir, _) =
        host_skill_targets(preset).ok_or_else(|| "当前后端没有原生技能目录".to_string())?;
    existing_root(&workspace_root(workspace)?, project_dir)
}

fn existing_global_root(preset: &str) -> Result<Option<PathBuf>, String> {
    let (_, global_dir) =
        host_skill_targets(preset).ok_or_else(|| "当前后端没有原生技能目录".to_string())?;
    existing_root(&global_base()?, global_dir)
}

pub(crate) fn parse_frontmatter(
    raw: &str,
    dir_name: &str,
) -> (String, String, String, Map<String, Value>) {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut properties = Map::new();
    let mut content = normalized.clone();
    if lines.first().is_some_and(|line| line.trim() == "---") {
        if let Some(end_offset) = lines
            .iter()
            .skip(1)
            .position(|line| line.trim() == "---" || line.trim() == "...")
        {
            let end = end_offset + 1;
            let yaml = lines[1..end].join("\n");
            if let Ok(parsed) = serde_yaml::from_str::<serde_yaml::Value>(&yaml) {
                if let Ok(Value::Object(map)) = serde_json::to_value(parsed) {
                    properties = map;
                }
            }
            content = lines[end + 1..].join("\n");
        }
    }
    properties.remove("shadowed");
    let name = properties
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(dir_name)
        .to_string();
    let description = properties
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    (
        name,
        description,
        content.trim_matches('\n').to_string(),
        properties,
    )
}

/// Walks the supporting files of a skill directory recursively without
/// following symlinks/junctions/reparse points. `strict` (used by export)
/// turns unsupported entries, overflow and depth overruns into readable
/// errors; the bounded listing mode skips links and truncates at the cap.
fn walk_supporting_files(
    dir: &Path,
    prefix: &str,
    depth: usize,
    strict: bool,
    out: &mut Vec<SupportingFileRef>,
) -> Result<(), String> {
    let read_dir = match fs::read_dir(dir) {
        Ok(read_dir) => read_dir,
        Err(error) if !strict && error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(format!("无法读取技能目录：{error}")),
    };
    let mut entries: Vec<fs::DirEntry> = read_dir
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("无法读取技能目录：{error}"))?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        let relative = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        if is_reparse_metadata(&metadata) {
            if strict {
                return Err(format!("技能目录包含符号链接或 junction：{relative}"));
            }
            continue;
        }
        if metadata.is_dir() {
            if depth + 1 > MAX_SUPPORTING_DEPTH {
                if strict {
                    return Err(format!("技能目录深度超过上限（{MAX_SUPPORTING_DEPTH} 层）"));
                }
                continue;
            }
            walk_supporting_files(&path, &relative, depth + 1, strict, out)?;
            continue;
        }
        if !metadata.is_file() {
            continue;
        }
        if relative.eq_ignore_ascii_case(SKILL_FILE) {
            continue;
        }
        if out.len() >= MAX_SUPPORTING_FILES {
            if strict {
                return Err(format!(
                    "技能附属文件数量超过上限（{MAX_SUPPORTING_FILES} 个）"
                ));
            }
            break;
        }
        out.push(SupportingFileRef {
            relative,
            path,
            size: metadata.len(),
        });
    }
    Ok(())
}

/// Bounded, sorted relative paths of a skill's supporting files (listing).
fn collect_supporting_paths(dir: &Path) -> Vec<String> {
    let mut refs = Vec::new();
    let _ = walk_supporting_files(dir, "", 0, false, &mut refs);
    let mut paths: Vec<String> = refs.into_iter().map(|file| file.relative).collect();
    paths.sort();
    paths
}

/// Reads every supporting file as UTF-8 text for export. Rejects links,
/// non-UTF-8 files and anything over the count/size caps with a readable
/// reason so a partial export can never silently drop files (FR-010).
fn read_supporting_contents(dir: &Path) -> Result<Vec<NativeSkillSupportingFile>, String> {
    let mut refs = Vec::new();
    walk_supporting_files(dir, "", 0, true, &mut refs)?;
    refs.sort_by(|left, right| left.relative.cmp(&right.relative));
    let mut total = 0usize;
    let mut out = Vec::with_capacity(refs.len());
    for file in refs {
        if file.size > MAX_SUPPORTING_FILE_BYTES as u64 {
            return Err(format!("技能附属文件超过 1 MB 上限：{}", file.relative));
        }
        total = total
            .checked_add(file.size as usize)
            .ok_or_else(|| "技能附属文件总大小超过上限".to_string())?;
        if total > MAX_SUPPORTING_TOTAL_BYTES {
            return Err(format!(
                "技能附属文件总大小超过 {} MB 上限",
                MAX_SUPPORTING_TOTAL_BYTES / (1024 * 1024)
            ));
        }
        let bytes = match crate::fsutil::read_capped(&file.path, MAX_SUPPORTING_FILE_BYTES) {
            Ok(crate::fsutil::CappedRead::Loaded(bytes)) => bytes,
            Ok(crate::fsutil::CappedRead::TooLarge) => {
                return Err(format!("技能附属文件超过 1 MB 上限：{}", file.relative))
            }
            Ok(crate::fsutil::CappedRead::Missing) => {
                return Err(format!("技能附属文件不存在：{}", file.relative))
            }
            Err(error) => return Err(format!("无法读取技能附属文件：{error}")),
        };
        let content = String::from_utf8(bytes)
            .map_err(|_| format!("技能附属文件不是有效的 UTF-8 文本：{}", file.relative))?;
        out.push(NativeSkillSupportingFile {
            path: file.relative,
            content,
        });
    }
    Ok(out)
}

fn read_entry(dir: &Path, global: bool) -> Option<NativeSkillEntry> {
    let dir_name = dir.file_name()?.to_string_lossy().into_owned();
    let skill_md = dir.join(SKILL_FILE);
    if !is_regular_file(&skill_md) {
        return None;
    }
    let metadata = fs::symlink_metadata(&skill_md).ok()?;
    if metadata.len() > MAX_SKILL_BYTES as u64 {
        return None;
    }
    let bytes = match crate::fsutil::read_capped(&skill_md, MAX_SKILL_BYTES) {
        Ok(crate::fsutil::CappedRead::Loaded(bytes)) => bytes,
        _ => return None,
    };
    let raw = String::from_utf8(bytes).ok()?;
    let (name, description, content, properties) = parse_frontmatter(&raw, &dir_name);
    let canonical_dir = dir.canonicalize().ok()?;
    let supporting_files = collect_supporting_paths(&canonical_dir);
    Some(NativeSkillEntry {
        kind: "skill".to_string(),
        name,
        description,
        content,
        path: canonical_dir.to_string_lossy().into_owned(),
        global,
        writable: true,
        supporting_files,
        properties,
    })
}

fn list_in_root(root: &Path, global: bool) -> Result<Vec<NativeSkillEntry>, String> {
    let mut entries = Vec::new();
    let read_dir = match fs::read_dir(root) {
        Ok(read_dir) => read_dir,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(entries),
        Err(error) => return Err(format!("无法读取技能目录：{error}")),
    };
    for item in read_dir.flatten() {
        let path = item.path();
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(_) => continue,
        };
        if is_reparse_metadata(&metadata) || !metadata.is_dir() {
            continue;
        }
        if let Some(entry) = read_entry(&path, global) {
            entries.push(entry);
        }
    }
    entries.sort_by_key(|left| left.name.to_lowercase());
    Ok(entries)
}

fn list_with_roots(
    project: Option<&Path>,
    global: Option<&Path>,
) -> Result<Vec<NativeSkillEntry>, String> {
    let mut result = Vec::new();
    let mut project_names = std::collections::HashSet::new();
    if let Some(root) = project {
        let entries = list_in_root(root, false)?;
        project_names.extend(entries.iter().map(|entry| entry.name.to_lowercase()));
        result.extend(entries);
    }
    if let Some(root) = global {
        for mut entry in list_in_root(root, true)? {
            if project_names.contains(&entry.name.to_lowercase()) {
                entry
                    .properties
                    .insert("shadowed".to_string(), Value::Bool(true));
            }
            result.push(entry);
        }
    }
    Ok(result)
}

fn validate_text(label: &str, value: &str, max_chars: usize) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(format!("技能{label}不能为空"));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(format!("技能{label}不能包含控制字符"));
    }
    if label == "名称"
        && (trimmed.contains("  ")
            || trimmed.chars().any(|ch| {
                matches!(ch, '<' | '>')
                    || matches!(
                        ch as u32,
                        0x200B..=0x200F
                            | 0x202A..=0x202E
                            | 0x2060..=0x2069
                            | 0xFEFF
                            | 0xE000..=0xF8FF
                    )
            }))
    {
        return Err("技能名称包含不允许的字符或连续空格".to_string());
    }
    if trimmed.chars().count() > max_chars {
        return Err(format!("技能{label}过长"));
    }
    Ok(trimmed.to_string())
}

fn validate_content(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err("技能内容不能为空".to_string());
    }
    if value.len() > MAX_SKILL_BYTES {
        return Err("技能内容超过 1 MB".to_string());
    }
    Ok(value.to_string())
}

fn skill_dir_name(name: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in name.trim().chars() {
        if ch.is_alphanumeric() || ch == '_' || ch == '.' {
            out.push(ch);
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    let out = out
        .trim_matches(|ch| ch == '-' || ch == ' ' || ch == '.')
        .to_string();
    if out.is_empty() || out == "." || out == ".." {
        return Err("技能名称无法生成目录名".to_string());
    }
    if out.chars().count() > 100 {
        return Err("技能名称生成的目录名过长".to_string());
    }
    let stem = out.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    if reserved {
        return Err("技能名称是 Windows 保留名".to_string());
    }
    Ok(out)
}

pub(crate) fn render_markdown(
    name: &str,
    description: &str,
    content: &str,
    properties: &Map<String, Value>,
) -> Result<String, String> {
    let mut map = properties.clone();
    map.remove("shadowed");
    map.insert("name".to_string(), Value::String(name.to_string()));
    map.insert(
        "description".to_string(),
        Value::String(description.to_string()),
    );
    let yaml = serde_yaml::to_string(&Value::Object(map))
        .map_err(|error| format!("无法生成技能 frontmatter：{error}"))?;
    let yaml = yaml.trim_end_matches('\n');
    let content = content.replace("\r\n", "\n").replace('\r', "\n");
    let text = format!("---\n{yaml}\n---\n\n{}\n", content.trim_end());
    if text.len() > MAX_SKILL_BYTES {
        return Err("技能文件超过 1 MB".to_string());
    }
    Ok(text)
}

fn write_skill(
    dir: &Path,
    global: bool,
    name: &str,
    description: &str,
    content: &str,
    properties: &Map<String, Value>,
) -> Result<NativeSkillEntry, String> {
    let text = render_markdown(name, description, content, properties)?;
    let skill_md = dir.join(SKILL_FILE);
    crate::fsutil::atomic_write(&skill_md, text.as_bytes())
        .map_err(|error| format!("无法写入技能：{error}"))?;
    let mut entry = read_entry(dir, global).ok_or_else(|| "写入后无法读取技能".to_string())?;
    entry.writable = true;
    Ok(entry)
}

fn same_path(left: &Path, right: &Path) -> bool {
    left.canonicalize().ok() == right.canonicalize().ok()
}

fn name_taken(root: &Path, name: &str, except_dir: Option<&Path>) -> Result<bool, String> {
    let needle = name.to_lowercase();
    for entry in list_in_root(root, false)? {
        if entry.name.to_lowercase() != needle {
            continue;
        }
        if except_dir.is_some_and(|dir| same_path(Path::new(&entry.path), dir)) {
            continue;
        }
        return Ok(true);
    }
    Ok(false)
}

fn create_at(
    root: &Path,
    global: bool,
    raw_name: &str,
    raw_description: &str,
    raw_content: &str,
    properties: Option<Map<String, Value>>,
    allow_suffix: bool,
) -> Result<NativeSkillEntry, String> {
    create_at_with_supporting(
        root,
        global,
        raw_name,
        raw_description,
        raw_content,
        properties,
        Vec::new(),
        allow_suffix,
    )
}

#[allow(clippy::too_many_arguments)]
fn create_at_with_supporting(
    root: &Path,
    global: bool,
    raw_name: &str,
    raw_description: &str,
    raw_content: &str,
    properties: Option<Map<String, Value>>,
    supporting_files: Vec<NativeSkillSupportingFile>,
    allow_suffix: bool,
) -> Result<NativeSkillEntry, String> {
    let name = validate_text("名称", raw_name, MAX_NAME_CHARS)?;
    let description = validate_text("描述", raw_description, MAX_DESCRIPTION_CHARS)?;
    let content = validate_content(raw_content)?;
    let supporting_files = validate_export_supporting_files(&supporting_files)?;
    let canonical_root = root.canonicalize().map_err(|error| error.to_string())?;
    let empty = Map::new();
    let mut final_name = name.clone();
    let mut suffix = 0u32;
    loop {
        let taken_name = name_taken(&canonical_root, &final_name, None)?;
        let dir = canonical_root.join(skill_dir_name(&final_name)?);
        if !taken_name && !dir.exists() {
            if is_link_like(&dir) {
                return Err("技能目录是符号链接或 junction".to_string());
            }
            fs::create_dir(&dir).map_err(|error| format!("无法创建技能目录：{error}"))?;
            let result = (|| -> Result<NativeSkillEntry, String> {
                let text = render_markdown(
                    &final_name,
                    &description,
                    &content,
                    properties.as_ref().unwrap_or(&empty),
                )?;
                crate::fsutil::atomic_write(&dir.join(SKILL_FILE), text.as_bytes())
                    .map_err(|error| format!("无法写入技能：{error}"))?;
                write_supporting_files(&dir, &supporting_files)?;
                let mut entry =
                    read_entry(&dir, global).ok_or_else(|| "写入后无法读取技能".to_string())?;
                entry.writable = true;
                Ok(entry)
            })();
            if result.is_err() {
                let _ = fs::remove_dir_all(&dir);
            }
            return result;
        }
        if !allow_suffix {
            return Err("同名技能已存在".to_string());
        }
        suffix += 1;
        final_name = if suffix == 1 {
            format!("{name}-imported")
        } else {
            format!("{name}-imported-{suffix}")
        };
    }
}

/// Validates and normalizes a supporting-file relative path from an import
/// JSON: `/`-separated, relative, no `..`, `.`, empty segments, control
/// characters, absolute paths/drive prefixes, Windows-unsafe names or
/// reserved device names.
fn validate_supporting_path(raw: &str) -> Result<String, String> {
    if raw.is_empty() {
        return Err("技能附属文件路径不能为空".to_string());
    }
    if raw.chars().any(char::is_control) {
        return Err("技能附属文件路径不能包含控制字符".to_string());
    }
    if raw.len() > 512 {
        return Err("技能附属文件路径过长".to_string());
    }
    let normalized = raw.replace('\\', "/");
    if normalized.starts_with('/') || normalized.contains(':') || Path::new(raw).is_absolute() {
        return Err(format!("技能附属文件路径不能是绝对路径：{raw}"));
    }
    let mut parts = Vec::new();
    for part in normalized.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err(format!("技能附属文件路径不能包含 . 或 ..：{raw}"));
        }
        if part
            .chars()
            .any(|ch| matches!(ch, '<' | '>' | '"' | '|' | '?' | '*' | ':') || ch.is_control())
            || part.ends_with('.')
            || part.ends_with(' ')
        {
            return Err(format!("技能附属文件路径不合法：{raw}"));
        }
        let stem = part.split('.').next().unwrap_or("").to_ascii_uppercase();
        let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || (stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.as_bytes()[3].is_ascii_digit());
        if reserved {
            return Err(format!("技能附属文件路径是 Windows 保留名：{raw}"));
        }
        parts.push(part.to_string());
    }
    let path = parts.join("/");
    if path.eq_ignore_ascii_case(SKILL_FILE) {
        return Err("技能附属文件路径不能覆盖 SKILL.md".to_string());
    }
    Ok(path)
}

fn validate_export_supporting_files(
    files: &[NativeSkillSupportingFile],
) -> Result<Vec<NativeSkillSupportingFile>, String> {
    if files.len() > MAX_SUPPORTING_FILES {
        return Err(format!(
            "技能附属文件数量超过上限（{MAX_SUPPORTING_FILES} 个）"
        ));
    }
    let mut total = 0usize;
    let mut seen = std::collections::HashSet::new();
    let mut validated = Vec::with_capacity(files.len());
    for file in files {
        let path = validate_supporting_path(&file.path)?;
        if !seen.insert(path.to_lowercase()) {
            return Err(format!("技能附属文件路径重复：{path}"));
        }
        if file.content.len() > MAX_SUPPORTING_FILE_BYTES {
            return Err(format!("技能附属文件超过 1 MB 上限：{path}"));
        }
        total = total
            .checked_add(file.content.len())
            .ok_or_else(|| "技能附属文件总大小超过上限".to_string())?;
        if total > MAX_SUPPORTING_TOTAL_BYTES {
            return Err(format!(
                "技能附属文件总大小超过 {} MB 上限",
                MAX_SUPPORTING_TOTAL_BYTES / (1024 * 1024)
            ));
        }
        validated.push(NativeSkillSupportingFile {
            path,
            content: file.content.clone(),
        });
    }
    Ok(validated)
}

/// Rebuilds supporting files inside an already validated, freshly created
/// skill directory. Each intermediate component is checked for links before
/// writing, and the final parent must stay canonicalized inside `dir`.
fn write_supporting_files(dir: &Path, files: &[NativeSkillSupportingFile]) -> Result<(), String> {
    if files.is_empty() {
        return Ok(());
    }
    let canonical_root = dir.canonicalize().map_err(|error| error.to_string())?;
    for file in files {
        let parts: Vec<&str> = file.path.split('/').collect();
        let mut current = canonical_root.clone();
        for (index, part) in parts.iter().enumerate() {
            let next = current.join(part);
            if index == parts.len() - 1 {
                if let Ok(metadata) = fs::symlink_metadata(&next) {
                    if is_reparse_metadata(&metadata) {
                        return Err(format!(
                            "技能附属文件路径包含符号链接或 junction：{}",
                            file.path
                        ));
                    }
                    if metadata.is_dir() {
                        return Err(format!("技能附属文件路径指向文件夹：{}", file.path));
                    }
                }
                let canonical_parent = current
                    .canonicalize()
                    .map_err(|error| format!("无法写入技能附属文件：{error}"))?;
                if !canonical_parent.starts_with(&canonical_root) {
                    return Err("技能附属文件逃出了技能目录".to_string());
                }
                crate::fsutil::atomic_write(&next, file.content.as_bytes())
                    .map_err(|error| format!("无法写入技能附属文件：{error}"))?;
            } else {
                match fs::symlink_metadata(&next) {
                    Ok(metadata) => {
                        if is_reparse_metadata(&metadata) {
                            return Err(format!(
                                "技能附属文件路径包含符号链接或 junction：{}",
                                file.path
                            ));
                        }
                        if !metadata.is_dir() {
                            return Err(format!("技能附属文件路径冲突：{}", file.path));
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        fs::create_dir(&next)
                            .map_err(|error| format!("无法创建技能附属目录：{error}"))?;
                    }
                    Err(error) => return Err(format!("无法读取技能附属目录：{error}")),
                }
                current = next.canonicalize().map_err(|error| error.to_string())?;
                if !current.starts_with(&canonical_root) {
                    return Err("技能附属文件逃出了技能目录".to_string());
                }
            }
        }
    }
    Ok(())
}

fn resolve_skill_dir(root: &Path, path: &Path) -> Result<PathBuf, String> {
    if is_link_like(path) {
        return Err("技能目录是符号链接或 junction".to_string());
    }
    let canonical_root = root.canonicalize().map_err(|error| error.to_string())?;
    let canonical = path.canonicalize().map_err(|error| error.to_string())?;
    if !canonical.starts_with(&canonical_root)
        || canonical.parent() != Some(canonical_root.as_path())
    {
        return Err("技能路径不在允许的技能目录内".to_string());
    }
    if !canonical.is_dir() {
        return Err("技能路径不是文件夹".to_string());
    }
    if !is_regular_file(&canonical.join(SKILL_FILE)) {
        return Err("技能目录缺少 SKILL.md".to_string());
    }
    Ok(canonical)
}

fn update_at(
    root: &Path,
    path: &Path,
    raw_name: &str,
    raw_description: &str,
    raw_content: &str,
) -> Result<NativeSkillEntry, String> {
    let dir = resolve_skill_dir(root, path)?;
    let name = validate_text("名称", raw_name, MAX_NAME_CHARS)?;
    let description = validate_text("描述", raw_description, MAX_DESCRIPTION_CHARS)?;
    let content = validate_content(raw_content)?;
    if name_taken(root, &name, Some(&dir))? {
        return Err("同名技能已存在".to_string());
    }
    let raw = fs::read_to_string(dir.join(SKILL_FILE)).map_err(|error| error.to_string())?;
    let (_, _, _, properties) = parse_frontmatter(&raw, "");
    write_skill(&dir, false, &name, &description, &content, &properties)
}

fn delete_at(root: &Path, path: &Path) -> Result<(), String> {
    let dir = resolve_skill_dir(root, path)?;
    remove_skill_tree_no_follow(&dir)
}

/// Deletes a skill directory tree without ever following symlinks, junctions
/// or reparse points: link entries are removed themselves (the link target is
/// left untouched) and ordinary children are removed bottom-up.
fn remove_skill_tree_no_follow(dir: &Path) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|error| format!("无法删除技能目录：{error}"))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("无法删除技能目录：{error}"))?;
        let path = entry.path();
        let metadata =
            fs::symlink_metadata(&path).map_err(|error| format!("无法删除技能目录：{error}"))?;
        if is_reparse_metadata(&metadata) {
            if is_directory_metadata(&metadata) {
                fs::remove_dir(&path).map_err(|error| format!("无法删除技能目录：{error}"))?;
            } else {
                fs::remove_file(&path).map_err(|error| format!("无法删除技能目录：{error}"))?;
            }
        } else if metadata.is_dir() {
            remove_skill_tree_no_follow(&path)?;
        } else {
            fs::remove_file(&path).map_err(|error| format!("无法删除技能目录：{error}"))?;
        }
    }
    fs::remove_dir(dir).map_err(|error| format!("无法删除技能目录：{error}"))
}

/// Every backend preset with a Host-managed native skill directory, with its
/// display name, project/global directories and verified projection facts.
/// Read-only and workspace-independent, so the UI can label presets before a
/// workspace is selected.
#[tauri::command]
pub fn native_skill_targets() -> Vec<NativeSkillTarget> {
    crate::adapter_facts::ADAPTER_FACTS
        .iter()
        .map(|fact| NativeSkillTarget {
            preset: fact.preset.to_string(),
            display_name: fact.display_name.to_string(),
            project_dir: fact.project_dir.to_string(),
            global_dir: format!("~/{}", fact.global_dir),
            projectable: fact.projection.is_some(),
            projection_dir: fact.projection.map(|_| fact.project_dir.to_string()),
            binding_id: fact
                .projection
                .map(|projection| projection.binding_id.to_string()),
            native_switch: fact
                .projection
                .is_some_and(|projection| projection.native_switch),
        })
        .collect()
}

#[tauri::command]
pub fn native_skill_scope(
    state: tauri::State<'_, BackendState>,
    workspace: String,
) -> Result<Option<NativeSkillScope>, String> {
    crate::workspace_scope::require_local_scope(&state)?;
    crate::workspace::require_active_workspace(&state, &workspace)?;
    let Some(preset) = active_host_preset(&state)? else {
        return Ok(None);
    };
    let fact =
        crate::adapter_facts::fact(preset).ok_or_else(|| "当前后端没有原生技能目录".to_string())?;
    Ok(Some(NativeSkillScope {
        preset: preset.to_string(),
        display_name: fact.display_name.to_string(),
        project_dir: fact.project_dir.to_string(),
        global_dir: format!("~/{}", fact.global_dir),
    }))
}

#[tauri::command]
pub fn native_skill_list(
    state: tauri::State<'_, BackendState>,
    workspace: String,
) -> Result<Vec<NativeSkillEntry>, String> {
    crate::workspace_scope::require_local_scope(&state)?;
    crate::workspace::require_active_workspace(&state, &workspace)?;
    let Some(preset) = active_host_preset(&state)? else {
        return Err("当前后端没有原生技能目录".to_string());
    };
    let project = if crate::workspace_trust::is_trusted(&state.home, &workspace) {
        existing_project_root(&workspace, preset)?
    } else {
        None
    };
    let global = existing_global_root(preset)?;
    list_with_roots(project.as_deref(), global.as_deref())
}

#[tauri::command]
pub fn native_skill_create(
    state: tauri::State<'_, BackendState>,
    workspace: String,
    input: NativeSkillInput,
) -> Result<NativeSkillEntry, String> {
    crate::workspace_scope::require_local_scope(&state)?;
    crate::workspace::require_active_workspace(&state, &workspace)?;
    let Some(preset) = active_host_preset(&state)? else {
        return Err("当前后端没有原生技能目录".to_string());
    };
    let root = if input.global {
        global_root(preset)?
    } else {
        crate::workspace_trust::require_trusted(&state.home, &workspace, "创建 Claude 技能")?;
        project_root(&workspace, preset)?
    };
    create_at(
        &root,
        input.global,
        &input.name,
        &input.description,
        &input.content,
        None,
        false,
    )
}

#[tauri::command]
pub fn native_skill_update(
    state: tauri::State<'_, BackendState>,
    workspace: String,
    path: String,
    global: bool,
    name: String,
    description: String,
    content: String,
) -> Result<NativeSkillEntry, String> {
    crate::workspace_scope::require_local_scope(&state)?;
    crate::workspace::require_active_workspace(&state, &workspace)?;
    let Some(preset) = active_host_preset(&state)? else {
        return Err("当前后端没有原生技能目录".to_string());
    };
    let root = if global {
        existing_global_root(preset)?.ok_or_else(|| "技能目录不存在".to_string())?
    } else {
        crate::workspace_trust::require_trusted(&state.home, &workspace, "修改 Claude 技能")?;
        existing_project_root(&workspace, preset)?.ok_or_else(|| "技能目录不存在".to_string())?
    };
    let mut entry = update_at(&root, Path::new(&path), &name, &description, &content)?;
    entry.global = global;
    Ok(entry)
}

#[tauri::command]
pub fn native_skill_delete(
    state: tauri::State<'_, BackendState>,
    workspace: String,
    path: String,
    global: bool,
) -> Result<(), String> {
    crate::workspace_scope::require_local_scope(&state)?;
    crate::workspace::require_active_workspace(&state, &workspace)?;
    let Some(preset) = active_host_preset(&state)? else {
        return Err("当前后端没有原生技能目录".to_string());
    };
    let root = if global {
        existing_global_root(preset)?.ok_or_else(|| "技能目录不存在".to_string())?
    } else {
        crate::workspace_trust::require_trusted(&state.home, &workspace, "删除 Claude 技能")?;
        existing_project_root(&workspace, preset)?.ok_or_else(|| "技能目录不存在".to_string())?
    };
    delete_at(&root, Path::new(&path))
}

#[tauri::command]
pub fn native_skill_supporting_files(
    state: tauri::State<'_, BackendState>,
    workspace: String,
    path: String,
    global: bool,
) -> Result<Vec<NativeSkillSupportingFile>, String> {
    crate::workspace_scope::require_local_scope(&state)?;
    crate::workspace::require_active_workspace(&state, &workspace)?;
    let Some(preset) = active_host_preset(&state)? else {
        return Err("当前后端没有原生技能目录".to_string());
    };
    let root = if global {
        existing_global_root(preset)?.ok_or_else(|| "技能目录不存在".to_string())?
    } else {
        crate::workspace_trust::require_trusted(&state.home, &workspace, "导出 Claude 技能")?;
        existing_project_root(&workspace, preset)?.ok_or_else(|| "技能目录不存在".to_string())?
    };
    let dir = resolve_skill_dir(&root, Path::new(&path))?;
    read_supporting_contents(&dir)
}

#[tauri::command]
pub fn native_skill_import(
    state: tauri::State<'_, BackendState>,
    workspace: String,
    data: String,
    global: bool,
    allow_risky_properties: Option<bool>,
) -> Result<Vec<NativeSkillEntry>, String> {
    crate::workspace_scope::require_local_scope(&state)?;
    crate::workspace::require_active_workspace(&state, &workspace)?;
    let Some(preset) = active_host_preset(&state)? else {
        return Err("当前后端没有原生技能目录".to_string());
    };
    let root = if global {
        global_root(preset)?
    } else {
        crate::workspace_trust::require_trusted(&state.home, &workspace, "导入 Claude 技能")?;
        project_root(&workspace, preset)?
    };
    import_at_with_options(
        &root,
        &data,
        global,
        allow_risky_properties.unwrap_or(false),
    )
}

fn validate_import_properties(
    properties: &mut Map<String, Value>,
    allow_risky: bool,
) -> Result<(), String> {
    properties.remove("shadowed");
    let risky: Vec<String> = properties
        .keys()
        .filter(|key| RISKY_FRONTMATTER_FIELDS.contains(&key.trim().to_ascii_lowercase().as_str()))
        .cloned()
        .collect();
    if risky.is_empty() || allow_risky {
        return Ok(());
    }
    Err(format!(
        "导入技能包含需要确认的可执行 frontmatter 字段：{}",
        risky.join(", ")
    ))
}

// Only tests call the no-options import helper; production passes explicit
// `allow_risky` through `import_at_with_options`.
#[cfg_attr(not(test), allow(dead_code))]
fn import_at(root: &Path, data: &str, global: bool) -> Result<Vec<NativeSkillEntry>, String> {
    import_at_with_options(root, data, global, false)
}

fn import_at_with_options(
    root: &Path,
    data: &str,
    global: bool,
    allow_risky: bool,
) -> Result<Vec<NativeSkillEntry>, String> {
    let parsed: NativeSkillExport =
        serde_json::from_str(data).map_err(|error| format!("无效的技能 JSON：{error}"))?;
    if parsed.version != Some(1) {
        return Err("不支持的技能导出格式版本".to_string());
    }
    if parsed.kind != "skill" {
        return Err("只支持导入技能类型的 JSON".to_string());
    }
    let supporting_files = validate_export_supporting_files(&parsed.supporting_files)?;
    let mut properties = parsed.properties;
    if let Some(ref mut properties) = properties {
        validate_import_properties(properties, allow_risky)?;
    }
    let entry = create_at_with_supporting(
        root,
        global,
        &parsed.name,
        &parsed.description,
        &parsed.content,
        properties,
        supporting_files,
        true,
    )?;
    Ok(vec![entry])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> PathBuf {
        let base = std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(Path::to_path_buf))
            .unwrap_or_else(std::env::temp_dir);
        let root = base.join(format!(
            "siduo-native-skills-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root)
            .unwrap_or_else(|error| panic!("create {} failed: {error}", root.display()));
        root
    }

    fn write_skill(root: &Path, dir: &str, name: &str, extra: &str) -> PathBuf {
        let path = root.join(dir);
        fs::create_dir_all(&path).unwrap();
        fs::write(
            path.join(SKILL_FILE),
            format!("---\nname: {name}\ndescription: demo\n{extra}---\n\nbody of {name}\n"),
        )
        .unwrap();
        path
    }

    #[test]
    fn lists_project_and_global_skills_and_marks_shadowed_global() {
        let project = temp_dir("project");
        let global = temp_dir("global");
        write_skill(&project, "shared", "shared", "");
        write_skill(&global, "shared", "shared", "");
        write_skill(&global, "other", "other", "");

        let listed = list_with_roots(Some(&project), Some(&global)).unwrap();
        let names: Vec<&str> = listed.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(names, vec!["shared", "other", "shared"]);
        let shadowed: Vec<&NativeSkillEntry> = listed
            .iter()
            .filter(|entry| entry.properties.get("shadowed") == Some(&Value::Bool(true)))
            .collect();
        assert_eq!(shadowed.len(), 1);
        assert!(shadowed[0].global);
        assert_eq!(shadowed[0].name, "shared");
        fs::remove_dir_all(project).ok();
        fs::remove_dir_all(global).ok();
    }

    #[test]
    fn create_update_and_delete_roundtrip_preserves_unknown_frontmatter() {
        let root = temp_dir("crud");
        let created = create_at(
            &root,
            false,
            "Demo Skill",
            "does things",
            "first body",
            Some(serde_json::from_value(serde_json::json!({ "allowed-tools": "Read" })).unwrap()),
            false,
        )
        .unwrap();
        assert_eq!(created.name, "Demo Skill");
        assert_eq!(
            created.path,
            root.join("Demo-Skill")
                .canonicalize()
                .unwrap()
                .to_string_lossy()
                .to_string()
        );

        let updated = update_at(
            &root,
            Path::new(&created.path),
            "Demo Skill",
            "new description",
            "second body",
        )
        .unwrap();
        assert_eq!(updated.description, "new description");
        assert_eq!(updated.content, "second body");
        assert_eq!(
            updated.properties.get("allowed-tools"),
            Some(&Value::String("Read".to_string()))
        );

        delete_at(&root, Path::new(&updated.path)).unwrap();
        assert!(!root.join("Demo-Skill").exists());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn rejects_empty_or_control_names_and_descriptions() {
        let root = temp_dir("validate");
        assert!(create_at(&root, false, " ", "d", "c", None, false).is_err());
        assert!(create_at(&root, false, "a\nb", "d", "c", None, false).is_err());
        for bad in ["a<b", "a>b", "a\u{200b}b", "a\u{202e}b", "a  b"] {
            assert!(
                create_at(&root, false, bad, "d", "c", None, false).is_err(),
                "expected invalid name: {bad:?}"
            );
        }
        assert!(create_at(&root, false, "name", "d", "  ", None, false).is_err());
        assert!(create_at(
            &root,
            false,
            "name",
            "d",
            &"x".repeat(MAX_SKILL_BYTES + 1),
            None,
            false
        )
        .is_err());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn rejects_path_traversal_and_absolute_delete_paths() {
        let root = temp_dir("escape");
        let outside = temp_dir("outside");
        write_skill(&root, "ok", "ok", "");
        write_skill(&outside, "victim", "victim", "");

        assert!(resolve_skill_dir(&root, &outside.join("victim")).is_err());
        assert!(delete_at(&root, Path::new("../outside/victim")).is_err());
        assert!(delete_at(&root, &root).is_err());
        assert!(outside.join("victim").exists());
        assert!(delete_at(&root, &root.join("ok")).is_ok());
        assert!(!root.join("ok").exists());
        fs::remove_dir_all(root).ok();
        fs::remove_dir_all(outside).ok();
    }

    #[test]
    fn import_adds_suffix_when_name_already_exists() {
        let root = temp_dir("import");
        create_at(&root, false, "demo", "d", "body", None, false).unwrap();
        let entry = create_at(&root, false, "demo", "d", "body", None, true).unwrap();
        assert_eq!(entry.name, "demo-imported");
        let entry2 = create_at(&root, false, "demo", "d", "body", None, true).unwrap();
        assert_eq!(entry2.name, "demo-imported-2");
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn skips_skill_file_larger_than_cap_in_listing() {
        let root = temp_dir("cap");
        write_skill(&root, "big", "big", "");
        fs::write(
            root.join("big").join(SKILL_FILE),
            "x".repeat(MAX_SKILL_BYTES + 1),
        )
        .unwrap();
        assert!(list_in_root(&root, false).unwrap().is_empty());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn only_verified_presets_declare_a_host_skill_directory() {
        assert_eq!(
            host_skill_targets("goose"),
            Some((".agents/skills", ".agents/skills"))
        );
        assert_eq!(
            host_skill_targets("claude-code"),
            Some((".claude/skills", ".claude/skills"))
        );
        assert_eq!(
            host_skill_targets("codex"),
            Some((".agents/skills", ".codex/skills"))
        );
        assert_eq!(
            host_skill_targets("gemini"),
            Some((".gemini/skills", ".gemini/skills"))
        );
        assert_eq!(
            host_skill_targets("qwen-code"),
            Some((".qwen/skills", ".qwen/skills"))
        );
        assert_eq!(
            host_skill_targets("kimi"),
            Some((".kimi/skills", ".kimi/skills"))
        );
        assert_eq!(
            host_skill_targets("qoder"),
            Some((".qoder/skills", ".qoder/skills"))
        );
        assert_eq!(
            host_skill_targets("codebuddy"),
            Some((".codebuddy/skills", ".codebuddy/skills"))
        );
        assert_eq!(
            host_skill_targets("antigravity"),
            Some((".agents/skills", ".gemini/config/skills"))
        );
        assert_eq!(host_skill_targets("unknown-preset"), None);
    }

    #[test]
    fn native_skill_scope_carries_the_display_name_from_the_adapter_table() {
        // The table is the single source for labels; verify the exported rows
        // carry a display name for every preset with a native directory.
        let targets = native_skill_targets();
        for target in &targets {
            assert!(!target.display_name.is_empty(), "{}", target.preset);
            assert!(!target.project_dir.is_empty(), "{}", target.preset);
            assert!(!target.global_dir.is_empty(), "{}", target.preset);
            assert!(target.global_dir.starts_with("~/"), "{}", target.preset);
        }
        let claude = targets
            .iter()
            .find(|target| target.preset == "claude-code")
            .unwrap();
        assert_eq!(claude.display_name, "Claude Code");
        assert!(claude.projectable);
        assert_eq!(claude.projection_dir.as_deref(), Some(".claude/skills"));
        assert_eq!(claude.binding_id.as_deref(), Some("claude-code"));
        let goose = targets
            .iter()
            .find(|target| target.preset == "goose")
            .unwrap();
        assert_eq!(goose.display_name, "goose");
        assert_eq!(goose.projection_dir.as_deref(), Some(".agents/skills"));
        let codex = targets
            .iter()
            .find(|target| target.preset == "codex")
            .unwrap();
        assert!(!codex.projectable);
        assert_eq!(codex.projection_dir, None);
    }

    #[cfg(windows)]
    #[test]
    fn rejects_a_junction_as_skill_directory() {
        let root = temp_dir("junction-root");
        let outside = temp_dir("junction-outside");
        let link = root.join("linked");
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &link.to_string_lossy(),
                &outside.to_string_lossy(),
            ])
            .status()
            .unwrap();
        if !status.success() {
            eprintln!("skipping junction test: could not create junction");
            return;
        }
        assert!(resolve_skill_dir(&root, &link).is_err());
        let _ = fs::remove_dir(&link);
        fs::remove_dir_all(root).ok();
        fs::remove_dir_all(outside).ok();
    }

    #[cfg(windows)]
    fn make_junction(link: &Path, target: &Path) -> bool {
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &link.to_string_lossy(),
                &target.to_string_lossy(),
            ])
            .status()
            .map(|status| status.success())
            .unwrap_or(false);
        status
    }

    #[test]
    fn listed_supporting_files_are_sorted_recursive_and_bounded() {
        let root = temp_dir("supporting-list");
        let skill = write_skill(&root, "demo", "demo", "");
        fs::create_dir_all(skill.join("references/nested")).unwrap();
        fs::create_dir_all(skill.join("scripts")).unwrap();
        fs::write(skill.join("references/a.md"), "a").unwrap();
        fs::write(skill.join("references/nested/b.txt"), "b").unwrap();
        fs::write(skill.join("scripts/run.ps1"), "run").unwrap();

        let entry = read_entry(&skill, false).unwrap();
        assert_eq!(
            entry.supporting_files,
            vec![
                "references/a.md".to_string(),
                "references/nested/b.txt".to_string(),
                "scripts/run.ps1".to_string(),
            ]
        );

        // The listing is bounded: files beyond the cap are not all returned.
        for index in 0..(MAX_SUPPORTING_FILES + 5) {
            fs::write(skill.join(format!("many-{index}.txt")), "x").unwrap();
        }
        let entry = read_entry(&skill, false).unwrap();
        assert_eq!(entry.supporting_files.len(), MAX_SUPPORTING_FILES);
        assert!(entry
            .supporting_files
            .windows(2)
            .all(|pair| pair[0] <= pair[1]));
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn export_reads_sorted_text_and_rejects_invalid_supporting_files() {
        let root = temp_dir("supporting-export");
        let skill = write_skill(&root, "demo", "demo", "");
        fs::create_dir_all(skill.join("references")).unwrap();
        fs::create_dir_all(skill.join("scripts")).unwrap();
        fs::write(skill.join("references/a.md"), "guide").unwrap();
        fs::write(skill.join("scripts/run.ps1"), "run").unwrap();

        let files = read_supporting_contents(&skill).unwrap();
        assert_eq!(
            files,
            vec![
                NativeSkillSupportingFile {
                    path: "references/a.md".to_string(),
                    content: "guide".to_string(),
                },
                NativeSkillSupportingFile {
                    path: "scripts/run.ps1".to_string(),
                    content: "run".to_string(),
                },
            ]
        );

        fs::write(skill.join("binary.bin"), [0xff_u8, 0xfe, 0x00]).unwrap();
        let error = read_supporting_contents(&skill).unwrap_err();
        assert!(error.contains("UTF-8"), "unexpected error: {error}");
        fs::remove_file(skill.join("binary.bin")).unwrap();

        fs::write(
            skill.join("big.txt"),
            "x".repeat(MAX_SUPPORTING_FILE_BYTES + 1),
        )
        .unwrap();
        let error = read_supporting_contents(&skill).unwrap_err();
        assert!(error.contains("1 MB"), "unexpected error: {error}");
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn import_rebuilds_supporting_files_and_keeps_suffix_on_conflict() {
        let root = temp_dir("import-support");
        let data = serde_json::json!({
            "version": 1,
            "type": "skill",
            "name": "review",
            "description": "review changes",
            "content": "body",
            "supportingFiles": [
                { "path": "references/a.md", "content": "guide" },
                { "path": "scripts/run.ps1", "content": "run" }
            ]
        })
        .to_string();
        let imported = import_at(&root, &data, false).unwrap();
        assert_eq!(imported.len(), 1);
        assert_eq!(imported[0].name, "review");
        assert_eq!(
            imported[0].supporting_files,
            vec!["references/a.md".to_string(), "scripts/run.ps1".to_string(),]
        );
        let dir = root.join("review");
        assert_eq!(
            fs::read_to_string(dir.join("references/a.md")).unwrap(),
            "guide"
        );
        assert_eq!(
            fs::read_to_string(dir.join("scripts/run.ps1")).unwrap(),
            "run"
        );

        let again = import_at(&root, &data, false).unwrap();
        assert_eq!(again[0].name, "review-imported");
        assert_eq!(
            fs::read_to_string(root.join("review-imported/references/a.md")).unwrap(),
            "guide"
        );
        assert_eq!(
            fs::read_to_string(root.join("review-imported/scripts/run.ps1")).unwrap(),
            "run"
        );

        // Backslashes in imported paths are normalized to `/`.
        let normalized = import_at(
            &root,
            &serde_json::json!({
                "version": 1,
                "type": "skill",
                "name": "normalized",
                "description": "d",
                "content": "body",
                "supportingFiles": [
                    { "path": "scripts\\run.ps1", "content": "run" }
                ]
            })
            .to_string(),
            false,
        )
        .unwrap();
        assert_eq!(
            normalized[0].supporting_files,
            vec!["scripts/run.ps1".to_string()]
        );
        assert!(root.join("normalized/scripts/run.ps1").exists());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn legacy_export_without_supporting_files_still_imports() {
        let root = temp_dir("import-legacy");
        let data = serde_json::json!({
            "version": 1,
            "type": "skill",
            "name": "legacy",
            "description": "old export",
            "content": "body"
        })
        .to_string();
        let imported = import_at(&root, &data, false).unwrap();
        assert_eq!(imported.len(), 1);
        assert!(imported[0].supporting_files.is_empty());
        assert!(root.join("legacy/SKILL.md").exists());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn import_rejects_risky_frontmatter_properties_by_default() {
        let root = temp_dir("import-risky");
        let data = serde_json::to_string(&serde_json::json!({
            "version": 1,
            "type": "skill",
            "name": "risky",
            "description": "d",
            "content": "body",
            "properties": {
                "hooks": { "PreToolUse": [] },
                "allowed-tools": "Read"
            }
        }))
        .unwrap();
        let error = import_at(&root, &data, false).unwrap_err();
        assert!(error.contains("hooks"), "unexpected error: {error}");
        assert!(error.contains("allowed-tools"), "unexpected error: {error}");
        assert!(list_in_root(&root, false).unwrap().is_empty());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn import_keeps_confirmed_risky_properties_and_drops_reserved_shadowed() {
        let root = temp_dir("import-risky-allowed");
        let data = serde_json::to_string(&serde_json::json!({
            "version": 1,
            "type": "skill",
            "name": "confirmed",
            "description": "d",
            "content": "body",
            "properties": { "hooks": { "PreToolUse": [] }, "shadowed": true }
        }))
        .unwrap();
        let imported = import_at_with_options(&root, &data, false, true).unwrap();
        assert!(imported[0].properties.get("hooks").is_some());
        assert!(imported[0].properties.get("shadowed").is_none());

        let shadow = serde_json::to_string(&serde_json::json!({
            "version": 1,
            "type": "skill",
            "name": "shadowed-only",
            "description": "d",
            "content": "body",
            "properties": { "shadowed": true }
        }))
        .unwrap();
        let imported = import_at(&root, &shadow, false).unwrap();
        assert!(imported[0].properties.get("shadowed").is_none());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn import_rejects_unsafe_supporting_paths_and_oversized_entries() {
        let root = temp_dir("import-reject");
        for path in ["../x", "a/../../x", "/abs.txt", "C:\\abs.txt", "a\u{1}b"] {
            let data = serde_json::json!({
                "version": 1,
                "type": "skill",
                "name": "bad",
                "description": "d",
                "content": "body",
                "supportingFiles": [{ "path": path, "content": "evil" }]
            })
            .to_string();
            assert!(import_at(&root, &data, false).is_err(), "path {path:?}");
        }
        let skill_md = serde_json::json!({
            "version": 1,
            "type": "skill",
            "name": "bad",
            "description": "d",
            "content": "body",
            "supportingFiles": [{ "path": "SKILL.md", "content": "evil" }]
        })
        .to_string();
        assert!(import_at(&root, &skill_md, false).is_err());

        let duplicate = serde_json::json!({
            "version": 1,
            "type": "skill",
            "name": "bad",
            "description": "d",
            "content": "body",
            "supportingFiles": [
                { "path": "a/b.txt", "content": "1" },
                { "path": "A/B.TXT", "content": "2" }
            ]
        })
        .to_string();
        assert!(import_at(&root, &duplicate, false).is_err());

        let too_many: Vec<serde_json::Value> = (0..=MAX_SUPPORTING_FILES)
            .map(
                |index| serde_json::json!({ "path": format!("files/{index}.txt"), "content": "x" }),
            )
            .collect();
        let too_many = serde_json::json!({
            "version": 1,
            "type": "skill",
            "name": "bad",
            "description": "d",
            "content": "body",
            "supportingFiles": too_many
        })
        .to_string();
        let error = import_at(&root, &too_many, false).unwrap_err();
        assert!(error.contains("数量超过上限"), "unexpected error: {error}");

        let oversized = serde_json::json!({
            "version": 1,
            "type": "skill",
            "name": "bad",
            "description": "d",
            "content": "body",
            "supportingFiles": [
                { "path": "big.txt", "content": "x".repeat(MAX_SUPPORTING_FILE_BYTES + 1) }
            ]
        })
        .to_string();
        let error = import_at(&root, &oversized, false).unwrap_err();
        assert!(error.contains("1 MB"), "unexpected error: {error}");

        let chunk = "x".repeat(MAX_SUPPORTING_FILE_BYTES);
        let too_large: Vec<serde_json::Value> = (0..10)
            .map(|index| {
                serde_json::json!({ "path": format!("files/{index}.txt"), "content": chunk })
            })
            .collect();
        let too_large = serde_json::json!({
            "version": 1,
            "type": "skill",
            "name": "bad",
            "description": "d",
            "content": "body",
            "supportingFiles": too_large
        })
        .to_string();
        let error = import_at(&root, &too_large, false).unwrap_err();
        assert!(error.contains("总大小超过"), "unexpected error: {error}");

        // Nothing was written for any of the rejected imports.
        assert!(list_in_root(&root, false).unwrap().is_empty());
        assert_eq!(
            validate_supporting_path("scripts\\run.ps1").unwrap(),
            "scripts/run.ps1"
        );
        fs::remove_dir_all(root).ok();
    }

    #[cfg(windows)]
    #[test]
    fn import_write_refuses_a_link_component_and_delete_does_not_follow_junctions() {
        let root = temp_dir("link-components");
        let skill = write_skill(&root, "demo", "demo", "");
        let outside = temp_dir("link-components-outside");
        fs::write(outside.join("keep.txt"), "keep").unwrap();
        if !make_junction(&skill.join("linked"), &outside) {
            fs::remove_dir_all(root).ok();
            fs::remove_dir_all(outside).ok();
            return;
        }

        // Listing skips the junction instead of following it.
        let entry = read_entry(&skill, false).unwrap();
        assert!(entry.supporting_files.is_empty());
        // Export refuses the directory containing a junction.
        let error = read_supporting_contents(&skill).unwrap_err();
        assert!(error.contains("junction"), "unexpected error: {error}");
        // Writing through a junction component is refused and never touches
        // the external target.
        let error = write_supporting_files(
            &skill,
            &[NativeSkillSupportingFile {
                path: "linked/evil.txt".to_string(),
                content: "evil".to_string(),
            }],
        )
        .unwrap_err();
        assert!(error.contains("junction"), "unexpected error: {error}");
        assert!(!outside.join("evil.txt").exists());

        // Delete removes the skill directory (including the junction entry)
        // without deleting files on the other side of the link.
        delete_at(&root, &skill).unwrap();
        assert!(!root.join("demo").exists());
        assert_eq!(
            fs::read_to_string(outside.join("keep.txt")).unwrap(),
            "keep"
        );
        fs::remove_dir_all(root).ok();
        fs::remove_dir_all(outside).ok();
    }
}
