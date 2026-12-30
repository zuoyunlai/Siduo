//! Persistent cross-backend orchestration model (P3 T040 / FR-014).
//!
//! `orchestration.json` stores Tasks, Dispatches, Messages and Gates through the
//! shared `persist.rs` store (per-file lock, atomic writes, size cap, corrupt
//! backups). The first phase has no Run entity and no dependency DAG: a Task
//! owns Dispatches (attempts), completion authority comes from the current
//! Dispatch (`taskId + dispatchId`), stale or duplicate reports are rejected,
//! missing `worker_done` fails the attempt, an unverifiable/lost runtime blocks
//! it instead of failing it, and three consecutive failures open the circuit.

#![allow(dead_code)] // wired into Siduo MCP tools in T041/T042

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const ORCHESTRATION_FILE: &str = "orchestration.json";
pub const VERSION: u32 = 2;
pub const MAX_BYTES: usize = crate::persist::DEFAULT_MAX_BYTES;
pub const MAX_CONSECUTIVE_FAILURES: u32 = 3;
/// Delivery claim lease in seconds (FR-030 / audit 2026-12-28 A4). A claim
/// older than this may be re-claimed by the next poll; claims without a
/// recorded timestamp are treated as stale.
pub const CLAIM_LEASE_SECS: u64 = 120;
const CORRUPT_PREFIX: &str = "orchestration.corrupt-";
pub const CHANGED_EVENT: &str = "orchestration://changed";
pub const MAX_WAKE_DELIVERY_ATTEMPTS: u32 = 3;
/// Storage pruning bounds (audit S9): the orchestration file used to grow
/// without limit, and once it passed the 1 MiB persist cap every write failed
/// until the file was deleted by hand.
const MAX_TASKS: usize = 100;
const MAX_DISPATCHES: usize = 200;
const MAX_MESSAGES: usize = 200;
const MAX_GATES: usize = 100;

static APP_HANDLE: std::sync::OnceLock<tauri::AppHandle> = std::sync::OnceLock::new();
static CHANGE_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static CHANGE_SIGNAL: std::sync::OnceLock<(std::sync::Mutex<()>, std::sync::Condvar)> =
    std::sync::OnceLock::new();

fn change_signal() -> &'static (std::sync::Mutex<()>, std::sync::Condvar) {
    CHANGE_SIGNAL.get_or_init(|| (std::sync::Mutex::new(()), std::sync::Condvar::new()))
}

/// Monotonic counter bumped after every persisted orchestration mutation.
pub fn change_generation() -> u64 {
    CHANGE_GENERATION.load(std::sync::atomic::Ordering::SeqCst)
}

/// Blocks until the generation differs from `since` or `timeout` elapses.
pub fn wait_for_change(since: u64, timeout: std::time::Duration) -> bool {
    let (lock, condvar) = change_signal();
    let guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if change_generation() != since {
        return true;
    }
    let _ = condvar
        .wait_timeout(guard, timeout)
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    change_generation() != since
}

/// Registers the app handle so background Siduo MCP tool calls can wake the UI
/// immediately instead of waiting for the next poll tick.
pub fn register_app_handle(handle: tauri::AppHandle) {
    let _ = APP_HANDLE.set(handle);
}

