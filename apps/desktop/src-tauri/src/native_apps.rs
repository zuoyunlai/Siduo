//! Host-owned application library shared across backends.
//!
//! Applications are HTML assets with JSON-LD metadata (the goose `GooseApp`
//! exchange format). The library stores one JSON document per app under
//! `~/.siduo/library/apps/`. The goose backend keeps its own RPC-managed cache;
//! the UI merges both views. No goose source files or caches are touched here.

use crate::fsutil::{ensure_dir_under, existing_dir_under, is_regular_file};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

const LIBRARY_RELATIVE_DIR: &str = ".siduo/library/apps";
const MAX_APP_BYTES: usize = 4 * 1024 * 1024;
const MAX_STORED_APP_BYTES: usize = MAX_APP_BYTES * 6 + 1024 * 1024;
const STORED_APP_VERSION: u32 = 1;
const LIBRARY_LOCK_FILE: &str = ".siduo-app-library.lock";
const MAX_NAME_CHARS: usize = 128;
const METADATA_SCRIPT_TYPE: &str = "application/ld+json";
const GOOSE_SCHEMA_CONTEXT: &str = "urn:goose.ai:schema";
const GOOSE_APP_TYPE: &str = "GooseApp";
const APP_MIME_TYPE: &str = "text/html;profile=mcp-app";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowProps {
    pub width: u32,
    pub height: u32,
    pub resizable: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredApp {
    #[serde(default)]
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(default)]
    html: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    window_props: Option<WindowProps>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    mcp_servers: Vec<String>,
    #[serde(default)]
    version: u32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeApp {
    uri: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    mime_type: String,
    text: String,
    mcp_servers: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    window_props: Option<WindowProps>,
    deletable: bool,
    host_managed: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedApp {
    name: String,
    message: String,
}

#[derive(Debug)]
struct ParsedHtml {
    name: String,
    description: Option<String>,
    html: String,
    window_props: Option<WindowProps>,
    mcp_servers: Vec<String>,
}

#[derive(Debug)]
struct StoredEntry {
    app: StoredApp,
    path: PathBuf,
}

fn validate_app_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("应用名称不能为空".to_string());
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err("应用名称过长".to_string());
    }
    if name.chars().any(char::is_control) {
        return Err("应用名称包含控制字符".to_string());
    }
    if name.contains('/') || name.contains('\\') || name.contains(':') {
        return Err("应用名称包含路径分隔符或盘符".to_string());
    }
    if name == "." || name == ".." {
        return Err("应用名称无效".to_string());
    }
    Ok(())
}

fn home_dir() -> Result<PathBuf, String> {
    dirs::home_dir().ok_or_else(|| "无法定位用户目录".to_string())
}

fn ensure_library_root(home: &Path) -> Result<PathBuf, String> {
    ensure_dir_under(home, LIBRARY_RELATIVE_DIR, "应用库")
}

fn existing_library_root(home: &Path) -> Result<Option<PathBuf>, String> {
    existing_dir_under(home, LIBRARY_RELATIVE_DIR, "应用库")
}

fn library_lock_key(home: &Path) -> PathBuf {
    home.canonicalize()
        .unwrap_or_else(|_| home.to_path_buf())
        .join(LIBRARY_LOCK_FILE)
}

fn with_library_lock<R>(home: &Path, run: impl FnOnce() -> Result<R, String>) -> Result<R, String> {
    crate::persist::with_path_lock(&library_lock_key(home), run)
}

fn slug(name: &str) -> String {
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
        "app".to_string()
    } else {
        base
    }
}

fn unique_file_path(root: &Path, name: &str) -> PathBuf {
    let base = slug(name);
    let first = root.join(format!("{base}.json"));
    if !first.exists() {
        return first;
    }
    let mut counter = 2u32;
    loop {
        let candidate = root.join(format!("{base}-{counter}.json"));
        if !candidate.exists() {
            return candidate;
        }
        counter += 1;
    }
}

