//! Host-owned recipe library shared across backends.
//!
//! Recipes are YAML documents (the goose recipe exchange format). The library
//! stores one YAML file per recipe under `~/.siduo/library/recipes/`. The goose
//! backend keeps its own RPC-managed storage and stays the only recipe runner;
//! the UI merges both views. No goose files are touched here.

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

const LIBRARY_RELATIVE_DIR: &str = ".siduo/library/recipes";
const MAX_RECIPE_BYTES: usize = 1024 * 1024;
const MAX_ID_CHARS: usize = 128;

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

#[cfg(windows)]
fn is_reparse_metadata(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    metadata.file_type().is_symlink()
        || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_reparse_metadata(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

fn is_link_like(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|metadata| is_reparse_metadata(&metadata))
        .unwrap_or(false)
}

fn is_regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|metadata| metadata.is_file() && !is_reparse_metadata(&metadata))
        .unwrap_or(false)
}

fn home_dir() -> Result<PathBuf, String> {
    dirs::home_dir().ok_or_else(|| "无法定位用户目录".to_string())
}

fn ensure_dir_under(base: &Path, relative: &str) -> Result<PathBuf, String> {
    let canonical_base = base
        .canonicalize()
        .map_err(|error| format!("无法定位配方库根目录：{error}"))?;
    let mut current = canonical_base.clone();
    for part in relative.split('/') {
        if part.is_empty() {
            continue;
        }
        let next = current.join(part);
        if next.exists() {
            if is_link_like(&next) {
                return Err("配方库目录位于符号链接或 junction 内，拒绝访问".to_string());
            }
            if !next.is_dir() {
                return Err("配方库路径不是文件夹".to_string());
            }
        } else {
            fs::create_dir(&next).map_err(|error| format!("无法创建配方库目录：{error}"))?;
        }
        current = next.canonicalize().map_err(|error| error.to_string())?;
        if !current.starts_with(&canonical_base) {
            return Err("配方库目录逃出了允许的根目录".to_string());
        }
    }
    Ok(current)
}

fn existing_dir_under(base: &Path, relative: &str) -> Result<Option<PathBuf>, String> {
    let mut current = base.to_path_buf();
    for part in relative.split('/') {
        if part.is_empty() {
            continue;
        }
        current = current.join(part);
        if !current.exists() {
            return Ok(None);
        }
        if is_link_like(&current) {
            return Err("配方库目录位于符号链接或 junction 内，拒绝访问".to_string());
        }
        if !current.is_dir() {
            return Ok(None);
        }
    }
    let canonical_base = base.canonicalize().map_err(|error| error.to_string())?;
    let canonical = current.canonicalize().map_err(|error| error.to_string())?;
    if !canonical.starts_with(&canonical_base) {
        return Err("配方库目录逃出了允许的根目录".to_string());
    }
    Ok(Some(canonical))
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

fn recipe_to_yaml_text(recipe: &Value) -> Result<String, String> {
    let yaml_value: serde_yaml::Value =
        serde_json::from_value(recipe.clone()).map_err(|error| format!("配方无法转换：{error}"))?;
    serde_yaml::to_string(&yaml_value).map_err(|error| format!("配方无法序列化：{error}"))
}

fn scan_library(root: &Path) -> Result<Vec<HostRecipeEntry>, String> {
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
        let Ok(yaml_value) = serde_yaml::from_slice::<serde_yaml::Value>(&bytes) else {
            continue;
        };
        let Ok(recipe) = serde_json::to_value(&yaml_value) else {
            continue;
        };
        if validate_recipe(&recipe).is_err() {
            continue;
        }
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

fn save_at(root: &Path, recipe: Value, id: Option<String>) -> Result<SavedRecipe, String> {
    validate_recipe(&recipe)?;
    if serde_json::to_vec(&recipe)
        .map(|bytes| bytes.len() > MAX_RECIPE_BYTES)
        .unwrap_or(true)
    {
        return Err("配方超过 1 MB 上限".to_string());
    }
    let resolved_id = match id.as_deref() {
        Some(explicit) => {
            validate_recipe_id(explicit)?;
            if !recipe_path(root, explicit).exists() {
                return Err(format!("配方 “{explicit}” 不存在，无法更新"));
            }
            explicit.to_string()
        }
        None => {
            let existing: Vec<String> = scan_library(root)?.into_iter().map(|e| e.id).collect();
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
    let mut body = String::from("# siduo host recipe v1\n");
    body.push_str(&recipe_to_yaml_text(&recipe)?);
    crate::fsutil::atomic_write(&recipe_path(root, &resolved_id), body.as_bytes())
        .map_err(|error| format!("无法保存配方：{error}"))?;
    Ok(SavedRecipe {
        message: format!("配方 “{resolved_id}” 已保存"),
        id: resolved_id,
    })
}

fn delete_at(root: &Path, id: &str) -> Result<bool, String> {
    validate_recipe_id(id)?;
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
}

#[tauri::command]
pub fn host_recipe_list() -> Result<Vec<HostRecipeEntry>, String> {
    let home = home_dir()?;
    let Some(root) = existing_dir_under(&home, LIBRARY_RELATIVE_DIR)? else {
        return Ok(Vec::new());
    };
    scan_library(&root)
}

#[tauri::command]
pub fn host_recipe_save(recipe: Value, id: Option<String>) -> Result<SavedRecipe, String> {
    let home = home_dir()?;
    let root = ensure_dir_under(&home, LIBRARY_RELATIVE_DIR)?;
    save_at(&root, recipe, id)
}

#[tauri::command]
pub fn host_recipe_delete(id: String) -> Result<bool, String> {
    validate_recipe_id(&id)?;
    let home = home_dir()?;
    let Some(root) = existing_dir_under(&home, LIBRARY_RELATIVE_DIR)? else {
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
        let root = ensure_dir_under(home, LIBRARY_RELATIVE_DIR).unwrap();
        save_at(&root, recipe(title), id).unwrap()
    }

    fn library_root(home: &Path) -> PathBuf {
        existing_dir_under(home, LIBRARY_RELATIVE_DIR)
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
        let root = ensure_dir_under(&home, LIBRARY_RELATIVE_DIR).unwrap();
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
}
