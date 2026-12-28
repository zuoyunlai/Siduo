use crate::fsutil::{ensure_dir_under, existing_dir_under};
use serde::{Deserialize, Serialize};
use serde_yaml::Value;
use std::path::{Path, PathBuf};

const MAX_AGENT_BYTES: u64 = 256 * 1024;
const MAX_AGENTS: usize = 500;
const MAX_AGENT_WRITE_ATTEMPTS: usize = 3;
const LOCK_FILE_NAME: &str = ".siduo.lock";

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
struct AgentFrontmatter {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: String,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    tools: Option<Value>,
    #[serde(default, rename = "disallowedTools")]
    disallowed_tools: Option<Value>,
    #[serde(default)]
    skills: Option<Value>,
    #[serde(default)]
    memory: Option<String>,
    #[serde(default, rename = "permissionMode")]
    permission_mode: Option<String>,
    #[serde(default)]
    background: Option<bool>,
    #[serde(default)]
    isolation: Option<String>,
    #[serde(default)]
    color: Option<String>,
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
            .filter_map(|item| item.as_str())
            .flat_map(split_list)
            .collect(),
        _ => Vec::new(),
    }
}

fn read_agent(path: &Path, global: bool) -> Option<ClaudeAgentInfo> {
    let bytes = match crate::fsutil::read_capped(path, MAX_AGENT_BYTES as usize).ok()? {
        crate::fsutil::CappedRead::Loaded(bytes) => bytes,
        crate::fsutil::CappedRead::Missing | crate::fsutil::CappedRead::TooLarge => return None,
    };
    let text = String::from_utf8(bytes).ok()?;
    let yaml = frontmatter(&text)?;
    let meta: AgentFrontmatter = serde_yaml::from_str(&yaml).ok()?;
    let fallback_name = path.file_stem()?.to_string_lossy().to_string();
    let name = meta
        .name
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(fallback_name);
    Some(ClaudeAgentInfo {
        name,
        description: meta.description,
        content: body_text(&text),
        model: meta.model,
        tools: string_list(meta.tools.as_ref()),
        disallowed_tools: string_list(meta.disallowed_tools.as_ref()),
        skills: string_list(meta.skills.as_ref()),
        memory: meta.memory,
        permission_mode: meta.permission_mode,
        background: meta.background.unwrap_or(false),
        isolation: meta.isolation,
        color: meta.color,
        global,
        path: path.to_string_lossy().to_string(),
    })
}

fn collect_from_dir(
    dir: &Path,
    global: bool,
    workspace_root: Option<&Path>,
    out: &mut Vec<ClaudeAgentInfo>,
) {
    let _ = crate::persist::with_path_lock(&agent_lock_key(dir), || -> Result<(), String> {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(_) => return Ok(()),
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
                match workspace_root {
                    Some(root) => crate::fsutil::regular_file_within(root, &path),
                    None => path.is_file().then_some(path),
                }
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
        Ok(())
    });
}

fn collect_with(workspace: &str, home: Option<&Path>) -> Vec<ClaudeAgentInfo> {
    let mut project = Vec::new();
    let project_root = Path::new(workspace);
    collect_from_dir(
        &project_root.join(".claude").join("agents"),
        false,
        Some(project_root),
        &mut project,
    );

    let mut global = Vec::new();
    if let Some(home) = home {
        collect_from_dir(
            &home.join(".claude").join("agents"),
            true,
            None,
            &mut global,
        );
    }

    let project_names: Vec<&str> = project.iter().map(|agent| agent.name.as_str()).collect();
    global.retain(|agent| !project_names.contains(&agent.name.as_str()));

    project.append(&mut global);
    project.sort_by(|left, right| left.name.cmp(&right.name));
    project
}

pub fn collect_claude_agents(workspace: &str) -> Vec<ClaudeAgentInfo> {
    let home = dirs::home_dir();
    collect_with(workspace, home.as_deref())
}

