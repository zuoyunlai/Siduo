use std::fs;
use std::path::{Path, PathBuf};

const FILE_NAME: &str = "recipe-sources.json";
const MAX_BYTES: usize = 1024 * 1024;

fn sources_path(root: &Path) -> PathBuf {
    root.join(FILE_NAME)
}

fn read_at(root: &Path) -> Result<String, String> {
    let path = sources_path(root);
    crate::persist::with_path_lock(&path, || {
        let bytes = match crate::fsutil::read_capped(&path, MAX_BYTES) {
            Ok(crate::fsutil::CappedRead::Missing) => return Ok("{}".to_string()),
            Ok(crate::fsutil::CappedRead::TooLarge) => {
                return Err("配方来源记录超过 1 MB".to_string())
            }
            Ok(crate::fsutil::CappedRead::Loaded(bytes)) => bytes,
            Err(error) => return Err(format!("无法读取配方来源记录：{error}")),
        };
        let text = String::from_utf8(bytes).map_err(|_| "配方来源记录不是 UTF-8".to_string())?;
        parse_object(&text)?;
        Ok(text)
    })
}

fn write_at(root: &Path, content: &str) -> Result<(), String> {
    if content.len() > MAX_BYTES {
        return Err("配方来源记录超过 1 MB".to_string());
    }
    parse_object(content)?;
    let path = sources_path(root);
    crate::persist::with_path_lock(&path, || {
        fs::create_dir_all(root).map_err(|error| format!("无法创建数据目录：{error}"))?;
        crate::fsutil::atomic_write(&path, content.as_bytes())
            .map_err(|error| format!("无法写入配方来源记录：{error}"))
    })
}

fn parse_object(content: &str) -> Result<serde_json::Value, String> {
    let value: serde_json::Value = serde_json::from_str(content)
        .map_err(|error| format!("配方来源记录不是合法 JSON：{error}"))?;
    if !value.is_object() {
        return Err("配方来源记录必须是对象".to_string());
    }
    Ok(value)
}

#[tauri::command]
pub fn read_recipe_sources() -> Result<String, String> {
    read_at(&crate::data_root()?)
}

#[tauri::command]
pub fn write_recipe_sources(content: String) -> Result<(), String> {
    write_at(&crate::data_root()?, &content)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "siduo-recipe-sources-{}-{}-{name}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn returns_empty_object_when_missing() {
        let root = temp_root("missing");
        assert_eq!(read_at(&root).unwrap(), "{}");
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn writes_and_reads_an_object() {
        let root = temp_root("roundtrip");
        write_at(&root, r#"{"review":{"source":"deeplink"}}"#).unwrap();
        assert_eq!(
            read_at(&root).unwrap(),
            r#"{"review":{"source":"deeplink"}}"#
        );
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn rejects_non_object_and_oversized_content() {
        let root = temp_root("invalid");
        assert!(write_at(&root, "[]").is_err());
        assert!(write_at(&root, &"x".repeat(MAX_BYTES + 1)).is_err());
        fs::write(sources_path(&root), vec![b' '; MAX_BYTES + 1]).unwrap();
        assert!(read_at(&root).is_err());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn concurrent_writes_and_reads_never_observe_partial_content() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, Barrier};

        let root = temp_root("concurrent");
        let first = format!(r#"{{"writer":"a","pad":"{}"}}"#, "a".repeat(64 * 1024));
        let second = format!(r#"{{"writer":"b","pad":"{}"}}"#, "b".repeat(64 * 1024));
        write_at(&root, &first).unwrap();

        let barrier = Arc::new(Barrier::new(5));
        let done = Arc::new(AtomicBool::new(false));
        let mut handles = Vec::new();
        for payload in [first.clone(), second.clone()] {
            let barrier = Arc::clone(&barrier);
            let root = root.clone();
            handles.push(std::thread::spawn(move || {
                barrier.wait();
                for _ in 0..30 {
                    write_at(&root, &payload).unwrap();
                }
            }));
        }
        for _ in 0..2 {
            let barrier = Arc::clone(&barrier);
            let done = Arc::clone(&done);
            let root = root.clone();
            let first = first.clone();
            let second = second.clone();
            handles.push(std::thread::spawn(move || {
                barrier.wait();
                while !done.load(Ordering::SeqCst) {
                    let text = read_at(&root).unwrap();
                    assert!(
                        text == first || text == second,
                        "read a torn or invalid recipe source store ({} bytes)",
                        text.len()
                    );
                }
            }));
        }
        barrier.wait();
        // Wait for the two writers, then stop the readers.
        for handle in handles.drain(..2) {
            handle.join().unwrap();
        }
        done.store(true, Ordering::SeqCst);
        for handle in handles {
            handle.join().unwrap();
        }
        let final_text = read_at(&root).unwrap();
        assert!(final_text == first || final_text == second);
        assert!(!fs::read_dir(&root)
            .unwrap()
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().ends_with(".tmp")));
        fs::remove_dir_all(root).ok();
    }
}
