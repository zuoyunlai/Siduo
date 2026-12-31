//! Process-layer policy (tool-governance-gateway FR-010 / AC-010).
//!
//! The job object itself lives in `platform` (one factory for external stdio
//! backends, the bundled sidecar and ConPTY); this module only decides *which*
//! limits apply and whether children start under a restricted token.
//! `<data root>/governance.json` may carry
//!
//! ```json
//! { "process": { "restrictedToken": false,
//!                "job": { "activeProcesses": 128, "processMemoryMb": 4096,
//!                         "sidecarProcessMemoryMb": null } } }
//! ```
//!
//! Defaults: 128 active processes, 4 GiB per process, and **no** memory cap for
//! the bundled sidecar (FR-010). A missing, oversized or unparsable file means
//! "defaults", never "no limits": the job still carries `KILL_ON_JOB_CLOSE` and
//! the default caps. The restricted token is an advanced switch that defaults to
//! off; when it is on, every spawn path must use it and a failure to build the
//! token is a hard error, not a silent full-privilege fallback.

use crate::platform::{JobLimits, SpawnSpec, StdioMode};
use serde::Serialize;
use serde_json::{json, Value};
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub(crate) const CONFIG_FILE: &str = crate::governance::config::CONFIG_FILE;
const MAX_CONFIG_BYTES: u64 = 16 * 1024;

const DEFAULT_ACTIVE_PROCESSES: u32 = 128;
const DEFAULT_PROCESS_MEMORY_MB: u64 = 4096;
const MIN_ACTIVE_PROCESSES: u32 = 8;
const MAX_ACTIVE_PROCESSES: u32 = 4096;
const MIN_PROCESS_MEMORY_MB: u64 = 128;
const MAX_PROCESS_MEMORY_MB: u64 = 65_536;

const SMOKE_TIMEOUT: Duration = Duration::from_secs(15);
const NO_WINDOW: u32 = 0x0800_0000;

static JOB_FAILURES: AtomicU64 = AtomicU64::new(0);
static LAST_SMOKE: Mutex<Vec<SmokeRow>> = Mutex::new(Vec::new());
/// Transports whose child was successfully attached to a job object in this
/// process run. The report's `process` column needs a positive fact, and one
/// audit line per spawn would drown the decision stream, so this stays in
/// memory and is deduplicated per transport.
static ATTACHED: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

/// Which spawn path is asking. The bundled sidecar keeps no memory cap by
/// default (FR-010: a cap there would kill a healthy goose).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum JobKind {
    Sidecar,
    Stdio,
    Terminal,
}

impl JobKind {
    fn transport(self) -> &'static str {
        match self {
            Self::Sidecar => "sidecar",
            Self::Stdio => "stdio",
            Self::Terminal => "terminal",
        }
    }

    fn rule_id(self) -> &'static str {
        match self {
            Self::Sidecar => "process.job.sidecar",
            Self::Stdio => "process.job.stdio",
            Self::Terminal => "process.job.terminal",
        }
    }
}

/// One smoke result. `detail` holds an exit code or an OS error code only —
/// never command text, paths or output.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SmokeRow {
    pub(crate) name: String,
    pub(crate) ok: bool,
    pub(crate) detail: String,
}

/// What the diagnostics page and the report show about the process layer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProcessState {
    pub(crate) restricted_token: bool,
    pub(crate) active_processes: u32,
    pub(crate) process_memory_mb: u64,
    pub(crate) sidecar_memory_mb: Option<u64>,
    pub(crate) job_failures: u64,
    pub(crate) last_smoke: Vec<SmokeRow>,
}

fn read_config(root: &Path) -> Option<Value> {
    let path = root.join(CONFIG_FILE);
    let metadata = std::fs::metadata(&path).ok()?;
    if metadata.len() > MAX_CONFIG_BYTES {
        crate::log_warn!(
            "governance",
            "governance.json is too large; process defaults"
        );
        return None;
    }
    let text = std::fs::read_to_string(&path).ok()?;
    serde_json::from_str::<Value>(&text).ok()
}

fn bounded(value: Option<u64>, min: u64, max: u64, default: u64) -> u64 {
    value.map_or(default, |value| value.clamp(min, max))
}

