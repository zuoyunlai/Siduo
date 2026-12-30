use serde_json::{json, Value};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

const MAX_ENTRIES: usize = 500;
const MAX_FILE_BYTES: u64 = 200 * 1024;
const MAX_IMAGE_BYTES: u64 = 20 * 1024 * 1024;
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
    // Markdown keeps its own kind so the existing markdown preview provider is
    // chosen; common image formats are previewed as data URLs over HTTP.
    let (kind, mime) = match extension.as_str() {
        "md" | "markdown" => ("markdown", "text/markdown"),
        "png" => ("image", "image/png"),
        "jpg" | "jpeg" => ("image", "image/jpeg"),
        "gif" => ("image", "image/gif"),
        "webp" => ("image", "image/webp"),
        "bmp" => ("image", "image/bmp"),
        "svg" => ("image", "image/svg+xml"),
        "ico" => ("image", "image/x-icon"),
        "avif" => ("image", "image/avif"),
        _ => ("text", "text/plain"),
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

pub fn read_image(workspace: &Path, relative: &str) -> Result<Value, String> {
    use base64::Engine as _;
    let root = workspace_root(workspace)?;
    let path = resolve_within(&root, relative)?;
    let metadata = fs::metadata(&path).map_err(|error| format!("无法读取文件：{error}"))?;
    if !metadata.is_file() {
        return Err("目标不是文件".to_string());
    }
    if metadata.len() > MAX_IMAGE_BYTES {
        return Err("图片超过 20 MB".to_string());
    }
    let extension = path
        .extension()
        .map(|value| value.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mime = match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "avif" => "image/avif",
        _ => return Err("不支持的图片格式".to_string()),
    };
    let bytes = fs::read(&path).map_err(|error| format!("无法读取文件：{error}"))?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(Value::String(format!("data:{mime};base64,{encoded}")))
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

fn validate_relative(relative: &str) -> Result<PathBuf, String> {
    let trimmed = relative.trim();
    if trimmed.is_empty() {
        return Err("路径为空".to_string());
    }
    if trimmed.contains('\0') {
        return Err("路径包含空字节".to_string());
    }
    let rel = PathBuf::from(trimmed);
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
    Ok(rel)
}

fn ensure_parent_within(root: &Path, relative: &str) -> Result<(PathBuf, String), String> {
    let rel = validate_relative(relative)?;
    let name = rel
        .file_name()
        .ok_or_else(|| "路径不合法".to_string())?
        .to_string_lossy()
        .into_owned();
    if name.is_empty() || name == "." || name == ".." {
        return Err("路径不合法".to_string());
    }
    let parent_rel = rel.parent().unwrap_or_else(|| Path::new(""));
    let parent = fs::canonicalize(root.join(parent_rel)).map_err(|_| "父目录不存在".to_string())?;
    if !parent.starts_with(root) {
        return Err("路径必须位于工作区内".to_string());
    }
    Ok((parent, name))
}

pub fn create_entry(workspace: &Path, relative: &str, is_dir: bool) -> Result<Value, String> {
    let root = workspace_root(workspace)?;
    let (parent, name) = ensure_parent_within(&root, relative)?;
    let target = parent.join(&name);
    if target.exists() {
        return Err("已存在同名文件或目录".to_string());
    }
    if is_dir {
        fs::create_dir(&target).map_err(|error| format!("无法创建目录：{error}"))?;
    } else {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .map_err(|error| format!("无法创建文件：{error}"))?;
    }
    Ok(json!({"path": relative.trim(), "isDir": is_dir}))
}

pub fn rename_entry(workspace: &Path, from: &str, to: &str) -> Result<Value, String> {
    let root = workspace_root(workspace)?;
    let source = resolve_within(&root, from)?;
    if source == root {
        return Err("不能重命名工作区根目录".to_string());
    }
    let (parent, name) = ensure_parent_within(&root, to)?;
    let dest = parent.join(&name);
    if dest.exists() {
        return Err("目标已存在".to_string());
    }
    fs::rename(&source, &dest).map_err(|error| format!("无法重命名：{error}"))?;
    let rel = dest
        .strip_prefix(&root)
        .map(|path| path.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| to.trim().to_string());
    Ok(json!({"path": rel}))
}

pub fn delete_entry(workspace: &Path, relative: &str) -> Result<Value, String> {
    let root = workspace_root(workspace)?;
    let target = resolve_within(&root, relative)?;
    if target == root {
        return Err("不能删除工作区根目录".to_string());
    }
    if target.is_dir() {
        fs::remove_dir_all(&target).map_err(|error| format!("无法删除：{error}"))?;
    } else {
        fs::remove_file(&target).map_err(|error| format!("无法删除：{error}"))?;
    }
    Ok(json!({}))
}

pub fn write_text(workspace: &Path, relative: &str, content: &str) -> Result<Value, String> {
    let root = workspace_root(workspace)?;
    let _ = validate_relative(relative)?;
    if content.len() > 8 * 1024 * 1024 {
        return Err("文件超过 8 MiB".to_string());
    }
    let (parent, name) = ensure_parent_within(&root, relative)?;
    let target = parent.join(&name);
    if let Ok(metadata) = fs::symlink_metadata(&target) {
        if metadata.file_type().is_symlink() {
            return Err("目标是符号链接".to_string());
        }
        let canonical =
            fs::canonicalize(&target).map_err(|error| format!("无法写入文件：{error}"))?;
        if !canonical.starts_with(&root) {
            return Err("路径必须位于工作区内".to_string());
        }
        if canonical.is_dir() {
            return Err("目标不是文件".to_string());
        }
    }
    fs::write(&target, content.as_bytes()).map_err(|error| format!("无法写入文件：{error}"))?;
    Ok(json!({"path": relative.trim()}))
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

    #[test]
    fn creates_renames_writes_and_deletes_inside_the_workspace() {
        let dir = workspace("write");
        create_entry(&dir, "notes", true).unwrap();
        assert!(dir.join("notes").is_dir());
        assert!(create_entry(&dir, "notes", true).is_err());
        create_entry(&dir, "notes/todo.txt", false).unwrap();
        write_text(&dir, "notes/todo.txt", "line one\n").unwrap();
        assert_eq!(read_text(&dir, "notes/todo.txt").unwrap(), "line one\n");
        rename_entry(&dir, "notes/todo.txt", "notes/done.txt").unwrap();
        assert!(dir.join("notes").join("done.txt").is_file());
        assert!(!dir.join("notes").join("todo.txt").exists());
        delete_entry(&dir, "notes/done.txt").unwrap();
        assert!(!dir.join("notes").join("done.txt").exists());
        assert!(create_entry(&dir, "../escape.txt", false).is_err());
        assert!(write_text(&dir, "../escape.txt", "x").is_err());
        assert!(rename_entry(&dir, "notes", "../moved").is_err());
        assert!(delete_entry(&dir, "../workspace").is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reports_and_reads_image_files_as_data_urls() {
        let dir = workspace("image");
        fs::write(dir.join("demo.png"), b"PNGDATA").unwrap();
        let meta_value = meta(&dir, "demo.png").unwrap();
        assert_eq!(meta_value["kind"], "image");
        assert_eq!(meta_value["mime"], "image/png");
        let url = read_image(&dir, "demo.png").unwrap();
        let text = url.as_str().unwrap();
        assert!(text.starts_with("data:image/png;base64,"), "url={text}");
        assert!(read_image(&dir, "readme.md").is_err());
        assert!(read_image(&dir, "../escape.png").is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
