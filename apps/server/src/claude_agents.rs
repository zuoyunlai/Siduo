//! Native Claude-agent definitions (`.claude/agents/*.md`): the server-side
//! counterpart of the desktop `claude_agents` module. The file format is a
//! YAML frontmatter block followed by the instruction body; a project agent
//! lives in `<workspace>/.claude/agents`, a global one in `<home>/.claude/agents`.

use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value};
use std::fs;
use std::path::{Path, PathBuf};

const MAX_AGENT_BYTES: u64 = 256 * 1024;
const MAX_AGENTS: usize = 500;

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeAgentInfo {
    pub name: String,
    pub description: String,
    pub content: String,
    pub model: Option<String>,
    pub tools: Vec<String>,
    pub disallowed_tools: Vec<String>,
    pub skills: Vec<String>,
    pub memory: Option<String>,
    pub permission_mode: Option<String>,
    pub background: bool,
    pub isolation: Option<String>,
    pub color: Option<String>,
    pub global: bool,
    pub path: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct NativeAgentInput {
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub tools: Option<Vec<String>>,
    #[serde(default)]
    pub global: bool,
}

fn frontmatter(text: &str) -> Option<String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.lines();
    if lines.next()?.trim_end() != "---" {
        return None;
    }
    let mut yaml = String::new();
    for line in lines {
        if line.trim_end() == "---" {
            return Some(yaml);
        }
        yaml.push_str(line);
        yaml.push('\n');
    }
    None
}

fn body_text(text: &str) -> String {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.lines();
    if lines.next().map(str::trim_end) != Some("---") {
        return text.trim_end().to_string();
    }
    let mut seen_close = false;
    let mut body = Vec::new();
    for line in lines {
        if !seen_close {
            if line.trim_end() == "---" {
                seen_close = true;
            }
            continue;
        }
        body.push(line);
    }
    body.join("\n").trim_matches('\n').to_string()
}

fn split_list(value: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut depth = 0usize;
    for ch in value.chars() {
        match ch {
            '(' => {
                depth += 1;
                current.push(ch);
            }
            ')' => {
                depth = depth.saturating_sub(1);
                current.push(ch);
            }
            ',' | ' ' | '\t' | '\n' if depth == 0 => {
                let trimmed = current.trim();
                if !trimmed.is_empty() {
                    parts.push(trimmed.to_string());
                }
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    let trimmed = current.trim();
    if !trimmed.is_empty() {
        parts.push(trimmed.to_string());
    }
    parts
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::String(text)) => split_list(text),
        Some(Value::Sequence(items)) => items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    }
}

fn scalar(value: Option<&Value>) -> Option<String> {
    value.and_then(|value| value.as_str()).map(str::to_string)
}

fn read_agent(path: &Path, global: bool) -> Option<ClaudeAgentInfo> {
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_AGENT_BYTES {
        return None;
    }
    let text = String::from_utf8(fs::read(path).ok()?).ok()?;
    let yaml = frontmatter(&text).unwrap_or_default();
    let mapping: Mapping = serde_yaml::from_str(&yaml).unwrap_or_default();
    let get = |key: &str| mapping.get(Value::String(key.to_string()));
    let name = scalar(get("name")).unwrap_or_else(|| {
        path.file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("")
            .to_string()
    });
    if name.is_empty() {
        return None;
    }
    Some(ClaudeAgentInfo {
        name,
        description: scalar(get("description")).unwrap_or_default(),
        content: body_text(&text),
        model: scalar(get("model")),
        tools: string_list(get("tools")),
        disallowed_tools: string_list(get("disallowedTools")),
        skills: string_list(get("skills")),
        memory: scalar(get("memory")),
        permission_mode: scalar(get("permissionMode")),
        background: get("background").and_then(Value::as_bool).unwrap_or(false),
        isolation: scalar(get("isolation")),
        color: scalar(get("color")),
        global,
        path: path.to_string_lossy().to_string(),
    })
}

fn collect_from_dir(dir: &Path, global: bool, out: &mut Vec<ClaudeAgentInfo>) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
            {
                return None;
            }
            path.is_file().then_some(path)
        })
        .collect();
    paths.sort();
    for path in paths {
        if out.len() >= MAX_AGENTS {
            break;
        }
        if let Some(agent) = read_agent(&path, global) {
            out.push(agent);
        }
    }
}

/// Project agents first, then global agents whose names are not shadowed, both
/// sorted by name — the same visibility rule the desktop host uses.
pub fn list_in(workspace: &Path, home: Option<&Path>) -> Vec<ClaudeAgentInfo> {
    let mut project = Vec::new();
    collect_from_dir(
        &workspace.join(".claude").join("agents"),
        false,
        &mut project,
    );
    let mut global = Vec::new();
    if let Some(home) = home {
        collect_from_dir(&home.join(".claude").join("agents"), true, &mut global);
    }
    let project_names: Vec<&str> = project.iter().map(|agent| agent.name.as_str()).collect();
    global.retain(|agent| !project_names.contains(&agent.name.as_str()));
    project.append(&mut global);
    project.sort_by(|left, right| left.name.cmp(&right.name));
    project
}