fn find_metadata_script(html: &str) -> Option<(usize, usize)> {
    let lower = html.to_ascii_lowercase();
    let mut search = 0usize;
    while let Some(relative) = lower[search..].find("<script") {
        let start = search + relative;
        let after = start + "<script".len();
        let rest = &lower[after..];
        if !rest.starts_with(|ch: char| ch.is_whitespace() || ch == '>') {
            search = after;
            continue;
        }
        let tag_end_relative = html[after..].find('>')?;
        let tag_end = after + tag_end_relative;
        let open_tag = &lower[after..tag_end];
        let has_type = open_tag.split_whitespace().any(|attribute| {
            let attribute = attribute.trim_matches('/');
            let Some((key, value)) = attribute.split_once('=') else {
                return false;
            };
            if !key.eq_ignore_ascii_case("type") {
                return false;
            }
            value
                .trim_matches(|ch| ch == '"' || ch == '\'')
                .eq_ignore_ascii_case(METADATA_SCRIPT_TYPE)
        });
        if has_type {
            let content_start = tag_end + 1;
            let close_relative = lower[content_start..].find("</script>")?;
            let close_start = content_start + close_relative;
            return Some((start, close_start + "</script>".len()));
        }
        search = tag_end + 1;
    }
    None
}

fn metadata_bounds(html: &str) -> Option<(usize, usize, String)> {
    let (start, end) = find_metadata_script(html)?;
    let open_end = html[start..].find('>')? + start + 1;
    let close = end.checked_sub("</script>".len())?;
    if close < open_end {
        return None;
    }
    Some((start, end, html[open_end..close].to_string()))
}

fn parse_app_html(html: &str) -> Result<ParsedHtml, String> {
    if html.len() > MAX_APP_BYTES {
        return Err("应用 HTML 超过 4 MB 上限".to_string());
    }
    let (start, end, metadata_json) =
        metadata_bounds(html).ok_or_else(|| "HTML 中没有 GooseApp JSON-LD 元数据".to_string())?;
    let metadata: Value = serde_json::from_str(metadata_json.trim())
        .map_err(|error| format!("GooseApp 元数据不是合法 JSON：{error}"))?;
    let object = metadata
        .as_object()
        .ok_or_else(|| "GooseApp 元数据必须是 JSON 对象".to_string())?;
    let name = object
        .get("name")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| "GooseApp 元数据缺少 name".to_string())?;
    validate_app_name(&name)?;
    let description = object
        .get("description")
        .and_then(Value::as_str)
        .map(str::to_string);
    let width = object.get("width").and_then(Value::as_u64);
    let height = object.get("height").and_then(Value::as_u64);
    let resizable = object.get("resizable").and_then(Value::as_bool);
    let window_props = if width.is_some() || height.is_some() || resizable.is_some() {
        Some(WindowProps {
            width: width.unwrap_or(800) as u32,
            height: height.unwrap_or(600) as u32,
            resizable: resizable.unwrap_or(true),
        })
    } else {
        None
    };
    let mcp_servers = object
        .get("mcpServers")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let mut clean_html = String::with_capacity(html.len() - (end - start));
    clean_html.push_str(&html[..start]);
    clean_html.push_str(&html[end..]);
    Ok(ParsedHtml {
        name,
        description,
        html: clean_html,
        window_props,
        mcp_servers,
    })
}

