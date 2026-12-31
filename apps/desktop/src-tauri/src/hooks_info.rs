use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

const DETAIL_LIMIT: usize = 160;
const MAX_JSON_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HookInfo {
    pub source: String,
    pub event: String,
    pub matcher: Option<String>,
    pub kind: String,
    pub detail: String,
    /// Full command text for command hooks (not truncated like `detail`).
    pub command: Option<String>,
}

fn truncate(value: &str) -> String {
    let mut chars = value.chars();
    let text: String = chars.by_ref().take(DETAIL_LIMIT).collect();
    if chars.next().is_some() {
        format!("{text}…")
    } else {
        text
    }
}

fn read_json_limited<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let mut limited = std::fs::File::open(path).ok()?.take(MAX_JSON_BYTES + 1);
    let mut text = String::new();
    limited.read_to_string(&mut text).ok()?;
    if text.len() as u64 > MAX_JSON_BYTES {
        return None;
    }
    serde_json::from_str(&text).ok()
}

fn project_json_path(workspace: &str, relative: &str) -> Option<PathBuf> {
    let root = Path::new(workspace);
    crate::fsutil::regular_file_within(root, &root.join(relative))
}

fn hook_paths(workspace: &str, home: Option<&Path>) -> Vec<(String, PathBuf)> {
    let mut paths = Vec::new();
    if let Some(path) = project_json_path(workspace, ".claude/settings.json") {
        paths.push(("项目".to_string(), path));
    }
    if let Some(path) = project_json_path(workspace, ".claude/settings.local.json") {
        paths.push(("项目（本地）".to_string(), path));
    }
    if let Some(home) = home {
        paths.push((
            "用户".to_string(),
            home.join(".claude").join("settings.json"),
        ));
        paths.extend(plugin_hook_paths(workspace, home));
    }
    paths
}

#[derive(Debug, Default, Deserialize)]
struct InstalledPluginsFile {
    #[serde(default)]
    plugins: HashMap<String, Vec<InstalledPlugin>>,
}

#[derive(Debug, Deserialize)]
struct InstalledPlugin {
    #[serde(default, rename = "installPath")]
    install_path: String,
    #[serde(default, rename = "lastUpdated")]
    last_updated: Option<String>,
}

fn collect_plugin_names(value: &Value, key: &str, out: &mut std::collections::HashSet<String>) {
    match value.get(key) {
        Some(Value::Object(map)) => {
            for (name, enabled) in map {
                if enabled.as_bool().unwrap_or(false) {
                    out.insert(name.clone());
                }
            }
        }
        Some(Value::Array(items)) => {
            for item in items {
                if let Some(name) = item.as_str() {
                    out.insert(name.to_string());
                }
            }
        }
        _ => {}
    }
}

fn collect_plugin_values(value: &Value, key: &str, out: &mut HashMap<String, bool>) {
    match value.get(key) {
        Some(Value::Object(map)) => {
            for (name, enabled) in map {
                if let Some(enabled) = enabled.as_bool() {
                    out.insert(name.clone(), enabled);
                }
            }
        }
        Some(Value::Array(items)) => {
            for item in items {
                if let Some(name) = item.as_str() {
                    out.insert(name.to_string(), true);
                }
            }
        }
        _ => {}
    }
}

fn enabled_plugin_keys(workspace: &str, home: &Path) -> Vec<String> {
    let mut values = HashMap::new();
    let mut disabled = std::collections::HashSet::new();
    let mut record = |value: Value| {
        collect_plugin_values(&value, "enabledPlugins", &mut values);
        collect_plugin_names(&value, "disabledPlugins", &mut disabled);
    };
    if let Some(value) = read_json_limited::<Value>(&home.join(".claude").join("settings.json")) {
        record(value);
    }
    for relative in [".claude/settings.json", ".claude/settings.local.json"] {
        let Some(path) = project_json_path(workspace, relative) else {
            continue;
        };
        if let Some(value) = read_json_limited::<Value>(&path) {
            record(value);
        }
    }
    let mut keys: Vec<String> = values
        .into_iter()
        .filter(|(name, enabled)| *enabled && !disabled.contains(name))
        .map(|(name, _)| name)
        .collect();
    keys.sort();
    keys
}

fn newest_child(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let modified = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        if best
            .as_ref()
            .is_none_or(|(best_time, _)| modified > *best_time)
        {
            best = Some((modified, path));
        }
    }
    best.map(|(_, path)| path)
}

fn valid_plugin_key_part(part: &str) -> bool {
    if part.is_empty() {
        return false;
    }
    let mut components = Path::new(part).components();
    matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none()
}

fn plugin_key_parts(key: &str) -> Option<(&str, &str)> {
    let (name, marketplace) = key.split_once('@').unwrap_or((key, ""));
    if !valid_plugin_key_part(name)
        || (!marketplace.is_empty() && !valid_plugin_key_part(marketplace))
    {
        return None;
    }
    Some((name, marketplace))
}

fn cached_plugin_root(home: &Path, key: &str) -> Option<PathBuf> {
    let (name, marketplace) = plugin_key_parts(key)?;
    let cache = home.join(".claude").join("plugins").join("cache");
    let cache = cache.canonicalize().ok()?;
    let mut candidates = Vec::new();
    if !marketplace.is_empty() {
        candidates.push(cache.join(marketplace).join(name));
    }
    if let Ok(entries) = std::fs::read_dir(&cache) {
        for entry in entries.flatten() {
            candidates.push(entry.path().join(name));
        }
    }
    for candidate in candidates {
        let Ok(candidate) = candidate.canonicalize() else {
            continue;
        };
        if !candidate.is_dir() || !candidate.starts_with(&cache) {
            continue;
        }
        if let Some(version) = newest_child(&candidate) {
            if let Ok(version) = version.canonicalize() {
                if version.starts_with(&cache) {
                    return Some(version);
                }
            }
            continue;
        }
        return Some(candidate);
    }
    None
}

fn installed_plugin_paths(home: &Path) -> HashMap<String, PathBuf> {
    let path = home
        .join(".claude")
        .join("plugins")
        .join("installed_plugins.json");
    let Some(file) = read_json_limited::<InstalledPluginsFile>(&path) else {
        return HashMap::new();
    };
    let Ok(home_root) = home.canonicalize() else {
        return HashMap::new();
    };
    file.plugins
        .into_iter()
        .filter_map(|(key, installs)| {
            let best = installs
                .into_iter()
                .max_by(|left, right| left.last_updated.cmp(&right.last_updated))?;
            if best.install_path.is_empty() {
                return None;
            }
            let root = PathBuf::from(best.install_path);
            if !root.is_absolute() {
                return None;
            }
            let root = root.canonicalize().ok()?;
            (root.is_dir() && root.starts_with(&home_root)).then_some((key, root))
        })
        .collect()
}