/// The caps every child of `kind` gets. `KILL_ON_JOB_CLOSE` is added by
/// `platform::job_for`, not here.
pub(crate) fn job_limits_at(root: Option<&Path>, kind: JobKind) -> JobLimits {
    let config = root.and_then(read_config).unwrap_or(Value::Null);
    let active = bounded(
        config
            .pointer("/process/job/activeProcesses")
            .and_then(Value::as_u64),
        MIN_ACTIVE_PROCESSES as u64,
        MAX_ACTIVE_PROCESSES as u64,
        DEFAULT_ACTIVE_PROCESSES as u64,
    ) as u32;
    let memory_mb = match kind {
        JobKind::Sidecar => config
            .pointer("/process/job/sidecarProcessMemoryMb")
            .and_then(Value::as_u64)
            .map(|value| {
                bounded(
                    Some(value),
                    MIN_PROCESS_MEMORY_MB,
                    MAX_PROCESS_MEMORY_MB,
                    DEFAULT_PROCESS_MEMORY_MB,
                )
            }),
        _ => Some(bounded(
            config
                .pointer("/process/job/processMemoryMb")
                .and_then(Value::as_u64),
            MIN_PROCESS_MEMORY_MB,
            MAX_PROCESS_MEMORY_MB,
            DEFAULT_PROCESS_MEMORY_MB,
        )),
    };
    JobLimits {
        active_processes: Some(active),
        process_memory_bytes: memory_mb.map(|mb| mb * 1024 * 1024),
    }
}

pub(crate) fn job_limits(kind: JobKind) -> JobLimits {
    let root = crate::data_root().ok();
    job_limits_at(root.as_deref(), kind)
}

pub(crate) fn restricted_token_at(root: Option<&Path>) -> bool {
    root.and_then(read_config)
        .and_then(|config| {
            config
                .pointer("/process/restrictedToken")
                .and_then(Value::as_bool)
        })
        .unwrap_or(false)
}

/// FR-010: the advanced switch, default off. Read at every spawn so a change
/// applies to newly started children without a restart.
pub(crate) fn restricted_token_enabled() -> bool {
    let root = crate::data_root().ok();
    restricted_token_at(root.as_deref())
}

/// One child could not be put in a job object: log it, count it for the report
/// and leave an audit trail. The caller keeps running (degraded cleanup), which
/// is what FR-010 asks for — the failure is visible, not silent.
pub(crate) fn record_job_failure(kind: JobKind, error: &std::io::Error) {
    JOB_FAILURES.fetch_add(1, Ordering::Relaxed);
    crate::log_warn!(
        "governance",
        "{} is not attached to a job object: {error}",
        kind.transport()
    );
    let root = crate::data_root().ok();
    crate::governance::audit::record(
        root.as_deref(),
        &crate::governance::audit::Event {
            backend_id: "process",
            transport: kind.transport(),
            tier: "process",
            kind: crate::governance::audit::Kind::Unavailable,
            rule_id: kind.rule_id(),
            intent_hash: "",
            outcome: "job-unavailable",
            actor: "host",
        },
    );
}

/// Remembers that a child of `kind` was attached to a job object. Called from
/// the three real spawn paths on the success branch only.
pub(crate) fn record_job_attached(kind: JobKind) {
    let Ok(mut attached) = ATTACHED.lock() else {
        return;
    };
    let transport = kind.transport();
    if !attached.contains(&transport) {
        attached.push(transport);
    }
}

/// Transports this process run put under job caps, for the report matrix.
pub(crate) fn attached_transports() -> Vec<String> {
    ATTACHED
        .lock()
        .map(|attached| attached.iter().map(|value| (*value).to_string()).collect())
        .unwrap_or_default()
}

pub(crate) fn state_at(root: Option<&Path>) -> ProcessState {
    let config = root.and_then(read_config).unwrap_or(Value::Null);
    let active = bounded(
        config
            .pointer("/process/job/activeProcesses")
            .and_then(Value::as_u64),
        MIN_ACTIVE_PROCESSES as u64,
        MAX_ACTIVE_PROCESSES as u64,
        DEFAULT_ACTIVE_PROCESSES as u64,
    ) as u32;
    let process_memory_mb = bounded(
        config
            .pointer("/process/job/processMemoryMb")
            .and_then(Value::as_u64),
        MIN_PROCESS_MEMORY_MB,
        MAX_PROCESS_MEMORY_MB,
        DEFAULT_PROCESS_MEMORY_MB,
    );
    ProcessState {
        restricted_token: restricted_token_at(root),
        active_processes: active,
        process_memory_mb,
        sidecar_memory_mb: config
            .pointer("/process/job/sidecarProcessMemoryMb")
            .and_then(Value::as_u64)
            .map(|value| {
                bounded(
                    Some(value),
                    MIN_PROCESS_MEMORY_MB,
                    MAX_PROCESS_MEMORY_MB,
                    DEFAULT_PROCESS_MEMORY_MB,
                )
            }),
        job_failures: JOB_FAILURES.load(Ordering::Relaxed),
        last_smoke: LAST_SMOKE
            .lock()
            .map(|rows| rows.clone())
            .unwrap_or_default(),
    }
}