fn render_html(app: &StoredApp) -> String {
    let mut metadata = json!({
        "@context": GOOSE_SCHEMA_CONTEXT,
        "@type": GOOSE_APP_TYPE,
        "name": app.name,
    });
    if let Some(description) = &app.description {
        metadata["description"] = json!(description);
    }
    if let Some(props) = &app.window_props {
        metadata["width"] = json!(props.width);
        metadata["height"] = json!(props.height);
        metadata["resizable"] = json!(props.resizable);
    }
    if !app.mcp_servers.is_empty() {
        metadata["mcpServers"] = json!(app.mcp_servers);
    }
    let metadata_json =
        serde_json::to_string_pretty(&metadata).unwrap_or_else(|_| "{}".to_string());
    let script = format!("<script type=\"{METADATA_SCRIPT_TYPE}\">{metadata_json}</script>");
    let html = &app.html;
    if let Some(head_pos) = html.find("</head>") {
        let mut result = html.clone();
        result.insert_str(head_pos, &script);
        return result;
    }
    if let Some(html_pos) = html.find("<html") {
        if let Some(offset) = html[html_pos..].find('>') {
            let pos = html_pos + offset + 1;
            let mut result = html.clone();
            result.insert_str(pos, &format!("\n<head>{script}</head>"));
            return result;
        }
    }
    format!("<html>\n<head>{script}</head>\n<body>\n{html}\n</body>\n</html>")
}

/// Scans the library. The caller must hold the library lock (see
/// `with_library_lock`).
fn scan_library(root: &Path) -> Result<Vec<StoredEntry>, String> {
    let mut entries = Vec::new();
    let listing = match fs::read_dir(root) {
        Ok(listing) => listing,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(entries),
        Err(error) => return Err(format!("无法读取应用库：{error}")),
    };
    for item in listing {
        let item = item.map_err(|error| format!("无法读取应用库：{error}"))?;
        let path = item.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        if !is_regular_file(&path) {
            continue;
        }
        // JSON escaping can expand HTML several times over (each byte may become
        // a `\u00XX` escape); the HTML length cap is enforced after parsing.
        let bytes = match crate::fsutil::read_capped(&path, MAX_STORED_APP_BYTES) {
            Ok(crate::fsutil::CappedRead::Loaded(bytes)) => bytes,
            _ => continue,
        };
        let Ok(app) = serde_json::from_slice::<StoredApp>(&bytes) else {
            continue;
        };
        // Unknown/future versions stay untouched on disk and are not loaded;
        // re-serializing them would drop fields this version does not know.
        if app.name.is_empty()
            || app.version != STORED_APP_VERSION
            || app.html.len() > MAX_APP_BYTES
        {
            continue;
        }
        if validate_app_name(&app.name).is_err() {
            continue;
        }
        entries.push(StoredEntry { app, path });
    }
    entries.sort_by(|left, right| {
        left.app
            .name
            .to_ascii_lowercase()
            .cmp(&right.app.name.to_ascii_lowercase())
    });
    Ok(entries)
}

fn import_at(home: &Path, html: &str) -> Result<ImportedApp, String> {
    let parsed = parse_app_html(html)?;
    with_library_lock(home, || {
        let root = ensure_library_root(home)?;
        let existing = scan_library(&root)?;
        let existing_names: HashSet<String> = existing
            .iter()
            .map(|entry| entry.app.name.to_ascii_lowercase())
            .collect();
        let mut name = parsed.name.clone();
        let mut counter = 1u32;
        while existing_names.contains(&name.to_ascii_lowercase()) {
            name = format!("{}_{}", parsed.name, counter);
            counter += 1;
            if counter > 10_000 {
                return Err("无法为应用生成唯一名称".to_string());
            }
        }
        validate_app_name(&name)?;
        let app = StoredApp {
            name: name.clone(),
            description: parsed.description.clone(),
            html: parsed.html.clone(),
            window_props: parsed.window_props.clone(),
            mcp_servers: parsed.mcp_servers.clone(),
            version: STORED_APP_VERSION,
        };
        let path = unique_file_path(&root, &name);
        let serialized =
            serde_json::to_vec(&app).map_err(|error| format!("无法序列化应用：{error}"))?;
        if serialized.len() > MAX_STORED_APP_BYTES {
            return Err("应用超过 4 MB 上限".to_string());
        }
        crate::fsutil::atomic_write(&path, &serialized)
            .map_err(|error| format!("无法保存应用：{error}"))?;
        Ok(ImportedApp {
            message: format!("应用 “{name}” 已导入"),
            name,
        })
    })
}

