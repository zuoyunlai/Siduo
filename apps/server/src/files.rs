use serde_json::{json, Value};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

const MAX_ENTRIES: usize = 500;
const MAX_FILE_BYTES: u64 = 200 * 1024;
const MAX_SEARCH_RESULTS: usize = 100;
const MAX_SEARCH_VISITED: usize = 5000;

const IGNORED_DIRS: [&str; 14] = [
    ".git",
    ".idea",
    ".next",
    ".turbo",
    ".venv",
    ".vscode",
    "__pycache__",
    "build",
    "dist",
    "node_modules",
    "target",
    "venv",
    ".cache",
    ".dsh-project-memory",
];
const IGNORED_FILES: [&str; 2] = [".DS_Store", "Thumbs.db"];

fn workspace_root(workspace: &Path) -> Result<PathBuf, String> {
    let root = fs::canonicalize(workspace).map_err(|error| format!("工作区不可用：{error}"))?;
    if !root.is_dir() {
        return Err("工作区不是目录".to_string());
    }
    Ok(root)
}

/// Resolves `relative` under the workspace and rejects absolute paths, parent
/// components and anything whose canonical target escapes the workspace.
fn resolve_within(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let trimmed = relative.trim();
    if trimmed.contains('\0') {
        return Err("路径包含空字节".to_string());
    }
    let rel = Path::new(trimmed);
    if rel.is_absolute()
        || rel.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err("路径必须位于工作区内".to_string());
    }
    let candidate = root.join(rel);
    let canonical = fs::canonicalize(&candidate).map_err(|error| format!("路径不可用：{error}"))?;
    if !canonical.starts_with(root) {
        return Err("路径必须位于工作区内".to_string());
    }
    Ok(canonical)
}

fn relative_slash(root: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?;
    let text = relative.to_string_lossy().replace('\\', "/");
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

pub fn list(workspace: &Path, relative: &str) -> Result<Value, String> {
    let root = workspace_root(workspace)?;
    let target = resolve_within(&root, relative)?;
    if !target.is_dir() {
        return Err("目标不是目录".to_string());
    }
    let mut entries: Vec<(String, String, bool)> = Vec::new();
    for entry in fs::read_dir(&target).map_err(|error| format!("无法读取目录：{error}"))? {
        if entries.len() >= MAX_ENTRIES {
            break;
        }
        let Ok(entry) = entry else { continue };
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_dir = file_type.is_dir();
        if is_dir && IGNORED_DIRS.contains(&name.as_str()) {
            continue;
        }
        if !is_dir && IGNORED_FILES.contains(&name.as_str()) {
            continue;
        }
        let Some(path) = relative_slash(&root, &entry.path()) else {
            continue;
        };
        entries.push((name, path, is_dir));
    }
    entries.sort_by(|left, right| {
        right
            .2
            .cmp(&left.2)
            .then_with(|| left.0.to_lowercase().cmp(&right.0.to_lowercase()))
    });
    Ok(Value::Array(
        entries
            .into_iter()
            .map(|(name, path, is_dir)| json!({"name": name, "path": path, "isDir": is_dir}))
            .collect(),
    ))
}

pub fn read_text(workspace: &Path, relative: &str) -> Result<String, String> {
    let root = workspace_root(workspace)?;
    let path = resolve_within(&root, relative)?;
    let metadata = fs::metadata(&path).map_err(|error| format!("无法读取文件：{error}"))?;
    if !metadata.is_file() {
        return Err("目标不是文件".to_string());
    }
    if metadata.len() > MAX_FILE_BYTES {
        return Err("文件超过 200 KB".to_string());
    }
    let bytes = fs::read(&path).map_err(|error| format!("无法读取文件：{error}"))?;
    String::from_utf8(bytes).map_err(|error| format!("不是 UTF-8 文本: {error}"))
}

pub fn meta(workspace: &Path, relative: &str) -> Result<Value, String> {
    let root = workspace_root(workspace)?;
    let path = resolve_within(&root, relative)?;
    let metadata = fs::metadata(&path).map_err(|error| format!("无法读取文件：{error}"))?;
    if !metadata.is_file() {
        return Err("目标不是文件".to_string());
    }
    let extension = path
        .extension()
        .map(|value| value.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    // The web preview only renders UTF-8 text today; markdown keeps its own kind
    // so the existing markdown preview provider is chosen.
    let (kind, mime) = if extension == "md" || extension == "markdown" {
        ("markdown", "text/markdown")
    } else {
        ("text", "text/plain")
    };
    let mtime_ms = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0);
    Ok(json!({
        "path": relative,
        "mime": mime,
        "kind": kind,
        "size": metadata.len(),
        "mtimeMs": mtime_ms,
    }))
}

pub fn search(workspace: &Path, query: &str) -> Result<Value, String> {
    let root = workspace_root(workspace)?;
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Ok(json!([]));
    }
    let mut results: Vec<String> = Vec::new();
    let mut visited = 0usize;
    let mut stack: Vec<PathBuf> = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries {
            if visited >= MAX_SEARCH_VISITED || results.len() >= MAX_SEARCH_RESULTS {
                break;
            }
            let Ok(entry) = entry else { continue };
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() {
                continue;
            }
            visited += 1;
            let name = entry.file_name().to_string_lossy().into_owned();
            if file_type.is_dir() {
                if !IGNORED_DIRS.contains(&name.as_str()) {
                    stack.push(entry.path());
                }
                continue;
            }
            if !name.to_lowercase().contains(&needle) {
                continue;
            }
            if let Some(relative) = relative_slash(&root, &entry.path()) {
                results.push(relative);
            }
        }
    }
    results.sort();
    Ok(Value::Array(
        results.into_iter().map(Value::String).collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("siduo-files-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::create_dir_all(dir.join("node_modules")).unwrap();
        fs::write(dir.join("readme.md"), "# Hello\n").unwrap();
        fs::write(dir.join("src").join("main.rs"), "fn main() {}\n").unwrap();
        fs::write(dir.join("node_modules").join("hidden.js"), "x").unwrap();
        dir
    }

    #[test]
    fn lists_and_reads_inside_the_workspace() {
        let dir = workspace("list");
        let entries = list(&dir, "").unwrap();
        let names: Vec<&str> = entries
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, vec!["src", "readme.md"]);
        assert_eq!(entries[0]["isDir"], true);
        let nested = list(&dir, "src").unwrap();
        assert_eq!(nested[0]["path"], "src/main.rs");

        assert_eq!(read_text(&dir, "readme.md").unwrap(), "# Hello\n");
        assert!(read_text(&dir, "missing.txt").is_err());
        let meta_value = meta(&dir, "readme.md").unwrap();
        assert_eq!(meta_value["kind"], "markdown");
        assert_eq!(meta_value["mime"], "text/markdown");

        let found = search(&dir, "main").unwrap();
        assert_eq!(found, json!(["src/main.rs"]));
        assert_eq!(search(&dir, "hidden").unwrap(), json!([]));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_escapes_and_oversized_files() {
        let dir = workspace("reject");
        assert!(read_text(&dir, "../secret").is_err());
        assert!(read_text(&dir, "/etc/passwd").is_err());
        let big = dir.join("big.txt");
        fs::write(&big, vec![b'a'; (MAX_FILE_BYTES + 1) as usize]).unwrap();
        assert!(read_text(&dir, "big.txt").unwrap_err().contains("200 KB"));
        let _ = fs::remove_dir_all(&dir);
    }
}
