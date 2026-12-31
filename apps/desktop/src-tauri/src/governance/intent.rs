//! Normalized tool-call intent for the host governance gateway (FR-001).
//!
//! The bridge only ever sees ACP JSON-RPC, so the intent is derived from a
//! `session/request_permission` request: the tool kind, the command segments
//! and any paths the call names. Nothing here does I/O.

use serde_json::Value;

/// The tool families a rule can target (`match.tool`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToolKind {
    Shell,
    Mcp,
    Write,
    Edit,
    Terminal,
    Any,
}

impl ToolKind {
    /// Parses a `match.tool` value. Unknown names are rejected so a typo in a
    /// rule file skips that rule instead of silently matching everything.
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "shell" => Some(Self::Shell),
            "mcp" => Some(Self::Mcp),
            "write" => Some(Self::Write),
            "edit" => Some(Self::Edit),
            "terminal" => Some(Self::Terminal),
            "any" => Some(Self::Any),
            _ => None,
        }
    }
}

/// One tool-call intent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ToolIntent {
    pub(crate) session_id: String,
    pub(crate) tool: ToolKind,
    /// Command tokens of the whole call, in order.
    pub(crate) tokens: Vec<String>,
    /// Command segments split at shell separators; each segment starts at a
    /// command position.
    pub(crate) segments: Vec<Vec<String>>,
    /// Paths named by the call (`write` / `edit` / `mcp` arguments).
    pub(crate) paths: Vec<String>,
}

impl ToolIntent {
    /// A shell intent from a raw command string. Test-only: production intents
    /// always come from [`ToolIntent::from_permission_request`].
    #[cfg(test)]
    pub(crate) fn for_shell(command: &str) -> Self {
        let segments = split_segments(command);
        let tokens = segments.concat();
        Self {
            session_id: String::new(),
            tool: ToolKind::Shell,
            tokens,
            segments,
            paths: Vec::new(),
        }
    }

