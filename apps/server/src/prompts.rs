use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

const MAX_PROMPT_BYTES: usize = 1024 * 1024;

/// Built-in prompt templates, identical to the desktop host's set: the same
/// files are compiled in from `apps/desktop/src-tauri/prompts` so one source
/// of truth feeds both hosts.
const PROMPTS: [(&str, &str, &str); 10] = [
    (
        "system.md",
        "Main system prompt that defines goose's personality and behavior",
        include_str!("../../desktop/src-tauri/prompts/system.md"),
    ),
    (
        "compaction.md",
        "Prompt for summarizing conversation history when context limits are reached",
        include_str!("../../desktop/src-tauri/prompts/compaction.md"),
    ),
    (
        "compaction_summary.md",
        "Renders the structured compaction output into the post-compaction context",
        include_str!("../../desktop/src-tauri/prompts/compaction_summary.md"),
    ),
    (
        "compaction_request.md",
        "Asks the model to summarize the conversation it is in when context limits are reached",
        include_str!("../../desktop/src-tauri/prompts/compaction_request.md"),
    ),
    (
        "subagent_system.md",
        "System prompt for subagents spawned to handle specific tasks",
        include_str!("../../desktop/src-tauri/prompts/subagent_system.md"),
    ),
    (
        "apps_create.md",
        "Prompt for generating new Goose apps based on the user instructions",
        include_str!("../../desktop/src-tauri/prompts/apps_create.md"),
    ),
    (
        "apps_iterate.md",
        "Prompt for updating existing Goose apps based on feedback",
        include_str!("../../desktop/src-tauri/prompts/apps_iterate.md"),
    ),
    (
        "permission_judge.md",
        "Prompt for analyzing tool operations for read-only detection",
        include_str!("../../desktop/src-tauri/prompts/permission_judge.md"),
    ),
    (
        "tiny_model_system.md",
        "System prompt for tiny local models using shell command emulation",
        include_str!("../../desktop/src-tauri/prompts/tiny_model_system.md"),
    ),
    (
        "session_name.md",
        "System prompt for generating short session names from conversation history",
        include_str!("../../desktop/src-tauri/prompts/session_name.md"),
    ),
];

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PromptFile {
    pub name: String,
    pub description: String,
    pub content: String,
    pub customized: bool,
}

/// Where the external goose backend keeps its configuration: goose reads
/// `config_dir()/prompts/<name>` as the override for a built-in template.
/// Follows the XDG convention (`XDG_CONFIG_HOME/goose` or `~/.config/goose`).
pub fn config_dir() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME") {
        if !dir.is_empty() {
            return Ok(PathBuf::from(dir).join("goose"));
        }
    }
    let home = std::env::var_os("HOME").ok_or_else(|| "无法确定当前用户主目录".to_string())?;
    if home.is_empty() {
        return Err("无法确定当前用户主目录".to_string());
    }
    Ok(PathBuf::from(home).join(".config").join("goose"))
}

fn known(name: &str) -> bool {
    PROMPTS.iter().any(|(prompt, _, _)| *prompt == name)
}

fn read_override(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    if bytes.len() > MAX_PROMPT_BYTES {
        return None;
    }
    String::from_utf8(bytes).ok()
}

pub fn list(config_dir: &Path) -> Vec<PromptFile> {
    let dir = config_dir.join("prompts");
    PROMPTS
        .iter()
        .map(|(name, description, builtin)| {
            let override_content = read_override(&dir.join(name));
            let customized = override_content.is_some();
            PromptFile {
                name: (*name).to_string(),
                description: (*description).to_string(),
                content: override_content.unwrap_or_else(|| (*builtin).to_string()),
                customized,
            }
        })
        .collect()
}

pub fn save(config_dir: &Path, name: &str, content: &str) -> Result<(), String> {
    if !known(name) {
        return Err("不支持的提示词".to_string());
    }
    if content.len() > MAX_PROMPT_BYTES {
        return Err("提示词超过 1 MiB".to_string());
    }
    let dir = config_dir.join("prompts");
    fs::create_dir_all(&dir).map_err(|error| format!("无法创建提示词目录：{error}"))?;
    fs::write(dir.join(name), content).map_err(|error| format!("无法保存提示词：{error}"))
}

pub fn reset(config_dir: &Path, name: &str) -> Result<(), String> {
    if !known(name) {
        return Err("不支持的提示词".to_string());
    }
    match fs::remove_file(config_dir.join("prompts").join(name)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("无法恢复内置提示词：{error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("siduo-serve-prompts-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn lists_builtins_and_round_trips_overrides() {
        let dir = temp_dir("roundtrip");
        let listed = list(&dir);
        assert_eq!(listed.len(), 10);
        let system = listed
            .iter()
            .find(|prompt| prompt.name == "system.md")
            .unwrap();
        assert!(!system.customized);
        assert!(system.content.contains("goose") || !system.content.is_empty());

        save(&dir, "system.md", "custom {{content}}").unwrap();
        let listed = list(&dir);
        let system = listed
            .iter()
            .find(|prompt| prompt.name == "system.md")
            .unwrap();
        assert!(system.customized);
        assert_eq!(system.content, "custom {{content}}");

        reset(&dir, "system.md").unwrap();
        let listed = list(&dir);
        let system = listed
            .iter()
            .find(|prompt| prompt.name == "system.md")
            .unwrap();
        assert!(!system.customized);
        // Resetting an absent builtin is a no-op.
        reset(&dir, "session_name.md").unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_unknown_names_and_oversized_content() {
        let dir = temp_dir("invalid");
        assert!(save(&dir, "../evil.md", "x").is_err());
        assert!(save(&dir, "unknown.md", "x").is_err());
        assert!(reset(&dir, "unknown.md").is_err());
        assert!(save(&dir, "system.md", &"x".repeat(MAX_PROMPT_BYTES + 1)).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
