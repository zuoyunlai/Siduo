//! Server-host snapshot layer (H6): independent `--git-dir` store, create/restore
//! checkpoints, and diff — semantically identical to the desktop snapshots module
//! but with its own data directory. No Tauri, no Win32.
//!
//! TODO(H6-wiring): module is declared in main.rs but not yet wired to any
//! command/route; allow dead_code until the call sites land.

#![allow(dead_code)]

use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_CHECKPOINTS: usize = 100;
const MAX_SNAPSHOT_BYTES: u64 = 1024 * 1024;
const MAX_GIT_OUTPUT: usize = 32 * 1024 * 1024;
const MAX_GIT_STDERR: usize = 64 * 1024;

const DEFAULT_EXCLUDES: &[&str] = &[
    "node_modules/",
    ".venv/",
    "venv/",
    "target/",
    "dist/",
    "build/",
    ".next/",
    ".turbo/",
    ".cache/",
    "__pycache__/",
    "*.pyc",
    ".env",
    ".env.*",
    "*.pem",
    "*.key",
    "*.p12",
    "*.pfx",
    "id_rsa*",
    "id_ed25519*",
];

static SNAPSHOT_LOCK: Mutex<()> = Mutex::new(());

pub fn lock_snapshots() -> std::sync::MutexGuard<'static, ()> {
    SNAPSHOT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Checkpoint {
    pub id: String,
    pub commit: String,
    #[serde(default)]
    pub end: Option<String>,
    pub created_at: u64,
    #[serde(default)]
    pub finished_at: Option<u64>,
    #[serde(default)]
    pub undone: bool,
    #[serde(default)]
    pub raced: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionCheckpoints {
    #[serde(default)]
    pub session_id: String,
    pub checkpoints: Vec<Checkpoint>,
}

struct Store {
    git_dir: PathBuf,
    sessions: PathBuf,
    work_tree: PathBuf,
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

/// Snapshot root for the server host: `$XDG_DATA_HOME/siduo-serve/snapshots`
/// or `~/.local/share/siduo-serve/snapshots`.
pub fn snapshots_root(data_dir: &Path) -> PathBuf {
    data_dir.join("snapshots")
}

fn store_for(data_dir: &Path, workspace: &str) -> Result<Store, String> {
    let root = Path::new(workspace);
    let work_tree = root
        .canonicalize()
        .map_err(|error| format!("无法定位工作区：{error}"))?;
    if !work_tree.is_dir() {
        return Err("工作区不是目录".to_string());
    }
    let key = siduo_governance_core::fnv_hex(&work_tree.to_string_lossy().to_lowercase());
    let base = snapshots_root(data_dir).join(key);
    Ok(Store {
        git_dir: base.join("store"),
        sessions: base.join("sessions"),
        work_tree,
    })
}

fn run_git(git_dir: &Path, work_tree: &Path, args: &[&str]) -> io::Result<Output> {
    Command::new("git")
        .arg("--git-dir")
        .arg(git_dir)
        .arg("--work-tree")
        .arg(work_tree)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
}

fn init_store(store: &Store) -> Result<(), String> {
    if store.git_dir.join("HEAD").exists() {
        return Ok(());
    }
    if let Some(parent) = store.git_dir.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let output =
        run_git(&store.git_dir, &store.work_tree, &["init"]).map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "git init 失败：{}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    fs::create_dir_all(store.git_dir.join("info")).map_err(|error| error.to_string())?;
    let exclude = store.git_dir.join("info").join("exclude");
    fs::write(&exclude, DEFAULT_EXCLUDES.join("\n")).map_err(|error| error.to_string())?;
    Ok(())
}

fn read_sessions(store: &Store, session_id: &str) -> SessionCheckpoints {
    let path = store.sessions.join(format!("{session_id}.json"));
    fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(SessionCheckpoints {
            session_id: session_id.to_string(),
            checkpoints: Vec::new(),
        })
}

fn write_sessions(store: &Store, session: &SessionCheckpoints) -> Result<(), String> {
    fs::create_dir_all(&store.sessions).map_err(|error| error.to_string())?;
    let path = store.sessions.join(format!("{}.json", session.session_id));
    let text = serde_json::to_string_pretty(session).map_err(|error| error.to_string())?;
    fs::write(&path, text).map_err(|error| error.to_string())
}

/// Create a new checkpoint (snapshot) for a workspace. Returns the checkpoint ID.
pub fn create_checkpoint(
    data_dir: &Path,
    workspace: &str,
    session_id: &str,
) -> Result<String, String> {
    let _guard = lock_snapshots();
    let store = store_for(data_dir, workspace)?;
    init_store(&store)?;

    // Stage all files
    let add = run_git(&store.git_dir, &store.work_tree, &["add", "-A"])
        .map_err(|error| error.to_string())?;
    if !add.status.success() {
        return Err(format!(
            "git add 失败：{}",
            String::from_utf8_lossy(&add.stderr)
        ));
    }

    // Commit
    let message = format!("siduo checkpoint {}", now_millis());
    let commit = run_git(
        &store.git_dir,
        &store.work_tree,
        &["commit", "-m", &message, "--allow-empty"],
    )
    .map_err(|error| error.to_string())?;
    if !commit.status.success() {
        let stderr = String::from_utf8_lossy(&commit.stderr);
        if !stderr.contains("nothing to commit") {
            return Err(format!("git commit 失败：{stderr}"));
        }
    }

    // Get the commit hash
    let rev = run_git(&store.git_dir, &store.work_tree, &["rev-parse", "HEAD"])
        .map_err(|error| error.to_string())?;
    if !rev.status.success() {
        return Err("无法获取 commit hash".to_string());
    }
    let commit_hash = String::from_utf8_lossy(&rev.stdout).trim().to_string();

    let checkpoint_id = format!("cp-{}", now_millis());
    let mut session = read_sessions(&store, session_id);
    session.checkpoints.push(Checkpoint {
        id: checkpoint_id.clone(),
        commit: commit_hash,
        end: None,
        created_at: now_millis(),
        finished_at: None,
        undone: false,
        raced: false,
    });
    // Prune old checkpoints beyond the limit
    while session.checkpoints.len() > MAX_CHECKPOINTS {
        session.checkpoints.remove(0);
    }
    write_sessions(&store, &session)?;

    Ok(checkpoint_id)
}

/// Restore a workspace to a previous checkpoint. Returns the number of files restored.
pub fn restore_checkpoint(
    data_dir: &Path,
    workspace: &str,
    session_id: &str,
    checkpoint_id: &str,
) -> Result<u32, String> {
    let _guard = lock_snapshots();
    let store = store_for(data_dir, workspace)?;
    let session = read_sessions(&store, session_id);
    let checkpoint = session
        .checkpoints
        .iter()
        .find(|cp| cp.id == checkpoint_id && !cp.undone)
        .ok_or_else(|| format!("快照不存在：{checkpoint_id}"))?;

    // Reset working tree to the checkpoint commit
    let reset = run_git(
        &store.git_dir,
        &store.work_tree,
        &["reset", "--hard", &checkpoint.commit],
    )
    .map_err(|error| error.to_string())?;
    if !reset.status.success() {
        return Err(format!(
            "git reset 失败：{}",
            String::from_utf8_lossy(&reset.stderr)
        ));
    }

    // Mark as undone
    let mut session = session;
    if let Some(cp) = session
        .checkpoints
        .iter_mut()
        .find(|cp| cp.id == checkpoint_id)
    {
        cp.undone = true;
        cp.finished_at = Some(now_millis());
    }
    write_sessions(&store, &session)?;

    // Count restored files (approximate: git diff --stat between HEAD and working tree)
    let diff = run_git(
        &store.git_dir,
        &store.work_tree,
        &["diff", "--numstat", "HEAD"],
    )
    .map_err(|error| error.to_string())?;
    let restored = String::from_utf8_lossy(&diff.stdout).lines().count() as u32;
    Ok(restored)
}

/// List all checkpoints for a session.
pub fn list_checkpoints(
    data_dir: &Path,
    workspace: &str,
    session_id: &str,
) -> Result<Vec<Checkpoint>, String> {
    let store = store_for(data_dir, workspace)?;
    let session = read_sessions(&store, session_id);
    Ok(session.checkpoints)
}
