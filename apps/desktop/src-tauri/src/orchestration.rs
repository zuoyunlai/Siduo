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
const CORRUPT_PREFIX: &str = "orchestration.corrupt-";
pub const CHANGED_EVENT: &str = "orchestration://changed";
pub const MAX_WAKE_DELIVERY_ATTEMPTS: u32 = 3;
/// Storage pruning bounds (audit S9): the orchestration file used to grow
/// without limit, and once it passed the 1 MiB persist cap every write failed
/// until the file was deleted by hand.
const MAX_TASKS: usize = 100;
const MAX_DISPATCHES: usize = 200;
const MAX_MESSAGES: usize = 200;

static APP_HANDLE: std::sync::OnceLock<tauri::AppHandle> = std::sync::OnceLock::new();

/// Registers the app handle so background Siduo MCP tool calls can wake the UI
/// immediately instead of waiting for the next poll tick.
pub fn register_app_handle(handle: tauri::AppHandle) {
    let _ = APP_HANDLE.set(handle);
}

fn notify_changed() {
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
    let result = crate::persist::with_locked_file::<OrchestrationFile, Result<R, String>>(
        &orchestration_path(root),
        MAX_BYTES,
        CORRUPT_PREFIX,
        |file| {
            if file.version == 1 {
                *file = migrate_v1(file.clone());
            }
            if file.version != VERSION {
                return Err(format!("编排状态版本 {} 不受支持", file.version));
            }
            let before_tasks = file.tasks.clone();
            let before_dispatches = file.dispatches.clone();
            let before_messages = file.messages.clone();
            let before_gates = file.gates.clone();
            file.revision = file.revision.saturating_add(1);
            let value = edit(file)?;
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
            prune_file(file);
            Ok(value)
        },
    )??;
    notify_changed();
    Ok(result)
}

/// Drops settled history so the file stays well under the persist cap. Only
/// terminal tasks (and the dispatches they own) and settled messages are
/// removed: a dispatch a kept task still points at is never touched, so
/// completion authority keeps resolving (audit S9).
fn prune_file(file: &mut OrchestrationFile) {
    let mut removed_any = false;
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
            file.dispatches
                .retain(|dispatch| !dropped_ids.contains(&dispatch.task_id));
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
                return false;
            }
            true
        });
    }
    if removed_any {
        file.pruned_at_revision = file.revision;
    }
}

