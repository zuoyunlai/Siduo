//! Host-owned recipe library shared across backends.
//!
//! Recipes are YAML documents (the goose recipe exchange format). The library
//! stores one YAML file per recipe under `~/.siduo/library/recipes/`. The goose
//! backend keeps its own RPC-managed storage and stays the only recipe runner;
//! the UI merges both views. No goose files are touched here.

use crate::fsutil::{ensure_dir_under, existing_dir_under, is_regular_file};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

const LIBRARY_RELATIVE_DIR: &str = ".siduo/library/recipes";
const MAX_RECIPE_BYTES: usize = 1024 * 1024;
const MAX_ID_CHARS: usize = 128;
const RECIPE_HEADER: &str = "# siduo host recipe v1";
const RECIPE_HEADER_PREFIX: &str = "# siduo host recipe v";
const RECIPE_VERSION: u32 = 1;
const LOCK_FILE_NAME: &str = ".siduo.lock";

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostRecipeEntry {
    id: String,
    recipe: Value,
    file_path: String,
    last_modified: String,
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedRecipe {
    id: String,
    message: String,
}

fn home_dir() -> Result<PathBuf, String> {
    dirs::home_dir().ok_or_else(|| "无法定位用户目录".to_string())
}

fn validate_recipe_id(id: &str) -> Result<(), String> {
    if id.trim().is_empty() {
        return Err("配方 id 不能为空".to_string());
    }
    if id.chars().count() > MAX_ID_CHARS {
        return Err("配方 id 过长".to_string());
    }
    if id.chars().any(char::is_control) {
        return Err("配方 id 包含控制字符".to_string());
    }
    if id.contains('/') || id.contains('\\') || id.contains(':') {
        return Err("配方 id 包含路径分隔符或盘符".to_string());
    }
    if id == "." || id == ".." {
        return Err("配方 id 无效".to_string());
    }
    Ok(())
}

fn slug(id: &str) -> String {
    let mut out = String::new();
    for ch in id.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    let base: String = trimmed.chars().take(64).collect();
    if base.is_empty() {
        "recipe".to_string()
    } else {
        base
    }
}

fn validate_recipe(recipe: &Value) -> Result<(), String> {
    let object = recipe
        .as_object()
        .ok_or_else(|| "配方必须是 JSON 对象".to_string())?;
    for field in ["version", "title", "description"] {
        let value = object.get(field).and_then(Value::as_str);
        if value.map(str::trim).unwrap_or("").is_empty() {
            return Err(format!("配方缺少有效的 {field}"));
        }
    }
    Ok(())
}

fn recipe_path(root: &Path, id: &str) -> PathBuf {
    root.join(format!("{}.yaml", slug(id)))
}

fn library_lock_key(root: &Path) -> PathBuf {
    root.canonicalize()
        .unwrap_or_else(|_| root.to_path_buf())
        .join(LOCK_FILE_NAME)
}

/// Validates the version header written at the top of every host recipe file.
/// A future/unknown version is reported (and never rewritten), so a newer
/// Siduo's recipe stays untouched instead of being parsed as the current one.
fn check_recipe_header(bytes: &[u8]) -> Result<(), String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "配方文件不是 UTF-8".to_string())?;
    let first_line = text.lines().next().unwrap_or("").trim_end_matches('\r');
    if first_line == RECIPE_HEADER {
        return Ok(());
    }
    if let Some(version) = first_line.strip_prefix(RECIPE_HEADER_PREFIX) {
        let version = version.trim();
        return Err(format!(
            "配方文件版本 v{version} 不受支持（当前支持 v{RECIPE_VERSION}），已拒绝读取且未改动文件"
        ));
    }
    Err(format!(
        "配方文件缺少受支持的版本头（{RECIPE_HEADER}），已拒绝读取且未改动文件"
    ))
}

fn parse_recipe_file(bytes: &[u8]) -> Result<Value, String> {
    check_recipe_header(bytes)?;
    let yaml_value: serde_yaml::Value =
        serde_yaml::from_slice(bytes).map_err(|error| format!("配方不是合法 YAML：{error}"))?;
    let recipe: Value =
        serde_json::to_value(&yaml_value).map_err(|error| format!("配方结构无法转换：{error}"))?;
    validate_recipe(&recipe)?;
    Ok(recipe)
}

fn recipe_to_yaml_text(recipe: &Value) -> Result<String, String> {
    let yaml_value: serde_yaml::Value =
        serde_json::from_value(recipe.clone()).map_err(|error| format!("配方无法转换：{error}"))?;
    serde_yaml::to_string(&yaml_value).map_err(|error| format!("配方无法序列化：{error}"))
}

