//! Claude hooks listing and project-hook editing for the server host: reads
//! `.claude/settings.json`, `.claude/settings.local.json` and the user's
//! `~/.claude/settings.json` (`hooks` objects) and edits the project file with
//! the same shape the desktop host uses. Plugin `hooks/hooks.json` files are
//! not scanned here.

use serde::Serialize;
use serde_json::{Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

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

fn regular_file_within(root: &Path, path: &Path) -> Option<PathBuf> {
    let canonical_root = root.canonicalize().ok()?;
    let canonical = path.canonicalize().ok()?;
    if !canonical.starts_with(&canonical_root) {
        return None;
    }
    let metadata = fs::metadata(&canonical).ok()?;
    if metadata.is_file() {
        Some(canonical)
    } else {
        None
    }
}

fn hook_paths(workspace: &Path, home: Option<&Path>) -> Vec<(String, PathBuf)> {
    let mut paths = Vec::new();
    if let Some(path) = regular_file_within(workspace, &workspace.join(".claude/settings.json")) {
        paths.push(("项目".to_string(), path));
    }
    if let Some(path) =
        regular_file_within(workspace, &workspace.join(".claude/settings.local.json"))
    {
        paths.push(("项目（本地）".to_string(), path));
    }
    if let Some(home) = home {
        let user = home.join(".claude").join("settings.json");
        if let Some(path) = regular_file_within(home, &user).or_else(|| {
            // Outside the home dir the canonical check does not apply; fall back
            // to the plain file check for the fixed `~/.claude/settings.json`.
            fs::metadata(&user)
                .ok()
                .filter(|m| m.is_file())
                .map(|_| user.clone())
        }) {
            paths.push(("用户".to_string(), path));
        }
    }
    paths
}

fn read_json_limited(path: &Path) -> Option<Value> {
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_JSON_BYTES {
        return None;
    }
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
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
    let Some(value) = read_json_limited(path) else {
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

pub fn collect(workspace: &Path, home: Option<&Path>) -> Vec<HookInfo> {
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
        .or_insert_with(|| Value::Object(Map::new()))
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
            let mut rule = Map::new();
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

fn project_settings_path(workspace: &Path) -> PathBuf {
    workspace.join(".claude").join("settings.json")
}

fn ensure_claude_dir(workspace: &Path) -> Result<(), String> {
    let root = workspace
        .canonicalize()
        .map_err(|error| format!("无法定位工作区：{error}"))?;
    let next = root.join(".claude");
    if next.exists() {
        if fs::symlink_metadata(&next)
            .map(|meta| meta.file_type().is_symlink())
            .unwrap_or(false)
        {
            return Err(".claude 位于符号链接或 junction 内，拒绝写入".to_string());
        }
        if !next.is_dir() {
            return Err(".claude 路径不是文件夹".to_string());
        }
        let canonical = next.canonicalize().map_err(|error| error.to_string())?;
        if !canonical.starts_with(&root) {
            return Err(".claude 逃出了工作区".to_string());
        }
    } else {
        fs::create_dir(&next).map_err(|error| format!("无法创建 .claude 目录：{error}"))?;
    }
    Ok(())
}

fn read_settings(workspace: &Path, path: &Path) -> Result<Value, String> {
    if !path.exists() {
        return Ok(Value::Object(Map::new()));
    }
    let Some(file) = regular_file_within(workspace, path) else {
        return Err(".claude/settings.json 不是工作区内的普通文件".to_string());
    };
    let metadata = fs::metadata(&file).map_err(|error| error.to_string())?;
    if metadata.len() > MAX_JSON_BYTES {
        return Err("settings.json 超过 1 MB 上限".to_string());
    }
    let text =
        fs::read_to_string(&file).map_err(|error| format!("无法读取 settings.json：{error}"))?;
    if text.trim().is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    serde_json::from_str(&text).map_err(|error| format!("settings.json 不是合法 JSON：{error}"))
}

pub fn add(
    workspace: &Path,
    event: &str,
    matcher: Option<&str>,
    command: &str,
) -> Result<(), String> {
    validate_hook_fields(event, normalize_hook_matcher(matcher).as_deref(), command)?;
    let path = project_settings_path(workspace);
    let mut value = read_settings(workspace, &path)?;
    add_hook_to_value(&mut value, event, matcher, command)?;
    let body = serde_json::to_vec_pretty(&value)
        .map_err(|error| format!("无法序列化 settings.json：{error}"))?;
    if body.len() as u64 > MAX_JSON_BYTES {
        return Err("settings.json 超过 1 MB 上限".to_string());
    }
    ensure_claude_dir(workspace)?;
    fs::write(&path, body).map_err(|error| format!("无法写入 settings.json：{error}"))
}

pub fn delete(
    workspace: &Path,
    event: &str,
    matcher: Option<&str>,
    command: &str,
) -> Result<bool, String> {
    validate_hook_fields(event, normalize_hook_matcher(matcher).as_deref(), command)?;
    let path = project_settings_path(workspace);
    let mut value = read_settings(workspace, &path)?;
    if !delete_hook_from_value(&mut value, event, matcher, command) {
        return Ok(false);
    }
    let body = serde_json::to_vec_pretty(&value)
        .map_err(|error| format!("无法序列化 settings.json：{error}"))?;
    fs::write(&path, body).map_err(|error| format!("无法写入 settings.json：{error}"))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_workspace(name: &str) -> (PathBuf, PathBuf) {
        let base =
            std::env::temp_dir().join(format!("siduo-serve-hooks-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let workspace = base.join("workspace");
        let home = base.join("home");
        fs::create_dir_all(&workspace).unwrap();
        fs::create_dir_all(&home).unwrap();
        (workspace, home)
    }

    #[test]
    fn collects_hooks_from_project_and_user_settings() {
        let (workspace, home) = temp_workspace("collect");
        fs::create_dir_all(workspace.join(".claude")).unwrap();
        fs::write(
            workspace.join(".claude/settings.json"),
            r#"{"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"echo check"}]}]}}"#,
        )
        .unwrap();
        fs::create_dir_all(home.join(".claude")).unwrap();
        fs::write(
            home.join(".claude/settings.json"),
            r#"{"hooks":{"PostToolUse":[{"hooks":[{"type":"http","url":"https://example.test/hook"}]}]}}"#,
        )
        .unwrap();
        let hooks = collect(&workspace, Some(&home));
        assert_eq!(hooks.len(), 2);
        let project = hooks.iter().find(|h| h.source == "项目").unwrap();
        assert_eq!(project.event, "PreToolUse");
        assert_eq!(project.matcher.as_deref(), Some("Bash"));
        assert_eq!(project.kind, "command");
        assert_eq!(project.detail, "echo check");
        assert_eq!(project.command.as_deref(), Some("echo check"));
        let user = hooks.iter().find(|h| h.source == "用户").unwrap();
        assert_eq!(user.kind, "http");
        assert_eq!(user.detail, "https://example.test/hook");
        let _ = fs::remove_dir_all(workspace.parent().unwrap());
    }

    #[test]
    fn adds_and_deletes_project_hooks_preserving_other_settings() {
        let (workspace, _home) = temp_workspace("edit");
        fs::create_dir_all(workspace.join(".claude")).unwrap();
        fs::write(
            workspace.join(".claude/settings.json"),
            r#"{"model":"opus","hooks":{"PreToolUse":[{"matcher":"Read","hooks":[{"type":"command","command":"echo read"}]}]}}"#,
        )
        .unwrap();
        add(&workspace, "PreToolUse", Some("Bash"), "echo bash").unwrap();
        add(&workspace, "PreToolUse", Some("Bash"), "echo second").unwrap();
        add(&workspace, "Stop", None, "echo stop").unwrap();
        let hooks = collect(&workspace, None);
        assert_eq!(hooks.iter().filter(|h| h.event == "PreToolUse").count(), 3);
        let value: Value = serde_json::from_str(
            &fs::read_to_string(workspace.join(".claude/settings.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(value["model"], "opus");

        assert!(delete(&workspace, "PreToolUse", Some("Bash"), "echo bash").unwrap());
        assert!(!delete(&workspace, "PreToolUse", Some("Bash"), "echo bash").unwrap());
        let hooks = collect(&workspace, None);
        assert_eq!(hooks.iter().filter(|h| h.event == "PreToolUse").count(), 2);
        assert_eq!(hooks.iter().filter(|h| h.event == "Stop").count(), 1);
        let _ = fs::remove_dir_all(workspace.parent().unwrap());
    }

    #[test]
    fn rejects_invalid_fields_and_non_file_settings() {
        let (workspace, _home) = temp_workspace("invalid");
        assert_eq!(
            add(&workspace, "bad event", None, "echo").unwrap_err(),
            "Hook 事件名无效"
        );
        assert_eq!(
            add(&workspace, "Stop", None, "   ").unwrap_err(),
            "Hook 命令无效"
        );
        fs::create_dir_all(workspace.join(".claude/settings.json")).unwrap();
        assert!(add(&workspace, "Stop", None, "echo").is_err());
        let _ = fs::remove_dir_all(workspace.parent().unwrap());
    }
}