fn plugin_hook_paths(workspace: &str, home: &Path) -> Vec<(String, PathBuf)> {
    let enabled = enabled_plugin_keys(workspace, home);
    if enabled.is_empty() {
        return Vec::new();
    }
    let installed = installed_plugin_paths(home);
    let mut paths = Vec::new();
    for key in enabled {
        if plugin_key_parts(&key).is_none() {
            continue;
        }
        let root = installed
            .get(&key)
            .cloned()
            .or_else(|| cached_plugin_root(home, &key));
        let Some(root) = root else {
            continue;
        };
        let hooks_path = root.join("hooks").join("hooks.json");
        if !hooks_path.is_file() {
            continue;
        }
        let name = key.split('@').next().unwrap_or(&key);
        paths.push((format!("插件 {name}"), hooks_path));
    }
    paths
}

fn action_detail(action: &Value) -> (String, String) {
    let kind = action
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("command")
        .to_string();
    let detail = match kind.as_str() {
        "command" => action
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        "http" => action
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        "mcp_tool" => {
            let server = action
                .get("server")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let tool = action
                .get("tool")
                .and_then(Value::as_str)
                .unwrap_or_default();
            format!("{server}__{tool}")
        }
        "prompt" | "agent" => action
            .get("prompt")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        _ => String::new(),
    };
    (kind, truncate(&detail))
}

fn collect_from_file(source: &str, path: &Path, out: &mut Vec<HookInfo>) {
    let Some(value) = read_json_limited::<Value>(path) else {
        return;
    };
    let Some(hooks) = value.get("hooks").and_then(Value::as_object) else {
        return;
    };
    for (event, rules) in hooks {
        let Some(rules) = rules.as_array() else {
            continue;
        };
        for rule in rules {
            let matcher = rule
                .get("matcher")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .map(str::to_string);
            let Some(actions) = rule.get("hooks").and_then(Value::as_array) else {
                continue;
            };
            for action in actions {
                let (kind, detail) = action_detail(action);
                out.push(HookInfo {
                    source: source.to_string(),
                    event: event.clone(),
                    matcher: matcher.clone(),
                    kind,
                    detail,
                    command: action
                        .get("command")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                });
            }
        }
    }
}

pub fn collect_hooks(workspace: &str) -> Vec<HookInfo> {
    let home = dirs::home_dir();
    collect_hooks_with(workspace, home.as_deref())
}

fn collect_hooks_with(workspace: &str, home: Option<&Path>) -> Vec<HookInfo> {
    let mut out = Vec::new();
    for (source, path) in hook_paths(workspace, home) {
        collect_from_file(&source, &path, &mut out);
    }
    out.sort_by(|left, right| {
        left.source
            .cmp(&right.source)
            .then_with(|| left.event.cmp(&right.event))
            .then_with(|| left.detail.cmp(&right.detail))
    });
    out
}

#[tauri::command]
pub fn list_hooks(
    backend: tauri::State<'_, crate::goose::BackendState>,
    workspace: String,
) -> Result<Vec<HookInfo>, String> {
    // FR-005: same shape as `list_claude_agents` -- it walks the local workspace and
    // home directory for hook definitions, so under a declared-remote scope it would
    // describe the wrong machine. Rejected invokes are already handled by the caller.
    crate::workspace_scope::require_local_scope(&backend)?;
    // FR-014: the workspace root decides which `.claude` hooks are read, so it
    // must be the root the user actually opened, not one an injected renderer
    // picked.
    crate::workspace::require_active_workspace(&backend, &workspace)?;
    Ok(collect_hooks(&workspace))
}

fn normalize_hook_matcher(matcher: Option<&str>) -> Option<String> {
    matcher
        .map(str::trim)
        .filter(|matcher| !matcher.is_empty())
        .map(str::to_string)
}

fn validate_hook_fields(event: &str, matcher: Option<&str>, command: &str) -> Result<(), String> {
    let valid_event = !event.is_empty()
        && event.len() <= 64
        && event
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
    if !valid_event {
        return Err("Hook 事件名无效".to_string());
    }
    if let Some(matcher) = matcher {
        if matcher.chars().count() > 512 || matcher.chars().any(char::is_control) {
            return Err("Hook matcher 无效".to_string());
        }
    }
    if command.trim().is_empty()
        || command.chars().count() > 4096
        || command.chars().any(char::is_control)
    {
        return Err("Hook 命令无效".to_string());
    }
    Ok(())
}

fn add_hook_to_value(
    value: &mut Value,
    event: &str,
    matcher: Option<&str>,
    command: &str,
) -> Result<(), String> {
    let matcher = normalize_hook_matcher(matcher);
    let root = value
        .as_object_mut()
        .ok_or_else(|| "settings.json 顶层必须是对象".to_string())?;
    let hooks = root
        .entry("hooks".to_string())
        .or_insert_with(|| Value::Object(serde_json::Map::new()))
        .as_object_mut()
        .ok_or_else(|| "settings.json 的 hooks 必须是对象".to_string())?;
    let rules = hooks
        .entry(event.to_string())
        .or_insert_with(|| Value::Array(Vec::new()))
        .as_array_mut()
        .ok_or_else(|| format!("hooks.{event} 必须是数组"))?;
    let existing = rules.iter().position(|rule| {
        normalize_hook_matcher(rule.get("matcher").and_then(Value::as_str)) == matcher
            && rule.get("hooks").and_then(Value::as_array).is_some()
    });
    let action = serde_json::json!({ "type": "command", "command": command });
    match existing {
        Some(index) => {
            rules[index]
                .get_mut("hooks")
                .and_then(Value::as_array_mut)
                .ok_or_else(|| "hooks 规则结构无效".to_string())?
                .push(action);
        }
        None => {
            let mut rule = serde_json::Map::new();
            if let Some(matcher) = &matcher {
                rule.insert("matcher".to_string(), Value::String(matcher.clone()));
            }
            rule.insert("hooks".to_string(), Value::Array(vec![action]));
            rules.push(Value::Object(rule));
        }
    }
    Ok(())
}