/// Audit S8: creates the task, marks it ready and dispatches it in one
/// persisted mutation. The previous three-step flow left a permanent `ready`
/// orphan (counted against `max_concurrency`, never garbage collected) when
/// `dispatch_task` failed after `mark_ready` had already landed.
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
    mutate(root, |file| {
        let (task, dispatch) = current_dispatch_mut(file, task_id, dispatch_id)?;
        dispatch.outcome = Some(outcome);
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
                apply_failure(task, now, Some("worker_done_failed".to_string()));
            }
        }
        Ok(task.clone())
    })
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
    let parent_exists = |parent: &str| {
        crate::thread_store::load(root)
            .map(|file| file.threads.iter().any(|thread| thread.thread_id == parent))
            .unwrap_or(false)
    };
    mutate(root, |file| {
        let Some(message) = file.messages.iter_mut().find(|message| {
            message.message_id == message_id && is_deliverable_message_kind(&message.kind)
        }) else {
            return Ok(None);
        };
        if message.delivery_state.as_deref() != Some("pending") {
            return Ok(None);
        }
        if let Some(parent) = message.parent_thread_id.as_deref() {
            if !parent_exists(parent) {
                message.delivery_state = Some("query_only".to_string());
                return Ok(None);
            }
        }
        let attempts = message.delivery_attempts.unwrap_or(0);
        if attempts >= MAX_WAKE_DELIVERY_ATTEMPTS {
            message.delivery_state = Some("failed".to_string());
            return Ok(None);
        }
        message.delivery_attempts = Some(attempts + 1);
        message.delivery_state = Some(format!("claimed:{mode}"));
        let _ = now;
        Ok(Some(message.clone()))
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
        let Some(message) = file.messages.iter_mut().find(|message| {
            message.message_id == message_id && is_deliverable_message_kind(&message.kind)
        }) else {
            return Ok(None);
        };
        if message
            .delivery_state
            .as_deref()
            .is_none_or(|value| !value.starts_with("claimed:"))
            && state != "pending"
        {
            return Ok(None);
        }
        message.delivery_state = Some(state.to_string());
        if matches!(state, "queued" | "delivered") {
            message.delivered_at = Some(now.to_string());
        }
        Ok(Some(message.clone()))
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
                Some("claimed") | Some("delivered") | Some("failed") => return Ok(None),
                _ => {}
            }
        }
        let attempts = file.dispatches[dispatch_index]
            .delivery_attempts
            .unwrap_or(0);
        let dispatch = &mut file.dispatches[dispatch_index];
        if attempts >= MAX_DISPATCH_DELIVERY_ATTEMPTS {
            dispatch.delivery_state = Some("failed".to_string());
            dispatch.outcome = Some(DispatchOutcome::Failed);
            let task = &mut file.tasks[task_index];
            apply_failure(task, now, Some("dispatch_delivery_failed".to_string()));
            return Ok(None);
        }
        dispatch.delivery_attempts = Some(attempts + 1);
        dispatch.delivery_state = Some("claimed".to_string());
        Ok(Some(dispatch.clone()))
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
        let Some(dispatch) = file
            .dispatches
            .iter_mut()
            .find(|dispatch| dispatch.dispatch_id == dispatch_id)
        else {
            return Ok(None);
        };
        if dispatch.delivery_state.as_deref() != Some("claimed") && state != "pending" {
            return Ok(None);
        }
        dispatch.delivery_state = Some(state.to_string());
        Ok(Some(dispatch.clone()))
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
        let message = file
            .messages
            .iter_mut()
            .find(|message| message.message_id == message_id)
            .ok_or_else(|| format!("消息不存在：{message_id}"))?;
        if let Some(existing) = message.answer.as_deref() {
            if existing == answer {
                return Ok(message.clone());
            }
            return Err("answer_conflict".to_string());
        }
        message.answer = Some(answer.to_string());
        message.answered_by = Some(answered_by.to_string());
        Ok(message.clone())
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
        let gate = file
            .gates
            .iter_mut()
            .find(|gate| gate.gate_id == gate_id)
            .ok_or_else(|| format!("决策门不存在：{gate_id}"))?;
        if let Some(existing) = gate.resolution.as_deref() {
            if existing == answer {
                return Ok(gate.clone());
            }
            return Err("answer_conflict".to_string());
        }
        if !gate.options.is_empty() && !gate.options.iter().any(|option| option == answer) {
            return Err("决议不在选项中".to_string());
        }
        gate.resolution = Some(answer.to_string());
        gate.answered_by = Some(answered_by.to_string());
        Ok(gate.clone())
    })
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
            reset: true,
            tasks: file.tasks,
            dispatches: file.dispatches,
            messages: file.messages,
            gates: file.gates,
        });
    }
    Ok(OrchestrationChanges {
        revision: file.revision,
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
    fn task_moves_pending_ready_dispatched_completed_and_rejects_stale_duplicate_reports() {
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

        // Duplicate report and mismatched pair are rejected.
        assert!(
            complete_dispatch(&root, "t1", "d1", DispatchOutcome::Succeeded, None, "5").is_err()
        );
        assert!(
            complete_dispatch(&root, "t2", "d1", DispatchOutcome::Succeeded, None, "5").is_err()
        );
        // Duplicate dispatch idempotency key is rejected on retry.
        let file = load(&root).unwrap();
        assert_eq!(file.tasks.len(), 1);
        assert_eq!(file.dispatches.len(), 1);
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
}