/// Scans the library. The caller must hold the library lock (see `scan_library`).
fn scan_library_unlocked(root: &Path) -> Result<Vec<HostRecipeEntry>, String> {
    let mut entries = Vec::new();
    let listing = match fs::read_dir(root) {
        Ok(listing) => listing,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(entries),
        Err(error) => return Err(format!("无法读取配方库：{error}")),
    };
    for item in listing {
        let item = item.map_err(|error| format!("无法读取配方库：{error}"))?;
        let path = item.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("yaml") {
            continue;
        }
        if !is_regular_file(&path) {
            continue;
        }
        let bytes = match crate::fsutil::read_capped(&path, MAX_RECIPE_BYTES) {
            Ok(crate::fsutil::CappedRead::Loaded(bytes)) => bytes,
            _ => continue,
        };
        let Ok(recipe) = parse_recipe_file(&bytes) else {
            continue;
        };
        let Some(id) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        let last_modified = item
            .metadata()
            .ok()
            .and_then(|metadata| metadata.modified().ok())
            .map(|time| {
                time.duration_since(std::time::UNIX_EPOCH)
                    .map(|duration| duration.as_secs())
                    .unwrap_or(0)
                    .to_string()
            })
            .unwrap_or_default();
        entries.push(HostRecipeEntry {
            id: id.to_string(),
            recipe,
            file_path: path.to_string_lossy().into_owned(),
            last_modified,
        });
    }
    entries.sort_by(|left, right| left.id.cmp(&right.id));
    Ok(entries)
}

fn scan_library(root: &Path) -> Result<Vec<HostRecipeEntry>, String> {
    crate::persist::with_path_lock(&library_lock_key(root), || scan_library_unlocked(root))
}

fn save_at(root: &Path, recipe: Value, id: Option<String>) -> Result<SavedRecipe, String> {
    validate_recipe(&recipe)?;
    if serde_json::to_vec(&recipe)
        .map(|bytes| bytes.len() > MAX_RECIPE_BYTES)
        .unwrap_or(true)
    {
        return Err("配方超过 1 MB 上限".to_string());
    }
    crate::persist::with_path_lock(&library_lock_key(root), || {
        let resolved_id = match id.as_deref() {
            Some(explicit) => {
                validate_recipe_id(explicit)?;
                let path = recipe_path(root, explicit);
                if !path.exists() {
                    return Err(format!("配方 “{explicit}” 不存在，无法更新"));
                }
                if !is_regular_file(&path) {
                    return Err(format!("配方 “{explicit}” 不是配方库内的普通文件，未覆盖"));
                }
                // Refuse to overwrite a file written by a newer/unknown recipe
                // format instead of silently downgrading it to v1.
                let bytes = match crate::fsutil::read_capped(&path, MAX_RECIPE_BYTES) {
                    Ok(crate::fsutil::CappedRead::Loaded(bytes)) => bytes,
                    Ok(crate::fsutil::CappedRead::TooLarge) => {
                        return Err("配方文件超过 1 MB 上限".to_string())
                    }
                    _ => return Err(format!("配方 “{explicit}” 无法读取，未覆盖")),
                };
                check_recipe_header(&bytes)
                    .map_err(|error| format!("配方 “{explicit}” {error}"))?;
                explicit.to_string()
            }
            None => {
                let existing: Vec<String> = scan_library_unlocked(root)?
                    .into_iter()
                    .map(|entry| entry.id)
                    .collect();
                let base = slug(
                    recipe
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("recipe"),
                );
                let mut candidate = base.clone();
                let mut counter = 1u32;
                while existing.iter().any(|existing_id| existing_id == &candidate) {
                    counter += 1;
                    candidate = format!("{base}-{counter}");
                }
                validate_recipe_id(&candidate)?;
                candidate
            }
        };
        let mut body = String::from(RECIPE_HEADER);
        body.push('\n');
        body.push_str(&recipe_to_yaml_text(&recipe)?);
        if body.len() > MAX_RECIPE_BYTES {
            return Err("配方超过 1 MB 上限".to_string());
        }
        crate::fsutil::atomic_write(&recipe_path(root, &resolved_id), body.as_bytes())
            .map_err(|error| format!("无法保存配方：{error}"))?;
        Ok(SavedRecipe {
            message: format!("配方 “{resolved_id}” 已保存"),
            id: resolved_id,
        })
    })
}

fn delete_at(root: &Path, id: &str) -> Result<bool, String> {
    validate_recipe_id(id)?;
    crate::persist::with_path_lock(&library_lock_key(root), || {
        let path = recipe_path(root, id);
        if !is_regular_file(&path) {
            return Ok(false);
        }
        let canonical_root = root.canonicalize().map_err(|error| error.to_string())?;
        let canonical_parent = path
            .parent()
            .ok_or_else(|| "配方文件路径无效".to_string())?
            .canonicalize()
            .map_err(|error| error.to_string())?;
        if canonical_parent != canonical_root {
            return Err("配方文件不在配方库根目录内".to_string());
        }
        fs::remove_file(&path).map_err(|error| format!("无法删除配方：{error}"))?;
        Ok(true)
    })
}

