use crate::goose::BackendState;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use tauri::State;

const DAY_SECS: u64 = 86_400;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotUsage {
    pub root: String,
    pub workspaces: u32,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotPrune {
    pub removed: u32,
    pub bytes: u64,
}

fn valid_hash(name: &str) -> bool {
    name.len() == 16 && name.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn workspace_dirs(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| {
            entry
                .file_type()
                .map(|file_type| file_type.is_dir())
                .unwrap_or(false)
        })
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(valid_hash)
        })
        .collect()
}

fn dir_stats(root: &Path) -> (u64, SystemTime) {
    let mut bytes = 0;
    let mut newest = SystemTime::UNIX_EPOCH;
    let mut stack = vec![root.to_path_buf()];
    while let Some(path) = stack.pop() {
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if metadata.is_dir() {
            if let Ok(entries) = fs::read_dir(&path) {
                for entry in entries.flatten() {
                    stack.push(entry.path());
                }
            }
        } else {
            bytes += metadata.len();
            if let Ok(modified) = metadata.modified() {
                if modified > newest {
                    newest = modified;
                }
            }
        }
    }
    (bytes, newest)
}

pub fn usage_at(root: &Path) -> SnapshotUsage {
    let mut workspaces = 0;
    let mut bytes = 0;
    for dir in workspace_dirs(root) {
        workspaces += 1;
        bytes += dir_stats(&dir).0;
    }
    SnapshotUsage {
        root: root.to_string_lossy().into_owned(),
        workspaces,
        bytes,
    }
}

pub fn prune_at(root: &Path, older_than_days: u64, now: SystemTime) -> SnapshotPrune {
    let mut removed = 0;
    let mut bytes = 0;
    if older_than_days == 0 {
        return SnapshotPrune { removed, bytes };
    }
    let cutoff = now
        .checked_sub(Duration::from_secs(
            older_than_days.saturating_mul(DAY_SECS),
        ))
        .unwrap_or(SystemTime::UNIX_EPOCH);
    for dir in workspace_dirs(root) {
        let (size, newest) = dir_stats(&dir);
        if newest < cutoff && fs::remove_dir_all(&dir).is_ok() {
            removed += 1;
            bytes += size;
        }
    }
    gc_at(root);
    SnapshotPrune { removed, bytes }
}

/// Packs and prunes unreachable objects in every surviving snapshot store.
/// Checkpoints are pruned independently of git history, so without this the
/// loose objects of dropped checkpoints accumulate indefinitely.
pub fn gc_at(root: &Path) -> u32 {
    let mut collected = 0;
    for dir in workspace_dirs(root) {
        let store = dir.join("store");
        if !store.join("HEAD").exists() {
            continue;
        }
        match crate::platform::quiet_command("git")
            .arg("--git-dir")
            .arg(&store)
            .args(["gc", "--prune=now", "--quiet"])
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
        {
            Ok(output) if output.status.success() => collected += 1,
            Ok(output) => {
                let stderr = String::from_utf8_lossy(&output.stderr);
                crate::log_warn!("snapshots", "snapshot gc failed: {}", stderr.trim());
            }
            Err(error) => {
                crate::log_warn!("snapshots", "snapshot gc failed to start: {}", error);
            }
        }
    }
    collected
}

#[tauri::command]
pub async fn snapshot_usage(state: State<'_, BackendState>) -> Result<SnapshotUsage, String> {
    let home = state.home.clone();
    tauri::async_runtime::spawn_blocking(move || {
        Ok(usage_at(&crate::snapshots::snapshots_root(&home)))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn snapshot_prune(
    state: State<'_, BackendState>,
    older_than_days: u64,
) -> Result<SnapshotPrune, String> {
    let home = state.home.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _lock = crate::snapshots::lock_snapshots();
        Ok(prune_at(
            &crate::snapshots::snapshots_root(&home),
            older_than_days,
            SystemTime::now(),
        ))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_root() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "siduo-snapshot-maintenance-{}-{}",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_file(path: &Path, bytes: usize, modified: SystemTime) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![0u8; bytes]).unwrap();
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(modified).unwrap();
    }

    #[test]
    fn usage_counts_only_hash_directories() {
        let root = temp_root();
        write_file(
            &root.join("0123456789abcdef").join("store").join("object"),
            100,
            SystemTime::now(),
        );
        write_file(
            &root.join("not-a-hash").join("store").join("object"),
            50,
            SystemTime::now(),
        );

        let usage = usage_at(&root);

        assert_eq!(usage.workspaces, 1);
        assert_eq!(usage.bytes, 100);
        assert!(!usage.root.is_empty());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn prune_removes_only_old_workspaces() {
        let root = temp_root();
        let now = SystemTime::now();
        let old = root.join("aaaaaaaaaaaaaaaa");
        let fresh = root.join("bbbbbbbbbbbbbbbb");
        write_file(
            &old.join("store").join("object"),
            40,
            now - Duration::from_secs(40 * DAY_SECS),
        );
        write_file(&fresh.join("store").join("object"), 60, now);

        let result = prune_at(&root, 30, now);

        assert_eq!(result.removed, 1);
        assert_eq!(result.bytes, 40);
        assert!(!old.exists());
        assert!(fresh.exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn prune_collects_garbage_in_surviving_snapshot_stores() {
        use std::io::Write;
        use std::process::{Command, Stdio};

        let root = temp_root();
        let now = SystemTime::now();
        let fresh = root.join("dddddddddddddddd");
        let store = fresh.join("store");
        let init = Command::new("git")
            .args(["init", "--bare", "--quiet"])
            .arg(&store)
            .status()
            .unwrap();
        assert!(init.success());
        let mut child = Command::new("git")
            .arg("--git-dir")
            .arg(&store)
            .args(["hash-object", "-w", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"unreachable snapshot blob\n")
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        let hash = String::from_utf8(output.stdout).unwrap();
        let hash = hash.trim();
        let object = store.join("objects").join(&hash[..2]).join(&hash[2..]);
        assert!(object.exists());

        let result = prune_at(&root, 30, now);

        assert_eq!(result.removed, 0);
        assert!(fresh.exists());
        assert!(
            !object.exists(),
            "unreachable loose object should be collected"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn prune_with_zero_days_removes_nothing() {
        let root = temp_root();
        let now = SystemTime::now();
        write_file(
            &root.join("cccccccccccccccc").join("store").join("object"),
            10,
            now - Duration::from_secs(400 * DAY_SECS),
        );

        assert_eq!(prune_at(&root, 0, now).removed, 0);
        assert!(root.join("cccccccccccccccc").exists());

        let _ = fs::remove_dir_all(&root);
    }
}