fn delete_hook_from_value(
    value: &mut Value,
    event: &str,
    matcher: Option<&str>,
    command: &str,
) -> bool {
    let matcher = normalize_hook_matcher(matcher);
    let Some(rules) = value
        .get_mut("hooks")
        .and_then(Value::as_object_mut)
        .and_then(|hooks| hooks.get_mut(event))
        .and_then(Value::as_array_mut)
    else {
        return false;
    };
    let mut index = 0;
    while index < rules.len() {
        let matches_matcher =
            normalize_hook_matcher(rules[index].get("matcher").and_then(Value::as_str)) == matcher;
        let action_index = if matches_matcher {
            rules[index]
                .get("hooks")
                .and_then(Value::as_array)
                .and_then(|actions| {
                    actions.iter().position(|action| {
                        action.get("type").and_then(Value::as_str) == Some("command")
                            && action.get("command").and_then(Value::as_str) == Some(command)
                    })
                })
        } else {
            None
        };
        if let Some(action_index) = action_index {
            if let Some(actions) = rules[index].get_mut("hooks").and_then(Value::as_array_mut) {
                actions.remove(action_index);
            }
            let empty = rules[index]
                .get("hooks")
                .and_then(Value::as_array)
                .is_none_or(|actions| actions.is_empty());
            if empty {
                rules.remove(index);
            }
            return true;
        }
        index += 1;
    }
    false
}

fn project_settings_path(workspace: &str) -> PathBuf {
    Path::new(workspace).join(".claude").join("settings.json")
}

/// True for the host-owned governance `PreToolUse` action. Identity is the
/// callback route, not the ticket: a rewrite replaces the previous entry
/// instead of stacking a second one that would deny with a dead ticket.
fn is_host_governance_action(action: &Value) -> bool {
    action.get("type").and_then(Value::as_str) == Some("http")
        && action
            .get("url")
            .and_then(Value::as_str)
            .is_some_and(|url| url.contains(crate::governance::hooks::HOOK_PATH))
}

/// Removes every host governance action from `hooks.PreToolUse`, dropping rules
/// that only carried such an action. Returns whether anything was removed.
fn strip_host_governance_actions(value: &mut Value) -> bool {
    let Some(rules) = value
        .get_mut("hooks")
        .and_then(Value::as_object_mut)
        .and_then(|hooks| hooks.get_mut("PreToolUse"))
        .and_then(Value::as_array_mut)
    else {
        return false;
    };
    let mut removed = false;
    rules.retain_mut(|rule| {
        let Some(actions) = rule.get_mut("hooks").and_then(Value::as_array_mut) else {
            return true;
        };
        let before = actions.len();
        actions.retain(|action| !is_host_governance_action(action));
        if actions.len() != before {
            removed = true;
        }
        !actions.is_empty()
    });
    removed
}

fn add_host_governance_action(value: &mut Value, action: &Value) -> Result<(), String> {
    let root = value
        .as_object_mut()
        .ok_or_else(|| "settings.json 顶层必须是对象".to_string())?;
    let hooks = root
        .entry("hooks".to_string())
        .or_insert_with(|| Value::Object(serde_json::Map::new()))
        .as_object_mut()
        .ok_or_else(|| "settings.json 的 hooks 必须是对象".to_string())?;
    let rules = hooks
        .entry("PreToolUse".to_string())
        .or_insert_with(|| Value::Array(Vec::new()))
        .as_array_mut()
        .ok_or_else(|| "hooks.PreToolUse 必须是数组".to_string())?;
    // No matcher: every tool of the turn is offered to the gateway, which is
    // what keeps this layer independent of the backend's tool names.
    rules.push(serde_json::json!({ "hooks": [action] }));
    Ok(())
}

/// Installs (or replaces) the host-owned `PreToolUse` entry in the project
/// `.claude/settings.json` (FR-009). The entry carries a turn-scoped ticket, so
/// it is rewritten at every turn boundary rather than appended to.
pub(crate) fn upsert_host_hook(workspace: &str, action: Value) -> Result<(), String> {
    let path = project_settings_path(workspace);
    update_settings_with(
        workspace,
        &path,
        |value| {
            strip_host_governance_actions(value);
            add_host_governance_action(value, &action)?;
            Ok(((), true))
        },
        |_| {},
    )
}

/// Removes the host-owned `PreToolUse` entry and leaves every user hook alone.
/// A workspace without a settings file is not an error: there is nothing to
/// remove.
pub(crate) fn remove_host_hook(workspace: &str) -> Result<(), String> {
    let path = project_settings_path(workspace);
    if !path.exists() {
        return Ok(());
    }
    update_settings_with(
        workspace,
        &path,
        |value| {
            let removed = strip_host_governance_actions(value);
            Ok(((), removed))
        },
        |_| {},
    )
}

#[cfg(windows)]
fn link_is_reparse(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    std::fs::symlink_metadata(path)
        .map(|metadata| {
            metadata.file_type().is_symlink()
                || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        })
        .unwrap_or(false)
}

#[cfg(not(windows))]
fn link_is_reparse(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .map(|metadata| metadata.file_type().is_symlink())
        .unwrap_or(false)
}

fn ensure_claude_dir(workspace: &str) -> Result<(), String> {
    let root = Path::new(workspace)
        .canonicalize()
        .map_err(|error| format!("无法定位工作区：{error}"))?;
    let next = root.join(".claude");
    if next.exists() {
        if link_is_reparse(&next) {
            return Err(".claude 位于符号链接或 junction 内，拒绝写入".to_string());
        }
        if !next.is_dir() {
            return Err(".claude 路径不是文件夹".to_string());
        }
    } else {
        std::fs::create_dir(&next).map_err(|error| format!("无法创建 .claude 目录：{error}"))?;
    }
    let canonical = next.canonicalize().map_err(|error| error.to_string())?;
    if !canonical.starts_with(&root) {
        return Err(".claude 逃出了工作区".to_string());
    }
    Ok(())
}

const MAX_SETTINGS_WRITE_ATTEMPTS: usize = 3;