#[tauri::command]
pub fn host_recipe_list() -> Result<Vec<HostRecipeEntry>, String> {
    let home = home_dir()?;
    let Some(root) = existing_dir_under(&home, LIBRARY_RELATIVE_DIR, "配方库")? else {
        return Ok(Vec::new());
    };
    scan_library(&root)
}

#[tauri::command]
pub fn host_recipe_save(recipe: Value, id: Option<String>) -> Result<SavedRecipe, String> {
    let home = home_dir()?;
    let root = ensure_dir_under(&home, LIBRARY_RELATIVE_DIR, "配方库")?;
    save_at(&root, recipe, id)
}

#[tauri::command]
pub fn host_recipe_delete(id: String) -> Result<bool, String> {
    validate_recipe_id(&id)?;
    let home = home_dir()?;
    let Some(root) = existing_dir_under(&home, LIBRARY_RELATIVE_DIR, "配方库")? else {
        return Ok(false);
    };
    delete_at(&root, &id)
}

#[tauri::command]
pub fn host_recipe_to_yaml(recipe: Value) -> Result<String, String> {
    validate_recipe(&recipe)?;
    recipe_to_yaml_text(&recipe)
}

#[tauri::command]
pub fn host_recipe_parse(content: String) -> Result<Value, String> {
    if content.len() > MAX_RECIPE_BYTES {
        return Err("配方超过 1 MB 上限".to_string());
    }
    let yaml_value: serde_yaml::Value =
        serde_yaml::from_str(&content).map_err(|error| format!("配方不是合法 YAML：{error}"))?;
    let recipe: Value =
        serde_json::to_value(&yaml_value).map_err(|error| format!("配方结构无法转换：{error}"))?;
    validate_recipe(&recipe)?;
    Ok(recipe)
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
            "siduo-host-recipes-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap_or_else(|error| panic!("create failed: {error}"));
        root
    }

    fn recipe(title: &str) -> Value {
        serde_json::json!({
            "version": "1.0.0",
            "title": title,
            "description": "演示配方",
            "instructions": "检查代码",
            "parameters": [
                {"key": "path", "input_type": "string", "requirement": "required", "description": "文件路径"}
            ],
        })
    }

    fn save(home: &Path, title: &str, id: Option<String>) -> SavedRecipe {
        let root = ensure_dir_under(home, LIBRARY_RELATIVE_DIR, "配方库").unwrap();
        save_at(&root, recipe(title), id).unwrap()
    }

    fn library_root(home: &Path) -> PathBuf {
        existing_dir_under(home, LIBRARY_RELATIVE_DIR, "配方库")
            .unwrap()
            .unwrap()
    }

    #[test]
    fn saves_lists_and_roundtrips_yaml() {
        let home = temp_home("roundtrip");
        let saved = save(&home, "Code Review", None);
        assert_eq!(saved.id, "code-review");
        let listed = scan_library(&library_root(&home)).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "code-review");
        assert_eq!(
            listed[0].recipe.get("title").and_then(Value::as_str),
            Some("Code Review")
        );
        assert!(listed[0].file_path.ends_with("code-review.yaml"));

        let yaml = host_recipe_to_yaml(listed[0].recipe.clone()).unwrap();
        let parsed = host_recipe_parse(yaml).unwrap();
        assert_eq!(parsed, listed[0].recipe);
        fs::remove_dir_all(home).ok();
    }

    #[test]
    fn updates_existing_id_and_rejects_missing_recipe() {
        let home = temp_home("update");
        let first = save(&home, "Review", None);
        let root = library_root(&home);
        let updated = save_at(&root, recipe("Review v2"), Some(first.id.clone())).unwrap();
        assert_eq!(updated.id, first.id);
        assert_eq!(scan_library(&root).unwrap().len(), 1);
        assert_eq!(
            scan_library(&root).unwrap()[0]
                .recipe
                .get("title")
                .and_then(Value::as_str),
            Some("Review v2")
        );
        assert!(save_at(&root, recipe("Ghost"), Some("ghost".into())).is_err());
        fs::remove_dir_all(home).ok();
    }

    #[test]
    fn rejects_invalid_recipes_and_yaml() {
        let home = temp_home("invalid");
        let root = ensure_dir_under(&home, LIBRARY_RELATIVE_DIR, "配方库").unwrap();
        let mut broken = recipe("Broken");
        broken.as_object_mut().unwrap().remove("title");
        assert!(save_at(&root, broken, None).is_err());
        assert!(save_at(&root, Value::Null, None).is_err());
        assert!(host_recipe_parse("not: [valid".to_string()).is_err());
        assert!(host_recipe_parse("description: missing version and title".to_string()).is_err());
        assert!(scan_library(&root).unwrap().is_empty());
        fs::remove_dir_all(home).ok();
    }

    #[test]
    fn deletes_only_library_files() {
        let home = temp_home("delete");
        let first = save(&home, "Keep", None);
        let second = save(&home, "Remove", None);
        let root = library_root(&home);
        assert!(delete_at(&root, &second.id).unwrap());
        assert!(!delete_at(&root, &second.id).unwrap());
        let remaining = scan_library(&root).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, first.id);
        assert!(delete_at(&root, "../escape").is_err());
        assert!(delete_at(&root, "a/b").is_err());
        assert!(delete_at(&root, "").is_err());
        fs::remove_dir_all(home).ok();
    }

    #[test]
    fn generates_unique_slugs_for_duplicate_titles() {
        let home = temp_home("dup");
        let first = save(&home, "Same", None);
        let second = save(&home, "Same", None);
        assert_eq!(first.id, "same");
        assert_eq!(second.id, "same-2");
        assert_eq!(scan_library(&library_root(&home)).unwrap().len(), 2);
        fs::remove_dir_all(home).ok();
    }

    #[test]
    fn concurrent_saves_of_the_same_title_get_distinct_ids_and_are_both_readable() {
        use std::sync::{Arc, Barrier};

        let home = temp_home("concurrent");
        let root = ensure_dir_under(&home, LIBRARY_RELATIVE_DIR, "配方库").unwrap();
        let barrier = Arc::new(Barrier::new(3));
        let mut handles = Vec::new();
        for index in 0..2 {
            let barrier = Arc::clone(&barrier);
            let root = root.clone();
            handles.push(std::thread::spawn(move || {
                barrier.wait();
                let mut value = recipe("Same");
                value["instructions"] = Value::String(format!("并发指令 {index}"));
                save_at(&root, value, None).unwrap()
            }));
        }
        barrier.wait();
        let saved: Vec<SavedRecipe> = handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect();
        assert_ne!(saved[0].id, saved[1].id);
        let listed = scan_library(&root).unwrap();
        assert_eq!(listed.len(), 2);
        for entry in &saved {
            let found = listed
                .iter()
                .find(|candidate| candidate.id == entry.id)
                .unwrap_or_else(|| panic!("missing saved recipe {}", entry.id));
            assert_eq!(
                found.recipe.get("title").and_then(Value::as_str),
                Some("Same")
            );
            assert!(found.recipe.get("instructions").is_some());
        }
        assert!(!fs::read_dir(&root)
            .unwrap()
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().ends_with(".tmp")));
        fs::remove_dir_all(home).ok();
    }

    #[test]
    fn rejects_unknown_or_future_recipe_versions_without_rewriting_them() {
        let home = temp_home("version");
        let root = ensure_dir_under(&home, LIBRARY_RELATIVE_DIR, "配方库").unwrap();
        let future = b"# siduo host recipe v99\nversion: \"99.0.0\"\ntitle: Future\ndescription: future\nfutureField: keep-me\n";
        fs::write(root.join("future.yaml"), future).unwrap();
        let legacy = b"version: \"1.0.0\"\ntitle: Legacy\ndescription: no header\n";
        fs::write(root.join("legacy.yaml"), legacy).unwrap();

        assert!(scan_library(&root).unwrap().is_empty());
        assert_eq!(fs::read(root.join("future.yaml")).unwrap(), future);
        assert_eq!(fs::read(root.join("legacy.yaml")).unwrap(), legacy);

        let error = save_at(&root, recipe("Future"), Some("future".into())).unwrap_err();
        assert!(error.contains("版本"), "{error}");
        assert_eq!(fs::read(root.join("future.yaml")).unwrap(), future);

        let error = save_at(&root, recipe("Legacy"), Some("legacy".into())).unwrap_err();
        assert!(error.contains("版本头"), "{error}");
        assert_eq!(fs::read(root.join("legacy.yaml")).unwrap(), legacy);
        fs::remove_dir_all(home).ok();
    }

    #[test]
    fn rejects_recipes_that_exceed_the_size_cap() {
        let home = temp_home("size");
        let root = ensure_dir_under(&home, LIBRARY_RELATIVE_DIR, "配方库").unwrap();
        let mut big = recipe("Big");
        big["instructions"] = Value::String("x".repeat(MAX_RECIPE_BYTES));
        let error = save_at(&root, big, None).unwrap_err();
        assert!(error.contains("1 MB"), "{error}");
        assert!(!root.join("big.yaml").exists());
        fs::remove_dir_all(home).ok();
    }
}