fn validate_agent_input(input: &NativeAgentInput) -> Result<(), String> {
    let name = input.name.trim();
    if name.is_empty()
        || name.chars().count() > 128
        || name.chars().any(char::is_control)
        || name.contains('/')
        || name.contains('\\')
        || name.contains(':')
    {
        return Err("代理名称无效".to_string());
    }
    let description = input.description.trim();
    if description.is_empty()
        || description.chars().count() > 1024
        || description.chars().any(char::is_control)
    {
        return Err("代理描述无效".to_string());
    }
    if input.content.len() > MAX_AGENT_BYTES as usize {
        return Err("代理内容超过大小上限".to_string());
    }
    if let Some(model) = &input.model {
        if model.chars().count() > 128 || model.chars().any(char::is_control) {
            return Err("代理模型名称无效".to_string());
        }
    }
    if let Some(tools) = &input.tools {
        if tools.iter().any(|tool| {
            tool.trim().is_empty() || tool.chars().any(char::is_control) || tool.len() > 512
        }) {
            return Err("代理工具列表包含无效项".to_string());
        }
    }
    Ok(())
}

fn slug_name(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    let base: String = trimmed.chars().take(64).collect();
    if base.is_empty() {
        "agent".to_string()
    } else {
        base
    }
}

fn render_agent_text(input: &NativeAgentInput, existing: Option<&str>) -> Result<String, String> {
    let mut mapping = existing
        .and_then(frontmatter)
        .and_then(|yaml| serde_yaml::from_str::<Mapping>(&yaml).ok())
        .unwrap_or_default();
    mapping.insert(
        Value::String("name".to_string()),
        Value::String(input.name.trim().to_string()),
    );
    mapping.insert(
        Value::String("description".to_string()),
        Value::String(input.description.trim().to_string()),
    );
    match input
        .model
        .as_deref()
        .map(str::trim)
        .filter(|model| !model.is_empty())
    {
        Some(model) => {
            mapping.insert(
                Value::String("model".to_string()),
                Value::String(model.to_string()),
            );
        }
        None => {
            mapping.remove(Value::String("model".to_string()));
        }
    }
    match &input.tools {
        Some(tools) if !tools.is_empty() => {
            mapping.insert(
                Value::String("tools".to_string()),
                Value::Sequence(
                    tools
                        .iter()
                        .map(|tool| Value::String(tool.trim().to_string()))
                        .collect(),
                ),
            );
        }
        _ => {
            mapping.remove(Value::String("tools".to_string()));
        }
    }
    let yaml =
        serde_yaml::to_string(&mapping).map_err(|error| format!("无法序列化代理定义：{error}"))?;
    let mut text = String::from("---\n");
    text.push_str(&yaml);
    if !yaml.ends_with('\n') {
        text.push('\n');
    }
    text.push_str("---\n\n");
    text.push_str(&input.content);
    if !input.content.ends_with('\n') {
        text.push('\n');
    }
    Ok(text)
}

fn existing_agent_names(root: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
            {
                return None;
            }
            read_agent(&path, false).map(|agent| agent.name)
        })
        .collect()
}

fn agent_file_in_dir(root: &Path, path: &Path) -> Result<PathBuf, String> {
    let canonical_root = root.canonicalize().map_err(|error| error.to_string())?;
    let canonical = path
        .canonicalize()
        .map_err(|error| format!("代理定义不存在：{error}"))?;
    if canonical.parent() != Some(canonical_root.as_path()) {
        return Err("代理定义不在允许的目录内".to_string());
    }
    if !canonical
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
    {
        return Err("代理定义必须是 .md 文件".to_string());
    }
    let metadata = fs::metadata(&canonical).map_err(|error| error.to_string())?;
    if !metadata.is_file() {
        return Err("代理定义不是普通文件".to_string());
    }
    Ok(canonical)
}

fn create_at(root: &Path, input: &NativeAgentInput) -> Result<ClaudeAgentInfo, String> {
    validate_agent_input(input)?;
    fs::create_dir_all(root).map_err(|error| format!("无法创建代理目录：{error}"))?;
    let name = input.name.trim();
    if existing_agent_names(root)
        .iter()
        .any(|existing| existing.eq_ignore_ascii_case(name))
    {
        return Err(format!("同名代理定义已存在：{name}"));
    }
    let base = slug_name(name);
    let mut candidate = base.clone();
    let mut counter = 1u32;
    while root.join(format!("{candidate}.md")).exists() {
        counter += 1;
        candidate = format!("{base}-{counter}");
    }
    let path = root.join(format!("{candidate}.md"));
    let text = render_agent_text(input, None)?;
    if text.len() > MAX_AGENT_BYTES as usize {
        return Err("代理定义超过大小上限".to_string());
    }
    fs::write(&path, text).map_err(|error| format!("无法保存代理定义：{error}"))?;
    read_agent(&path, input.global).ok_or_else(|| "保存后无法读取代理定义".to_string())
}