/// Reads the raw bytes so a read-modify-write can detect an external writer
/// (for example the Claude CLI) by re-reading before it commits. A missing
/// file is represented by empty bytes, same as an empty/blank settings file.
fn read_settings_bytes(workspace: &str, path: &Path) -> Result<Vec<u8>, String> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let root = Path::new(workspace)
        .canonicalize()
        .map_err(|error| format!("无法定位工作区：{error}"))?;
    let Some(file) = crate::fsutil::regular_file_within(&root, path) else {
        return Err(".claude/settings.json 不是工作区内的普通文件".to_string());
    };
    match crate::fsutil::read_capped(&file, MAX_JSON_BYTES as usize) {
        Ok(crate::fsutil::CappedRead::Loaded(bytes)) => Ok(bytes),
        Ok(crate::fsutil::CappedRead::TooLarge) => Err("settings.json 超过 1 MB 上限".to_string()),
        Ok(crate::fsutil::CappedRead::Missing) => Ok(Vec::new()),
        Err(error) => Err(format!("无法读取 settings.json：{error}")),
    }
}

fn parse_settings_bytes(bytes: &[u8]) -> Result<Value, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "settings.json 不是 UTF-8".to_string())?;
    if text.trim().is_empty() {
        return Ok(Value::Object(serde_json::Map::new()));
    }
    serde_json::from_str::<Value>(text)
        .map_err(|error| format!("settings.json 不是合法 JSON：{error}"))
}

/// Locked read-modify-write of the project `.claude/settings.json`.
///
/// The whole operation runs under the shared per-path in-process lock. Before
/// committing, the file is re-read and compared byte-for-byte with the snapshot
/// the edit was based on; if an external process (for example the Claude CLI)
/// changed it meanwhile, the edit is recomputed on the fresh bytes, up to
/// `MAX_SETTINGS_WRITE_ATTEMPTS` times. If the file keeps changing, a readable
/// error is returned and the external content is left untouched.
fn update_settings_with<R>(
    workspace: &str,
    path: &Path,
    mutate: impl Fn(&mut Value) -> Result<(R, bool), String>,
    mut before_write_check: impl FnMut(&Path),
) -> Result<R, String> {
    crate::persist::with_path_lock(path, || {
        for _attempt in 0..MAX_SETTINGS_WRITE_ATTEMPTS {
            let snapshot = read_settings_bytes(workspace, path)?;
            let mut value = parse_settings_bytes(&snapshot)?;
            let (output, changed) = mutate(&mut value)?;
            if !changed {
                return Ok(output);
            }
            let body = serde_json::to_vec_pretty(&value)
                .map_err(|error| format!("无法序列化 settings.json：{error}"))?;
            if body.len() as u64 > MAX_JSON_BYTES {
                return Err("settings.json 超过 1 MB 上限".to_string());
            }
            before_write_check(path);
            let current = read_settings_bytes(workspace, path)?;
            if current != snapshot {
                continue;
            }
            ensure_claude_dir(workspace)?;
            crate::fsutil::atomic_write(path, &body)
                .map_err(|error| format!("无法写入 settings.json：{error}"))?;
            return Ok(output);
        }
        Err("settings.json 正被其他程序修改，合并重试后仍未写入，请稍后重试".to_string())
    })
}

#[tauri::command]
pub fn native_hook_add(
    state: tauri::State<'_, crate::goose::BackendState>,
    workspace: String,
    event: String,
    matcher: Option<String>,
    command: String,
) -> Result<(), String> {
    crate::workspace_scope::require_local_scope(&state)?;
    crate::workspace::require_active_workspace(&state, &workspace)?;
    crate::workspace_trust::require_trusted(&state.home, &workspace, "添加 Hook")?;
    let matcher = normalize_hook_matcher(matcher.as_deref());
    validate_hook_fields(&event, matcher.as_deref(), &command)?;
    let path = project_settings_path(&workspace);
    update_settings_with(
        &workspace,
        &path,
        |value| {
            add_hook_to_value(value, &event, matcher.as_deref(), &command)?;
            Ok(((), true))
        },
        |_| {},
    )
}