fn write_restricted_token(root: &Path, enabled: bool) -> Result<(), String> {
    let path = root.join(CONFIG_FILE);
    let mut config = read_config(root).unwrap_or_else(|| json!({}));
    if !config.is_object() {
        config = json!({});
    }
    let Some(object) = config.as_object_mut() else {
        return Err("governance.json 不是对象".to_string());
    };
    let process = object.entry("process").or_insert_with(|| json!({}));
    if !process.is_object() {
        *process = json!({});
    }
    if let Some(process) = process.as_object_mut() {
        process.insert("restrictedToken".to_string(), Value::Bool(enabled));
    }
    let text = serde_json::to_string_pretty(&config).map_err(|error| error.to_string())?;
    crate::fsutil::atomic_write(&path, text.as_bytes()).map_err(|error| error.to_string())
}

// ---- smoke experiment (§11.4 row 2) ---------------------------------------

fn smoke_spec(program: &Path, args: &[&str]) -> SpawnSpec {
    SpawnSpec {
        program: program.as_os_str().to_os_string(),
        args: args.iter().map(|arg| (*arg).into()).collect(),
        cwd: None,
        env: Vec::new(),
        inherit_env: true,
        creation_flags: NO_WINDOW,
        stdin: StdioMode::Null,
        stdout: StdioMode::Pipe,
        stderr: StdioMode::Null,
    }
}

/// Runs one program under the restricted token and returns its trimmed stdout.
fn run_restricted(program: &Path, args: &[&str]) -> Result<String, String> {
    let mut child = crate::platform::spawn(smoke_spec(program, args), true)
        .map_err(|error| format!("error={}", error.raw_os_error().unwrap_or(-1)))?;
    let deadline = Instant::now() + SMOKE_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("timeout".to_string());
            }
            Err(error) => return Err(format!("error={}", error.raw_os_error().unwrap_or(-1))),
        }
    };
    let mut text = String::new();
    if let Some(mut stdout) = child.take_stdout() {
        let _ = stdout.read_to_string(&mut text);
    }
    if !status.success() {
        return Err(format!("exit={}", status.code().unwrap_or(-1)));
    }
    Ok(text.trim().to_string())
}

fn smoke_row(name: &str, result: Result<String, String>) -> SmokeRow {
    match result {
        Ok(output) => SmokeRow {
            name: name.to_string(),
            ok: !output.is_empty(),
            detail: if output.is_empty() {
                "empty".to_string()
            } else {
                "ok".to_string()
            },
        },
        Err(detail) => SmokeRow {
            name: name.to_string(),
            ok: false,
            detail,
        },
    }
}

/// The FR-010 / AC-010 experiment, run when the switch is turned on: node, npx,
/// git and the bundled sidecar must still start under the restricted token, and
/// `%APPDATA%` plus the credential manager must stay reachable. Results go into
/// the diagnostics state and the audit stream (`kind=probe`).
fn run_smoke(root: &Path) {
    let node = Path::new("node.exe");
    let git = Path::new("git.exe");
    let cmd = Path::new("cmd.exe");
    let mut rows = vec![
        smoke_row("node", run_restricted(node, &["--version"])),
        smoke_row("npx", run_restricted(cmd, &["/C", "npx --version"])),
        smoke_row("git", run_restricted(git, &["--version"])),
        smoke_row("appdata", run_restricted(cmd, &["/C", "echo %APPDATA%"])),
        smoke_row("credentials", run_restricted(cmd, &["/C", "cmdkey /list"])),
        smoke_row(
            "terminal",
            run_restricted(cmd, &["/C", "echo siduo-terminal"]),
        ),
    ];
    rows.push(match crate::goose::resolve_goose_binary() {
        Ok(binary) => smoke_row("goose", run_restricted(&binary, &["--version"])),
        Err(_) => SmokeRow {
            name: "goose".to_string(),
            ok: false,
            detail: "missing".to_string(),
        },
    });
    for row in &rows {
        crate::governance::audit::record(
            Some(root),
            &crate::governance::audit::Event {
                backend_id: "process",
                transport: "local",
                tier: "process",
                kind: crate::governance::audit::Kind::Probe,
                rule_id: "process.restricted-token",
                intent_hash: "",
                outcome: if row.ok { "ok" } else { "failed" },
                actor: "host",
            },
        );
    }
    if let Ok(mut stored) = LAST_SMOKE.lock() {
        *stored = rows;
    }
}

// ---- Tauri commands -------------------------------------------------------