#[tauri::command]
pub fn list_claude_agents(
    backend: tauri::State<'_, crate::goose::BackendState>,
    workspace: String,
) -> Result<Vec<ClaudeAgentInfo>, String> {
    // FR-005: reads `.claude/agents` out of `workspace` plus the local home dir, so a
    // declared-remote scope must not get an answer describing this machine. The caller
    // already handles a rejected invoke, so no UI change is needed.
    crate::workspace_scope::require_local_scope(&backend)?;
    // FR-014: the workspace root decides whose agents are listed, so it must be
    // the root the user actually opened, not one an injected renderer picked.
    crate::workspace::require_active_workspace(&backend, &workspace)?;
    Ok(collect_claude_agents(&workspace))
}

fn agent_lock_key(root: &Path) -> PathBuf {
    root.canonicalize()
        .unwrap_or_else(|_| root.to_path_buf())
        .join(LOCK_FILE_NAME)
}

#[derive(Debug, Deserialize)]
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
        .and_then(|yaml| serde_yaml::from_str::<serde_yaml::Mapping>(&yaml).ok())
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
    let mut text = String::from("---\n");
    let yaml =
        serde_yaml::to_string(&mapping).map_err(|error| format!("无法序列化代理定义：{error}"))?;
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
    let Ok(entries) = std::fs::read_dir(root) else {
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

fn read_agent_text(path: &Path) -> Result<String, String> {
    match crate::fsutil::read_capped(path, MAX_AGENT_BYTES as usize) {
        Ok(crate::fsutil::CappedRead::Loaded(bytes)) => {
            String::from_utf8(bytes).map_err(|_| "代理定义不是 UTF-8".to_string())
        }
        Ok(crate::fsutil::CappedRead::TooLarge) => Err("代理定义超过大小上限".to_string()),
        Ok(crate::fsutil::CappedRead::Missing) => Err("代理定义不存在".to_string()),
        Err(error) => Err(format!("无法读取代理定义：{error}")),
    }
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
    crate::fsutil::regular_file_within(&canonical_root, &canonical)
        .ok_or_else(|| "代理定义不是普通文件".to_string())
}

fn create_agent_at(root: &Path, input: &NativeAgentInput) -> Result<ClaudeAgentInfo, String> {
    validate_agent_input(input)?;
    crate::persist::with_path_lock(&agent_lock_key(root), || {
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
        crate::fsutil::atomic_write(&path, text.as_bytes())
            .map_err(|error| format!("无法保存代理定义：{error}"))?;
        read_agent(&path, input.global).ok_or_else(|| "保存后无法读取代理定义".to_string())
    })
}

fn update_agent_at(
    root: &Path,
    path: &Path,
    input: &NativeAgentInput,
    global: bool,
) -> Result<ClaudeAgentInfo, String> {
    update_agent_at_with(root, path, input, global, |_| {})
}

/// Update with a pre-commit hook point used by tests to simulate an external
/// process (an editor or another CLI) modifying the definition file between our
/// read and write. If the file changed, the edit is recomputed on the fresh
/// content a bounded number of times; otherwise a readable error is returned
/// and the external content stays untouched.
fn update_agent_at_with(
    root: &Path,
    path: &Path,
    input: &NativeAgentInput,
    global: bool,
    mut before_write: impl FnMut(&Path),
) -> Result<ClaudeAgentInfo, String> {
    validate_agent_input(input)?;
    crate::persist::with_path_lock(&agent_lock_key(root), || {
        let file = agent_file_in_dir(root, path)?;
        for _attempt in 0..MAX_AGENT_WRITE_ATTEMPTS {
            let existing = read_agent_text(&file)?;
            let text = render_agent_text(input, Some(&existing))?;
            if text.len() > MAX_AGENT_BYTES as usize {
                return Err("代理定义超过大小上限".to_string());
            }
            before_write(&file);
            let current = read_agent_text(&file)?;
            if current != existing {
                continue;
            }
            crate::fsutil::atomic_write(&file, text.as_bytes())
                .map_err(|error| format!("无法保存代理定义：{error}"))?;
            return read_agent(&file, global).ok_or_else(|| "保存后无法读取代理定义".to_string());
        }
        Err("代理定义正被其他程序修改，重试后仍未写入，请稍后重试".to_string())
    })
}

fn delete_agent_at(root: &Path, path: &Path) -> Result<(), String> {
    crate::persist::with_path_lock(&agent_lock_key(root), || {
        let file = agent_file_in_dir(root, path)?;
        std::fs::remove_file(&file).map_err(|error| format!("无法删除代理定义：{error}"))
    })
}

fn home_base() -> Result<PathBuf, String> {
    dirs::home_dir().ok_or_else(|| "无法定位用户目录".to_string())
}

#[tauri::command]
pub fn native_agent_create(
    state: tauri::State<'_, crate::goose::BackendState>,
    workspace: String,
    input: NativeAgentInput,
) -> Result<ClaudeAgentInfo, String> {
    crate::workspace_scope::require_local_scope(&state)?;
    crate::workspace::require_active_workspace(&state, &workspace)?;
    let root = if input.global {
        ensure_dir_under(&home_base()?, ".claude/agents", "代理定义")?
    } else {
        crate::workspace_trust::require_trusted(&state.home, &workspace, "创建代理定义")?;
        ensure_dir_under(Path::new(&workspace), ".claude/agents", "代理定义")?
    };
    create_agent_at(&root, &input)
}

#[tauri::command]
pub fn native_agent_update(
    state: tauri::State<'_, crate::goose::BackendState>,
    workspace: String,
    path: String,
    global: bool,
    input: NativeAgentInput,
) -> Result<ClaudeAgentInfo, String> {
    crate::workspace_scope::require_local_scope(&state)?;
    crate::workspace::require_active_workspace(&state, &workspace)?;
    let root = if global {
        existing_dir_under(&home_base()?, ".claude/agents", "代理定义")?
            .ok_or_else(|| "代理定义目录不存在".to_string())?
    } else {
        crate::workspace_trust::require_trusted(&state.home, &workspace, "修改代理定义")?;
        existing_dir_under(Path::new(&workspace), ".claude/agents", "代理定义")?
            .ok_or_else(|| "代理定义目录不存在".to_string())?
    };
    update_agent_at(&root, Path::new(&path), &input, global)
}

#[tauri::command]
pub fn native_agent_delete(
    state: tauri::State<'_, crate::goose::BackendState>,
    workspace: String,
    path: String,
    global: bool,
) -> Result<(), String> {
    crate::workspace_scope::require_local_scope(&state)?;
    crate::workspace::require_active_workspace(&state, &workspace)?;
    let root = if global {
        existing_dir_under(&home_base()?, ".claude/agents", "代理定义")?
            .ok_or_else(|| "代理定义目录不存在".to_string())?
    } else {
        crate::workspace_trust::require_trusted(&state.home, &workspace, "删除代理定义")?;
        existing_dir_under(Path::new(&workspace), ".claude/agents", "代理定义")?
            .ok_or_else(|| "代理定义目录不存在".to_string())?
    };
    delete_agent_at(&root, Path::new(&path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_workspace() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "siduo-agents-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(dir.join(".claude/agents")).unwrap();
        dir
    }

    #[test]
    fn splits_tool_lists_without_breaking_parentheses() {
        assert_eq!(
            split_list("Read Bash(git status:*) Bash(git commit:*)"),
            vec!["Read", "Bash(git status:*)", "Bash(git commit:*)"]
        );
        assert_eq!(
            split_list("Read, Edit, Bash(npm run test:*)"),
            vec!["Read", "Edit", "Bash(npm run test:*)"]
        );
    }

    #[test]
    fn parses_agent_frontmatter() {
        let workspace = temp_workspace();
        fs::write(
            workspace.join(".claude/agents/reviewer.md"),
            "---\nname: reviewer\ndescription: Reviews diffs\nmodel: sonnet\ntools: Read, Grep\nskills:\n  - code-review\nmemory: project\npermissionMode: plan\nbackground: true\nisolation: worktree\ncolor: green\n---\nBody\n",
        )
        .unwrap();

        let agents = collect_with(workspace.to_str().unwrap(), None);
        assert_eq!(agents.len(), 1);
        let agent = &agents[0];
        assert_eq!(agent.name, "reviewer");
        assert_eq!(agent.description, "Reviews diffs");
        assert_eq!(agent.model.as_deref(), Some("sonnet"));
        assert_eq!(agent.tools, vec!["Read", "Grep"]);
        assert_eq!(agent.skills, vec!["code-review"]);
        assert_eq!(agent.memory.as_deref(), Some("project"));
        assert_eq!(agent.permission_mode.as_deref(), Some("plan"));
        assert!(agent.background);
        assert_eq!(agent.isolation.as_deref(), Some("worktree"));
        assert_eq!(agent.color.as_deref(), Some("green"));
        assert!(!agent.global);

        fs::remove_dir_all(workspace).ok();
    }

    #[test]
    fn falls_back_to_file_stem_and_ignores_invalid_files() {
        let workspace = temp_workspace();
        fs::write(
            workspace.join(".claude/agents/helper.md"),
            "---\ndescription: Helps\n---\n",
        )
        .unwrap();
        fs::write(
            workspace.join(".claude/agents/notes.md"),
            "no frontmatter\n",
        )
        .unwrap();

        let agents = collect_with(workspace.to_str().unwrap(), None);
        assert_eq!(agents.len(), 1);
        assert_eq!(agents[0].name, "helper");

        fs::remove_dir_all(workspace).ok();
    }

    #[test]
    fn project_agents_override_global_agents_with_the_same_name() {
        let workspace = temp_workspace();
        let home = workspace.join("home");
        fs::create_dir_all(home.join(".claude/agents")).unwrap();
        fs::write(
            home.join(".claude/agents/reviewer.md"),
            "---\nname: reviewer\ndescription: Global\n---\n",
        )
        .unwrap();
        fs::write(
            workspace.join(".claude/agents/reviewer.md"),
            "---\nname: reviewer\ndescription: Project\n---\n",
        )
        .unwrap();

        let agents = collect_with(workspace.to_str().unwrap(), Some(&home));
        assert_eq!(agents.len(), 1);
        assert_eq!(agents[0].description, "Project");
        assert!(!agents[0].global);

        fs::remove_dir_all(workspace).ok();
    }

    #[test]
    fn ignores_oversized_agent_files() {
        let workspace = temp_workspace();
        let mut body = String::from("---\nname: big\ndescription: Big\n---\n");
        body.push_str(&"x".repeat(MAX_AGENT_BYTES as usize));
        fs::write(workspace.join(".claude/agents/big.md"), body).unwrap();
        fs::write(
            workspace.join(".claude/agents/small.md"),
            "---\nname: small\ndescription: Small\n---\n",
        )
        .unwrap();

        let agents = collect_with(workspace.to_str().unwrap(), None);
        assert_eq!(agents.len(), 1);
        assert_eq!(agents[0].name, "small");

        fs::remove_dir_all(workspace).ok();
    }

    #[cfg(windows)]
    #[test]
    fn project_agents_behind_a_junction_are_ignored() {
        let workspace = temp_workspace();
        fs::remove_dir_all(workspace.join(".claude")).unwrap();
        let outside = std::env::temp_dir().join(format!(
            "siduo-agents-outside-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(outside.join("agents")).unwrap();
        fs::write(
            outside.join("agents/escape.md"),
            "---\nname: escape\ndescription: Outside\n---\n",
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

        let agents = collect_with(workspace.to_str().unwrap(), None);
        assert!(agents.is_empty());

        fs::remove_dir(&link).ok();
        fs::remove_dir_all(outside).ok();
        fs::remove_dir_all(workspace).ok();
    }

    fn agent_input(name: &str, description: &str) -> NativeAgentInput {
        NativeAgentInput {
            name: name.to_string(),
            description: description.to_string(),
            content: "You are a reviewer.".to_string(),
            model: None,
            tools: None,
            global: false,
        }
    }

    #[test]
    fn creates_updates_and_deletes_agent_definitions() {
        let workspace = temp_workspace();
        let root = workspace.join(".claude/agents");

        let created =
            create_agent_at(&root, &agent_input("Code Reviewer", "Reviews diffs")).unwrap();
        assert_eq!(created.name, "Code Reviewer");
        assert_eq!(created.description, "Reviews diffs");
        assert!(created.path.ends_with("code-reviewer.md"));
        assert!(fs::read_to_string(&created.path)
            .unwrap()
            .contains("You are a reviewer."));

        let mut changed = agent_input("Code Reviewer", "Reviews diffs carefully");
        changed.model = Some("sonnet".to_string());
        changed.tools = Some(vec!["Read".to_string(), "Grep".to_string()]);
        changed.content = "Updated body".to_string();
        let updated = update_agent_at(&root, Path::new(&created.path), &changed, false).unwrap();
        assert_eq!(updated.description, "Reviews diffs carefully");
        assert_eq!(updated.model.as_deref(), Some("sonnet"));
        assert_eq!(updated.tools, vec!["Read", "Grep"]);
        assert!(fs::read_to_string(&created.path)
            .unwrap()
            .contains("Updated body"));

        delete_agent_at(&root, Path::new(&created.path)).unwrap();
        assert!(collect_with(workspace.to_str().unwrap(), None).is_empty());
        fs::remove_dir_all(workspace).ok();
    }

    #[test]
    fn update_preserves_unknown_frontmatter_fields() {
        let workspace = temp_workspace();
        let root = workspace.join(".claude/agents");
        let created = create_agent_at(&root, &agent_input("Helper", "Helps")).unwrap();
        let path = PathBuf::from(&created.path);
        let text = fs::read_to_string(&path).unwrap();
        let patched = text.replacen("---\n", "---\ncolor: green\n", 1);
        fs::write(&path, patched).unwrap();

        let updated =
            update_agent_at(&root, &path, &agent_input("Helper", "Helps more"), false).unwrap();
        assert_eq!(updated.color.as_deref(), Some("green"));
        assert_eq!(updated.description, "Helps more");
        fs::remove_dir_all(workspace).ok();
    }

    #[test]
    fn rejects_duplicate_names_bad_fields_and_outside_paths() {
        let workspace = temp_workspace();
        let root = workspace.join(".claude/agents");
        create_agent_at(&root, &agent_input("Reviewer", "Reviews")).unwrap();
        assert!(create_agent_at(&root, &agent_input("reviewer", "Duplicate")).is_err());

        let mut bad_name = agent_input("Bad", "x");
        bad_name.name = "a/b".to_string();
        assert!(create_agent_at(&root, &bad_name).is_err());

        let mut empty_description = agent_input("Empty", "x");
        empty_description.description = " ".to_string();
        assert!(create_agent_at(&root, &empty_description).is_err());

        let outside = workspace.join("outside.md");
        fs::write(&outside, "x").unwrap();
        assert!(update_agent_at(&root, &outside, &agent_input("X", "Y"), false).is_err());
        assert!(delete_agent_at(&root, &outside).is_err());
        fs::remove_dir_all(workspace).ok();
    }

    #[test]
    fn concurrent_creates_sharing_a_slug_get_distinct_files_and_are_both_complete() {
        use std::sync::{Arc, Barrier};

        let workspace = temp_workspace();
        let root = workspace.join(".claude/agents");
        let barrier = Arc::new(Barrier::new(3));
        let mut handles = Vec::new();
        for name in ["Code Reviewer", "Code-Reviewer"] {
            let barrier = Arc::clone(&barrier);
            let root = root.clone();
            handles.push(std::thread::spawn(move || {
                barrier.wait();
                create_agent_at(&root, &agent_input(name, "Reviews diffs")).unwrap()
            }));
        }
        barrier.wait();
        let created: Vec<ClaudeAgentInfo> = handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect();
        assert_ne!(created[0].path, created[1].path);
        for agent in &created {
            let text = fs::read_to_string(&agent.path).unwrap();
            assert!(text.contains("You are a reviewer."), "{text}");
        }
        let listed = collect_with(workspace.to_str().unwrap(), None);
        assert_eq!(listed.len(), 2);
        let mut names: Vec<&str> = listed.iter().map(|agent| agent.name.as_str()).collect();
        names.sort();
        assert_eq!(names, vec!["Code Reviewer", "Code-Reviewer"]);
        assert!(!fs::read_dir(&root)
            .unwrap()
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().ends_with(".tmp")));
        fs::remove_dir_all(workspace).ok();
    }

    #[test]
    fn update_retries_and_merges_an_external_frontmatter_change() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let workspace = temp_workspace();
        let root = workspace.join(".claude/agents");
        let created = create_agent_at(&root, &agent_input("Helper", "Helps")).unwrap();
        let path = PathBuf::from(&created.path);
        let attempts = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&attempts);
        let updated = update_agent_at_with(
            &root,
            &path,
            &agent_input("Helper", "Helps more"),
            false,
            |check_path| {
                if seen.fetch_add(1, Ordering::SeqCst) == 0 {
                    // Simulates an external editor adding fields between our
                    // read and our write.
                    let text = fs::read_to_string(check_path).unwrap();
                    let patched =
                        text.replacen("---\n", "---\ncustomField: keep-me\ncolor: green\n", 1);
                    fs::write(check_path, patched).unwrap();
                }
            },
        )
        .unwrap();
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
        assert_eq!(updated.description, "Helps more");
        assert_eq!(updated.color.as_deref(), Some("green"));
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("customField: keep-me"), "{text}");
        assert!(text.contains("color: green"), "{text}");
        assert!(text.contains("description: Helps more"), "{text}");
        assert!(text.contains("You are a reviewer."), "{text}");
        fs::remove_dir_all(workspace).ok();
    }

    #[test]
    fn update_gives_up_without_overwriting_when_the_file_keeps_changing() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let workspace = temp_workspace();
        let root = workspace.join(".claude/agents");
        let created = create_agent_at(&root, &agent_input("Helper", "Helps")).unwrap();
        let path = PathBuf::from(&created.path);
        let counter = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&counter);
        let error = update_agent_at_with(
            &root,
            &path,
            &agent_input("Helper", "Helps more"),
            false,
            |check_path| {
                let attempt = seen.fetch_add(1, Ordering::SeqCst) + 1;
                let text = format!(
                    "---\nname: Helper\ndescription: External {attempt}\n---\nexternal body {attempt}\n"
                );
                fs::write(check_path, text).unwrap();
            },
        )
        .unwrap_err();
        assert!(error.contains("其他程序修改"), "{error}");
        assert_eq!(counter.load(Ordering::SeqCst), 3);
        let stored = fs::read_to_string(&path).unwrap();
        assert!(
            stored.contains("description: External 3") && stored.contains("external body 3"),
            "{stored}"
        );
        assert!(!stored.contains("Helps more"), "{stored}");
        fs::remove_dir_all(workspace).ok();
    }

    #[test]
    fn rejects_oversized_agent_content_without_touching_the_file() {
        let workspace = temp_workspace();
        let root = workspace.join(".claude/agents");
        let created = create_agent_at(&root, &agent_input("Helper", "Helps")).unwrap();
        let path = PathBuf::from(&created.path);
        let before = fs::read_to_string(&path).unwrap();
        let mut oversized = agent_input("Helper", "Helps more");
        oversized.content = "x".repeat(MAX_AGENT_BYTES as usize + 1);
        assert!(update_agent_at(&root, &path, &oversized, false).is_err());
        assert!(create_agent_at(&root, &oversized).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        fs::remove_dir_all(workspace).ok();
    }
}