fn library_at(home: &Path) -> Result<Vec<NativeApp>, String> {
    with_library_lock(home, || {
        let Some(root) = existing_library_root(home)? else {
            return Ok(Vec::new());
        };
        let entries = scan_library(&root)?;
        Ok(entries
            .into_iter()
            .map(|entry| NativeApp {
                uri: format!("ui://apps/{}", entry.app.name),
                name: entry.app.name,
                description: entry.app.description,
                mime_type: APP_MIME_TYPE.to_string(),
                text: entry.app.html,
                mcp_servers: entry.app.mcp_servers,
                window_props: entry.app.window_props,
                deletable: true,
                host_managed: true,
            })
            .collect())
    })
}

fn export_at(home: &Path, name: &str) -> Result<Option<String>, String> {
    validate_app_name(name)?;
    with_library_lock(home, || {
        let Some(root) = existing_library_root(home)? else {
            return Ok(None);
        };
        let entries = scan_library(&root)?;
        Ok(entries
            .into_iter()
            .find(|entry| entry.app.name == name)
            .map(|entry| render_html(&entry.app)))
    })
}

fn delete_at(home: &Path, name: &str) -> Result<bool, String> {
    validate_app_name(name)?;
    with_library_lock(home, || {
        let Some(root) = existing_library_root(home)? else {
            return Ok(false);
        };
        let entries = scan_library(&root)?;
        let Some(entry) = entries.into_iter().find(|entry| entry.app.name == name) else {
            return Ok(false);
        };
        let canonical_root = root.canonicalize().map_err(|error| error.to_string())?;
        let canonical_parent = entry
            .path
            .parent()
            .ok_or_else(|| "应用文件路径无效".to_string())?
            .canonicalize()
            .map_err(|error| error.to_string())?;
        if canonical_parent != canonical_root || !is_regular_file(&entry.path) {
            return Err("应用文件不在应用库根目录内".to_string());
        }
        fs::remove_file(&entry.path).map_err(|error| format!("无法删除应用：{error}"))?;
        Ok(true)
    })
}

#[tauri::command]
pub fn native_app_list() -> Result<Vec<NativeApp>, String> {
    library_at(&home_dir()?)
}

#[tauri::command]
pub fn native_app_import(html: String) -> Result<ImportedApp, String> {
    import_at(&home_dir()?, &html)
}

#[tauri::command]
pub fn native_app_export(name: String) -> Result<Option<String>, String> {
    export_at(&home_dir()?, &name)
}