fn notify_changed() {
    CHANGE_GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    {
        let (lock, condvar) = change_signal();
        let _guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        condvar.notify_all();
    }
    if let Some(app) = APP_HANDLE.get() {
        use tauri::Emitter;
        let _ = app.emit(CHANGED_EVENT, ());
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Pending,
    Ready,
    Dispatched,
    Completed,
    Failed,
    Canceled,
    Rejected,
    WaitingInput,
    WaitingAuth,
    Blocked,
}

impl TaskStatus {
    /// Terminal states cannot be restarted, re-dispatched or rewritten; a
    /// refinement starts a new task with its own id and referenceTaskIds.
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            TaskStatus::Completed
                | TaskStatus::Failed
                | TaskStatus::Canceled
                | TaskStatus::Rejected
        )
    }

    /// Interrupted states wait for user input or authentication and may be
    /// moved back to ready without creating a new task.
    pub fn is_interrupted(self) -> bool {
        matches!(self, TaskStatus::WaitingInput | TaskStatus::WaitingAuth)
    }

    /// States from which a task may be prepared for another dispatch.
    pub fn can_become_ready(self) -> bool {
        matches!(
            self,
            TaskStatus::Pending
                | TaskStatus::WaitingInput
                | TaskStatus::WaitingAuth
                | TaskStatus::Blocked
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DispatchOutcome {
    Succeeded,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub task_id: String,
    pub spec: String,
    pub status: TaskStatus,
    /// Groups related tasks/messages. Defaults to the parent thread id (or the
    /// task id) so the v1 -> v2 migration is lossless.
    #[serde(default)]
    pub context_id: String,
    /// Earlier tasks this task refines or retries.
    #[serde(default)]
    pub reference_task_ids: Vec<String>,
    /// Monotonic read-model revision; bumped whenever this task changes.
    #[serde(default)]
    pub revision: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_thread_id: Option<String>,
    #[serde(default)]
    pub consecutive_failures: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_dispatch_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dispatch {
    pub dispatch_id: String,
    pub task_id: String,
    pub backend_id: String,
    pub thread_id: String,
    pub attempt: u32,
    pub idempotency_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<DispatchOutcome>,
    /// Execution delivery state owned by the UI runner: pending | claimed |
    /// delivered | failed. Separate from task outcome (worker_done authority).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_attempts: Option<u32>,
    #[serde(default)]
    pub revision: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub message_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    pub kind: String,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_by: Option<String>,
    /// Parent thread a wake/ask is addressed to (FR-014). Persisted before wake.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_thread_id: Option<String>,
    /// Wake delivery state: pending | claimed:<mode> | queued | delivered |
    /// failed | query_only. Enforces persist-before-wake and single delivery.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_attempts: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivered_at: Option<String>,
    #[serde(default)]
    pub revision: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gate {
    pub gate_id: String,
    pub task_id: String,
    pub question: String,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_by: Option<String>,
    #[serde(default)]
    pub revision: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrchestrationFile {
    pub version: u32,
    /// Monotonic revision of the whole orchestration file; bumped on every
    /// persisted mutation and exposed to the task-level read model.
    #[serde(default)]
    pub revision: u64,
    /// Revision at which pruning last removed entries. A delta request older
    /// than this must fall back to a full reset snapshot.
    #[serde(default)]
    pub pruned_at_revision: u64,
    #[serde(default)]
    pub tasks: Vec<Task>,
    #[serde(default)]
    pub dispatches: Vec<Dispatch>,
    #[serde(default)]
    pub messages: Vec<Message>,
    #[serde(default)]
    pub gates: Vec<Gate>,
    /// Local delivery-lease bookkeeping (message/dispatch id -> claim epoch
    /// seconds). Internal: omitted from the read-model payloads.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub claims: std::collections::BTreeMap<String, u64>,
}

impl Default for OrchestrationFile {
    fn default() -> Self {
        Self {
            version: VERSION,
            revision: 0,
            pruned_at_revision: 0,
            tasks: Vec::new(),
            dispatches: Vec::new(),
            messages: Vec::new(),
            gates: Vec::new(),
            claims: std::collections::BTreeMap::new(),
        }
    }
}

/// How a dispatched turn ended when no `worker_done` report arrived.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnSettlement {
    /// The backend exited or the turn ended normally without a report.
    ExitedWithoutDone,
    /// Runtime liveness is `unverifiable` / `lost`: never treated as failure.
    Unverifiable,
}

pub fn orchestration_path(root: &Path) -> PathBuf {
    root.join(ORCHESTRATION_FILE)
}

/// v1 -> v2 migration. v1 had no context/reference/revision fields; fill
/// contextId from the parent thread (or the task id) and reset revisions so the
/// first delta after migration is a full reset snapshot.
fn migrate_v1(mut file: OrchestrationFile) -> OrchestrationFile {
    if file.version == 1 {
        for task in &mut file.tasks {
            if task.context_id.is_empty() {
                task.context_id = task
                    .parent_thread_id
                    .clone()
                    .unwrap_or_else(|| task.task_id.clone());
            }
            task.reference_task_ids.clear();
            task.revision = 0;
        }
        for dispatch in &mut file.dispatches {
            dispatch.revision = 0;
        }
        for message in &mut file.messages {
            message.revision = 0;
        }
        for gate in &mut file.gates {
            gate.revision = 0;
        }
        file.version = VERSION;
        file.revision = 1;
        file.pruned_at_revision = 1;
    }
    file
}

pub fn load(root: &Path) -> Result<OrchestrationFile, String> {
    let path = orchestration_path(root);
    match crate::persist::load_json::<OrchestrationFile>(&path, MAX_BYTES, CORRUPT_PREFIX)? {
        Some(file) if file.version == VERSION => Ok(file),
        Some(file) if file.version == 1 => Ok(migrate_v1(file)),
        Some(file) => Err(format!(
            "{} 的版本 {} 不受支持",
            path.display(),
            file.version
        )),
        None => Ok(OrchestrationFile::default()),
    }
}

fn mutate<R>(
    root: &Path,
    edit: impl FnOnce(&mut OrchestrationFile) -> Result<R, String>,
) -> Result<R, String> {
    // FR-025 (audit 2026-12-28): a failed edit must neither persist nor advance
    // the global/entity revision. `persist::with_locked_file` saves
    // unconditionally, so hold the same per-file lock through
    // `with_file_locks` and only call `save_json_unlocked` after `edit`
    // succeeded.
    let path = orchestration_path(root);
    let mut persisted = false;
    let result = crate::persist::with_file_locks(&[path.as_path()], || {
        let mut file =
            match crate::persist::load_json::<OrchestrationFile>(&path, MAX_BYTES, CORRUPT_PREFIX)?
            {
                Some(file) if file.version == VERSION => file,
                Some(file) if file.version == 1 => migrate_v1(file),
                Some(file) => {
                    return Err(format!("编排状态版本 {} 不受支持", file.version));
                }
                None => OrchestrationFile::default(),
            };
        let before_tasks = file.tasks.clone();
        let before_dispatches = file.dispatches.clone();
        let before_messages = file.messages.clone();
        let before_gates = file.gates.clone();
        file.revision = file.revision.saturating_add(1);
        let value = edit(&mut file)?;
        let revision = file.revision;
        for task in &mut file.tasks {
            let changed = before_tasks
                .iter()
                .find(|old| old.task_id == task.task_id)
                .is_none_or(|old| old != task);
            if changed {
                task.revision = revision;
            }
        }
        for dispatch in &mut file.dispatches {
            let changed = before_dispatches
                .iter()
                .find(|old| old.dispatch_id == dispatch.dispatch_id)
                .is_none_or(|old| old != dispatch);
            if changed {
                dispatch.revision = revision;
            }
        }
        for message in &mut file.messages {
            let changed = before_messages
                .iter()
                .find(|old| old.message_id == message.message_id)
                .is_none_or(|old| old != message);
            if changed {
                message.revision = revision;
            }
        }
        for gate in &mut file.gates {
            let changed = before_gates
                .iter()
                .find(|old| old.gate_id == gate.gate_id)
                .is_none_or(|old| old != gate);
            if changed {
                gate.revision = revision;
            }
        }
        prune_file(&mut file);
        crate::persist::save_json_unlocked(&path, &file, MAX_BYTES)?;
        persisted = true;
        Ok(value)
    })?;
    if persisted {
        notify_changed();
    }
    Ok(result)
}

/// Drops settled history so the file stays well under the persist cap. Only
/// terminal tasks (and the dispatches they own) and settled messages are
/// removed: a dispatch a kept task still points at is never touched, so
/// completion authority keeps resolving (audit S9).
fn prune_file(file: &mut OrchestrationFile) {
    let mut removed_any = false;
    let mut dropped_task_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut dropped_dispatch_ids: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    if file.messages.len() > MAX_MESSAGES {
        let overflow = file.messages.len() - MAX_MESSAGES;
        let mut removed = 0usize;
        file.messages.retain(|message| {
            if removed >= overflow {
                return true;
            }
            let settled = message
                .delivery_state
                .as_deref()
                .map(|state| state != "pending")
                .unwrap_or(true)
                || message.answer.is_some();
            if settled {
                removed += 1;
                removed_any = true;
                false
            } else {
                true
            }
        });
    }
    if file.gates.len() > MAX_GATES {
        let excess = file.gates.len() - MAX_GATES;
        let mut to_remove: Vec<String> = Vec::new();
        // Resolved gates are history: drop the oldest ones first.
        for gate in &file.gates {
            if to_remove.len() >= excess {
                break;
            }
            if gate.resolution.is_some() {
                to_remove.push(gate.gate_id.clone());
                removed_any = true;
            }
        }
        // If unresolved gates alone exceed the cap, drop the oldest unresolved.
        for gate in &file.gates {
            if to_remove.len() >= excess {
                break;
            }
            if gate.resolution.is_none() && !to_remove.contains(&gate.gate_id) {
                to_remove.push(gate.gate_id.clone());
                removed_any = true;
            }
        }
        if !to_remove.is_empty() {
            file.gates.retain(|gate| !to_remove.contains(&gate.gate_id));
        }
    }
    if file.tasks.len() > MAX_TASKS {
        let excess = file.tasks.len() - MAX_TASKS;
        let mut dropped_ids: Vec<String> = Vec::new();
        let mut removed = 0usize;
        file.tasks.retain(|task| {
            if removed >= excess {
                return true;
            }
            let terminal = matches!(
                task.status,
                TaskStatus::Completed
                    | TaskStatus::Failed
                    | TaskStatus::Canceled
                    | TaskStatus::Rejected
            );
            if terminal {
                removed += 1;
                removed_any = true;
                dropped_ids.push(task.task_id.clone());
                false
            } else {
                true
            }
        });
        if !dropped_ids.is_empty() {
            for dispatch in &file.dispatches {
                if dropped_ids.contains(&dispatch.task_id) {
                    dropped_dispatch_ids.insert(dispatch.dispatch_id.clone());
                }
            }
            file.dispatches
                .retain(|dispatch| !dropped_ids.contains(&dispatch.task_id));
            dropped_task_ids.extend(dropped_ids.iter().cloned());
        }
    }
    if file.dispatches.len() > MAX_DISPATCHES {
        let overflow = file.dispatches.len() - MAX_DISPATCHES;
        let mut removed = 0usize;
        let pinned: std::collections::HashSet<&str> = file
            .tasks
            .iter()
            .filter_map(|task| task.current_dispatch_id.as_deref())
            .collect();
        file.dispatches.retain(|dispatch| {
            if removed >= overflow {
                return true;
            }
            if pinned.contains(dispatch.dispatch_id.as_str()) {
                return true;
            }
            if dispatch.outcome.is_some() {
                removed += 1;
                removed_any = true;
                dropped_dispatch_ids.insert(dispatch.dispatch_id.clone());
                return false;
            }
            true
        });
    }
    // No dangling references after pruning: drop only references to entities
    // this pass actually removed (ids that never existed stay untouched so
    // tests and out-of-band wake creators keep their existing semantics).
    if !dropped_task_ids.is_empty() || !dropped_dispatch_ids.is_empty() {
        let messages_before = file.messages.len();
        file.messages.retain(|message| {
            !message
                .task_id
                .as_ref()
                .is_some_and(|id| dropped_task_ids.contains(id))
                && !message
                    .dispatch_id
                    .as_ref()
                    .is_some_and(|id| dropped_dispatch_ids.contains(id))
        });
        let gates_before = file.gates.len();
        file.gates
            .retain(|gate| !dropped_task_ids.contains(&gate.task_id));
        if file.messages.len() < messages_before || file.gates.len() < gates_before {
            removed_any = true;
        }
    }
    if removed_any {
        let live: std::collections::BTreeSet<String> = file
            .messages
            .iter()
            .map(|message| message.message_id.clone())
            .chain(
                file.dispatches
                    .iter()
                    .map(|dispatch| dispatch.dispatch_id.clone()),
            )
            .collect();
        file.claims.retain(|id, _| live.contains(id));
        file.pruned_at_revision = file.revision;
    }
}

/// Audit S8: creates the task, marks it ready and dispatches it in one
/// persisted mutation. The previous three-step flow left a permanent `ready`
/// orphan (counted against `max_concurrency`, never garbage collected) when
/// `dispatch_task` failed after `mark_ready` had already landed.
#[allow(clippy::too_many_arguments)]
fn create_dispatched_task_impl(
    root: &Path,
    task_id: &str,
    spec: &str,
    parent_thread_id: Option<String>,
    context_id: Option<String>,
    reference_task_ids: Vec<String>,
    dispatch_id: &str,
    backend_id: &str,
    thread_id: &str,
    idempotency_key: &str,
    requested: Option<String>,
    effective: Option<String>,
    now: &str,
    limits: Option<&DelegateLimits>,
) -> Result<Dispatch, String> {
    if !valid_id(task_id) {
        return Err("taskId 不合法".to_string());
    }
    if spec.trim().is_empty() {
        return Err("任务描述不能为空".to_string());
    }
    if !valid_id(dispatch_id) || !valid_id(backend_id) {
        return Err("dispatch 标识不合法".to_string());
    }
    if idempotency_key.trim().is_empty() {
        return Err("缺少幂等键".to_string());
    }
    let mut reference_task_ids = reference_task_ids;
    reference_task_ids.sort();
    reference_task_ids.dedup();
    if reference_task_ids.len() > 32 {
        return Err("referenceTaskIds 数量过多".to_string());
    }
    if reference_task_ids.iter().any(|id| !valid_id(id)) {
        return Err("referenceTaskIds 含非法 id".to_string());
    }
    let context_id = context_id
        .filter(|value| !value.trim().is_empty())
        .map(|value| value.trim().to_string())
        .unwrap_or_else(|| {
            parent_thread_id
                .clone()
                .unwrap_or_else(|| task_id.to_string())
        });
    if !valid_id(&context_id) {
        return Err("contextId 不合法".to_string());
    }
    let task = Task {
        task_id: task_id.to_string(),
        spec: spec.to_string(),
        status: TaskStatus::Pending,
        context_id: context_id.clone(),
        reference_task_ids: reference_task_ids.clone(),
        revision: 0,
        result: None,
        blocked_reason: None,
        failure_reason: None,
        parent_thread_id,
        consecutive_failures: 0,
        current_dispatch_id: None,
        created_at: now.to_string(),
        updated_at: now.to_string(),
    };
    mutate(root, |file| {
        if file.tasks.iter().any(|task| task.task_id == task_id) {
            return Err(format!("任务已存在：{task_id}"));
        }
        for reference_id in &reference_task_ids {
            if !file.tasks.iter().any(|task| task.task_id == *reference_id) {
                return Err(format!("referenceTaskIds 含不存在的任务：{reference_id}"));
            }
        }
        if file
            .dispatches
            .iter()
            .any(|dispatch| dispatch.dispatch_id == dispatch_id)
        {
            return Err(format!("重复的 dispatchId：{dispatch_id}"));
        }
        if file.dispatches.iter().any(|dispatch| {
            dispatch.task_id == task_id && dispatch.idempotency_key == idempotency_key
        }) {
            return Err("重复的幂等键".to_string());
        }
        // FR-029 (audit 2026-12-28 A3): delegation limits are checked inside
        // the same orchestration mutation that creates the task, so concurrent
        // delegations cannot race past them. The child count covers non-terminal
        // tasks of this caller; concurrency counts dispatched tasks only.
        if let Some(limits) = limits {
            let parent = task.parent_thread_id.as_deref();
            let active_children = file
                .tasks
                .iter()
                .filter(|candidate| {
                    candidate.parent_thread_id.as_deref() == parent
                        && !candidate.status.is_terminal()
                })
                .count();
            if active_children >= limits.max_children {
                return Err(format!("超过子线程数量上限（{}）", limits.max_children));
            }
            let active_dispatched = file
                .tasks
                .iter()
                .filter(|candidate| {
                    candidate.parent_thread_id.as_deref() == parent
                        && candidate.status == TaskStatus::Dispatched
                })
                .count();
            if active_dispatched >= limits.max_concurrency {
                return Err(format!("超过并发委派上限（{}）", limits.max_concurrency));
            }
        }
        let dispatch_count = file
            .dispatches
            .iter()
            .filter(|dispatch| dispatch.task_id == task_id)
            .count();
        let inherited_failures = reference_task_ids
            .iter()
            .filter_map(|reference_id| file.tasks.iter().find(|task| task.task_id == *reference_id))
            .map(|task| task.consecutive_failures)
            .max()
            .unwrap_or(0);
        let mut task = task.clone();
        task.status = TaskStatus::Dispatched;
        task.consecutive_failures = inherited_failures;
        task.current_dispatch_id = Some(dispatch_id.to_string());
        task.updated_at = now.to_string();
        let dispatch = Dispatch {
            dispatch_id: dispatch_id.to_string(),
            task_id: task_id.to_string(),
            backend_id: backend_id.to_string(),
            thread_id: thread_id.to_string(),
            attempt: dispatch_count as u32 + 1,
            idempotency_key: idempotency_key.to_string(),
            requested,
            effective,
            outcome: None,
            delivery_state: None,
            delivery_attempts: None,
            revision: 0,
        };
        file.tasks.push(task);
        file.dispatches.push(dispatch.clone());
        Ok(dispatch)
    })
}

/// Creates a dispatched task without limit checks (kept for existing callers
/// and tests). Delegation via MCP uses [`create_dispatched_task_limited`].
#[allow(clippy::too_many_arguments)]
pub fn create_dispatched_task(
    root: &Path,
    task_id: &str,
    spec: &str,
    parent_thread_id: Option<String>,
    context_id: Option<String>,
    reference_task_ids: Vec<String>,
    dispatch_id: &str,
    backend_id: &str,
    thread_id: &str,
    idempotency_key: &str,
    requested: Option<String>,
    effective: Option<String>,
    now: &str,
) -> Result<Dispatch, String> {
    create_dispatched_task_impl(
        root,
        task_id,
        spec,
        parent_thread_id,
        context_id,
        reference_task_ids,
        dispatch_id,
        backend_id,
        thread_id,
        idempotency_key,
        requested,
        effective,
        now,
        None,
    )
}

/// Creates a dispatched task while enforcing `limits` inside the orchestration
/// mutation (FR-029 / audit 2026-12-28 A3).
#[allow(clippy::too_many_arguments)]
pub fn create_dispatched_task_limited(
    root: &Path,
    task_id: &str,
    spec: &str,
    parent_thread_id: Option<String>,
    context_id: Option<String>,
    reference_task_ids: Vec<String>,
    dispatch_id: &str,
    backend_id: &str,
    thread_id: &str,
    idempotency_key: &str,
    requested: Option<String>,
    effective: Option<String>,
    now: &str,
    limits: &DelegateLimits,
) -> Result<Dispatch, String> {
    create_dispatched_task_impl(
        root,
        task_id,
        spec,
        parent_thread_id,
        context_id,
        reference_task_ids,
        dispatch_id,
        backend_id,
        thread_id,
        idempotency_key,
        requested,
        effective,
        now,
        Some(limits),
    )
}

fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn find_task_mut<'a>(
    file: &'a mut OrchestrationFile,
    task_id: &str,
) -> Result<&'a mut Task, String> {
    file.tasks
        .iter_mut()
        .find(|task| task.task_id == task_id)
        .ok_or_else(|| format!("任务不存在：{task_id}"))
}

pub fn create_task(
    root: &Path,
    task_id: &str,
    spec: &str,
    parent_thread_id: Option<String>,
    now: &str,
) -> Result<Task, String> {
    if !valid_id(task_id) {
        return Err("taskId 不合法".to_string());
    }
    if spec.trim().is_empty() {
        return Err("任务描述不能为空".to_string());
    }
    let task = Task {
        task_id: task_id.to_string(),
        spec: spec.to_string(),
        status: TaskStatus::Pending,
        context_id: parent_thread_id
            .clone()
            .unwrap_or_else(|| task_id.to_string()),
        reference_task_ids: Vec::new(),
        revision: 0,
        result: None,
        blocked_reason: None,
        failure_reason: None,
        parent_thread_id,
        consecutive_failures: 0,
        current_dispatch_id: None,
        created_at: now.to_string(),
        updated_at: now.to_string(),
    };
    mutate(root, |file| {
        if file.tasks.iter().any(|task| task.task_id == task_id) {
            return Err(format!("任务已存在：{task_id}"));
        }
        file.tasks.push(task.clone());
        Ok(task.clone())
    })
}

/// Moves a `pending` task to `ready`; interrupted tasks and the recoverable
/// `blocked` state (unverifiable / circuit_open) may also be prepared for a
/// retry. Terminal tasks (`completed|failed|canceled|rejected`) cannot be
/// re-readied: retries/refinements create a new task in the same contextId.
pub fn mark_ready(root: &Path, task_id: &str, now: &str) -> Result<Task, String> {
    mutate(root, |file| {
        let task = find_task_mut(file, task_id)?;
        if task.status.can_become_ready() {
            task.status = TaskStatus::Ready;
            task.failure_reason = None;
            task.blocked_reason = None;
            task.updated_at = now.to_string();
            Ok(task.clone())
        } else {
            Err(format!("任务状态 {:?} 不能转为 ready", task.status))
        }
    })
}

/// Creates one dispatch attempt for a ready task and makes it the completion
/// authority. Duplicate dispatch ids and duplicate idempotency keys are
/// rejected so retries cannot double-report.
#[allow(clippy::too_many_arguments)]
pub fn dispatch_task(
    root: &Path,
    dispatch_id: &str,
    task_id: &str,
    backend_id: &str,
    thread_id: &str,
    idempotency_key: &str,
    requested: Option<String>,
    effective: Option<String>,
    now: &str,
) -> Result<Dispatch, String> {
    if !valid_id(dispatch_id) || !valid_id(task_id) || !valid_id(backend_id) {
        return Err("dispatch 标识不合法".to_string());
    }
    if idempotency_key.trim().is_empty() {
        return Err("缺少幂等键".to_string());
    }
    mutate(root, |file| {
        if file
            .dispatches
            .iter()
            .any(|dispatch| dispatch.dispatch_id == dispatch_id)
        {
            return Err(format!("重复的 dispatchId：{dispatch_id}"));
        }
        let dispatch_count = file
            .dispatches
            .iter()
            .filter(|dispatch| dispatch.task_id == task_id)
            .count();
        if file.dispatches.iter().any(|dispatch| {
            dispatch.task_id == task_id && dispatch.idempotency_key == idempotency_key
        }) {
            return Err("重复的幂等键".to_string());
        }
        let task = find_task_mut(file, task_id)?;
        if task.status != TaskStatus::Ready {
            return Err("任务未处于 ready 状态".to_string());
        }
        let dispatch = Dispatch {
            dispatch_id: dispatch_id.to_string(),
            task_id: task_id.to_string(),
            backend_id: backend_id.to_string(),
            thread_id: thread_id.to_string(),
            attempt: dispatch_count as u32 + 1,
            idempotency_key: idempotency_key.to_string(),
            requested,
            effective,
            outcome: None,
            delivery_state: None,
            delivery_attempts: None,
            revision: 0,
        };
        task.status = TaskStatus::Dispatched;
        task.current_dispatch_id = Some(dispatch_id.to_string());
        task.updated_at = now.to_string();
        file.dispatches.push(dispatch.clone());
        Ok(dispatch)
    })
}

fn current_dispatch_mut<'a>(
    file: &'a mut OrchestrationFile,
    task_id: &str,
    dispatch_id: &str,
) -> Result<(&'a mut Task, &'a mut Dispatch), String> {
    // Validate both exist and that the dispatch is the task's current authority.
    let current = file
        .tasks
        .iter()
        .find(|task| task.task_id == task_id)
        .ok_or_else(|| format!("任务不存在：{task_id}"))?
        .current_dispatch_id
        .clone();
    if current.as_deref() != Some(dispatch_id) {
        return Err(format!(
            "陈旧或不属于该任务的 dispatch：{task_id}/{dispatch_id}"
        ));
    }
    let task_index = file
        .tasks
        .iter()
        .position(|task| task.task_id == task_id)
        .unwrap();
    let dispatch_index = file
        .dispatches
        .iter()
        .position(|dispatch| dispatch.dispatch_id == dispatch_id && dispatch.task_id == task_id)
        .ok_or_else(|| format!("dispatch 不存在或与任务不匹配：{task_id}/{dispatch_id}"))?;
    if file.tasks[task_index].status != TaskStatus::Dispatched {
        return Err("任务当前不在 dispatched 状态".to_string());
    }
    if file.dispatches[dispatch_index].outcome.is_some() {
        return Err("重复的完成回报".to_string());
    }
    let (tasks, dispatches) = (&mut file.tasks, &mut file.dispatches);
    Ok((&mut tasks[task_index], &mut dispatches[dispatch_index]))
}

fn apply_failure(task: &mut Task, now: &str, reason: Option<String>) {
    task.consecutive_failures = task.consecutive_failures.saturating_add(1);
    task.updated_at = now.to_string();
    if task.consecutive_failures >= MAX_CONSECUTIVE_FAILURES {
        task.status = TaskStatus::Blocked;
        task.blocked_reason = Some("circuit_open".to_string());
        task.failure_reason = reason;
    } else {
        task.status = TaskStatus::Failed;
        task.failure_reason = reason;
    }
}

/// Records the authoritative `worker_done` outcome for the current dispatch.
/// `succeeded` means only "completed", not "correct".
pub fn complete_dispatch(
    root: &Path,
    task_id: &str,
    dispatch_id: &str,
    outcome: DispatchOutcome,
    result: Option<String>,
    now: &str,
) -> Result<Task, String> {
    complete_dispatch_with_wake(root, task_id, dispatch_id, outcome, result, now, |_| None)
        .map(|report| report.task)
}

/// Result of recording `worker_done` (FR-027 / audit 2026-12-28 A2).
#[derive(Clone, Debug)]
pub struct CompletionReport {
    pub task: Task,
    /// Wake message written in the same mutation (the stored one on replay).
    pub wake: Option<Message>,
    /// True when this call replayed an already-recorded completion.
    pub replayed: bool,
}

/// Atomically records `worker_done` and the optional parent wake (FR-027).
///
/// On the first completion the dispatch outcome and task status are updated
/// and `make_wake(&task)` (when it returns `Some`) is appended in the same
/// mutation, so a crash cannot leave a terminal task without its wake.
/// Repeating the call for a dispatch that already has an outcome is
/// idempotent: it returns the stored task and the stored
/// `wake-<taskId>-<dispatchId>` message (if any) with `replayed: true`, and
/// the first outcome wins.
pub fn complete_dispatch_with_wake<F>(
    root: &Path,
    task_id: &str,
    dispatch_id: &str,
    outcome: DispatchOutcome,
    result: Option<String>,
    now: &str,
    make_wake: F,
) -> Result<CompletionReport, String>
where
    F: FnOnce(&Task) -> Option<Message>,
{
    mutate(root, |file| {
        let task_index = file
            .tasks
            .iter()
            .position(|task| task.task_id == task_id)
            .ok_or_else(|| format!("任务不存在：{task_id}"))?;
        let dispatch_index = file
            .dispatches
            .iter()
            .position(|dispatch| dispatch.dispatch_id == dispatch_id && dispatch.task_id == task_id)
            .ok_or_else(|| format!("dispatch 不存在或与任务不匹配：{task_id}/{dispatch_id}"))?;
        if file.dispatches[dispatch_index].outcome.is_some() {
            let wake = find_wake_message(&file.messages, task_id, dispatch_id);
            return Ok(CompletionReport {
                task: file.tasks[task_index].clone(),
                wake,
                replayed: true,
            });
        }
        if file.tasks[task_index].current_dispatch_id.as_deref() != Some(dispatch_id) {
            return Err(format!(
                "陈旧或不属于该任务的 dispatch：{task_id}/{dispatch_id}"
            ));
        }
        if file.tasks[task_index].status != TaskStatus::Dispatched {
            return Err("任务当前不在 dispatched 状态".to_string());
        }
        file.dispatches[dispatch_index].outcome = Some(outcome);
        {
            let task = &mut file.tasks[task_index];
            match outcome {
                DispatchOutcome::Succeeded => {
                    task.consecutive_failures = 0;
                    task.status = TaskStatus::Completed;
                    task.result = result;
                    task.failure_reason = None;
                    task.blocked_reason = None;
                    task.updated_at = now.to_string();
                }
                DispatchOutcome::Failed => {
                    task.result = result;
                    apply_failure(task, now, Some("worker_done_failed".to_string()));
                }
            }
        }
        // Build the wake inside the same mutation so completion and wake are
        // persisted together (FR-027).
        let requested_wake = {
            let task = &file.tasks[task_index];
            make_wake(task)
        };
        let wake = match requested_wake {
            Some(message) => {
                if let Some(existing) = file
                    .messages
                    .iter()
                    .find(|existing| existing.message_id == message.message_id)
                    .cloned()
                {
                    Some(existing)
                } else {
                    let mut message = message;
                    message.revision = 0;
                    file.messages.push(message.clone());
                    Some(message)
                }
            }
            None => None,
        };
        Ok(CompletionReport {
            task: file.tasks[task_index].clone(),
            wake,
            replayed: false,
        })
    })
}

fn find_wake_message(messages: &[Message], task_id: &str, dispatch_id: &str) -> Option<Message> {
    let id = format!("wake-{task_id}-{dispatch_id}");
    messages
        .iter()
        .find(|message| message.message_id == id)
        .cloned()
}

/// Settles a dispatched turn that ended without `worker_done`. Exited or
/// silently ended turns fail as `missing_worker_done` (and count toward the
/// circuit breaker); `unverifiable`/`lost` runtimes become `blocked` instead.
pub fn settle_turn_without_done(
    root: &Path,
    task_id: &str,
    dispatch_id: &str,
    settlement: TurnSettlement,
    now: &str,
) -> Result<Task, String> {
    mutate(root, |file| {
        settle_locked(file, task_id, dispatch_id, settlement, now)
    })
}

fn settle_locked(
    file: &mut OrchestrationFile,
    task_id: &str,
    dispatch_id: &str,
    settlement: TurnSettlement,
    now: &str,
) -> Result<Task, String> {
    let (task, dispatch) = current_dispatch_mut(file, task_id, dispatch_id)?;
    match settlement {
        TurnSettlement::Unverifiable => {
            task.status = TaskStatus::Blocked;
            task.blocked_reason = Some("unverifiable".to_string());
            task.updated_at = now.to_string();
            Ok(task.clone())
        }
        TurnSettlement::ExitedWithoutDone => {
            dispatch.outcome = Some(DispatchOutcome::Failed);
            apply_failure(task, now, Some("missing_worker_done".to_string()));
            Ok(task.clone())
        }
    }
}

/// Settles the active dispatch (if any) belonging to a thread whose turn just
/// ended without `worker_done` (FR-014). Idempotent: a task already completed,
/// failed, blocked or without an active dispatch returns `Ok(None)`.
pub fn settle_thread_turn(
    root: &Path,
    thread_id: &str,
    settlement: TurnSettlement,
    now: &str,
) -> Result<Option<Task>, String> {
    mutate(root, |file| {
        let Some((task_id, dispatch_id)) = file
            .dispatches
            .iter()
            .rev()
            .find(|dispatch| {
                dispatch.thread_id == thread_id
                    && dispatch.outcome.is_none()
                    && file.tasks.iter().any(|task| {
                        task.task_id == dispatch.task_id
                            && task.current_dispatch_id.as_deref()
                                == Some(dispatch.dispatch_id.as_str())
                            && task.status == TaskStatus::Dispatched
                    })
            })
            .map(|dispatch| (dispatch.task_id.clone(), dispatch.dispatch_id.clone()))
        else {
            return Ok(None);
        };
        settle_locked(file, &task_id, &dispatch_id, settlement, now).map(Some)
    })
}

/// Pending wake messages persisted for a parent thread (or all parents).
fn is_deliverable_message_kind(kind: &str) -> bool {
    matches!(kind, "wake" | "thread_send" | "thread_interrupt")
}

pub fn pending_wakes(root: &Path, parent_thread_id: Option<&str>) -> Result<Vec<Message>, String> {
    let file = load(root)?;
    Ok(file
        .messages
        .into_iter()
        .filter(|message| {
            is_deliverable_message_kind(&message.kind)
                && message.delivery_state.as_deref() == Some("pending")
                && parent_thread_id
                    .is_none_or(|parent| message.parent_thread_id.as_deref() == Some(parent))
        })
        .collect())
}

/// Atomically claims one pending wake for delivery. Returns `None` when the
/// message was already claimed/delivered, has exhausted attempts, or its
/// parent thread no longer exists (in which case it becomes `query_only`).
pub fn claim_wake(
    root: &Path,
    message_id: &str,
    mode: &str,
    now: &str,
) -> Result<Option<Message>, String> {
    if mode != "prompt" && mode != "queued" {
        return Err("wake 投递模式只能是 prompt 或 queued".to_string());
    }
    let now_epoch = now.parse::<u64>().unwrap_or(0);
    let parent_exists = |parent: &str| {
        crate::thread_store::with_locked_threads(root, |file| {
            file.threads.iter().any(|thread| thread.thread_id == parent)
        })
        .ok()
        .unwrap_or(false)
    };
    mutate(root, |file| {
        let Some(index) = file.messages.iter().position(|message| {
            message.message_id == message_id && is_deliverable_message_kind(&message.kind)
        }) else {
            return Ok(None);
        };
        match file.messages[index].delivery_state.as_deref() {
            Some("pending") => {}
            Some(current) if current.starts_with("claimed:") => {
                // FR-030 (audit 2026-12-28 A4): a claim older than the lease
                // may be re-claimed (crash recovery); a live claim is kept.
                let stale = file
                    .claims
                    .get(message_id)
                    .copied()
                    .is_none_or(|at| now_epoch.saturating_sub(at) >= CLAIM_LEASE_SECS);
                if !stale {
                    return Ok(None);
                }
            }
            _ => return Ok(None),
        }
        if let Some(parent) = file.messages[index].parent_thread_id.clone() {
            if !parent_exists(&parent) {
                file.messages[index].delivery_state = Some("query_only".to_string());
                file.claims.remove(message_id);
                return Ok(None);
            }
        }
        let attempts = file.messages[index].delivery_attempts.unwrap_or(0);
        if attempts >= MAX_WAKE_DELIVERY_ATTEMPTS {
            file.messages[index].delivery_state = Some("failed".to_string());
            file.claims.remove(message_id);
            return Ok(None);
        }
        file.messages[index].delivery_attempts = Some(attempts + 1);
        file.messages[index].delivery_state = Some(format!("claimed:{mode}"));
        file.claims.insert(message_id.to_string(), now_epoch);
        Ok(Some(file.messages[index].clone()))
    })
}

/// Records the outcome of a claimed wake. `pending` releases a failed attempt
/// for retry; `queued`/`delivered` make it terminal so it is never replayed.
pub fn ack_wake(
    root: &Path,
    message_id: &str,
    state: &str,
    now: &str,
) -> Result<Option<Message>, String> {
    if !matches!(
        state,
        "pending" | "queued" | "delivered" | "failed" | "query_only"
    ) {
        return Err("wake 状态不合法".to_string());
    }
    mutate(root, |file| {
        let Some(index) = file.messages.iter().position(|message| {
            message.message_id == message_id && is_deliverable_message_kind(&message.kind)
        }) else {
            return Ok(None);
        };
        // Only a claimed message can be acknowledged (audit A4): a terminal or
        // queued message must never be moved back to pending or rewritten.
        if file.messages[index]
            .delivery_state
            .as_deref()
            .is_none_or(|value| !value.starts_with("claimed:"))
        {
            return Ok(None);
        }
        file.messages[index].delivery_state = Some(state.to_string());
        file.claims.remove(message_id);
        if matches!(state, "queued" | "delivered") {
            file.messages[index].delivered_at = Some(now.to_string());
        }
        Ok(Some(file.messages[index].clone()))
    })
}

const MAX_DISPATCH_DELIVERY_ATTEMPTS: u32 = 3;

/// Atomically claims a dispatched attempt for execution by the UI runner.
/// Only the current dispatch of a dispatched task can be claimed; once claimed
/// it cannot be claimed concurrently, and delivered/failed attempts are final.
pub fn claim_dispatch(
    root: &Path,
    dispatch_id: &str,
    now: &str,
) -> Result<Option<Dispatch>, String> {
    let now_epoch = now.parse::<u64>().unwrap_or(0);
    mutate(root, |file| {
        let Some(dispatch_index) = file
            .dispatches
            .iter()
            .position(|dispatch| dispatch.dispatch_id == dispatch_id)
        else {
            return Ok(None);
        };
        let task_id = file.dispatches[dispatch_index].task_id.clone();
        let Some(task_index) = file.tasks.iter().position(|task| task.task_id == task_id) else {
            return Ok(None);
        };
        {
            let task = &file.tasks[task_index];
            let dispatch = &file.dispatches[dispatch_index];
            if task.current_dispatch_id.as_deref() != Some(dispatch_id)
                || task.status != TaskStatus::Dispatched
                || dispatch.outcome.is_some()
            {
                return Ok(None);
            }
            match dispatch.delivery_state.as_deref() {
                Some("delivered") | Some("failed") => return Ok(None),
                Some("claimed") => {
                    // FR-030 (audit 2026-12-28 A4): reclaim a stale lease.
                    let stale = file
                        .claims
                        .get(dispatch_id)
                        .copied()
                        .is_none_or(|at| now_epoch.saturating_sub(at) >= CLAIM_LEASE_SECS);
                    if !stale {
                        return Ok(None);
                    }
                }
                _ => {}
            }
        }
        let attempts = file.dispatches[dispatch_index]
            .delivery_attempts
            .unwrap_or(0);
        if attempts >= MAX_DISPATCH_DELIVERY_ATTEMPTS {
            file.dispatches[dispatch_index].delivery_state = Some("failed".to_string());
            file.dispatches[dispatch_index].outcome = Some(DispatchOutcome::Failed);
            file.claims.remove(dispatch_id);
            let task = &mut file.tasks[task_index];
            apply_failure(task, now, Some("dispatch_delivery_failed".to_string()));
            return Ok(None);
        }
        file.dispatches[dispatch_index].delivery_attempts = Some(attempts + 1);
        file.dispatches[dispatch_index].delivery_state = Some("claimed".to_string());
        file.claims.insert(dispatch_id.to_string(), now_epoch);
        Ok(Some(file.dispatches[dispatch_index].clone()))
    })
}

/// Records the execution delivery result for a claimed dispatch. `pending`
/// releases a failed attempt for retry; `delivered` / `failed` are terminal.
pub fn ack_dispatch(
    root: &Path,
    dispatch_id: &str,
    state: &str,
) -> Result<Option<Dispatch>, String> {
    if !matches!(state, "pending" | "delivered" | "failed") {
        return Err("dispatch 投递状态不合法".to_string());
    }
    mutate(root, |file| {
        let Some(index) = file
            .dispatches
            .iter()
            .position(|dispatch| dispatch.dispatch_id == dispatch_id)
        else {
            return Ok(None);
        };
        // Only a claimed dispatch can be acknowledged; delivered/failed are
        // terminal and cannot be regressed to pending (audit A4).
        if file.dispatches[index].delivery_state.as_deref() != Some("claimed") {
            return Ok(None);
        }
        file.dispatches[index].delivery_state = Some(state.to_string());
        file.claims.remove(dispatch_id);
        Ok(Some(file.dispatches[index].clone()))
    })
}

/// Cancels an unfinished task: a dispatched attempt records `failed` while the
/// task becomes the terminal state `canceled`. Terminal tasks cannot be
/// canceled again.
pub fn cancel_task(root: &Path, task_id: &str, now: &str) -> Result<Task, String> {
    mutate(root, |file| {
        let task_index = file
            .tasks
            .iter()
            .position(|task| task.task_id == task_id)
            .ok_or_else(|| format!("任务不存在：{task_id}"))?;
        if file.tasks[task_index].status.is_terminal() {
            return Err("任务已结束，不能取消".to_string());
        }
        let current = file.tasks[task_index].current_dispatch_id.clone();
        if let Some(dispatch_id) = current {
            if let Some(dispatch) = file
                .dispatches
                .iter_mut()
                .find(|dispatch| dispatch.dispatch_id == dispatch_id && dispatch.task_id == task_id)
            {
                if dispatch.outcome.is_none() {
                    dispatch.outcome = Some(DispatchOutcome::Failed);
                }
            }
        }
        let task = &mut file.tasks[task_index];
        task.status = TaskStatus::Canceled;
        task.blocked_reason = None;
        task.updated_at = now.to_string();
        Ok(task.clone())
    })
}

/// Records a worker/parent message (e.g. `task_ask`). Message ids are unique.
pub fn record_message(root: &Path, message: Message) -> Result<Message, String> {
    if !valid_id(&message.message_id) {
        return Err("messageId 不合法".to_string());
    }
    if let Some(task_id) = message.task_id.as_deref() {
        if !valid_id(task_id) {
            return Err("taskId 不合法".to_string());
        }
    }
    mutate(root, |file| {
        if file
            .messages
            .iter()
            .any(|existing| existing.message_id == message.message_id)
        {
            return Err("重复的 messageId".to_string());
        }
        file.messages.push(message.clone());
        Ok(message)
    })
}

/// First answer wins; repeating the same answer is idempotent, a different
/// answer reports `answer_conflict`.
pub fn answer_message(
    root: &Path,
    message_id: &str,
    answer: &str,
    answered_by: &str,
) -> Result<Message, String> {
    if answer.trim().is_empty() || answered_by.trim().is_empty() {
        return Err("回答与回答者不能为空".to_string());
    }
    mutate(root, |file| {
        let index = file
            .messages
            .iter()
            .position(|message| message.message_id == message_id)
            .ok_or_else(|| format!("消息不存在：{message_id}"))?;
        if let Some(existing) = file.messages[index].answer.as_deref() {
            if existing == answer {
                return Ok(file.messages[index].clone());
            }
            return Err("answer_conflict".to_string());
        }
        file.messages[index].answer = Some(answer.to_string());
        file.messages[index].answered_by = Some(answered_by.to_string());
        let snapshot = file.messages[index].clone();
        // FR-026 (audit 2026-12-28 A1): relay the first answer to the worker
        // thread as a persisted wake addressed to that thread.
        let worker_thread = snapshot
            .dispatch_id
            .as_deref()
            .and_then(|dispatch_id| {
                file.dispatches
                    .iter()
                    .find(|dispatch| dispatch.dispatch_id == dispatch_id)
                    .map(|dispatch| dispatch.thread_id.clone())
            })
            .or_else(|| {
                snapshot
                    .task_id
                    .as_deref()
                    .and_then(|task_id| current_worker_thread(file, task_id))
            });
        if let Some(thread_id) = worker_thread {
            let wake_id = format!("answer-{message_id}");
            if !file
                .messages
                .iter()
                .any(|message| message.message_id == wake_id)
            {
                file.messages.push(Message {
                    message_id: wake_id,
                    dispatch_id: snapshot.dispatch_id.clone(),
                    task_id: snapshot.task_id.clone(),
                    kind: "wake".to_string(),
                    body: format!(
                        "委派任务答复（来源：{answered_by}；消息 {message_id}；问题摘要：{}）\n> {}",
                        short_quote(&snapshot.body, 200),
                        answer
                    ),
                    answer: None,
                    answered_by: None,
                    parent_thread_id: Some(thread_id),
                    delivery_state: Some("pending".to_string()),
                    delivery_attempts: None,
                    delivered_at: None,
                    revision: 0,
                });
            }
        }
        Ok(snapshot)
    })
}

pub fn create_gate(root: &Path, gate: Gate) -> Result<Gate, String> {
    if !valid_id(&gate.gate_id) || !valid_id(&gate.task_id) {
        return Err("gateId 或 taskId 不合法".to_string());
    }
    if gate.question.trim().is_empty() {
        return Err("决策门问题不能为空".to_string());
    }
    mutate(root, |file| {
        if file
            .gates
            .iter()
            .any(|existing| existing.gate_id == gate.gate_id)
        {
            return Err("重复的 gateId".to_string());
        }
        if !file.tasks.iter().any(|task| task.task_id == gate.task_id) {
            return Err(format!("任务不存在：{}", gate.task_id));
        }
        let gate = Gate {
            resolution: None,
            answered_by: None,
            ..gate
        };
        file.gates.push(gate.clone());
        Ok(gate)
    })
}

/// First resolution wins; repeating the same answer is idempotent, a different
/// answer reports `answer_conflict`. Permission approvals are not gates and
/// have no MCP tool.
pub fn resolve_gate(
    root: &Path,
    gate_id: &str,
    answer: &str,
    answered_by: &str,
) -> Result<Gate, String> {
    if answer.trim().is_empty() || answered_by.trim().is_empty() {
        return Err("决议与回答者不能为空".to_string());
    }
    mutate(root, |file| {
        let index = file
            .gates
            .iter()
            .position(|gate| gate.gate_id == gate_id)
            .ok_or_else(|| format!("决策门不存在：{gate_id}"))?;
        if let Some(existing) = file.gates[index].resolution.as_deref() {
            if existing == answer {
                return Ok(file.gates[index].clone());
            }
            return Err("answer_conflict".to_string());
        }
        if !file.gates[index].options.is_empty()
            && !file.gates[index]
                .options
                .iter()
                .any(|option| option == answer)
        {
            return Err("决议不在选项中".to_string());
        }
        file.gates[index].resolution = Some(answer.to_string());
        file.gates[index].answered_by = Some(answered_by.to_string());
        let snapshot = file.gates[index].clone();
        // FR-026 (audit 2026-12-28 A1): relay the first resolution to the
        // worker thread as a persisted wake addressed to that thread.
        if let Some(thread_id) = current_worker_thread(file, &snapshot.task_id) {
            let wake_id = format!("gate-answer-{gate_id}");
            if !file
                .messages
                .iter()
                .any(|message| message.message_id == wake_id)
            {
                file.messages.push(Message {
                    message_id: wake_id,
                    dispatch_id: None,
                    task_id: Some(snapshot.task_id.clone()),
                    kind: "wake".to_string(),
                    body: format!(
                        "委派任务决策门决议（来源：{answered_by}；决策门 {gate_id}；问题摘要：{}）\n> {}",
                        short_quote(&snapshot.question, 200),
                        answer
                    ),
                    answer: None,
                    answered_by: None,
                    parent_thread_id: Some(thread_id),
                    delivery_state: Some("pending".to_string()),
                    delivery_attempts: None,
                    delivered_at: None,
                    revision: 0,
                });
            }
        }
        Ok(snapshot)
    })
}

/// Thread currently responsible for a task (current dispatch, else the latest
/// dispatch), used as the target of answer/gate wake relays (FR-026).
fn current_worker_thread(file: &OrchestrationFile, task_id: &str) -> Option<String> {
    let task = file.tasks.iter().find(|task| task.task_id == task_id)?;
    if let Some(dispatch_id) = task.current_dispatch_id.as_deref() {
        if let Some(dispatch) = file
            .dispatches
            .iter()
            .find(|dispatch| dispatch.dispatch_id == dispatch_id)
        {
            return Some(dispatch.thread_id.clone());
        }
    }
    file.dispatches
        .iter()
        .rev()
        .find(|dispatch| dispatch.task_id == task_id)
        .map(|dispatch| dispatch.thread_id.clone())
}

fn short_quote(value: &str, max_chars: usize) -> String {
    let mut text: String = value.chars().take(max_chars).collect();
    if value.chars().count() > max_chars {
        text.push('…');
    }
    text
}

/// Creates the orchestration task + dispatch for one collaboration stage
/// (FR-009). The parent thread and stage thread are upserted by the UI before
/// the stage starts; the creation helper only validates identifiers and never
/// reads `thread_store`. Stages run serially, so the default delegation limits
/// (which count non-terminal children of the parent and currently dispatched
/// tasks) admit one active stage at a time without rejecting a long run.
#[allow(clippy::too_many_arguments)]
pub fn collaboration_start(
    root: &Path,
    task_id: &str,
    dispatch_id: &str,
    parent_thread_id: &str,
    spec: &str,
    backend_id: &str,
    thread_id: &str,
    requested: Option<String>,
    effective: Option<String>,
) -> Result<Task, String> {
    let idempotency_key = format!("{task_id}:{dispatch_id}");
    create_dispatched_task_limited(
        root,
        task_id,
        spec,
        Some(parent_thread_id.to_string()),
        None,
        Vec::new(),
        dispatch_id,
        backend_id,
        thread_id,
        &idempotency_key,
        requested,
        effective,
        &crate::thread_store::now_iso(),
        &DelegateLimits::default(),
    )?;
    load(root)?
        .tasks
        .into_iter()
        .find(|task| task.task_id == task_id)
        .ok_or_else(|| format!("任务不存在：{task_id}"))
}

/// Records the terminal outcome of a collaboration stage dispatch (FR-009).
/// Completion replay and non-dispatched rejection keep `complete_dispatch`'s
/// existing contract.
pub fn collaboration_finish(
    root: &Path,
    task_id: &str,
    dispatch_id: &str,
    outcome: &str,
    result: Option<String>,
) -> Result<Task, String> {
    let outcome = match outcome {
        "succeeded" => DispatchOutcome::Succeeded,
        "failed" => DispatchOutcome::Failed,
        _ => return Err("outcome 只能是 succeeded 或 failed".to_string()),
    };
    complete_dispatch(
        root,
        task_id,
        dispatch_id,
        outcome,
        result,
        &crate::thread_store::now_iso(),
    )
}

/// Cancels an unfinished collaboration stage task (FR-009); terminal tasks
/// surface `cancel_task`'s existing error.
pub fn collaboration_cancel(root: &Path, task_id: &str) -> Result<Task, String> {
    cancel_task(root, task_id, &crate::thread_store::now_iso())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn orchestration_collaboration_start(
    task_id: String,
    dispatch_id: String,
    parent_thread_id: String,
    spec: String,
    backend_id: String,
    thread_id: String,
    requested: Option<String>,
    effective: Option<String>,
) -> Result<Task, String> {
    collaboration_start(
        &crate::data_root()?,
        &task_id,
        &dispatch_id,
        &parent_thread_id,
        &spec,
        &backend_id,
        &thread_id,
        requested,
        effective,
    )
}

#[tauri::command]
pub fn orchestration_collaboration_finish(
    task_id: String,
    dispatch_id: String,
    outcome: String,
    result: Option<String>,
) -> Result<Task, String> {
    collaboration_finish(
        &crate::data_root()?,
        &task_id,
        &dispatch_id,
        &outcome,
        result,
    )
}

#[tauri::command]
pub fn orchestration_collaboration_cancel(task_id: String) -> Result<Task, String> {
    collaboration_cancel(&crate::data_root()?, &task_id)
}

#[tauri::command]
pub fn orchestration_list() -> Result<OrchestrationFile, String> {
    load(&crate::data_root()?)
}

/// Incremental read-model payload for task subscriptions (FR-023). When
/// `reset` is true the caller must replace its local state with the full sets
/// in this payload; otherwise it merges entities by id.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrchestrationChanges {
    pub revision: u64,
    pub pruned_at_revision: u64,
    pub reset: bool,
    pub tasks: Vec<Task>,
    pub dispatches: Vec<Dispatch>,
    pub messages: Vec<Message>,
    pub gates: Vec<Gate>,
}

pub fn changes_since(root: &Path, since: u64) -> Result<OrchestrationChanges, String> {
    let file = load(root)?;
    if since == 0 || since > file.revision || since < file.pruned_at_revision {
        return Ok(OrchestrationChanges {
            revision: file.revision,
            pruned_at_revision: file.pruned_at_revision,
            reset: true,
            tasks: file.tasks,
            dispatches: file.dispatches,
            messages: file.messages,
            gates: file.gates,
        });
    }
    Ok(OrchestrationChanges {
        revision: file.revision,
        pruned_at_revision: file.pruned_at_revision,
        reset: false,
        tasks: file
            .tasks
            .into_iter()
            .filter(|task| task.revision > since)
            .collect(),
        dispatches: file
            .dispatches
            .into_iter()
            .filter(|dispatch| dispatch.revision > since)
            .collect(),
        messages: file
            .messages
            .into_iter()
            .filter(|message| message.revision > since)
            .collect(),
        gates: file
            .gates
            .into_iter()
            .filter(|gate| gate.revision > since)
            .collect(),
    })
}

#[tauri::command]
pub fn orchestration_changes(since: u64) -> Result<OrchestrationChanges, String> {
    changes_since(&crate::data_root()?, since)
}

/// Convert a turn-end reason + runtime liveness into the settlement rule:
/// unverifiable/lost runtimes block instead of failing; only an actual exit
/// proof or normal turn end counts as missing_worker_done.
pub fn settlement_for_turn_end(
    reason: &str,
    liveness: crate::backend_runtime::Liveness,
) -> TurnSettlement {
    match reason {
        "disconnected" | "lost" | "unverifiable" | "error" => {
            if liveness == crate::backend_runtime::Liveness::Exited {
                TurnSettlement::ExitedWithoutDone
            } else {
                TurnSettlement::Unverifiable
            }
        }
        _ => TurnSettlement::ExitedWithoutDone,
    }
}

/// Called by the UI when a turn ends (normal completion, cancel, error or
/// transport disconnect) so a dispatch without `worker_done` is settled as
/// `missing_worker_done` unless the runtime is unverifiable.
#[tauri::command]
pub fn orchestration_settle_turn(
    thread_id: String,
    reason: Option<String>,
    state: tauri::State<'_, crate::goose::BackendState>,
) -> Result<Option<Task>, String> {
    let root = crate::data_root()?;
    let file = load(&root)?;
    let Some(dispatch) = file.dispatches.iter().rev().find(|dispatch| {
        dispatch.thread_id == thread_id
            && dispatch.outcome.is_none()
            && file.tasks.iter().any(|task| {
                task.task_id == dispatch.task_id
                    && task.current_dispatch_id.as_deref() == Some(dispatch.dispatch_id.as_str())
                    && task.status == TaskStatus::Dispatched
            })
    }) else {
        return Ok(None);
    };
    let liveness = state.runtime_snapshot(&dispatch.backend_id).liveness;
    let settlement = settlement_for_turn_end(reason.as_deref().unwrap_or("completed"), liveness);
    settle_thread_turn(
        &root,
        &thread_id,
        settlement,
        &crate::thread_store::now_iso(),
    )
}

#[tauri::command]
pub fn orchestration_answer_gate(gate_id: String, answer: String) -> Result<Gate, String> {
    resolve_gate(&crate::data_root()?, &gate_id, &answer, "user")
}

#[tauri::command]
pub fn orchestration_answer_ask(message_id: String, answer: String) -> Result<Message, String> {
    answer_message(&crate::data_root()?, &message_id, &answer, "user")
}

#[tauri::command]
pub fn orchestration_claim_dispatch(dispatch_id: String) -> Result<Option<Dispatch>, String> {
    crate::features::require(crate::features::SIDUO_MCP)?;
    claim_dispatch(
        &crate::data_root()?,
        &dispatch_id,
        &crate::thread_store::now_iso(),
    )
}

#[tauri::command]
pub fn orchestration_ack_dispatch(
    dispatch_id: String,
    state: String,
) -> Result<Option<Dispatch>, String> {
    crate::features::require(crate::features::SIDUO_MCP)?;
    ack_dispatch(&crate::data_root()?, &dispatch_id, &state)
}

#[tauri::command]
pub fn orchestration_claim_wake(
    message_id: String,
    mode: String,
) -> Result<Option<Message>, String> {
    claim_wake(
        &crate::data_root()?,
        &message_id,
        &mode,
        &crate::thread_store::now_iso(),
    )
}

#[tauri::command]
pub fn orchestration_ack_wake(
    message_id: String,
    state: String,
) -> Result<Option<Message>, String> {
    ack_wake(
        &crate::data_root()?,
        &message_id,
        &state,
        &crate::thread_store::now_iso(),
    )
}

/// Persistent delegation allowlist (`orchestration-policy.json`, FR-013).
/// Every target defaults to `delegable: false`; the UI must opt a backend in
/// explicitly before Siduo MCP `delegate_task` can route to it.
pub const POLICY_FILE: &str = "orchestration-policy.json";
pub const POLICY_VERSION: u32 = 1;
const POLICY_CORRUPT_PREFIX: &str = "orchestration-policy.corrupt-";
pub const MAX_POLICY_TARGETS: usize = 32;
pub const MAX_POLICY_MODELS: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DelegatePolicyTarget {
    pub backend_id: String,
    #[serde(default)]
    pub trusted: bool,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub delegable: bool,
    #[serde(default)]
    pub models: Vec<String>,
}

fn default_max_children() -> usize {
    crate::siduo_mcp::MAX_CHILDREN
}

fn default_max_depth() -> usize {
    crate::siduo_mcp::MAX_DEPTH
}

fn default_max_concurrency() -> usize {
    crate::siduo_mcp::MAX_CONCURRENCY
}

/// Configurable delegation limits (FR-014). Defaults remain 8 / 2 / 4.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DelegateLimits {
    #[serde(default = "default_max_children")]
    pub max_children: usize,
    #[serde(default = "default_max_depth")]
    pub max_depth: usize,
    #[serde(default = "default_max_concurrency")]
    pub max_concurrency: usize,
}