fn update_at(
    root: &Path,
    path: &Path,
    input: &NativeAgentInput,
    global: bool,
) -> Result<ClaudeAgentInfo, String> {
    validate_agent_input(input)?;
    let file = agent_file_in_dir(root, path)?;
    let existing =
        fs::read_to_string(&file).map_err(|error| format!("无法读取代理定义：{error}"))?;
    let text = render_agent_text(input, Some(&existing))?;
    if text.len() > MAX_AGENT_BYTES as usize {
        return Err("代理定义超过大小上限".to_string());
    }
    fs::write(&file, text).map_err(|error| format!("无法保存代理定义：{error}"))?;
    read_agent(&file, global).ok_or_else(|| "保存后无法读取代理定义".to_string())
}

fn delete_at(root: &Path, path: &Path) -> Result<(), String> {
    let file = agent_file_in_dir(root, path)?;
    fs::remove_file(&file).map_err(|error| format!("无法删除代理定义：{error}"))
}

fn home_root(home: Option<&Path>) -> Result<PathBuf, String> {
    let home = home.ok_or_else(|| "无法定位用户目录".to_string())?;
    Ok(home.join(".claude").join("agents"))
}

fn project_root(workspace: &Path) -> Result<PathBuf, String> {
    if !workspace.is_dir() {
        return Err("工作区不是目录".to_string());
    }
    Ok(workspace.join(".claude").join("agents"))
}

pub fn create_in(
    workspace: &Path,
    home: Option<&Path>,
    input: &NativeAgentInput,
) -> Result<ClaudeAgentInfo, String> {
    let root = if input.global {
        home_root(home)?
    } else {
        project_root(workspace)?
    };
    create_at(&root, input)
}

pub fn update_in(
    workspace: &Path,
    home: Option<&Path>,
    path: &str,
    global: bool,
    input: &NativeAgentInput,
) -> Result<ClaudeAgentInfo, String> {
    let root = if global {
        home_root(home)?
    } else {
        project_root(workspace)?
    };
    if !root.is_dir() {
        return Err("代理定义目录不存在".to_string());
    }
    update_at(&root, Path::new(path), input, global)
}

pub fn delete_in(
    workspace: &Path,
    home: Option<&Path>,
    path: &str,
    global: bool,
) -> Result<(), String> {
    let root = if global {
        home_root(home)?
    } else {
        project_root(workspace)?
    };
    if !root.is_dir() {
        return Err("代理定义目录不存在".to_string());
    }
    delete_at(&root, Path::new(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("siduo-serve-agents-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("workspace")).unwrap();
        fs::create_dir_all(dir.join("home")).unwrap();
        dir
    }

    fn input(name: &str, global: bool) -> NativeAgentInput {
        NativeAgentInput {
            name: name.to_string(),
            description: format!("{name} description"),
            content: "Body line".to_string(),
            model: Some("sonnet".to_string()),
            tools: Some(vec!["Read".to_string(), "Bash(git status:*)".to_string()]),
            global,
        }
    }

    #[test]
    fn creates_reads_and_deletes_an_agent() {
        let dir = temp_dir("crud");
        let workspace = dir.join("workspace");
        let home = dir.join("home");
        let created = create_in(&workspace, Some(&home), &input("Reviewer", false)).unwrap();
        assert_eq!(created.name, "Reviewer");
        assert_eq!(created.tools, vec!["Read", "Bash(git status:*)"]);
        assert!(!created.global);
        let file = workspace.join(".claude").join("agents").join("reviewer.md");
        assert!(file.is_file());

        let listed = list_in(&workspace, Some(&home));
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "Reviewer");

        // Updating preserves frontmatter fields the form does not own.
        let text = fs::read_to_string(&file).unwrap();
        fs::write(
            &file,
            text.replace("---\n\nBody line", "color: green\n---\n\nBody line"),
        )
        .unwrap();
        let mut edit = input("Reviewer", false);
        edit.description = "Updated".to_string();
        let updated = update_in(
            &workspace,
            Some(&home),
            &file.to_string_lossy(),
            false,
            &edit,
        )
        .unwrap();
        assert_eq!(updated.description, "Updated");
        assert!(fs::read_to_string(&file).unwrap().contains("color: green"));

        delete_in(&workspace, Some(&home), &file.to_string_lossy(), false).unwrap();
        assert!(list_in(&workspace, Some(&home)).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn project_agents_shadow_global_and_rejects_duplicates_and_escapes() {
        let dir = temp_dir("shadow");
        let workspace = dir.join("workspace");
        let home = dir.join("home");
        create_in(&workspace, Some(&home), &input("shared", true)).unwrap();
        create_in(&workspace, Some(&home), &input("shared", false)).unwrap();
        let listed = list_in(&workspace, Some(&home));
        assert_eq!(listed.len(), 1);
        assert!(!listed[0].global);

        let duplicate = create_in(&workspace, Some(&home), &input("shared", false));
        assert!(duplicate.is_err());
        let escape = update_in(
            &workspace,
            Some(&home),
            dir.join("home")
                .join(".claude")
                .join("agents")
                .join("shared.md")
                .to_string_lossy()
                .as_ref(),
            false,
            &input("x", false),
        );
        assert!(escape.is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