#[tauri::command]
pub fn native_app_delete(name: String) -> Result<bool, String> {
    delete_at(&home_dir()?, &name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_home(label: &str) -> PathBuf {
        let base = std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(Path::to_path_buf))
            .unwrap_or_else(std::env::temp_dir);
        let root = base.join(format!(
            "siduo-native-apps-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap_or_else(|error| panic!("create failed: {error}"));
        root
    }

    fn app_html(name: &str, body: &str) -> String {
        format!(
            "<!doctype html>\n<html>\n<head><title>{name}</title></head>\n<body>{body}</body>\n</html>"
        )
    }

    fn styled_html(name: &str, description: &str) -> String {
        format!(
            "<!doctype html>\n<html>\n<head><title>{name}</title>\n<script type=\"application/ld+json\">\n{{\"@context\":\"urn:goose.ai:schema\",\"@type\":\"GooseApp\",\"name\":\"{name}\",\"description\":\"{description}\",\"width\":640,\"height\":480,\"resizable\":false,\"mcpServers\":[\"apps\"]}}\n</script>\n</head>\n<body><h1>{name}</h1></body>\n</html>"
        )
    }

    fn requires_metadata(html: &str) -> bool {
        parse_app_html(html).is_err()
    }

    #[test]
    fn imports_lists_and_exports_roundtrip() {
        let home = temp_home("roundtrip");
        let imported = import_at(&home, &styled_html("Clock Demo", "演示时钟")).unwrap();
        assert_eq!(imported.name, "Clock Demo");
        let listed = library_at(&home).unwrap();
        assert_eq!(listed.len(), 1);
        let app = &listed[0];
        assert_eq!(app.name, "Clock Demo");
        assert_eq!(app.uri, "ui://apps/Clock Demo");
        assert_eq!(app.description.as_deref(), Some("演示时钟"));
        assert_eq!(app.mime_type, APP_MIME_TYPE);
        assert_eq!(
            app.window_props,
            Some(WindowProps {
                width: 640,
                height: 480,
                resizable: false
            })
        );
        assert!(app.deletable);
        assert!(app.host_managed);
        assert!(!app.text.contains("application/ld+json"));
        let exported = export_at(&home, "Clock Demo").unwrap().unwrap();
        assert!(exported.contains("application/ld+json"));
        assert!(exported.contains("\"name\": \"Clock Demo\""));
        let reimported = import_at(&home, &exported).unwrap();
        assert_eq!(reimported.name, "Clock Demo_1");
        let listed = library_at(&home).unwrap();
        let original = listed
            .iter()
            .find(|entry| entry.name == "Clock Demo")
            .unwrap();
        assert_eq!(original.text, app.text);
        assert_eq!(original.description, app.description);
        assert_eq!(original.window_props, app.window_props);
        fs::remove_dir_all(home).ok();
    }

    #[test]
    fn suffixes_duplicate_names_case_insensitively() {
        let home = temp_home("suffix");
        let first = import_at(&home, &styled_html("Notes", "第一次")).unwrap();
        let second = import_at(&home, &styled_html("notes", "第二次")).unwrap();
        let third = import_at(&home, &styled_html("NOTES", "第三次")).unwrap();
        assert_eq!(first.name, "Notes");
        assert_eq!(second.name, "notes_1");
        assert_eq!(third.name, "NOTES_2");
        let names: Vec<String> = library_at(&home)
            .unwrap()
            .into_iter()
            .map(|app| app.name)
            .collect();
        assert!(names.contains(&"Notes".to_string()));
        assert!(names.contains(&"notes_1".to_string()));
        assert!(names.contains(&"NOTES_2".to_string()));
        fs::remove_dir_all(home).ok();
    }

    #[test]
    fn rejects_missing_or_invalid_metadata() {
        let home = temp_home("metadata");
        assert!(requires_metadata(&app_html("plain", "body")));
        assert!(requires_metadata(
            "<html><head><script type=\"application/ld+json\">{not json}</script></head></html>"
        ));
        assert!(requires_metadata(
            "<html><head><script type=\"application/ld+json\">{\"description\":\"no name\"}</script></head></html>"
        ));
        assert!(requires_metadata(
            "<html><head><script type=\"application/ld+json\">{\"name\":\"../escape\"}</script></head></html>"
        ));
        assert!(requires_metadata(
            "<html><head><script type=\"application/ld+json\">{\"name\":\"a/b\"}</script></head></html>"
        ));
        assert!(requires_metadata(
            "<html><head><script type=\"application/ld+json\">{\"name\":\"bad\\u0001name\"}</script></head></html>"
        ));
        assert!(library_at(&home).unwrap().is_empty());
        fs::remove_dir_all(home).ok();
    }

    #[test]
    fn rejects_oversized_html() {
        let home = temp_home("size");
        let mut html = styled_html("Big", "size");
        html.push_str(&"x".repeat(MAX_APP_BYTES));
        assert!(import_at(&home, &html).is_err());
        assert!(library_at(&home).unwrap().is_empty());
        fs::remove_dir_all(home).ok();
    }

    #[test]
    fn exports_and_deletes_missing_apps_as_none_and_false() {
        let home = temp_home("missing");
        assert!(export_at(&home, "ghost").unwrap().is_none());
        assert!(!delete_at(&home, "ghost").unwrap());
        assert!(export_at(&home, "../escape").is_err());
        assert!(delete_at(&home, "C:\\Windows\\x").is_err());
        fs::remove_dir_all(home).ok();
    }

    #[test]
    fn deletes_only_the_selected_app_file() {
        let home = temp_home("delete");
        import_at(&home, &styled_html("Keep", "keep")).unwrap();
        import_at(&home, &styled_html("Remove", "remove")).unwrap();
        assert!(delete_at(&home, "Remove").unwrap());
        assert!(!delete_at(&home, "Remove").unwrap());
        let remaining = library_at(&home).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].name, "Keep");
        let root = existing_library_root(&home).unwrap().unwrap();
        assert!(root.is_dir());
        fs::remove_dir_all(home).ok();
    }

    #[test]
    fn rejects_app_library_root_that_is_a_file() {
        let home = temp_home("file-root");
        fs::write(home.join(".siduo"), "not a directory").unwrap();
        assert!(import_at(&home, &styled_html("Broken", "x")).is_err());
        assert!(library_at(&home).unwrap().is_empty());
        fs::remove_dir_all(home).ok();
    }

    #[test]
    fn concurrent_imports_of_the_same_name_get_distinct_names_and_are_both_complete() {
        use std::sync::{Arc, Barrier};

        let home = temp_home("concurrent");
        let barrier = Arc::new(Barrier::new(3));
        let mut handles = Vec::new();
        for index in 0..2 {
            let barrier = Arc::clone(&barrier);
            let home = home.clone();
            handles.push(std::thread::spawn(move || {
                let marker = format!("marker-{index}");
                let html = styled_html("Notes", &marker);
                barrier.wait();
                let imported = import_at(&home, &html).unwrap();
                (imported.name, marker)
            }));
        }
        barrier.wait();
        let results: Vec<(String, String)> = handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect();
        assert_ne!(results[0].0, results[1].0);
        let listed = library_at(&home).unwrap();
        assert_eq!(listed.len(), 2);
        for (name, marker) in results {
            let app = listed
                .iter()
                .find(|app| app.name == name)
                .unwrap_or_else(|| panic!("missing imported app {name}"));
            assert_eq!(app.description.as_deref(), Some(marker.as_str()));
            assert!(!app.text.contains("application/ld+json"));
        }
        let root = existing_library_root(&home).unwrap().unwrap();
        assert!(!fs::read_dir(&root)
            .unwrap()
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().ends_with(".tmp")));
        fs::remove_dir_all(home).ok();
    }

    #[test]
    fn rejects_unknown_or_future_stored_app_versions_without_rewriting_them() {
        let home = temp_home("version");
        let root = ensure_library_root(&home).unwrap();
        let future =
            br#"{"name":"Future","html":"<p>hi</p>","version":99,"futureField":{"keep":true}}"#;
        let legacy = br#"{"name":"Legacy","html":"<p>old</p>","version":0}"#;
        fs::write(root.join("future.json"), future).unwrap();
        fs::write(root.join("legacy.json"), legacy).unwrap();

        assert!(library_at(&home).unwrap().is_empty());
        assert_eq!(fs::read(root.join("future.json")).unwrap(), future);
        assert_eq!(fs::read(root.join("legacy.json")).unwrap(), legacy);
        assert!(!delete_at(&home, "Future").unwrap());
        assert_eq!(fs::read(root.join("future.json")).unwrap(), future);

        // A current-version entry still loads next to rejected future files.
        import_at(&home, &styled_html("Current", "ok")).unwrap();
        let listed = library_at(&home).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "Current");
        assert_eq!(fs::read(root.join("future.json")).unwrap(), future);
        fs::remove_dir_all(home).ok();
    }
}