    /// Builds an intent from one `session/request_permission` payload.
    pub(crate) fn from_permission_request(request: &Value) -> Option<Self> {
        let tool_call = request.pointer("/params/toolCall")?;
        let kind = tool_call.get("kind").and_then(Value::as_str);
        let raw = tool_call.get("rawInput");
        let tool = match kind {
            Some("execute") => ToolKind::Shell,
            Some("write") | Some("create") | Some("create_file") => ToolKind::Write,
            Some("edit") | Some("replace") => ToolKind::Edit,
            Some("read") | Some("search") | Some("fetch") => ToolKind::Mcp,
            _ => match raw.and_then(extract_command) {
                Some(_) => ToolKind::Shell,
                None => return None,
            },
        };
        let command = raw.and_then(extract_command);
        let segments = command.as_deref().map(split_segments).unwrap_or_default();
        let paths = raw.map(extract_paths).unwrap_or_default();
        if command.is_none() && paths.is_empty() {
            return None;
        }
        let session_id = request
            .pointer("/params/sessionId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        Some(Self {
            session_id,
            tool,
            tokens: segments.concat(),
            segments,
            paths,
        })
    }

    /// Builds an intent from one Claude-format `PreToolUse` hook payload
    /// (FR-009). The backend reports the tool name and its input: shell calls
    /// carry a command, editor calls carry a path.
    pub(crate) fn from_hook_payload(payload: &Value) -> Option<Self> {
        let session_id = payload
            .get("session_id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let name = payload
            .get("tool_name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let input = payload.get("tool_input");
        let command = input.and_then(extract_command);
        let paths = input.map(extract_paths).unwrap_or_default();
        if command.is_none() && paths.is_empty() {
            return None;
        }
        let tool = hook_tool_kind(name, input, command.is_some())?;
        let segments = command.as_deref().map(split_segments).unwrap_or_default();
        Some(Self {
            session_id,
            tool,
            tokens: segments.concat(),
            segments,
            paths,
        })
    }

    /// A short, stable hash of the intent for audit correlation. Never stores
    /// the command itself.
    pub(crate) fn hash(&self) -> String {
        let mut input = String::new();
        for token in &self.tokens {
            input.push_str(token);
            input.push('\u{1f}');
        }
        for path in &self.paths {
            input.push_str(path);
            input.push('\u{1e}');
        }
        crate::fsutil::fnv_hex(&input)
    }
}

/// Maps a hook tool name onto the rule families. Unknown names still yield a
/// shell intent when they carry a command, so a renamed tool cannot fall out of
/// the rules; with no command and a recognised family they stay MCP/file calls.
fn hook_tool_kind(name: &str, input: Option<&Value>, has_command: bool) -> Option<ToolKind> {
    let lower = name.to_ascii_lowercase();
    if lower.contains("shell") || lower == "bash" || lower.contains("execute") {
        return Some(ToolKind::Shell);
    }
    if lower.contains("text_editor") || lower.contains("edit") || lower.contains("write") {
        let verb = input
            .and_then(|input| input.get("command"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        return Some(match verb {
            "write" | "create" | "create_file" => ToolKind::Write,
            _ => ToolKind::Edit,
        });
    }
    if lower.contains("__") {
        // An MCP tool (`server__tool`) is not a shell unless its input names a
        // command; then the shell rules must still see it.
        return Some(if has_command {
            ToolKind::Shell
        } else {
            ToolKind::Mcp
        });
    }
    has_command.then_some(ToolKind::Shell)
}

/// Extracts a command from `rawInput` (string, argv array, or an object holding
/// one of the usual keys).
pub(crate) fn extract_command(raw: &Value) -> Option<String> {
    match raw {
        Value::String(text) if !text.trim().is_empty() => Some(text.clone()),
        Value::Array(items) => {
            let parts: Vec<&str> = items
                .iter()
                .filter_map(Value::as_str)
                .filter(|part| !part.is_empty())
                .collect();
            if parts.is_empty() {
                None
            } else {
                Some(parts.join(" "))
            }
        }
        Value::Object(map) => ["command", "cmd", "argv", "args"]
            .iter()
            .find_map(|key| map.get(*key).and_then(extract_command)),
        _ => None,
    }
}

/// Collects path-like arguments (`path`, `filePath`, `file_path`, `paths`).
fn extract_paths(raw: &Value) -> Vec<String> {
    fn push(value: &Value, out: &mut Vec<String>) {
        match value {
            Value::String(text) if !text.trim().is_empty() => out.push(text.clone()),
            Value::Array(items) => {
                for item in items {
                    push(item, out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    if let Value::Object(map) = raw {
        for key in ["path", "filePath", "file_path", "paths", "target"] {
            if let Some(value) = map.get(key) {
                push(value, &mut out);
            }
        }
    }
    out
}

/// Splits a command into command-position segments and normalizes tokens.
///
/// Shell separators (`;`, `&&`, `||`, `|`, `&`, parentheses, backticks, newline)
/// end a segment; whitespace separates tokens. Quoting is intentionally *not*
/// interpreted: a quoted payload is still scanned, so
/// `bash -c "git status && rm -rf ~/"` cannot hide its destructive half. This
/// mirrors how the previous bridge matcher tokenized, and stays conservative.
pub(crate) fn split_segments(command: &str) -> Vec<Vec<String>> {
    let mut segments: Vec<Vec<String>> = Vec::new();
    let mut current: Vec<String> = Vec::new();
    let mut token = String::new();
    let flush_token = |token: &mut String, current: &mut Vec<String>| {
        let trimmed = token
            .trim_matches(|character| character == '"' || character == '\'')
            .trim();
        if !trimmed.is_empty() {
            current.push(trimmed.to_ascii_lowercase());
        }
        token.clear();
    };
    for character in command.chars() {
        if matches!(character, ';' | '|' | '&' | '(' | ')' | '`' | '\n' | '\r') {
            flush_token(&mut token, &mut current);
            if !current.is_empty() {
                segments.push(std::mem::take(&mut current));
            }
            continue;
        }
        if character.is_whitespace() {
            flush_token(&mut token, &mut current);
            continue;
        }
        token.push(character);
    }
    flush_token(&mut token, &mut current);
    if !current.is_empty() {
        segments.push(current);
    }
    segments
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn splits_commands_at_shell_separators() {
        assert_eq!(
            split_segments("git status && rm -rf build"),
            vec![
                vec!["git".to_string(), "status".to_string()],
                vec!["rm".to_string(), "-rf".to_string(), "build".to_string()]
            ]
        );
        assert_eq!(
            split_segments("echo \"rm -rf /\" | cat"),
            vec![
                vec![
                    "echo".to_string(),
                    "rm".to_string(),
                    "-rf".to_string(),
                    "/".to_string()
                ],
                vec!["cat".to_string()]
            ]
        );
        assert!(split_segments("   ").is_empty());
    }

    #[test]
    fn builds_a_shell_intent_from_a_permission_request() {
        let request = json!({
            "method": "session/request_permission",
            "params": {
                "sessionId": "s-1",
                "toolCall": {
                    "toolCallId": "t1",
                    "kind": "execute",
                    "rawInput": { "command": "git push --force origin main" }
                }
            }
        });
        let intent = ToolIntent::from_permission_request(&request).expect("intent");
        assert_eq!(intent.tool, ToolKind::Shell);
        assert_eq!(intent.session_id, "s-1");
        assert_eq!(intent.segments.len(), 1);

        let write = json!({
            "params": {
                "toolCall": {
                    "toolCallId": "t2",
                    "kind": "write",
                    "rawInput": { "path": "/w/.ssh/authorized_keys" }
                }
            }
        });
        let intent = ToolIntent::from_permission_request(&write).expect("write intent");
        assert_eq!(intent.tool, ToolKind::Write);
        assert_eq!(intent.paths, vec!["/w/.ssh/authorized_keys".to_string()]);
        assert!(intent.segments.is_empty());

        assert!(ToolIntent::from_permission_request(&json!({ "params": {} })).is_none());
    }

    #[test]
    fn builds_an_intent_from_a_pretooluse_hook_payload() {
        let shell = json!({
            "hook_event_name": "PreToolUse",
            "session_id": "s-9",
            "tool_name": "developer__shell",
            "tool_input": { "command": "git push --force origin main" }
        });
        let intent = ToolIntent::from_hook_payload(&shell).expect("shell intent");
        assert_eq!(intent.tool, ToolKind::Shell);
        assert_eq!(intent.session_id, "s-9");
        assert_eq!(intent.segments.len(), 1);

        let write = json!({
            "session_id": "s-9",
            "tool_name": "developer__text_editor",
            "tool_input": { "command": "write", "path": ".ssh/authorized_keys" }
        });
        let intent = ToolIntent::from_hook_payload(&write).expect("write intent");
        assert_eq!(intent.tool, ToolKind::Write);
        assert_eq!(intent.paths, vec![".ssh/authorized_keys".to_string()]);

        let read = json!({
            "session_id": "s-9",
            "tool_name": "filesystem__read_file",
            "tool_input": { "path": "README.md" }
        });
        let intent = ToolIntent::from_hook_payload(&read).expect("mcp intent");
        assert_eq!(intent.tool, ToolKind::Mcp);

        assert!(
            ToolIntent::from_hook_payload(&json!({ "tool_name": "filesystem__ping" })).is_none()
        );
    }

    #[test]
    fn intent_hash_is_short_and_deterministic() {
        let one = ToolIntent::for_shell("git status");
        let two = ToolIntent::for_shell("git status");
        let other = ToolIntent::for_shell("git push --force");
        assert_eq!(one.hash(), two.hash());
        assert_ne!(one.hash(), other.hash());
        assert_eq!(one.hash().len(), 16);
        assert!(!one.hash().contains("git"));
    }
}