impl Default for DelegateLimits {
    fn default() -> Self {
        Self {
            max_children: default_max_children(),
            max_depth: default_max_depth(),
            max_concurrency: default_max_concurrency(),
        }
    }
}

fn validate_limits(limits: &DelegateLimits) -> Result<(), String> {
    if !(1..=32).contains(&limits.max_children) {
        return Err("最大子线程数必须在 1–32 之间".to_string());
    }
    if !(1..=8).contains(&limits.max_depth) {
        return Err("最大委派深度必须在 1–8 之间".to_string());
    }
    if !(1..=16).contains(&limits.max_concurrency) {
        return Err("最大并发委派数必须在 1–16 之间".to_string());
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DelegatePolicyFile {
    pub version: u32,
    #[serde(default)]
    pub targets: Vec<DelegatePolicyTarget>,
    #[serde(default)]
    pub limits: DelegateLimits,
    /// Explicit opt-in for Siduo MCP cross-backend thread operations
    /// (FR-013). Defaults off; each request re-checks this policy flag.
    #[serde(default)]
    pub allow_cross_backend_threads: bool,
}

impl Default for DelegatePolicyFile {
    fn default() -> Self {
        Self {
            version: POLICY_VERSION,
            targets: Vec::new(),
            limits: DelegateLimits::default(),
            allow_cross_backend_threads: false,
        }
    }
}

pub fn policy_path(root: &Path) -> PathBuf {
    root.join(POLICY_FILE)
}

fn valid_policy_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
}

pub fn load_policy(root: &Path) -> Result<DelegatePolicyFile, String> {
    let path = policy_path(root);
    match crate::persist::load_json::<DelegatePolicyFile>(&path, MAX_BYTES, POLICY_CORRUPT_PREFIX)?
    {
        Some(file) if file.version == POLICY_VERSION => Ok(file),
        Some(file) => Err(format!(
            "{} 的版本 {} 不受支持",
            path.display(),
            file.version
        )),
        None => Ok(DelegatePolicyFile::default()),
    }
}

pub fn save_policy(
    root: &Path,
    targets: Vec<DelegatePolicyTarget>,
) -> Result<DelegatePolicyFile, String> {
    save_policy_config(root, targets, DelegateLimits::default(), false)
}

pub fn save_policy_with_limits(
    root: &Path,
    targets: Vec<DelegatePolicyTarget>,
    limits: DelegateLimits,
) -> Result<DelegatePolicyFile, String> {
    save_policy_config(root, targets, limits, false)
}

pub fn save_policy_config(
    root: &Path,
    targets: Vec<DelegatePolicyTarget>,
    limits: DelegateLimits,
    allow_cross_backend_threads: bool,
) -> Result<DelegatePolicyFile, String> {
    validate_limits(&limits)?;
    if targets.len() > MAX_POLICY_TARGETS {
        return Err(format!("编排策略最多允许 {MAX_POLICY_TARGETS} 个后端"));
    }
    let mut seen = std::collections::HashSet::new();
    let mut normalized = Vec::with_capacity(targets.len());
    for mut target in targets {
        if !valid_policy_id(&target.backend_id) {
            return Err("编排策略中的后端标识不合法".to_string());
        }
        if !seen.insert(target.backend_id.clone()) {
            return Err(format!("编排策略中重复的后端：{}", target.backend_id));
        }
        if target.models.len() > MAX_POLICY_MODELS {
            return Err(format!(
                "{} 的模型清单超过 {MAX_POLICY_MODELS} 项",
                target.backend_id
            ));
        }
        let mut models = Vec::new();
        for model in target.models {
            let trimmed = model.trim();
            if trimmed.is_empty() {
                continue;
            }
            if trimmed.len() > 128 || !models.iter().any(|existing: &String| existing == trimmed) {
                if trimmed.len() > 128 {
                    return Err("模型标识过长".to_string());
                }
                models.push(trimmed.to_string());
            }
        }
        target.models = models;
        normalized.push(target);
    }
    let file = DelegatePolicyFile {
        version: POLICY_VERSION,
        targets: normalized,
        limits,
        allow_cross_backend_threads,
    };
    crate::persist::save_json(&policy_path(root), &file, MAX_BYTES)?;
    Ok(file)
}

#[tauri::command]
pub fn orchestration_policy_get() -> Result<DelegatePolicyFile, String> {
    load_policy(&crate::data_root()?)
}

#[tauri::command]
pub fn orchestration_policy_set(
    targets: Vec<DelegatePolicyTarget>,
    limits: Option<DelegateLimits>,
    allow_cross_backend_threads: Option<bool>,
) -> Result<DelegatePolicyFile, String> {
    crate::features::require(crate::features::SIDUO_MCP)?;
    let root = crate::data_root()?;
    let existing = load_policy(&root).ok();
    let limits = limits
        .or_else(|| existing.as_ref().map(|policy| policy.limits.clone()))
        .unwrap_or_default();
    let allow_cross_backend_threads = allow_cross_backend_threads
        .or_else(|| existing.map(|policy| policy.allow_cross_backend_threads))
        .unwrap_or(false);
    save_policy_config(&root, targets, limits, allow_cross_backend_threads)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "siduo-orch-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn policy_defaults_to_empty_and_round_trips_explicit_targets() {
        let root = temp_root("policy");
        let empty = load_policy(&root).unwrap();
        assert!(empty.targets.is_empty());
        let saved = save_policy(
            &root,
            vec![DelegatePolicyTarget {
                backend_id: "claude-code".to_string(),
                trusted: true,
                enabled: true,
                delegable: true,
                models: vec![" sonnet ".to_string(), "sonnet".to_string(), "".to_string()],
            }],
        )
        .unwrap();
        assert_eq!(saved.targets[0].models, vec!["sonnet".to_string()]);
        let loaded = load_policy(&root).unwrap();
        assert_eq!(loaded, saved);
        assert!(save_policy(
            &root,
            vec![DelegatePolicyTarget {
                backend_id: "../evil".to_string(),
                trusted: true,
                enabled: true,
                delegable: true,
                models: Vec::new(),
            }]
        )
        .is_err());
    }

    #[test]
    fn policy_limits_default_round_trip_and_validate_bounds() {
        let root = temp_root("policy-limits");
        let empty = load_policy(&root).unwrap();
        assert_eq!(
            empty.limits,
            DelegateLimits {
                max_children: crate::siduo_mcp::MAX_CHILDREN,
                max_depth: crate::siduo_mcp::MAX_DEPTH,
                max_concurrency: crate::siduo_mcp::MAX_CONCURRENCY,
            }
        );

        // Older policy files without a limits block load the documented defaults.
        crate::persist::save_json(
            &policy_path(&root),
            &serde_json::json!({ "version": POLICY_VERSION, "targets": [] }),
            MAX_BYTES,
        )
        .unwrap();
        assert_eq!(
            load_policy(&root).unwrap().limits,
            DelegateLimits::default()
        );

        let custom = DelegateLimits {
            max_children: 2,
            max_depth: 1,
            max_concurrency: 1,
        };
        let saved = save_policy_with_limits(&root, Vec::new(), custom.clone()).unwrap();
        assert_eq!(saved.limits, custom);
        assert!(!saved.allow_cross_backend_threads);
        assert_eq!(load_policy(&root).unwrap().limits, custom);
        let cross = save_policy_config(&root, Vec::new(), custom.clone(), true).unwrap();
        assert!(cross.allow_cross_backend_threads);
        assert!(load_policy(&root).unwrap().allow_cross_backend_threads);

        for bad in [
            DelegateLimits {
                max_children: 0,
                ..custom.clone()
            },
            DelegateLimits {
                max_depth: 99,
                ..custom.clone()
            },
            DelegateLimits {
                max_concurrency: 0,
                ..custom
            },
        ] {
            assert!(save_policy_with_limits(&root, Vec::new(), bad).is_err());
        }
    }

    #[test]
    fn policy_corrupt_file_is_backed_up_and_treated_as_empty() {
        let root = temp_root("policy-corrupt");
        fs::write(policy_path(&root), b"{not-json").unwrap();
        assert!(load_policy(&root).is_err());
        // The MCP server fails closed to an empty allowlist on corrupt policy.
        assert!(crate::siduo_mcp::load_delegate_targets(&root).is_empty());
        let backups = fs::read_dir(&root)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(POLICY_CORRUPT_PREFIX)
            })
            .count();
        assert_eq!(backups, 1);
    }

    fn dispatch_ready(
        root: &Path,
        task_id: &str,
        dispatch_id: &str,
        key: &str,
    ) -> Result<Dispatch, String> {
        mark_ready(root, task_id, "2")?;
        dispatch_task(
            root,
            dispatch_id,
            task_id,
            "claude-code",
            "child-thread",
            key,
            Some("requested-model".to_string()),
            Some("effective-model".to_string()),
            "3",
        )
    }

    #[test]
    fn task_moves_pending_ready_dispatched_completed_and_replays_duplicate_reports() {
        let root = temp_root("lifecycle");
        let task = create_task(&root, "t1", "do work", Some("parent".to_string()), "1").unwrap();
        assert_eq!(task.status, TaskStatus::Pending);
        // Dispatching before ready is rejected.
        assert!(
            dispatch_task(&root, "d1", "t1", "claude", "child", "k1", None, None, "2").is_err()
        );
        let dispatch = dispatch_ready(&root, "t1", "d1", "k1").unwrap();
        assert_eq!(dispatch.attempt, 1);
        assert_eq!(dispatch.requested.as_deref(), Some("requested-model"));
        assert_eq!(dispatch.effective.as_deref(), Some("effective-model"));
        let task = complete_dispatch(
            &root,
            "t1",
            "d1",
            DispatchOutcome::Succeeded,
            Some("done".to_string()),
            "4",
        )
        .unwrap();
        assert_eq!(task.status, TaskStatus::Completed);
        assert_eq!(task.result.as_deref(), Some("done"));

        // A duplicate report is an idempotent replay of the first result; a
        // mismatched pair is still rejected.
        let replay =
            complete_dispatch(&root, "t1", "d1", DispatchOutcome::Succeeded, None, "5").unwrap();
        assert_eq!(replay.status, TaskStatus::Completed);
        assert_eq!(replay.result.as_deref(), Some("done"));
        assert!(
            complete_dispatch(&root, "t2", "d1", DispatchOutcome::Succeeded, None, "5").is_err()
        );
        // Duplicate dispatch idempotency key is rejected on retry.
        let file = load(&root).unwrap();
        assert_eq!(file.tasks.len(), 1);
        assert_eq!(file.dispatches.len(), 1);
        fs::remove_dir_all(root).ok();
    }

    /// Audit 2026-12-28 FR-025: failed orchestration edits must not persist or
    /// advance the revision; only successful edits save and bump revision.
    #[test]
    fn failed_mutations_do_not_persist_or_advance_revision() {
        let root = temp_root("failed-mutations");
        create_task(&root, "t1", "work", None, "1").unwrap();
        mark_ready(&root, "t1", "2").unwrap();
        dispatch_task(
            &root,
            "d1",
            "t1",
            "backend-a",
            "thread-1",
            "key-1",
            None,
            None,
            "3",
        )
        .unwrap();
        let before = load(&root).unwrap();
        assert_eq!(before.tasks[0].status, TaskStatus::Dispatched);
        assert!(before.revision > 0);

        // mark_ready on a dispatched task is a business error.
        let error = mark_ready(&root, "t1", "4").unwrap_err();
        assert!(error.contains("不能转为 ready"), "{error}");
        assert_eq!(load(&root).unwrap(), before);

        // Duplicate dispatch identity / task identity are business errors.
        let error = dispatch_task(
            &root,
            "d1",
            "t1",
            "backend-a",
            "thread-1",
            "key-2",
            None,
            None,
            "5",
        )
        .unwrap_err();
        assert!(error.contains("重复的 dispatchId"), "{error}");
        assert_eq!(load(&root).unwrap(), before);

        let error = create_dispatched_task(
            &root,
            "t9",
            "spec",
            None,
            None,
            vec![],
            "d1",
            "backend-a",
            "thread-9",
            "key-9",
            None,
            None,
            "6",
        )
        .unwrap_err();
        assert!(error.contains("重复的 dispatchId"), "{error}");
        assert_eq!(load(&root).unwrap(), before);

        let error = create_task(&root, "t1", "again", None, "7").unwrap_err();
        assert!(error.contains("任务已存在"), "{error}");
        assert_eq!(load(&root).unwrap(), before);

        let error = resolve_gate(&root, "missing-gate", "yes", "user").unwrap_err();
        assert!(error.contains("决策门不存在"), "{error}");
        assert_eq!(load(&root).unwrap(), before);

        // A successful edit still persists and advances the global revision.
        let done = complete_dispatch(
            &root,
            "t1",
            "d1",
            DispatchOutcome::Succeeded,
            Some("done".to_string()),
            "8",
        )
        .unwrap();
        assert_eq!(done.status, TaskStatus::Completed);
        let after = load(&root).unwrap();
        assert!(after.revision > before.revision);
        assert_eq!(after.tasks[0].status, TaskStatus::Completed);
        assert!(after.tasks[0].revision > before.tasks[0].revision);
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn task_v2_terminal_states_context_chain_and_circuit_breaker() {
        let root = temp_root("circuit-v2");
        create_task(&root, "t1", "work", Some("p1".to_string()), "1").unwrap();
        let t1 = load(&root).unwrap().tasks[0].clone();
        assert_eq!(t1.context_id, "p1");
        assert_eq!(t1.reference_task_ids, Vec::<String>::new());
        dispatch_ready(&root, "t1", "d1", "k1").unwrap();
        let task =
            complete_dispatch(&root, "t1", "d1", DispatchOutcome::Failed, None, "4").unwrap();
        assert_eq!(task.status, TaskStatus::Failed);
        assert_eq!(task.consecutive_failures, 1);
        // Failed is terminal: no re-ready, no re-dispatch, no cancel.
        assert!(mark_ready(&root, "t1", "5").is_err());
        assert!(
            dispatch_task(&root, "d2", "t1", "claude", "child", "k2", None, None, "5").is_err()
        );
        assert!(cancel_task(&root, "t1", "5").is_err());

        // A refinement/retry is a NEW task in the same context referencing t1;
        // it inherits the failure count so the circuit breaker survives.
        create_dispatched_task(
            &root,
            "t2",
            "work2",
            Some("p1".to_string()),
            Some("p1".to_string()),
            vec!["t1".to_string()],
            "d3",
            "claude",
            "child2",
            "k3",
            None,
            None,
            "6",
        )
        .unwrap();
        let t2 = load(&root)
            .unwrap()
            .tasks
            .into_iter()
            .find(|task| task.task_id == "t2")
            .unwrap();
        assert_eq!(t2.context_id, "p1");
        assert_eq!(t2.reference_task_ids, vec!["t1".to_string()]);
        assert_eq!(t2.consecutive_failures, 1);
        let task2 =
            complete_dispatch(&root, "t2", "d3", DispatchOutcome::Failed, None, "7").unwrap();
        assert_eq!(task2.status, TaskStatus::Failed);
        assert_eq!(task2.consecutive_failures, 2);

        create_dispatched_task(
            &root,
            "t3",
            "work3",
            Some("p1".to_string()),
            None,
            vec!["t2".to_string()],
            "d4",
            "claude",
            "child3",
            "k4",
            None,
            None,
            "8",
        )
        .unwrap();
        let blocked =
            complete_dispatch(&root, "t3", "d4", DispatchOutcome::Failed, None, "9").unwrap();
        assert_eq!(blocked.status, TaskStatus::Blocked);
        assert_eq!(blocked.blocked_reason.as_deref(), Some("circuit_open"));
        // Blocked is recoverable, not terminal; cancel produces terminal canceled.
        let ready = mark_ready(&root, "t3", "10").unwrap();
        assert_eq!(ready.status, TaskStatus::Ready);
        let canceled = cancel_task(&root, "t3", "11").unwrap();
        assert_eq!(canceled.status, TaskStatus::Canceled);
        assert!(mark_ready(&root, "t3", "12").is_err());
        assert!(cancel_task(&root, "t3", "12").is_err());
        assert!(TaskStatus::WaitingInput.can_become_ready());
        assert!(TaskStatus::WaitingAuth.can_become_ready());
        assert!(!TaskStatus::Completed.can_become_ready());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn missing_worker_done_fails_but_unverifiable_blocks_without_failure_count() {
        let root = temp_root("settle");
        create_task(&root, "t1", "work", None, "1").unwrap();
        dispatch_ready(&root, "t1", "d1", "k1").unwrap();
        let task =
            settle_turn_without_done(&root, "t1", "d1", TurnSettlement::Unverifiable, "4").unwrap();
        assert_eq!(task.status, TaskStatus::Blocked);
        assert_eq!(task.blocked_reason.as_deref(), Some("unverifiable"));
        assert_eq!(task.consecutive_failures, 0);
        // A blocked task does not accept further reports.
        assert!(
            complete_dispatch(&root, "t1", "d1", DispatchOutcome::Succeeded, None, "5").is_err()
        );

        create_task(&root, "t2", "work", None, "1").unwrap();
        dispatch_ready(&root, "t2", "d2", "k2").unwrap();
        let task =
            settle_turn_without_done(&root, "t2", "d2", TurnSettlement::ExitedWithoutDone, "4")
                .unwrap();
        assert_eq!(task.status, TaskStatus::Failed);
        assert_eq!(task.failure_reason.as_deref(), Some("missing_worker_done"));
        let file = load(&root).unwrap();
        let dispatch = file
            .dispatches
            .iter()
            .find(|dispatch| dispatch.dispatch_id == "d2")
            .unwrap();
        assert_eq!(dispatch.outcome, Some(DispatchOutcome::Failed));
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn settle_thread_turn_finds_active_dispatch_and_maps_liveness_rules() {
        let root = temp_root("settle-thread");
        create_task(&root, "t1", "work", Some("p1".to_string()), "1").unwrap();
        mark_ready(&root, "t1", "2").unwrap();
        dispatch_task(&root, "d1", "t1", "codex", "c1", "k1", None, None, "2").unwrap();
        // A different thread's turn end does not touch this dispatch.
        assert!(
            settle_thread_turn(&root, "other", TurnSettlement::ExitedWithoutDone, "3")
                .unwrap()
                .is_none()
        );
        let settled = settle_thread_turn(&root, "c1", TurnSettlement::Unverifiable, "3")
            .unwrap()
            .expect("active dispatch is settled");
        assert_eq!(settled.status, TaskStatus::Blocked);
        assert_eq!(settled.blocked_reason.as_deref(), Some("unverifiable"));
        // Idempotent: a second turn end does not mutate or fail a blocked task.
        assert!(
            settle_thread_turn(&root, "c1", TurnSettlement::ExitedWithoutDone, "4")
                .unwrap()
                .is_none()
        );

        create_task(&root, "t2", "work", Some("p1".to_string()), "1").unwrap();
        mark_ready(&root, "t2", "2").unwrap();
        dispatch_task(&root, "d2", "t2", "codex", "c2", "k2", None, None, "2").unwrap();
        let settled = settle_thread_turn(&root, "c2", TurnSettlement::ExitedWithoutDone, "3")
            .unwrap()
            .unwrap();
        assert_eq!(settled.status, TaskStatus::Failed);
        assert_eq!(
            settled.failure_reason.as_deref(),
            Some("missing_worker_done")
        );

        use crate::backend_runtime::Liveness;
        assert_eq!(
            settlement_for_turn_end("completed", Liveness::Live),
            TurnSettlement::ExitedWithoutDone
        );
        assert_eq!(
            settlement_for_turn_end("disconnected", Liveness::Unverifiable),
            TurnSettlement::Unverifiable
        );
        assert_eq!(
            settlement_for_turn_end("disconnected", Liveness::Exited),
            TurnSettlement::ExitedWithoutDone
        );
        assert_eq!(
            settlement_for_turn_end("error", Liveness::Live),
            TurnSettlement::Unverifiable
        );
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn dispatch_delivery_claims_once_releases_for_retry_and_caps_attempts() {
        let root = temp_root("dispatch-delivery");
        create_task(&root, "t1", "do work", Some("p1".to_string()), "1").unwrap();
        mark_ready(&root, "t1", "2").unwrap();
        dispatch_task(
            &root, "d1", "t1", "codex", "child1", "key-1", None, None, "3",
        )
        .unwrap();
        let claimed = claim_dispatch(&root, "d1", "4").unwrap().unwrap();
        assert_eq!(claimed.delivery_state.as_deref(), Some("claimed"));
        assert_eq!(claimed.delivery_attempts, Some(1));
        assert!(claim_dispatch(&root, "d1", "5").unwrap().is_none());
        let released = ack_dispatch(&root, "d1", "pending").unwrap().unwrap();
        assert_eq!(released.delivery_state.as_deref(), Some("pending"));
        let again = claim_dispatch(&root, "d1", "6").unwrap().unwrap();
        assert_eq!(again.delivery_attempts, Some(2));
        let delivered = ack_dispatch(&root, "d1", "delivered").unwrap().unwrap();
        assert_eq!(delivered.delivery_state.as_deref(), Some("delivered"));
        assert!(claim_dispatch(&root, "d1", "7").unwrap().is_none());
        assert!(ack_dispatch(&root, "d1", "weird").is_err());

        create_task(&root, "t2", "retry work", None, "8").unwrap();
        mark_ready(&root, "t2", "9").unwrap();
        dispatch_task(&root, "d2", "t2", "codex", "child2", "k2", None, None, "10").unwrap();
        for (attempt, now) in [(1, "11"), (2, "12"), (3, "13")] {
            let claimed = claim_dispatch(&root, "d2", now).unwrap().unwrap();
            assert_eq!(claimed.delivery_attempts, Some(attempt));
            ack_dispatch(&root, "d2", "pending").unwrap();
        }
        assert!(claim_dispatch(&root, "d2", "14").unwrap().is_none());
        let file = load(&root).unwrap();
        let task = file.tasks.iter().find(|task| task.task_id == "t2").unwrap();
        assert_eq!(task.status, TaskStatus::Failed);
        assert_eq!(
            task.failure_reason.as_deref(),
            Some("dispatch_delivery_failed")
        );
        let dispatch = file
            .dispatches
            .iter()
            .find(|d| d.dispatch_id == "d2")
            .unwrap();
        assert_eq!(dispatch.delivery_state.as_deref(), Some("failed"));
        assert_eq!(dispatch.outcome, Some(DispatchOutcome::Failed));
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn wake_outbox_claims_once_and_fails_closed_for_missing_parent() {
        let root = temp_root("wake-outbox");
        let parent = crate::thread_store::SiduoThread {
            thread_id: "p1".to_string(),
            backend_id: "bundled".to_string(),
            acp_session_id: Some("s1".to_string()),
            workspace: "C:\\work".to_string(),
            workspace_scope: "local".to_string(),
            host_id: "local".to_string(),
            title: "Parent".to_string(),
            relation: crate::thread_store::ThreadRelation::Main,
            parent_thread_id: None,
            permission_mode: None,
            isolation: Some(crate::thread_store::ThreadIsolation::Shared),
            handoff: None,
            created_at: "1".to_string(),
            updated_at: "1".to_string(),
        };
        crate::thread_store::upsert(&root, parent).unwrap();
        let wake = |id: &str, parent: Option<&str>| Message {
            message_id: id.to_string(),
            dispatch_id: Some("d1".to_string()),
            task_id: Some("t1".to_string()),
            kind: "wake".to_string(),
            body: "[system] done".to_string(),
            answer: None,
            answered_by: None,
            parent_thread_id: parent.map(str::to_string),
            delivery_state: Some("pending".to_string()),
            delivery_attempts: None,
            delivered_at: None,
            revision: 0,
        };
        record_message(&root, wake("w1", Some("p1"))).unwrap();
        record_message(&root, wake("w2", Some("deleted-parent"))).unwrap();
        assert_eq!(pending_wakes(&root, Some("p1")).unwrap().len(), 1);
        assert_eq!(pending_wakes(&root, None).unwrap().len(), 2);

        let claimed = claim_wake(&root, "w1", "prompt", "5").unwrap().unwrap();
        assert_eq!(claimed.delivery_state.as_deref(), Some("claimed:prompt"));
        assert_eq!(claimed.delivery_attempts, Some(1));
        // A second concurrent claim cannot deliver the same wake again.
        assert!(claim_wake(&root, "w1", "queued", "5").unwrap().is_none());
        let delivered = ack_wake(&root, "w1", "delivered", "6").unwrap().unwrap();
        assert_eq!(delivered.delivery_state.as_deref(), Some("delivered"));
        assert_eq!(delivered.delivered_at.as_deref(), Some("6"));
        assert!(pending_wakes(&root, Some("p1")).unwrap().is_empty());
        assert!(claim_wake(&root, "w1", "prompt", "7").unwrap().is_none());

        // Parent deletion before delivery turns the wake into query_only.
        assert!(claim_wake(&root, "w2", "prompt", "5").unwrap().is_none());
        let file = load(&root).unwrap();
        let orphan = file.messages.iter().find(|m| m.message_id == "w2").unwrap();
        assert_eq!(orphan.delivery_state.as_deref(), Some("query_only"));
        assert!(ack_wake(&root, "w1", "bogus", "8").is_err());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn gates_and_asks_take_the_first_answer_and_report_conflicts() {
        let root = temp_root("gates");
        create_task(&root, "t1", "work", None, "1").unwrap();
        let gate = create_gate(
            &root,
            Gate {
                gate_id: "g1".to_string(),
                task_id: "t1".to_string(),
                question: "Use A or B?".to_string(),
                options: vec!["A".to_string(), "B".to_string()],
                resolution: Some("ignored".to_string()),
                answered_by: None,
                revision: 0,
            },
        )
        .unwrap();
        assert_eq!(gate.resolution, None);
        assert!(resolve_gate(&root, "g1", "C", "user").is_err());
        let resolved = resolve_gate(&root, "g1", "A", "user").unwrap();
        assert_eq!(resolved.resolution.as_deref(), Some("A"));
        assert_eq!(resolved.answered_by.as_deref(), Some("user"));
        assert_eq!(
            resolve_gate(&root, "g1", "A", "other")
                .unwrap()
                .resolution
                .as_deref(),
            Some("A")
        );
        assert_eq!(
            resolve_gate(&root, "g1", "B", "user").unwrap_err(),
            "answer_conflict"
        );
        assert!(create_gate(
            &root,
            Gate {
                gate_id: "g1".to_string(),
                task_id: "t1".to_string(),
                question: "dup".to_string(),
                options: vec![],
                resolution: None,
                answered_by: None,
                revision: 0,
            }
        )
        .is_err());

        let message = record_message(
            &root,
            Message {
                message_id: "m1".to_string(),
                dispatch_id: Some("d1".to_string()),
                task_id: Some("t1".to_string()),
                kind: "ask".to_string(),
                body: "Which branch?".to_string(),
                answer: None,
                answered_by: None,
                parent_thread_id: Some("p1".to_string()),
                delivery_state: None,
                delivery_attempts: None,
                delivered_at: None,
                revision: 0,
            },
        )
        .unwrap();
        assert_eq!(message.kind, "ask");
        assert!(record_message(&root, message.clone()).is_err());
        assert_eq!(
            answer_message(&root, "m1", "main", "parent")
                .unwrap()
                .answer
                .as_deref(),
            Some("main")
        );
        assert_eq!(
            answer_message(&root, "m1", "main", "parent")
                .unwrap()
                .answer
                .as_deref(),
            Some("main")
        );
        assert_eq!(
            answer_message(&root, "m1", "other", "parent").unwrap_err(),
            "answer_conflict"
        );
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn failed_worker_done_keeps_result_text() {
        let root = temp_root("failed-result");
        create_task(&root, "t1", "work", Some("p1".to_string()), "1").unwrap();
        mark_ready(&root, "t1", "2").unwrap();
        dispatch_task(&root, "d1", "t1", "goose", "c1", "idem-1", None, None, "3").unwrap();
        let report = complete_dispatch_with_wake(
            &root,
            "t1",
            "d1",
            DispatchOutcome::Failed,
            Some("boom detail".to_string()),
            "4",
            |_| None,
        )
        .unwrap();
        assert_eq!(report.task.status, TaskStatus::Failed);
        assert_eq!(report.task.result.as_deref(), Some("boom detail"));
        let replay = complete_dispatch_with_wake(
            &root,
            "t1",
            "d1",
            DispatchOutcome::Succeeded,
            None,
            "5",
            |_| None,
        )
        .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.task.result.as_deref(), Some("boom detail"));
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn gates_are_capped_and_reset_carries_pruned_at_revision() {
        let root = temp_root("gate-cap");
        create_task(&root, "t1", "work", Some("p1".to_string()), "1").unwrap();
        let gate = |id: &str| Gate {
            gate_id: id.to_string(),
            task_id: "t1".to_string(),
            question: "q".to_string(),
            options: vec![],
            resolution: None,
            answered_by: None,
            revision: 0,
        };
        for i in 0..5 {
            let id = format!("resolved-{i}");
            create_gate(&root, gate(&id)).unwrap();
            resolve_gate(&root, &id, "yes", "user").unwrap();
        }
        for i in 0..110 {
            create_gate(&root, gate(&format!("open-{i}"))).unwrap();
        }
        let file = load(&root).unwrap();
        assert_eq!(file.gates.len(), MAX_GATES);
        assert!(file
            .gates
            .iter()
            .all(|gate| !gate.gate_id.starts_with("resolved-")));
        assert!(file.gates.iter().any(|gate| gate.gate_id == "open-109"));
        assert!(file.pruned_at_revision > 0);
        let reset = changes_since(&root, 0).unwrap();
        assert!(reset.reset);
        assert_eq!(reset.pruned_at_revision, file.pruned_at_revision);
        let stale = changes_since(&root, file.pruned_at_revision - 1).unwrap();
        assert!(stale.reset);
        assert_eq!(stale.pruned_at_revision, file.pruned_at_revision);
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn prune_drops_messages_and_gates_with_dangling_references() {
        let root = temp_root("prune-refs");
        create_task(&root, "t-dropped", "work", None, "1").unwrap();
        cancel_task(&root, "t-dropped", "2").unwrap();
        record_message(
            &root,
            Message {
                message_id: "m-dropped".to_string(),
                dispatch_id: None,
                task_id: Some("t-dropped".to_string()),
                kind: "ask".to_string(),
                body: "q".to_string(),
                answer: None,
                answered_by: None,
                parent_thread_id: None,
                delivery_state: None,
                delivery_attempts: None,
                delivered_at: None,
                revision: 0,
            },
        )
        .unwrap();
        create_gate(
            &root,
            Gate {
                gate_id: "g-dropped".to_string(),
                task_id: "t-dropped".to_string(),
                question: "q".to_string(),
                options: vec![],
                resolution: None,
                answered_by: None,
                revision: 0,
            },
        )
        .unwrap();
        for index in 0..MAX_TASKS {
            create_task(&root, &format!("t-{index}"), "work", None, "3").unwrap();
        }
        let file = load(&root).unwrap();
        assert_eq!(file.tasks.len(), MAX_TASKS);
        assert!(!file.tasks.iter().any(|task| task.task_id == "t-dropped"));
        assert!(!file
            .messages
            .iter()
            .any(|message| message.message_id == "m-dropped"));
        assert!(!file.gates.iter().any(|gate| gate.gate_id == "g-dropped"));
        assert!(file.pruned_at_revision > 0);
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn read_model_changes_and_v1_migration() {
        let root = temp_root("read-model");
        create_task(&root, "t1", "work", Some("p1".to_string()), "1").unwrap();
        let first = load(&root).unwrap();
        assert!(first.revision >= 1);
        let empty = changes_since(&root, first.revision).unwrap();
        assert!(!empty.reset);
        assert!(empty.tasks.is_empty());
        mark_ready(&root, "t1", "2").unwrap();
        let delta = changes_since(&root, first.revision).unwrap();
        assert!(!delta.reset);
        assert_eq!(delta.tasks.len(), 1);
        assert_eq!(delta.tasks[0].status, TaskStatus::Ready);
        assert!(delta.tasks[0].revision > first.revision);
        assert!(delta.dispatches.is_empty());
        let reset = changes_since(&root, 0).unwrap();
        assert!(reset.reset);
        assert_eq!(reset.tasks.len(), 1);
        assert!(changes_since(&root, delta.revision + 100).unwrap().reset);
        fs::remove_dir_all(root).ok();

        // A v1 file migrates on load without losing tasks.
        let legacy = temp_root("legacy-v1");
        let path = orchestration_path(&legacy);
        crate::persist::save_json(
            &path,
            &serde_json::json!({
                "version": 1,
                "tasks": [{
                    "taskId": "old",
                    "spec": "old work",
                    "status": "dispatched",
                    "parentThreadId": "parent-1",
                    "createdAt": "1",
                    "updatedAt": "1"
                }],
                "dispatches": [],
                "messages": [],
                "gates": []
            }),
            MAX_BYTES,
        )
        .unwrap();
        let migrated = load(&legacy).unwrap();
        assert_eq!(migrated.version, VERSION);
        assert_eq!(migrated.tasks[0].context_id, "parent-1");
        assert_eq!(migrated.tasks[0].reference_task_ids, Vec::<String>::new());
        assert!(migrated.revision >= 1);
        fs::remove_dir_all(legacy).ok();
    }

    #[test]
    fn persistence_round_trip_versions_corrupt_and_size_caps() {
        let root = temp_root("persist");
        create_task(&root, "t1", "work", None, "1").unwrap();
        let loaded = load(&root).unwrap();
        assert_eq!(loaded.version, VERSION);
        assert_eq!(loaded.tasks.len(), 1);

        let path = orchestration_path(&root);
        crate::persist::save_json(
            &path,
            &serde_json::json!({"version": 9, "tasks": []}),
            MAX_BYTES,
        )
        .unwrap();
        assert!(load(&root).is_err());
        fs::write(&path, b"{broken").unwrap();
        assert!(load(&root).is_err());
        let backup = fs::read_dir(&root).unwrap().flatten().any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(CORRUPT_PREFIX)
        });
        assert!(backup);
        fs::write(&path, vec![b' '; MAX_BYTES + 1]).unwrap();
        assert!(load(&root).is_err());
        fs::remove_dir_all(root).ok();
    }

    fn wake_message(task_id: &str, dispatch_id: &str, parent: Option<&str>) -> Message {
        Message {
            message_id: format!("wake-{task_id}-{dispatch_id}"),
            dispatch_id: Some(dispatch_id.to_string()),
            task_id: Some(task_id.to_string()),
            kind: "wake".to_string(),
            body: format!("done {task_id}/{dispatch_id}"),
            answer: None,
            answered_by: None,
            parent_thread_id: parent.map(str::to_string),
            delivery_state: Some("pending".to_string()),
            delivery_attempts: None,
            delivered_at: None,
            revision: 0,
        }
    }

    #[test]
    fn worker_done_and_wake_are_written_atomically_and_replay_is_idempotent() {
        let root = temp_root("worker-done-wake");
        let _ = create_dispatched_task(
            &root,
            "t1",
            "spec",
            Some("parent-1".to_string()),
            None,
            vec![],
            "d1",
            "backend-a",
            "worker-1",
            "key-1",
            None,
            None,
            "1",
        )
        .unwrap();
        let report = complete_dispatch_with_wake(
            &root,
            "t1",
            "d1",
            DispatchOutcome::Succeeded,
            Some("done".to_string()),
            "2",
            |task| Some(wake_message("t1", "d1", task.parent_thread_id.as_deref())),
        )
        .unwrap();
        assert!(!report.replayed);
        assert_eq!(report.task.status, TaskStatus::Completed);
        assert_eq!(
            report.wake.as_ref().map(|m| m.message_id.as_str()),
            Some("wake-t1-d1")
        );
        let loaded = load(&root).unwrap();
        assert_eq!(loaded.tasks[0].status, TaskStatus::Completed);
        assert_eq!(
            loaded.dispatches[0].outcome,
            Some(DispatchOutcome::Succeeded)
        );
        assert_eq!(loaded.messages.len(), 1);
        assert_eq!(
            loaded.messages[0].delivery_state.as_deref(),
            Some("pending")
        );
        assert_eq!(
            loaded.messages[0].parent_thread_id.as_deref(),
            Some("parent-1")
        );

        // A replay (even with a conflicting outcome) returns the first result
        // and never appends a second wake.
        let replay = complete_dispatch_with_wake(
            &root,
            "t1",
            "d1",
            DispatchOutcome::Failed,
            Some("different".to_string()),
            "3",
            |task| Some(wake_message("t1", "d1", task.parent_thread_id.as_deref())),
        )
        .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.task.status, TaskStatus::Completed);
        assert_eq!(
            replay.wake.as_ref().map(|m| m.message_id.as_str()),
            Some("wake-t1-d1")
        );
        let after = load(&root).unwrap();
        assert_eq!(after.messages.len(), 1);
        assert_eq!(after.tasks[0].status, TaskStatus::Completed);
        assert_eq!(
            after.dispatches[0].outcome,
            Some(DispatchOutcome::Succeeded)
        );

        assert!(complete_dispatch_with_wake(
            &root,
            "t1",
            "missing",
            DispatchOutcome::Succeeded,
            None,
            "4",
            |_| None,
        )
        .is_err());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn answers_and_gate_resolutions_create_pending_wakes_for_the_worker() {
        let root = temp_root("answer-relay");
        let _ = create_dispatched_task(
            &root,
            "t1",
            "spec",
            Some("parent-1".to_string()),
            None,
            vec![],
            "d1",
            "backend-a",
            "worker-1",
            "key-1",
            None,
            None,
            "1",
        )
        .unwrap();
        record_message(
            &root,
            Message {
                message_id: "ask-1".to_string(),
                dispatch_id: Some("d1".to_string()),
                task_id: Some("t1".to_string()),
                kind: "ask".to_string(),
                body: "Which file?".to_string(),
                answer: None,
                answered_by: None,
                parent_thread_id: Some("parent-1".to_string()),
                delivery_state: None,
                delivery_attempts: None,
                delivered_at: None,
                revision: 0,
            },
        )
        .unwrap();
        answer_message(&root, "ask-1", "src/main.rs", "user").unwrap();
        let loaded = load(&root).unwrap();
        let wake = loaded
            .messages
            .iter()
            .find(|m| m.message_id == "answer-ask-1")
            .expect("answer wake");
        assert_eq!(wake.kind, "wake");
        assert_eq!(wake.parent_thread_id.as_deref(), Some("worker-1"));
        assert_eq!(wake.delivery_state.as_deref(), Some("pending"));
        assert!(wake.body.contains("src/main.rs"), "{}", wake.body);
        assert!(wake.body.contains("user"), "{}", wake.body);

        answer_message(&root, "ask-1", "src/main.rs", "user").unwrap();
        assert!(answer_message(&root, "ask-1", "other", "user")
            .unwrap_err()
            .contains("answer_conflict"));
        assert_eq!(
            load(&root)
                .unwrap()
                .messages
                .iter()
                .filter(|m| m.message_id == "answer-ask-1")
                .count(),
            1
        );

        create_gate(
            &root,
            Gate {
                gate_id: "g1".to_string(),
                task_id: "t1".to_string(),
                question: "Ship it?".to_string(),
                options: vec!["yes".to_string(), "no".to_string()],
                resolution: None,
                answered_by: None,
                revision: 0,
            },
        )
        .unwrap();
        resolve_gate(&root, "g1", "yes", "user").unwrap();
        let loaded = load(&root).unwrap();
        let gate_wake = loaded
            .messages
            .iter()
            .find(|m| m.message_id == "gate-answer-g1")
            .expect("gate wake");
        assert_eq!(gate_wake.kind, "wake");
        assert_eq!(gate_wake.parent_thread_id.as_deref(), Some("worker-1"));
        assert_eq!(gate_wake.delivery_state.as_deref(), Some("pending"));
        assert!(gate_wake.body.contains("yes"), "{}", gate_wake.body);
        resolve_gate(&root, "g1", "yes", "user").unwrap();
        assert!(resolve_gate(&root, "g1", "no", "user")
            .unwrap_err()
            .contains("answer_conflict"));
        assert_eq!(
            load(&root)
                .unwrap()
                .messages
                .iter()
                .filter(|m| m.message_id == "gate-answer-g1")
                .count(),
            1
        );
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn stale_claims_are_reclaimed_and_terminal_acks_cannot_regress() {
        let root = temp_root("claims-lease");
        let parent = crate::thread_store::SiduoThread {
            thread_id: "p1".to_string(),
            backend_id: "bundled".to_string(),
            acp_session_id: Some("s1".to_string()),
            workspace: "C:\\work".to_string(),
            workspace_scope: "local".to_string(),
            host_id: "local".to_string(),
            title: "Parent".to_string(),
            relation: crate::thread_store::ThreadRelation::Main,
            parent_thread_id: None,
            permission_mode: None,
            isolation: Some(crate::thread_store::ThreadIsolation::Shared),
            handoff: None,
            created_at: "1".to_string(),
            updated_at: "1".to_string(),
        };
        crate::thread_store::upsert(&root, parent).unwrap();
        let wake = Message {
            message_id: "w1".to_string(),
            dispatch_id: Some("d1".to_string()),
            task_id: Some("t1".to_string()),
            kind: "wake".to_string(),
            body: "done".to_string(),
            answer: None,
            answered_by: None,
            parent_thread_id: Some("p1".to_string()),
            delivery_state: Some("pending".to_string()),
            delivery_attempts: None,
            delivered_at: None,
            revision: 0,
        };
        record_message(&root, wake).unwrap();
        let first = claim_wake(&root, "w1", "prompt", "100").unwrap().unwrap();
        assert_eq!(first.delivery_attempts, Some(1));
        assert_eq!(load(&root).unwrap().claims.get("w1"), Some(&100));
        // A live lease cannot be re-claimed.
        assert!(claim_wake(&root, "w1", "queued", "150").unwrap().is_none());
        // A stale lease can be reclaimed and counts another attempt.
        let reclaimed = claim_wake(&root, "w1", "queued", &(100 + CLAIM_LEASE_SECS).to_string())
            .unwrap()
            .unwrap();
        assert_eq!(reclaimed.delivery_attempts, Some(2));
        let delivered = ack_wake(&root, "w1", "delivered", "230").unwrap().unwrap();
        assert_eq!(delivered.delivery_state.as_deref(), Some("delivered"));
        assert!(!load(&root).unwrap().claims.contains_key("w1"));
        // Terminal states cannot be regressed via an ack.
        assert!(ack_wake(&root, "w1", "pending", "231").unwrap().is_none());
        assert!(claim_wake(&root, "w1", "prompt", "500").unwrap().is_none());
        assert_eq!(
            load(&root)
                .unwrap()
                .messages
                .iter()
                .find(|m| m.message_id == "w1")
                .unwrap()
                .delivery_state
                .as_deref(),
            Some("delivered")
        );

        // Dispatch delivery claims follow the same lease/ack rules.
        create_task(&root, "t1", "work", Some("p1".to_string()), "1").unwrap();
        mark_ready(&root, "t1", "2").unwrap();
        dispatch_task(
            &root, "d1", "t1", "codex", "child1", "key-1", None, None, "3",
        )
        .unwrap();
        let claimed = claim_dispatch(&root, "d1", "100").unwrap().unwrap();
        assert_eq!(claimed.delivery_attempts, Some(1));
        assert!(claim_dispatch(&root, "d1", "150").unwrap().is_none());
        let reclaimed = claim_dispatch(&root, "d1", &(100 + CLAIM_LEASE_SECS).to_string())
            .unwrap()
            .unwrap();
        assert_eq!(reclaimed.delivery_attempts, Some(2));
        ack_dispatch(&root, "d1", "delivered").unwrap().unwrap();
        assert!(ack_dispatch(&root, "d1", "pending").unwrap().is_none());
        assert!(claim_dispatch(&root, "d1", "500").unwrap().is_none());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn delegation_limits_are_enforced_inside_the_task_mutation() {
        let root = temp_root("limits-in-lock");
        let limits = DelegateLimits {
            max_children: 1,
            max_depth: 2,
            max_concurrency: 1,
        };
        create_dispatched_task_limited(
            &root,
            "t1",
            "work",
            Some("p1".to_string()),
            None,
            vec![],
            "d1",
            "backend-a",
            "w1",
            "k1",
            None,
            None,
            "1",
            &limits,
        )
        .unwrap();
        let before = load(&root).unwrap();
        let error = create_dispatched_task_limited(
            &root,
            "t2",
            "work",
            Some("p1".to_string()),
            None,
            vec![],
            "d2",
            "backend-a",
            "w2",
            "k2",
            None,
            None,
            "2",
            &limits,
        )
        .unwrap_err();
        assert!(error.contains("子线程数量上限"), "{error}");
        // A rejected create persists nothing and advances no revision.
        assert_eq!(load(&root).unwrap(), before);

        // Finishing the active child frees a child slot.
        complete_dispatch(&root, "t1", "d1", DispatchOutcome::Succeeded, None, "3").unwrap();
        create_dispatched_task_limited(
            &root,
            "t2",
            "work",
            Some("p1".to_string()),
            None,
            vec![],
            "d2",
            "backend-a",
            "w2",
            "k2",
            None,
            None,
            "4",
            &limits,
        )
        .unwrap();

        // Concurrency is counted separately (max_children 2, max_concurrency 1).
        let root2 = temp_root("limits-concurrency");
        let limits2 = DelegateLimits {
            max_children: 2,
            max_depth: 2,
            max_concurrency: 1,
        };
        create_dispatched_task_limited(
            &root2,
            "u1",
            "work",
            Some("p2".to_string()),
            None,
            vec![],
            "e1",
            "backend-a",
            "x1",
            "m1",
            None,
            None,
            "1",
            &limits2,
        )
        .unwrap();
        let error = create_dispatched_task_limited(
            &root2,
            "u2",
            "work",
            Some("p2".to_string()),
            None,
            vec![],
            "e2",
            "backend-a",
            "x2",
            "m2",
            None,
            None,
            "2",
            &limits2,
        )
        .unwrap_err();
        assert!(error.contains("并发委派上限"), "{error}");
        assert_eq!(load(&root2).unwrap().tasks.len(), 1);
        fs::remove_dir_all(root).ok();
        fs::remove_dir_all(root2).ok();
    }

    fn upsert_collaboration_thread(
        root: &Path,
        thread_id: &str,
        backend_id: &str,
        relation: crate::thread_store::ThreadRelation,
        parent_thread_id: Option<&str>,
    ) {
        let thread = crate::thread_store::SiduoThread {
            thread_id: thread_id.to_string(),
            backend_id: backend_id.to_string(),
            acp_session_id: Some(format!("session-{thread_id}")),
            workspace: "C:\\work".to_string(),
            workspace_scope: "local".to_string(),
            host_id: "local".to_string(),
            title: format!("thread {thread_id}"),
            relation,
            parent_thread_id: parent_thread_id.map(str::to_string),
            permission_mode: None,
            isolation: Some(crate::thread_store::ThreadIsolation::Shared),
            handoff: None,
            created_at: "1".to_string(),
            updated_at: "1".to_string(),
        };
        crate::thread_store::upsert(root, thread).unwrap();
    }

    #[test]
    fn collaboration_start_creates_dispatched_task_and_dispatch_for_stage() {
        let root = temp_root("collab-start");
        upsert_collaboration_thread(
            &root,
            "run-1",
            "bundled",
            crate::thread_store::ThreadRelation::Main,
            None,
        );
        upsert_collaboration_thread(
            &root,
            "stage-1-1",
            "claude-code",
            crate::thread_store::ThreadRelation::Delegated,
            Some("run-1"),
        );
        let task = collaboration_start(
            &root,
            "run-1-1",
            "run-1-1-d1",
            "run-1",
            "阶段 1 提示",
            "claude-code",
            "stage-1-1",
            Some("{\"model\":\"requested\"}".to_string()),
            Some("{\"model\":\"effective\"}".to_string()),
        )
        .unwrap();
        assert_eq!(task.task_id, "run-1-1");
        assert_eq!(task.status, TaskStatus::Dispatched);
        assert_eq!(task.spec, "阶段 1 提示");
        assert_eq!(task.parent_thread_id.as_deref(), Some("run-1"));
        assert_eq!(task.context_id, "run-1");
        assert_eq!(task.current_dispatch_id.as_deref(), Some("run-1-1-d1"));

        // orchestration_list / orchestration_changes read through load().
        let file = load(&root).unwrap();
        assert_eq!(file.tasks, vec![task]);
        assert_eq!(file.dispatches.len(), 1);
        let dispatch = &file.dispatches[0];
        assert_eq!(dispatch.dispatch_id, "run-1-1-d1");
        assert_eq!(dispatch.task_id, "run-1-1");
        assert_eq!(dispatch.backend_id, "claude-code");
        assert_eq!(dispatch.thread_id, "stage-1-1");
        assert_eq!(dispatch.attempt, 1);
        assert_eq!(dispatch.idempotency_key, "run-1-1:run-1-1-d1");
        assert_eq!(
            dispatch.requested.as_deref(),
            Some("{\"model\":\"requested\"}")
        );
        assert_eq!(
            dispatch.effective.as_deref(),
            Some("{\"model\":\"effective\"}")
        );
        assert!(dispatch.outcome.is_none());
        let changes = changes_since(&root, 0).unwrap();
        assert!(changes.reset);
        assert_eq!(changes.tasks.len(), 1);
        assert_eq!(changes.dispatches.len(), 1);
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn collaboration_finish_records_succeeded_and_failed_outcomes() {
        let root = temp_root("collab-finish");
        upsert_collaboration_thread(
            &root,
            "run-1",
            "bundled",
            crate::thread_store::ThreadRelation::Main,
            None,
        );
        upsert_collaboration_thread(
            &root,
            "stage-1-1",
            "claude-code",
            crate::thread_store::ThreadRelation::Delegated,
            Some("run-1"),
        );
        collaboration_start(
            &root,
            "run-1-1",
            "run-1-1-d1",
            "run-1",
            "阶段 1",
            "claude-code",
            "stage-1-1",
            None,
            None,
        )
        .unwrap();
        let done = collaboration_finish(
            &root,
            "run-1-1",
            "run-1-1-d1",
            "succeeded",
            Some("阶段输出".to_string()),
        )
        .unwrap();
        assert_eq!(done.status, TaskStatus::Completed);
        assert_eq!(done.result.as_deref(), Some("阶段输出"));
        assert_eq!(done.consecutive_failures, 0);
        let file = load(&root).unwrap();
        assert_eq!(file.dispatches[0].outcome, Some(DispatchOutcome::Succeeded));

        // Completion replay is idempotent: the first outcome/result wins.
        let replay = collaboration_finish(
            &root,
            "run-1-1",
            "run-1-1-d1",
            "succeeded",
            Some("其他".to_string()),
        )
        .unwrap();
        assert_eq!(replay.status, TaskStatus::Completed);
        assert_eq!(replay.result.as_deref(), Some("阶段输出"));

        // Serial next stage under the same parent is admitted, then fails.
        collaboration_start(
            &root,
            "run-1-2",
            "run-1-2-d1",
            "run-1",
            "阶段 2",
            "codex",
            "stage-1-2",
            None,
            None,
        )
        .unwrap();
        let failed = collaboration_finish(
            &root,
            "run-1-2",
            "run-1-2-d1",
            "failed",
            Some("失败输出".to_string()),
        )
        .unwrap();
        assert_eq!(failed.status, TaskStatus::Failed);
        assert_eq!(failed.failure_reason.as_deref(), Some("worker_done_failed"));
        let file = load(&root).unwrap();
        let dispatch = file
            .dispatches
            .iter()
            .find(|dispatch| dispatch.dispatch_id == "run-1-2-d1")
            .unwrap();
        assert_eq!(dispatch.outcome, Some(DispatchOutcome::Failed));

        // Invalid outcome and missing task fail without mutating state.
        let before = load(&root).unwrap();
        let error =
            collaboration_finish(&root, "run-1-2", "run-1-2-d1", "canceled", None).unwrap_err();
        assert!(error.contains("succeeded"), "{error}");
        assert!(collaboration_finish(&root, "missing", "missing-d1", "succeeded", None).is_err());
        assert_eq!(load(&root).unwrap(), before);
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn collaboration_cancel_sets_canceled_and_terminal_tasks_error() {
        let root = temp_root("collab-cancel");
        upsert_collaboration_thread(
            &root,
            "run-1",
            "bundled",
            crate::thread_store::ThreadRelation::Main,
            None,
        );
        upsert_collaboration_thread(
            &root,
            "stage-1-1",
            "claude-code",
            crate::thread_store::ThreadRelation::Delegated,
            Some("run-1"),
        );
        collaboration_start(
            &root,
            "run-1-1",
            "run-1-1-d1",
            "run-1",
            "阶段 1",
            "claude-code",
            "stage-1-1",
            None,
            None,
        )
        .unwrap();
        let canceled = collaboration_cancel(&root, "run-1-1").unwrap();
        assert_eq!(canceled.status, TaskStatus::Canceled);
        let file = load(&root).unwrap();
        let dispatch = file
            .dispatches
            .iter()
            .find(|dispatch| dispatch.dispatch_id == "run-1-1-d1")
            .unwrap();
        assert_eq!(dispatch.outcome, Some(DispatchOutcome::Failed));

        // Existing complete_dispatch contract: a dispatch that already has an
        // outcome replays the stored (canceled) task instead of resurrecting it.
        let replayed = collaboration_finish(
            &root,
            "run-1-1",
            "run-1-1-d1",
            "succeeded",
            Some("迟到".to_string()),
        )
        .unwrap();
        assert_eq!(replayed.status, TaskStatus::Canceled);
        assert_eq!(replayed.result, None);

        let error = collaboration_cancel(&root, "run-1-1").unwrap_err();
        assert!(error.contains("不能取消"), "{error}");
        assert!(collaboration_cancel(&root, "missing").is_err());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn collaboration_start_validates_ids_and_admits_long_serial_runs() {
        let root = temp_root("collab-start-validation");
        upsert_collaboration_thread(
            &root,
            "run-1",
            "bundled",
            crate::thread_store::ThreadRelation::Main,
            None,
        );
        upsert_collaboration_thread(
            &root,
            "stage-1",
            "claude-code",
            crate::thread_store::ThreadRelation::Delegated,
            Some("run-1"),
        );
        // Identifier rules follow create_dispatched_task.
        assert!(collaboration_start(
            &root,
            "bad task",
            "d1",
            "run-1",
            "spec",
            "claude-code",
            "stage-1",
            None,
            None
        )
        .is_err());
        assert!(collaboration_start(
            &root,
            "run-1-1",
            "bad dispatch",
            "run-1",
            "spec",
            "claude-code",
            "stage-1",
            None,
            None
        )
        .is_err());
        assert!(collaboration_start(
            &root,
            "run-1-1",
            "d1",
            "run-1",
            "spec",
            "bad backend",
            "stage-1",
            None,
            None
        )
        .is_err());
        assert!(collaboration_start(
            &root,
            "run-1-1",
            "d1",
            "run-1",
            "   ",
            "claude-code",
            "stage-1",
            None,
            None
        )
        .is_err());
        assert!(load(&root).unwrap().tasks.is_empty());

        // More serial stages than the default max_children (8) still pass
        // because every previous stage is terminal before the next starts.
        for index in 1..=10 {
            let task_id = format!("run-1-{index}");
            let dispatch_id = format!("run-1-{index}-d1");
            collaboration_start(
                &root,
                &task_id,
                &dispatch_id,
                "run-1",
                &format!("阶段 {index}"),
                "claude-code",
                "stage-1",
                None,
                None,
            )
            .unwrap();
            let done = collaboration_finish(
                &root,
                &task_id,
                &dispatch_id,
                "succeeded",
                Some(format!("out-{index}")),
            )
            .unwrap();
            assert_eq!(done.status, TaskStatus::Completed);
        }
        // Duplicate task/dispatch is rejected.
        assert!(collaboration_start(
            &root,
            "run-1-1",
            "run-1-1-d1",
            "run-1",
            "dup",
            "claude-code",
            "stage-1",
            None,
            None
        )
        .is_err());
        assert_eq!(load(&root).unwrap().tasks.len(), 10);
        let changes = changes_since(&root, 0).unwrap();
        assert_eq!(changes.tasks.len(), 10);
        assert_eq!(changes.dispatches.len(), 10);
        fs::remove_dir_all(root).ok();
    }
}