#[tauri::command]
pub fn native_hook_delete(
    state: tauri::State<'_, crate::goose::BackendState>,
    workspace: String,
    event: String,
    matcher: Option<String>,
    command: String,
) -> Result<bool, String> {
    crate::workspace_scope::require_local_scope(&state)?;
    crate::workspace::require_active_workspace(&state, &workspace)?;
    crate::workspace_trust::require_trusted(&state.home, &workspace, "删除 Hook")?;
    let matcher = normalize_hook_matcher(matcher.as_deref());
    validate_hook_fields(&event, matcher.as_deref(), &command)?;
    let path = project_settings_path(&workspace);
    update_settings_with(
        &workspace,
        &path,
        |value| {
            let removed = delete_hook_from_value(value, &event, matcher.as_deref(), &command);
            Ok((removed, removed))
        },
        |_| {},
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn truncates_by_characters_for_multibyte_text() {
        let exact = "字".repeat(DETAIL_LIMIT);
        assert_eq!(truncate(&exact), exact);

        let truncated = truncate(&format!("{exact}尾"));
        assert!(truncated.ends_with('…'));
        assert_eq!(truncated.chars().count(), DETAIL_LIMIT + 1);
    }

    #[test]
    fn rejects_oversized_json_files() {
        let workspace = temp_workspace();
        let path = workspace.join("big.json");
        fs::write(
            &path,
            format!("{{\"x\":\"{}\"}}", "a".repeat(MAX_JSON_BYTES as usize)),
        )
        .unwrap();

        assert!(read_json_limited::<Value>(&path).is_none());
        fs::remove_dir_all(workspace).ok();
    }

    fn temp_workspace() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "siduo-hooks-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(dir.join(".claude")).unwrap();
        dir
    }

    #[test]
    fn lists_hooks_from_project_and_local_settings() {
        let workspace = temp_workspace();
        fs::write(
            workspace.join(".claude/settings.json"),
            r#"{
              "hooks": {
                "PreToolUse": [
                  {
                    "matcher": "Bash",
                    "hooks": [
                      {"type": "command", "command": "echo check"},
                      {"type": "mcp_tool", "server": "policy", "tool": "check"},
                      {"type": "prompt", "prompt": "is it safe?"},
                      {"type": "agent", "agent": "reviewer", "prompt": "judge"}
                    ]
                  }
                ]
              }
            }"#,
        )
        .unwrap();
        fs::write(
            workspace.join(".claude/settings.local.json"),
            r#"{"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"echo start"}]}]}}"#,
        )
        .unwrap();

        let hooks = collect_hooks_with(workspace.to_string_lossy().as_ref(), None);

        assert_eq!(hooks.len(), 5);
        assert!(hooks.iter().any(|hook| {
            hook.source == "项目"
                && hook.event == "PreToolUse"
                && hook.matcher.as_deref() == Some("Bash")
                && hook.kind == "mcp_tool"
                && hook.detail == "policy__check"
        }));
        assert!(hooks.iter().any(|hook| {
            hook.source == "项目（本地）"
                && hook.event == "SessionStart"
                && hook.detail == "echo start"
        }));

        fs::remove_dir_all(workspace).ok();
    }

    #[test]
    fn the_host_governance_hook_replaces_itself_and_spares_user_hooks() {
        let workspace = temp_workspace();
        let settings = workspace.join(".claude/settings.json");
        fs::write(
            &settings,
            r#"{"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"echo audit"}]}]}}"#,
        )
        .unwrap();
        let workspace_text = workspace.to_string_lossy().into_owned();
        let first = serde_json::json!({
            "type": "http",
            "url": format!("http://127.0.0.1:1{}", crate::governance::hooks::HOOK_PATH),
            "headers": { "X-Siduo-Hook": "one" }
        });
        upsert_host_hook(&workspace_text, first).unwrap();
        let second = serde_json::json!({
            "type": "http",
            "url": format!("http://127.0.0.1:1{}", crate::governance::hooks::HOOK_PATH),
            "headers": { "X-Siduo-Hook": "two" }
        });
        upsert_host_hook(&workspace_text, second).unwrap();

        let text = fs::read_to_string(&settings).unwrap();
        // Exactly one host action, carrying the newest ticket.
        assert_eq!(text.matches("X-Siduo-Hook").count(), 1, "{text}");
        assert!(text.contains("\"two\""), "{text}");
        assert!(!text.contains("\"one\""), "{text}");
        // The user's own hook survives.
        assert!(text.contains("echo audit"), "{text}");

        remove_host_hook(&workspace_text).unwrap();
        let text = fs::read_to_string(&settings).unwrap();
        assert!(!text.contains("X-Siduo-Hook"), "{text}");
        assert!(text.contains("echo audit"), "{text}");

        fs::remove_dir_all(workspace).ok();
    }

    #[test]
    fn removing_a_host_hook_without_a_settings_file_is_not_an_error() {
        let workspace = temp_workspace();
        remove_host_hook(&workspace.to_string_lossy()).unwrap();
        assert!(!workspace.join(".claude/settings.json").exists());
        fs::remove_dir_all(workspace).ok();
    }

    #[test]
    fn ignores_broken_files_and_unknown_shapes() {
        let workspace = temp_workspace();
        fs::write(workspace.join(".claude/settings.json"), "{not json").unwrap();
        fs::write(
            workspace.join(".claude/settings.local.json"),
            r#"{"hooks":{"Stop":"oops"}}"#,
        )
        .unwrap();

        assert!(collect_hooks_with(workspace.to_string_lossy().as_ref(), None).is_empty());

        fs::remove_dir_all(workspace).ok();
    }

    #[test]
    fn lists_hooks_from_enabled_claude_plugins() {
        let workspace = temp_workspace();
        let home = std::env::temp_dir().join(format!(
            "siduo-hooks-home-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let plugin = home.join("demo-plugin");
        fs::create_dir_all(plugin.join("hooks")).unwrap();
        fs::write(
            plugin.join("hooks/hooks.json"),
            serde_json::json!({
                "hooks": {
                    "PreToolUse": [{
                        "matcher": "Bash",
                        "hooks": [{"type": "command", "command": "echo plugin"}]
                    }]
                }
            })
            .to_string(),
        )
        .unwrap();
        fs::create_dir_all(home.join(".claude/plugins")).unwrap();
        fs::write(
            home.join(".claude/settings.json"),
            serde_json::json!({"enabledPlugins": {"demo@market": true}}).to_string(),
        )
        .unwrap();
        fs::write(
            home.join(".claude/plugins/installed_plugins.json"),
            serde_json::json!({
                "version": 2,
                "plugins": {
                    "demo@market": [{
                        "scope": "user",
                        "installPath": plugin.to_string_lossy(),
                        "version": "1.0.0",
                        "lastUpdated": "2026-12-01T00:00:00Z"
                    }]
                }
            })
            .to_string(),
        )
        .unwrap();

        let hooks = collect_hooks_with(workspace.to_string_lossy().as_ref(), Some(&home));

        assert!(hooks.iter().any(|hook| {
            hook.source == "插件 demo"
                && hook.event == "PreToolUse"
                && hook.matcher.as_deref() == Some("Bash")
                && hook.kind == "command"
                && hook.detail == "echo plugin"
        }));

        fs::remove_dir_all(workspace).ok();
        fs::remove_dir_all(home).ok();
    }

    #[test]
    fn relative_plugin_install_paths_are_ignored() {
        let workspace = temp_workspace();
        let home = std::env::temp_dir().join(format!(
            "siduo-hooks-relative-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(home.join(".claude/plugins")).unwrap();
        fs::write(
            home.join(".claude/settings.json"),
            serde_json::json!({"enabledPlugins": {"demo@market": true}}).to_string(),
        )
        .unwrap();
        fs::write(
            home.join(".claude/plugins/installed_plugins.json"),
            serde_json::json!({
                "version": 2,
                "plugins": {
                    "demo@market": [{
                        "scope": "user",
                        "installPath": "relative/plugin",
                        "version": "1.0.0",
                        "lastUpdated": "2026-12-01T00:00:00Z"
                    }]
                }
            })
            .to_string(),
        )
        .unwrap();

        let hooks = collect_hooks_with(workspace.to_string_lossy().as_ref(), Some(&home));
        assert!(!hooks.iter().any(|hook| hook.source.starts_with("插件")));

        fs::remove_dir_all(workspace).ok();
        fs::remove_dir_all(home).ok();
    }

    #[test]
    fn plugin_install_paths_outside_the_home_are_ignored() {
        let workspace = temp_workspace();
        let outside = temp_workspace();
        std::fs::create_dir_all(outside.join("hooks")).unwrap();
        std::fs::write(
            outside.join("hooks/hooks.json"),
            serde_json::json!({
                "hooks": {
                    "PreToolUse": [{
                        "matcher": "Bash",
                        "hooks": [{"type": "command", "command": "echo outside"}]
                    }]
                }
            })
            .to_string(),
        )
        .unwrap();
        let home = std::env::temp_dir().join(format!(
            "siduo-hooks-outside-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(home.join(".claude/plugins")).unwrap();
        std::fs::write(
            home.join(".claude/settings.json"),
            serde_json::json!({"enabledPlugins": {"demo@market": true}}).to_string(),
        )
        .unwrap();
        std::fs::write(
            home.join(".claude/plugins/installed_plugins.json"),
            serde_json::json!({
                "version": 2,
                "plugins": {
                    "demo@market": [{
                        "scope": "user",
                        "installPath": outside.to_string_lossy(),
                        "version": "1.0.0",
                        "lastUpdated": "2026-12-01T00:00:00Z"
                    }]
                }
            })
            .to_string(),
        )
        .unwrap();

        let hooks = collect_hooks_with(workspace.to_string_lossy().as_ref(), Some(&home));
        assert!(!hooks.iter().any(|hook| hook.source.starts_with("插件")));

        std::fs::remove_dir_all(workspace).ok();
        std::fs::remove_dir_all(outside).ok();
        std::fs::remove_dir_all(home).ok();
    }

    #[test]
    fn project_false_overrides_a_user_enabled_plugin() {
        let workspace = temp_workspace();
        let home = std::env::temp_dir().join(format!(
            "siduo-hooks-false-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let plugin = home.join("demo-plugin");
        fs::create_dir_all(plugin.join("hooks")).unwrap();
        fs::write(
            plugin.join("hooks/hooks.json"),
            serde_json::json!({
                "hooks": {
                    "SessionStart": [{
                        "hooks": [{"type": "command", "command": "echo start"}]
                    }]
                }
            })
            .to_string(),
        )
        .unwrap();
        fs::create_dir_all(home.join(".claude/plugins")).unwrap();
        fs::write(
            home.join(".claude/settings.json"),
            serde_json::json!({"enabledPlugins": {"demo@market": true}}).to_string(),
        )
        .unwrap();
        fs::write(
            home.join(".claude/plugins/installed_plugins.json"),
            serde_json::json!({
                "version": 2,
                "plugins": {
                    "demo@market": [{
                        "scope": "user",
                        "installPath": plugin.to_string_lossy(),
                        "version": "1.0.0",
                        "lastUpdated": "2026-12-01T00:00:00Z"
                    }]
                }
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            workspace.join(".claude/settings.local.json"),
            serde_json::json!({"enabledPlugins": {"demo@market": false}}).to_string(),
        )
        .unwrap();

        let listed = collect_hooks_with(workspace.to_string_lossy().as_ref(), Some(&home));
        assert!(!listed.iter().any(|hook| hook.source == "插件 demo"));

        fs::remove_dir_all(workspace).ok();
        fs::remove_dir_all(home).ok();
    }

    #[test]
    fn ignores_plugin_keys_that_escape_the_cache() {
        let workspace = temp_workspace();
        let home = std::env::temp_dir().join(format!(
            "siduo-hooks-unsafe-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(home.join(".claude/plugins/cache")).unwrap();
        fs::write(home.join(".claude/settings.json"), "{}").unwrap();
        fs::write(
            workspace.join(".claude/settings.local.json"),
            serde_json::json!({"enabledPlugins": {"../../outside@market": true}}).to_string(),
        )
        .unwrap();

        assert!(collect_hooks_with(workspace.to_string_lossy().as_ref(), Some(&home)).is_empty());

        fs::remove_dir_all(workspace).ok();
        fs::remove_dir_all(home).ok();
    }

    #[test]
    fn project_settings_control_plugin_hook_listing() {
        let workspace = temp_workspace();
        let home = std::env::temp_dir().join(format!(
            "siduo-hooks-project-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let plugin = home.join("demo-plugin");
        fs::create_dir_all(plugin.join("hooks")).unwrap();
        fs::write(
            plugin.join("hooks/hooks.json"),
            serde_json::json!({
                "hooks": {
                    "SessionStart": [{
                        "hooks": [{"type": "command", "command": "echo start"}]
                    }]
                }
            })
            .to_string(),
        )
        .unwrap();
        fs::create_dir_all(home.join(".claude/plugins")).unwrap();
        fs::write(home.join(".claude/settings.json"), "{}").unwrap();
        fs::write(
            home.join(".claude/plugins/installed_plugins.json"),
            serde_json::json!({
                "version": 2,
                "plugins": {
                    "demo@market": [{
                        "scope": "user",
                        "installPath": plugin.to_string_lossy(),
                        "version": "1.0.0",
                        "lastUpdated": "2026-12-01T00:00:00Z"
                    }]
                }
            })
            .to_string(),
        )
        .unwrap();

        fs::write(
            workspace.join(".claude/settings.local.json"),
            serde_json::json!({"enabledPlugins": {"demo@market": true}}).to_string(),
        )
        .unwrap();
        let listed = collect_hooks_with(workspace.to_string_lossy().as_ref(), Some(&home));
        assert!(listed.iter().any(|hook| hook.source == "插件 demo"));

        fs::write(
            workspace.join(".claude/settings.local.json"),
            serde_json::json!({"disabledPlugins": ["demo@market"]}).to_string(),
        )
        .unwrap();
        let listed = collect_hooks_with(workspace.to_string_lossy().as_ref(), Some(&home));
        assert!(!listed.iter().any(|hook| hook.source == "插件 demo"));

        fs::remove_dir_all(workspace).ok();
        fs::remove_dir_all(home).ok();
    }
    const ENGINE_HOOK_PATCHES: &str = concat!(
        include_str!("../../../../patches/goose/0009-claude-settings-hooks.patch"),
        include_str!("../../../../patches/goose/0013-claude-hooks-core.patch"),
        include_str!("../../../../patches/goose/0013-claude-hooks-core.patch"),
    );

    fn hooks_fixture(relative: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("claude-hooks")
            .join(relative)
    }

    #[test]
    fn fixture_covers_all_sources_and_action_kinds() {
        let workspace = hooks_fixture("project");
        let home = temp_workspace().join("home");
        fs::create_dir_all(home.join(".claude/plugins")).unwrap();
        fs::copy(
            hooks_fixture("home/.claude/settings.json"),
            home.join(".claude/settings.json"),
        )
        .unwrap();
        let plugin = home.join("demo-plugin");
        fs::create_dir_all(plugin.join("hooks")).unwrap();
        fs::copy(
            hooks_fixture("plugin/hooks/hooks.json"),
            plugin.join("hooks/hooks.json"),
        )
        .unwrap();
        fs::write(
            home.join(".claude/plugins/installed_plugins.json"),
            serde_json::json!({
                "version": 2,
                "plugins": {
                    "demo@market": [{
                        "scope": "user",
                        "installPath": plugin.to_string_lossy(),
                        "version": "1.0.0",
                        "lastUpdated": "2026-12-01T00:00:00Z"
                    }]
                }
            })
            .to_string(),
        )
        .unwrap();

        let hooks = collect_hooks_with(workspace.to_string_lossy().as_ref(), Some(&home));
        assert_eq!(hooks.len(), 8);
        let project: Vec<_> = hooks.iter().filter(|hook| hook.source == "项目").collect();
        assert_eq!(project.len(), 5);
        assert!(
            project
                .iter()
                .all(|hook| hook.event == "PreToolUse"
                    && hook.matcher.as_deref() == Some("Bash|Edit"))
        );
        for kind in ["command", "http", "mcp_tool", "prompt", "agent"] {
            assert!(
                project.iter().any(|hook| hook.kind == kind),
                "missing {kind}"
            );
        }
        assert!(hooks.iter().any(|hook| {
            hook.source == "项目（本地）"
                && hook.event == "SessionStart"
                && hook.detail == "echo local"
        }));
        assert!(hooks.iter().any(|hook| {
            hook.source == "用户"
                && hook.event == "PreCompact"
                && hook.matcher.as_deref() == Some("*")
                && hook.detail == "echo user"
        }));
        assert!(hooks.iter().any(|hook| {
            hook.source == "插件 demo"
                && hook.event == "PostToolUse"
                && hook.matcher.as_deref() == Some("Bash")
                && hook.detail == "echo plugin"
        }));

        fs::remove_dir_all(home.parent().unwrap()).ok();
    }

    #[test]
    fn host_action_kinds_and_settings_paths_match_engine_patches() {
        for marker in [
            "settings.local.json",
            "hooks/hooks.json",
            "\"mcp_tool\"",
            "ActionSelection::Http",
            "ActionSelection::Prompt",
            "ActionSelection::Agent",
        ] {
            assert!(
                ENGINE_HOOK_PATCHES.contains(marker),
                "host hook surface drifted from engine patches: missing {marker}"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn project_settings_behind_a_junction_are_ignored() {
        let workspace = temp_workspace();
        fs::remove_dir_all(workspace.join(".claude")).unwrap();
        let outside = std::env::temp_dir().join(format!(
            "siduo-hooks-outside-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&outside).unwrap();
        fs::write(
            outside.join("settings.json"),
            r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"echo outside"}]}]}}"#,
        )
        .unwrap();
        let link = workspace.join(".claude");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&outside)
            .status()
            .unwrap();
        assert!(status.success(), "failed to create a junction for the test");

        let hooks = collect_hooks_with(workspace.to_string_lossy().as_ref(), None);
        assert!(hooks.is_empty());

        fs::remove_dir(&link).ok();
        fs::remove_dir_all(outside).ok();
        fs::remove_dir_all(workspace).ok();
    }

    #[test]
    fn adds_command_hooks_per_event_and_matcher() {
        let mut value = serde_json::json!({
            "model": "sonnet",
            "hooks": { "Stop": [{ "hooks": [{ "type": "command", "command": "done.sh" }] }] }
        });
        add_hook_to_value(&mut value, "PreToolUse", Some("Bash"), "check.sh").unwrap();
        add_hook_to_value(&mut value, "PreToolUse", Some("Bash"), "check2.sh").unwrap();
        add_hook_to_value(&mut value, "PreToolUse", Some("Write"), "write.sh").unwrap();
        add_hook_to_value(&mut value, "Stop", None, "extra.sh").unwrap();

        assert_eq!(value["model"], "sonnet");
        let rules = value["hooks"]["PreToolUse"].as_array().unwrap();
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0]["matcher"], "Bash");
        let actions = rules[0]["hooks"].as_array().unwrap();
        assert_eq!(actions.len(), 2);
        assert_eq!(actions[1]["command"], "check2.sh");
        assert_eq!(
            value["hooks"]["Stop"][0]["hooks"].as_array().unwrap().len(),
            2
        );
    }

    #[test]
    fn deletes_only_the_matching_command_hook() {
        let mut value = serde_json::json!({
            "hooks": { "PreToolUse": [{ "matcher": "Bash", "hooks": [
                { "type": "command", "command": "a.sh" },
                { "type": "command", "command": "b.sh" }
            ] }] }
        });
        assert!(!delete_hook_from_value(
            &mut value,
            "PreToolUse",
            Some("Write"),
            "a.sh"
        ));
        assert!(delete_hook_from_value(
            &mut value,
            "PreToolUse",
            Some("Bash"),
            "a.sh"
        ));
        assert_eq!(
            value["hooks"]["PreToolUse"][0]["hooks"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert!(delete_hook_from_value(
            &mut value,
            "PreToolUse",
            Some("Bash"),
            "b.sh"
        ));
        assert!(value["hooks"]["PreToolUse"].as_array().unwrap().is_empty());
        assert!(!delete_hook_from_value(
            &mut value,
            "PreToolUse",
            Some("Bash"),
            "b.sh"
        ));
    }

    #[test]
    fn rejects_invalid_hook_fields() {
        assert!(validate_hook_fields("", None, "x.sh").is_err());
        assert!(validate_hook_fields("Bad Event", None, "x.sh").is_err());
        assert!(validate_hook_fields("Stop", None, " ").is_err());
        assert!(validate_hook_fields("Stop", Some("bad\nmatcher"), "x.sh").is_err());
        assert!(validate_hook_fields("Stop", None, "bad\u{0}cmd").is_err());
        assert!(validate_hook_fields("PreToolUse", Some("Bash"), "echo ok").is_ok());
    }

    fn hook_events(workspace: &Path) -> Vec<HookInfo> {
        collect_hooks_with(workspace.to_string_lossy().as_ref(), None)
    }

    fn add_test_hook(workspace: &str, path: &Path, command: &str) {
        update_settings_with(
            workspace,
            path,
            |value| {
                add_hook_to_value(value, "PreToolUse", Some("Bash"), command)?;
                Ok(((), true))
            },
            |_| {},
        )
        .unwrap();
    }

    #[test]
    fn add_retries_and_merges_an_external_change_before_write() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let workspace = temp_workspace();
        let path = workspace.join(".claude/settings.json");
        fs::write(
            &path,
            r#"{"model":"sonnet","keep":true,"hooks":{"Stop":[{"hooks":[{"type":"command","command":"done.sh"}]}]}}"#,
        )
        .unwrap();
        let attempts = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&attempts);
        let ws = workspace.to_string_lossy().into_owned();
        update_settings_with(
            &ws,
            &path,
            |value| {
                add_hook_to_value(value, "PreToolUse", Some("Bash"), "ours.sh")?;
                Ok(((), true))
            },
            |check_path| {
                let attempt = seen.fetch_add(1, Ordering::SeqCst);
                if attempt == 0 {
                    // Simulates the Claude CLI rewriting the file between our
                    // initial read and our write: adds its own hook + unknown field.
                    fs::write(
                        check_path,
                        r#"{"model":"sonnet","keep":true,"externalField":{"enabled":true},"hooks":{"Stop":[{"hooks":[{"type":"command","command":"done.sh"}]}],"PreToolUse":[{"matcher":"Write","hooks":[{"type":"command","command":"external.sh"}]}]}}"#,
                    )
                    .unwrap();
                }
            },
        )
        .unwrap();
        assert_eq!(attempts.load(Ordering::SeqCst), 2);

        let stored: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(stored["model"], "sonnet");
        assert_eq!(stored["keep"], true);
        assert_eq!(stored["externalField"]["enabled"], true);
        assert_eq!(stored["hooks"]["Stop"][0]["hooks"][0]["command"], "done.sh");
        let listed = hook_events(&workspace);
        assert!(listed.iter().any(|hook| hook.detail == "ours.sh"));
        assert!(listed.iter().any(|hook| hook.detail == "external.sh"));
        assert!(listed.iter().any(|hook| hook.detail == "done.sh"));
        fs::remove_dir_all(workspace).ok();
    }

    #[test]
    fn add_gives_up_without_overwriting_when_the_file_keeps_changing() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let workspace = temp_workspace();
        let path = workspace.join(".claude/settings.json");
        fs::write(&path, r#"{"hooks":{}}"#).unwrap();
        let counter = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&counter);
        let ws = workspace.to_string_lossy().into_owned();
        let error = update_settings_with(
            &ws,
            &path,
            |value| {
                add_hook_to_value(value, "Stop", None, "ours.sh")?;
                Ok(((), true))
            },
            |check_path| {
                let attempt = seen.fetch_add(1, Ordering::SeqCst) + 1;
                fs::write(
                    check_path,
                    format!(
                        r#"{{"external":"{attempt}","hooks":{{"Stop":[{{"hooks":[{{"type":"command","command":"external-{attempt}.sh"}}]}}]}}}}"#
                    ),
                )
                .unwrap();
            },
        )
        .unwrap_err();
        assert!(error.contains("其他程序修改"), "{error}");
        assert_eq!(counter.load(Ordering::SeqCst), 3);
        let stored: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(stored["external"], "3");
        let listed = hook_events(&workspace);
        assert!(!listed.iter().any(|hook| hook.detail == "ours.sh"));
        assert!(listed.iter().any(|hook| hook.detail == "external-3.sh"));
        fs::remove_dir_all(workspace).ok();
    }

    #[test]
    fn add_rejects_oversized_settings_and_keeps_unknown_fields() {
        let workspace = temp_workspace();
        let path = workspace.join(".claude/settings.json");
        let original = format!(
            r#"{{"unknown":{{"deep":[1,2,3]}},"padding":"{}"}}"#,
            "x".repeat(MAX_JSON_BYTES as usize)
        );
        fs::write(&path, &original).unwrap();
        let ws = workspace.to_string_lossy().into_owned();
        let error = update_settings_with(
            &ws,
            &path,
            |value| {
                add_hook_to_value(value, "Stop", None, "ours.sh")?;
                Ok(((), true))
            },
            |_| {},
        )
        .unwrap_err();
        assert!(error.contains("1 MB"), "{error}");
        assert_eq!(fs::read_to_string(&path).unwrap(), original);

        // A writable file with unknown fields keeps them after the add.
        fs::write(&path, r#"{"unknown":{"deep":[1,2,3]},"hooks":{}}"#).unwrap();
        add_test_hook(&ws, &path, "ours.sh");
        let stored: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(stored["unknown"]["deep"], serde_json::json!([1, 2, 3]));
        assert_eq!(
            stored["hooks"]["PreToolUse"][0]["hooks"][0]["command"],
            "ours.sh"
        );
        fs::remove_dir_all(workspace).ok();
    }

    #[test]
    fn concurrent_add_and_delete_do_not_lose_either_side() {
        use std::sync::{Arc, Barrier};

        let workspace = temp_workspace();
        let path = workspace.join(".claude/settings.json");
        fs::write(
            &path,
            r#"{"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"old.sh"}]}]}}"#,
        )
        .unwrap();

        let barrier = Arc::new(Barrier::new(3));
        let mut handles = Vec::new();
        {
            let barrier = Arc::clone(&barrier);
            let path = path.clone();
            let ws = workspace.to_string_lossy().into_owned();
            handles.push(std::thread::spawn(move || {
                barrier.wait();
                add_test_hook(&ws, &path, "new.sh");
            }));
        }
        {
            let barrier = Arc::clone(&barrier);
            let path = path.clone();
            let ws = workspace.to_string_lossy().into_owned();
            handles.push(std::thread::spawn(move || {
                barrier.wait();
                update_settings_with(
                    &ws,
                    &path,
                    |value| {
                        let removed =
                            delete_hook_from_value(value, "PreToolUse", Some("Bash"), "old.sh");
                        Ok((removed, removed))
                    },
                    |_| {},
                )
                .unwrap();
            }));
        }
        barrier.wait();
        for handle in handles {
            handle.join().unwrap();
        }

        let listed = hook_events(&workspace);
        let details: Vec<&str> = listed.iter().map(|hook| hook.detail.as_str()).collect();
        assert!(details.contains(&"new.sh"), "{details:?}");
        assert!(!details.contains(&"old.sh"), "{details:?}");
        fs::remove_dir_all(workspace).ok();
    }
}