/// Settings → Diagnostics: the current process-layer state.
#[tauri::command]
pub fn governance_process_state() -> Result<ProcessState, String> {
    let root = crate::data_root()?;
    Ok(state_at(Some(&root)))
}

/// Turns the restricted-token switch on or off. Turning it on immediately runs
/// the smoke experiment so the diagnostics page records what actually works.
/// Already running children are unaffected; the switch applies to the next
/// spawn (a backend switch, terminal start or app restart).
#[tauri::command]
pub fn governance_set_restricted_token(enabled: bool) -> Result<ProcessState, String> {
    let root = crate::data_root()?;
    write_restricted_token(&root, enabled)?;
    if enabled {
        run_smoke(&root);
    }
    Ok(state_at(Some(&root)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "siduo-governance-proc-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn job_attachments_are_deduplicated_per_transport() {
        record_job_attached(JobKind::Stdio);
        record_job_attached(JobKind::Stdio);
        let attached = attached_transports();
        assert_eq!(
            attached.iter().filter(|value| *value == "stdio").count(),
            1,
            "one attach per transport is enough for the report"
        );
    }

    #[test]
    fn defaults_cap_processes_and_memory_and_leave_the_sidecar_uncapped() {
        let root = temp_root("defaults");
        let stdio = job_limits_at(Some(&root), JobKind::Stdio);
        assert_eq!(stdio.active_processes, Some(DEFAULT_ACTIVE_PROCESSES));
        assert_eq!(
            stdio.process_memory_bytes,
            Some(DEFAULT_PROCESS_MEMORY_MB * 1024 * 1024)
        );
        let sidecar = job_limits_at(Some(&root), JobKind::Sidecar);
        assert_eq!(sidecar.active_processes, Some(DEFAULT_ACTIVE_PROCESSES));
        assert_eq!(sidecar.process_memory_bytes, None);
        assert!(!restricted_token_at(Some(&root)));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn configured_limits_are_clamped_and_never_disable_the_job() {
        let root = temp_root("configured");
        std::fs::write(
            root.join(CONFIG_FILE),
            r#"{"process":{"restrictedToken":true,"job":{"activeProcesses":2,"processMemoryMb":1,"sidecarProcessMemoryMb":2048}}}"#,
        )
        .unwrap();
        let stdio = job_limits_at(Some(&root), JobKind::Stdio);
        assert_eq!(stdio.active_processes, Some(MIN_ACTIVE_PROCESSES));
        assert_eq!(
            stdio.process_memory_bytes,
            Some(MIN_PROCESS_MEMORY_MB * 1024 * 1024)
        );
        let sidecar = job_limits_at(Some(&root), JobKind::Sidecar);
        assert_eq!(sidecar.process_memory_bytes, Some(2048 * 1024 * 1024));
        assert!(restricted_token_at(Some(&root)));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_broken_config_falls_back_to_defaults_instead_of_no_limits() {
        let root = temp_root("broken");
        std::fs::write(root.join(CONFIG_FILE), "{ not json").unwrap();
        let limits = job_limits_at(Some(&root), JobKind::Terminal);
        assert_eq!(limits.active_processes, Some(DEFAULT_ACTIVE_PROCESSES));
        assert_eq!(
            limits.process_memory_bytes,
            Some(DEFAULT_PROCESS_MEMORY_MB * 1024 * 1024)
        );
        assert!(!restricted_token_at(Some(&root)));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn writing_the_switch_keeps_unrelated_keys() {
        let root = temp_root("write");
        std::fs::write(
            root.join(CONFIG_FILE),
            r#"{"semantic":{"mode":"compare"},"process":{"job":{"activeProcesses":64}}}"#,
        )
        .unwrap();
        write_restricted_token(&root, true).unwrap();
        let text = std::fs::read_to_string(root.join(CONFIG_FILE)).unwrap();
        let config: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            config.pointer("/semantic/mode").and_then(Value::as_str),
            Some("compare")
        );
        assert_eq!(
            config
                .pointer("/process/job/activeProcesses")
                .and_then(Value::as_u64),
            Some(64)
        );
        assert!(restricted_token_at(Some(&root)));
        write_restricted_token(&root, false).unwrap();
        assert!(!restricted_token_at(Some(&root)));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn state_reports_the_effective_caps() {
        let root = temp_root("state");
        let state = state_at(Some(&root));
        assert_eq!(state.active_processes, DEFAULT_ACTIVE_PROCESSES);
        assert_eq!(state.process_memory_mb, DEFAULT_PROCESS_MEMORY_MB);
        assert_eq!(state.sidecar_memory_mb, None);
        assert!(!state.restricted_token);
        let _ = std::fs::remove_dir_all(&root);
    }
}
