//! Host-owned schedules: storage, due computation, claim leases and the trigger
//! loop.
//!
//! Schedules live in `host-schedules.json` under the app data dir. Due detection
//! and claiming happen inside one locked read-modify-write: a claimed plan gets
//! a unique `claimId` plus `claimedAt` (a [`CLAIM_LEASE_SECS`] lease) while its
//! `lastRunAt`/`lastRunDay` stay untouched until the UI reports success through
//! `host_schedule_confirm_run`. A failed run calls `host_schedule_release_run`
//! so the next tick can retry; an expired lease can be re-claimed and stale
//! claim ids are rejected. Execution happens in the UI: the 30s loop (and
//! `run_now`) emits `host-schedule-due` with the claimed plans and the frontend
//! opens a session on the target backend. goose keeps its own RPC schedules;
//! this module never touches them.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::Emitter;

const STORE_FILE: &str = "host-schedules.json";
const STORE_MAX_BYTES: usize = 1024 * 1024;
const STORE_VERSION: u32 = 1;
const MAX_NAME_CHARS: usize = 128;
const MAX_PROMPT_CHARS: usize = 8000;
pub const SCHEDULE_DUE_EVENT: &str = "host-schedule-due";
const TICK_SECS: u64 = 30;
/// How long a claim blocks other collectors before it may be re-claimed.
pub const CLAIM_LEASE_SECS: u64 = 120;

static SCHEDULER_SPAWNED: AtomicBool = AtomicBool::new(false);
static CLAIM_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ScheduleKind {
    Interval {
        /// Whole minutes between runs, 5..=10080.
        minutes: u32,
    },
    Daily {
        /// Local time of day, "HH:MM".
        time: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostSchedule {
    id: String,
    name: String,
    prompt: String,
    workspace: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    backend_id: Option<String>,
    kind: ScheduleKind,
    #[serde(default)]
    paused: bool,
    created_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_run_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_run_day: Option<String>,
    /// Unique id of the in-flight execution, absent when nobody holds the plan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    claim_id: Option<String>,
    /// Epoch seconds when the in-flight claim was taken (lease start).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    claimed_at: Option<u64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedSchedule {
    id: String,
    message: String,
}

#[derive(Default, Serialize, Deserialize)]
struct HostScheduleFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    schedules: Vec<HostSchedule>,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn new_claim_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let seq = CLAIM_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{nanos:x}-{seq:x}")
}

/// Local wall-clock snapshot: (epoch secs, "YYYY-MM-DD", minutes since midnight).
#[cfg(windows)]
fn local_now() -> (u64, String, u32) {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    let mut system_time: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut system_time) };
    let date = format!(
        "{:04}-{:02}-{:02}",
        system_time.wYear, system_time.wMonth, system_time.wDay
    );
    let minutes = u32::from(system_time.wHour) * 60 + u32::from(system_time.wMinute);
    (now_secs(), date, minutes)
}

#[cfg(unix)]
fn local_now() -> (u64, String, u32) {
    // Local wall clock from the C library, matching Windows' GetLocalTime.
    let secs = now_secs();
    let time = secs as libc::time_t;
    let mut local: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: `time` and `local` are valid for the call; localtime_r is thread-safe.
    let result = unsafe { libc::localtime_r(&time, &mut local) };
    if result.is_null() {
        return utc_now(secs);
    }
    let date = format!(
        "{:04}-{:02}-{:02}",
        local.tm_year + 1900,
        local.tm_mon + 1,
        local.tm_mday
    );
    let minutes = (local.tm_hour as u32) * 60 + (local.tm_min as u32);
    (secs, date, minutes)
}

#[cfg(not(any(windows, unix)))]
fn local_now() -> (u64, String, u32) {
    utc_now(now_secs())
}

/// UTC fallback used when the platform has no local-time source.
#[cfg(not(windows))]
fn utc_now(secs: u64) -> (u64, String, u32) {
    let days = secs / 86_400;
    let minutes_of_day = u32::try_from((secs % 86_400) / 60).unwrap_or(0);
    // Civil-from-days (Howard Hinnant's algorithm) without external crates.
    let z = i64::try_from(days).unwrap_or(0) + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    (
        secs,
        format!("{year:04}-{month:02}-{day:02}"),
        minutes_of_day,
    )
}

fn store_path() -> Result<PathBuf, String> {
    Ok(crate::data_root()?.join(STORE_FILE))
}

fn reject_control(text: &str) -> bool {
    text.chars().any(char::is_control)
}

fn validate_text(field: &str, value: &str, max_chars: usize) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err(format!("{field}不能为空"));
    }
    if value.chars().count() > max_chars {
        return Err(format!("{field}过长"));
    }
    if reject_control(value) {
        return Err(format!("{field}包含控制字符"));
    }
    Ok(())
}

fn validate_kind(kind: &ScheduleKind) -> Result<(), String> {
    match kind {
        ScheduleKind::Interval { minutes } => {
            if !(5..=10080).contains(minutes) {
                return Err("间隔分钟数必须在 5 到 10080 之间".to_string());
            }
            Ok(())
        }
        ScheduleKind::Daily { time } => {
            let Some((hour_text, minute_text)) = time.split_once(':') else {
                return Err("每日时间必须是 HH:MM".to_string());
            };
            let digits_ok =
                |text: &str| text.len() == 2 && text.chars().all(|ch| ch.is_ascii_digit());
            if !digits_ok(hour_text) || !digits_ok(minute_text) {
                return Err("每日时间必须是补零的 HH:MM".to_string());
            }
            let Ok(hour) = hour_text.parse::<u32>() else {
                return Err("每日时间的小时无效".to_string());
            };
            let Ok(minute) = minute_text.parse::<u32>() else {
                return Err("每日时间的分钟无效".to_string());
            };
            if hour > 23 || minute > 59 {
                return Err("每日时间超出 00:00–23:59".to_string());
            }
            Ok(())
        }
    }
}

fn validate_schedule(
    name: &str,
    prompt: &str,
    workspace: &str,
    kind: &ScheduleKind,
) -> Result<(), String> {
    validate_text("名称", name, MAX_NAME_CHARS)?;
    validate_text("提示词", prompt, MAX_PROMPT_CHARS)?;
    validate_text("工作区", workspace, 1024)?;
    validate_kind(kind)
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
        "schedule".to_string()
    } else {
        base
    }
}

fn is_due(schedule: &HostSchedule, now: u64, today: &str, minutes_of_day: u32) -> bool {
    if schedule.paused {
        return false;
    }
    match &schedule.kind {
        ScheduleKind::Interval { minutes } => {
            let base = schedule.last_run_at.unwrap_or(schedule.created_at);
            let step = u64::from(*minutes) * 60;
            now.saturating_sub(base) >= step
        }
        ScheduleKind::Daily { time } => {
            if schedule.last_run_day.as_deref() == Some(today) {
                return false;
            }
            let Some((hour_text, minute_text)) = time.split_once(':') else {
                return false;
            };
            let Ok(hour) = hour_text.parse::<u32>() else {
                return false;
            };
            let Ok(minute) = minute_text.parse::<u32>() else {
                return false;
            };
            minutes_of_day >= hour * 60 + minute
        }
    }
}

/// A claim is active while it is held and its lease has not elapsed.
fn claim_active(schedule: &HostSchedule, now: u64) -> bool {
    schedule.claim_id.is_some()
        && matches!(
            schedule.claimed_at,
            Some(claimed_at) if now.saturating_sub(claimed_at) < CLAIM_LEASE_SECS
        )
}

/// A confirm/release is accepted only for the current, non-expired holder.
fn claim_current(schedule: &HostSchedule, claim_id: &str, now: u64) -> bool {
    schedule.claim_id.as_deref() == Some(claim_id)
        && matches!(
            schedule.claimed_at,
            Some(claimed_at) if now.saturating_sub(claimed_at) < CLAIM_LEASE_SECS
        )
}

fn store_file_at<R>(
    path: &std::path::Path,
    edit: impl FnOnce(&mut HostScheduleFile) -> R,
) -> Result<R, String> {
    // `with_locked_file` always writes its value back, which would rewrite a
    // future-version file through today's struct and drop unknown fields. Do
    // the read-modify-write explicitly under the same per-path lock so the
    // version check can reject before anything is written.
    crate::persist::with_path_lock(path, || {
        let raw = crate::persist::load_json::<serde_json::Value>(
            path,
            STORE_MAX_BYTES,
            "host-schedules-corrupt-",
        )?
        .unwrap_or_else(|| serde_json::Value::Object(serde_json::Map::new()));
        match store_version_of(&raw)? {
            None | Some(0) => {}
            Some(version) if version == u64::from(STORE_VERSION) => {}
            Some(other) => {
                return Err(format!(
                    "host-schedules.json 版本 {other} 不受支持（当前版本 {STORE_VERSION}），已拒绝加载且未改动文件"
                ));
            }
        }
        let mut file: HostScheduleFile = serde_json::from_value(raw)
            .map_err(|error| format!("host-schedules.json 内容损坏：{error}"))?;
        if file.version == 0 {
            // Missing or 0 version is the old format: migrate on next write.
            file.version = STORE_VERSION;
        }
        let output = edit(&mut file);
        crate::persist::save_json_unlocked(path, &file, STORE_MAX_BYTES)?;
        Ok(output)
    })
}

fn store_version_of(value: &serde_json::Value) -> Result<Option<u64>, String> {
    let object = value
        .as_object()
        .ok_or_else(|| "host-schedules.json 内容损坏：顶层不是对象".to_string())?;
    match object.get("version") {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::Number(number)) => number
            .as_u64()
            .map(Some)
            .ok_or_else(|| "host-schedules.json 的版本字段无效".to_string()),
        Some(_) => Err("host-schedules.json 的版本字段无效".to_string()),
    }
}

fn store_file<R>(edit: impl FnOnce(&mut HostScheduleFile) -> R) -> Result<R, String> {
    store_file_at(&store_path()?, edit)
}

/// One locked transaction: find due plans without a live claim and write a
/// fresh `claimId`/`claimedAt`. `lastRunAt`/`lastRunDay` advance only on
/// confirm, so a crash between claim and execution retries after the lease.
fn collect_due_at(
    path: &std::path::Path,
    now: u64,
    today: &str,
    minutes_of_day: u32,
) -> Result<Vec<HostSchedule>, String> {
    store_file_at(path, |file| {
        let mut claimed = Vec::new();
        for schedule in &mut file.schedules {
            if !is_due(schedule, now, today, minutes_of_day) || claim_active(schedule, now) {
                continue;
            }
            schedule.claim_id = Some(new_claim_id());
            schedule.claimed_at = Some(now);
            claimed.push(schedule.clone());
        }
        claimed
    })
}

/// Claims one plan for immediate execution. Unlike collect-due this ignores
/// the cadence (and `paused`, so a paused plan can still be run manually), but
/// it never steals a live claim.
fn claim_run_now_at(path: &std::path::Path, id: &str, now: u64) -> Result<HostSchedule, String> {
    store_file_at(path, |file| -> Result<HostSchedule, String> {
        let Some(schedule) = file.schedules.iter_mut().find(|schedule| schedule.id == id) else {
            return Err(format!("计划 “{id}” 不存在"));
        };
        if claim_active(schedule, now) {
            return Err(format!("计划 “{id}” 正在执行中，请稍后再试"));
        }
        schedule.claim_id = Some(new_claim_id());
        schedule.claimed_at = Some(now);
        Ok(schedule.clone())
    })?
}

/// Commits a successful run: only the matching, unexpired claim may advance
/// `lastRunAt` (and `lastRunDay` for daily plans) and clear the claim.
fn confirm_run_at(
    path: &std::path::Path,
    id: &str,
    claim_id: &str,
    now: u64,
    today: &str,
) -> Result<bool, String> {
    store_file_at(path, |file| {
        let Some(schedule) = file.schedules.iter_mut().find(|schedule| schedule.id == id) else {
            return false;
        };
        if !claim_current(schedule, claim_id, now) {
            return false;
        }
        schedule.last_run_at = Some(now);
        if matches!(schedule.kind, ScheduleKind::Daily { .. }) {
            schedule.last_run_day = Some(today.to_string());
        }
        schedule.claim_id = None;
        schedule.claimed_at = None;
        true
    })
}

/// Drops the matching claim without advancing any run marker, so the next
/// tick retries the same period.
fn release_run_at(
    path: &std::path::Path,
    id: &str,
    claim_id: &str,
    now: u64,
) -> Result<bool, String> {
    store_file_at(path, |file| {
        let Some(schedule) = file.schedules.iter_mut().find(|schedule| schedule.id == id) else {
            return false;
        };
        if !claim_current(schedule, claim_id, now) {
            return false;
        }
        schedule.claim_id = None;
        schedule.claimed_at = None;
        true
    })
}

fn list_at() -> Result<Vec<HostSchedule>, String> {
    store_file(|file| file.schedules.clone())
}

#[tauri::command]
pub fn host_schedule_list() -> Result<Vec<HostSchedule>, String> {
    list_at()
}

#[tauri::command]
pub fn host_schedule_save(
    name: String,
    prompt: String,
    workspace: String,
    backend_id: Option<String>,
    kind: ScheduleKind,
    id: Option<String>,
) -> Result<SavedSchedule, String> {
    validate_schedule(&name, &prompt, &workspace, &kind)?;
    if let Some(backend_id) = backend_id.as_deref() {
        validate_text("后端 id", backend_id, 128)?;
    }
    save_at(
        &store_path()?,
        SaveScheduleInput {
            id,
            name,
            prompt,
            workspace,
            backend_id,
            kind,
        },
        now_secs(),
    )
}

struct SaveScheduleInput {
    id: Option<String>,
    name: String,
    prompt: String,
    workspace: String,
    backend_id: Option<String>,
    kind: ScheduleKind,
}

fn save_at(
    path: &std::path::Path,
    input: SaveScheduleInput,
    now: u64,
) -> Result<SavedSchedule, String> {
    store_file_at(path, |file| -> Result<SavedSchedule, String> {
        match input.id.as_deref() {
            Some(existing_id) => {
                let schedule = file
                    .schedules
                    .iter_mut()
                    .find(|schedule| schedule.id == existing_id)
                    .ok_or_else(|| format!("计划 “{existing_id}” 不存在，无法更新"))?;
                schedule.name = input.name.clone();
                schedule.prompt = input.prompt.clone();
                schedule.workspace = input.workspace.clone();
                schedule.backend_id = input.backend_id.clone();
                schedule.kind = input.kind.clone();
                // An edit invalidates any in-flight claim: the old holder ran
                // the previous configuration and must not confirm this one.
                schedule.claim_id = None;
                schedule.claimed_at = None;
                Ok(SavedSchedule {
                    id: existing_id.to_string(),
                    message: format!("计划 “{}” 已保存", schedule.name),
                })
            }
            None => {
                let existing: Vec<String> = file.schedules.iter().map(|s| s.id.clone()).collect();
                let base = slug(&input.name);
                let mut candidate = base.clone();
                let mut counter = 1u32;
                while existing.iter().any(|existing_id| existing_id == &candidate) {
                    counter += 1;
                    candidate = format!("{base}-{counter}");
                }
                let id = candidate;
                file.schedules.push(HostSchedule {
                    id: id.clone(),
                    name: input.name.clone(),
                    prompt: input.prompt.clone(),
                    workspace: input.workspace.clone(),
                    backend_id: input.backend_id.clone(),
                    kind: input.kind.clone(),
                    paused: false,
                    created_at: now,
                    last_run_at: None,
                    last_run_day: None,
                    claim_id: None,
                    claimed_at: None,
                });
                Ok(SavedSchedule {
                    message: format!("计划 “{}” 已保存", input.name),
                    id,
                })
            }
        }
    })?
}

#[tauri::command]
pub fn host_schedule_delete(id: String) -> Result<bool, String> {
    store_file(|file| {
        let before = file.schedules.len();
        file.schedules.retain(|schedule| schedule.id != id);
        file.schedules.len() != before
    })
}

#[tauri::command]
pub fn host_schedule_set_paused(id: String, paused: bool) -> Result<(), String> {
    store_file(|file| -> Result<(), String> {
        let schedule = file
            .schedules
            .iter_mut()
            .find(|schedule| schedule.id == id)
            .ok_or_else(|| format!("计划 “{id}” 不存在"))?;
        schedule.paused = paused;
        Ok(())
    })??;
    Ok(())
}

/// Claims due schedules (placeholders only, no run markers) and returns them.
#[tauri::command]
pub fn host_schedule_collect_due() -> Result<Vec<HostSchedule>, String> {
    let (now, today, minutes_of_day) = local_now();
    collect_due_at(&store_path()?, now, &today, minutes_of_day)
}

/// Claims one plan for immediate execution and dispatches it to the UI through
/// the same `host-schedule-due` event the 30s loop uses. A live claim held by
/// another run is reported as a conflict; a missing plan is an error.
#[tauri::command]
pub fn host_schedule_run_now(app: tauri::AppHandle, id: String) -> Result<HostSchedule, String> {
    let (now, _today, _minutes_of_day) = local_now();
    let plan = claim_run_now_at(&store_path()?, &id, now)?;
    if let Err(error) = app.emit(SCHEDULE_DUE_EVENT, std::slice::from_ref(&plan)) {
        // Dispatch failed: hand the claim back so the next tick can retry
        // instead of waiting out the whole lease.
        if let Some(claim_id) = plan.claim_id.as_deref() {
            let _ = release_run_at(&store_path()?, &id, claim_id, now);
        }
        return Err(format!("无法派发计划 “{id}”：{error}"));
    }
    Ok(plan)
}

/// Commits a successful execution reported by the UI: advances the run markers
/// and clears the claim. A stale/unknown claim id returns `false` untouched.
#[tauri::command]
pub fn host_schedule_confirm_run(id: String, claim_id: String) -> Result<bool, String> {
    let (now, today, _minutes_of_day) = local_now();
    confirm_run_at(&store_path()?, &id, &claim_id, now, &today)
}

/// Releases a failed execution's claim without advancing run markers so the
/// next tick retries. A stale/unknown claim id returns `false` untouched.
#[tauri::command]
pub fn host_schedule_release_run(id: String, claim_id: String) -> Result<bool, String> {
    let (now, _today, _minutes_of_day) = local_now();
    release_run_at(&store_path()?, &id, &claim_id, now)
}

/// Background trigger loop: collects due schedules every 30s and emits them to
/// the UI, which performs execution through the normal session machinery.
pub fn spawn_scheduler(app: tauri::AppHandle) {
    if SCHEDULER_SPAWNED.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::Builder::new()
        .name("host-schedules".to_string())
        .spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_secs(TICK_SECS));
            match host_schedule_collect_due() {
                Ok(plans) if plans.is_empty() => {}
                Ok(plans) => {
                    if let Err(error) = app.emit(SCHEDULE_DUE_EVENT, &plans) {
                        crate::log_warn!("host-schedules", "failed to emit due plans: {error}");
                    }
                }
                Err(error) => {
                    crate::log_warn!("host-schedules", "collect-due failed: {error}");
                }
            }
        })
        .map(|_| ())
        .unwrap_or_else(|error| {
            SCHEDULER_SPAWNED.store(false, Ordering::SeqCst);
            crate::log_warn!(
                "host-schedules",
                "failed to spawn scheduler thread: {error}"
            );
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schedule(id: &str, kind: ScheduleKind) -> HostSchedule {
        HostSchedule {
            id: id.to_string(),
            name: id.to_string(),
            prompt: "回复 ok".to_string(),
            workspace: "G:\\work".to_string(),
            backend_id: None,
            kind,
            paused: false,
            created_at: 1_000,
            last_run_at: None,
            last_run_day: None,
            claim_id: None,
            claimed_at: None,
        }
    }

    fn temp_store(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "siduo-host-schedules-test-{tag}-{}-{}-{}.json",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            CLAIM_SEQ.fetch_add(1, Ordering::Relaxed)
        ))
    }

    fn seed(path: &std::path::Path, plans: Vec<HostSchedule>) {
        store_file_at(path, |file| {
            file.version = STORE_VERSION;
            file.schedules = plans;
        })
        .unwrap();
    }

    fn stored(path: &std::path::Path) -> Vec<HostSchedule> {
        store_file_at(path, |file| file.schedules.clone()).unwrap()
    }

    fn save_input(id: Option<&str>, name: &str) -> SaveScheduleInput {
        SaveScheduleInput {
            id: id.map(str::to_string),
            name: name.to_string(),
            prompt: "回复 ok".to_string(),
            workspace: "G:\\work".to_string(),
            backend_id: None,
            kind: ScheduleKind::Interval { minutes: 5 },
        }
    }

    #[test]
    fn interval_is_due_from_creation_then_marker_advances() {
        let mut plan = schedule("tick", ScheduleKind::Interval { minutes: 5 });
        assert!(!is_due(&plan, 1_000 + 299, "2026-12-28", 0));
        assert!(is_due(&plan, 1_000 + 300, "2026-12-28", 0));
        plan.last_run_at = Some(1_000 + 300);
        assert!(!is_due(&plan, 1_000 + 599, "2026-12-28", 0));
        assert!(is_due(&plan, 1_000 + 600, "2026-12-28", 0));
    }

    #[test]
    fn daily_is_due_after_the_local_time_once_per_day() {
        let mut plan = schedule(
            "morning",
            ScheduleKind::Daily {
                time: "08:30".to_string(),
            },
        );
        assert!(!is_due(&plan, 86_400, "2026-12-28", 8 * 60 + 29));
        assert!(is_due(&plan, 86_400, "2026-12-28", 8 * 60 + 30));
        plan.last_run_day = Some("2026-12-28".to_string());
        assert!(!is_due(&plan, 86_400 + 3_600, "2026-12-28", 23 * 60));
        assert!(!is_due(&plan, 86_400 + 3_600, "2026-12-29", 8 * 60 + 29));
        assert!(is_due(&plan, 86_400 + 3_600, "2026-12-29", 8 * 60 + 30));
    }

    #[test]
    fn paused_plans_never_run() {
        let mut plan = schedule("paused", ScheduleKind::Interval { minutes: 5 });
        plan.paused = true;
        assert!(!is_due(&plan, 10_000, "2026-12-28", 0));
    }

    #[test]
    fn validation_rejects_bad_fields_and_kinds() {
        assert!(
            validate_schedule("", "p", "G:\\w", &ScheduleKind::Interval { minutes: 10 }).is_err()
        );
        assert!(
            validate_schedule("n", " \n", "G:\\w", &ScheduleKind::Interval { minutes: 10 })
                .is_err()
        );
        assert!(validate_schedule(
            "n\u{7}",
            "p",
            "G:\\w",
            &ScheduleKind::Interval { minutes: 10 }
        )
        .is_err());
        assert!(validate_schedule("n", "p", "", &ScheduleKind::Interval { minutes: 10 }).is_err());
        assert!(
            validate_schedule("n", "p", "G:\\w", &ScheduleKind::Interval { minutes: 4 }).is_err()
        );
        assert!(validate_schedule(
            "n",
            "p",
            "G:\\w",
            &ScheduleKind::Interval { minutes: 10_081 }
        )
        .is_err());
        assert!(validate_schedule(
            "n",
            "p",
            "G:\\w",
            &ScheduleKind::Daily {
                time: "24:00".into()
            }
        )
        .is_err());
        assert!(validate_schedule(
            "n",
            "p",
            "G:\\w",
            &ScheduleKind::Daily {
                time: "8:30".into()
            }
        )
        .is_err());
        assert!(validate_schedule(
            "n",
            "p",
            "G:\\w",
            &ScheduleKind::Daily {
                time: "ab:cd".into()
            }
        )
        .is_err());
        assert!(validate_schedule(
            "n",
            "p",
            "G:\\w",
            &ScheduleKind::Daily {
                time: "23:59".into()
            }
        )
        .is_ok());
    }

    #[test]
    fn slugs_are_unique_and_filesystem_safe() {
        assert_eq!(slug("每日检查"), "schedule");
        assert_eq!(slug("Code Review"), "code-review");
        assert_eq!(slug("code  review!!"), "code-review");
        let base = slug("code review");
        assert_eq!(format!("{base}-2"), "code-review-2");
    }

    #[test]
    fn store_roundtrip_via_persist_layer() {
        let path = temp_store("roundtrip");
        let plan = schedule("roundtrip", ScheduleKind::Interval { minutes: 30 });
        crate::persist::with_locked_file::<HostScheduleFile, ()>(
            &path,
            STORE_MAX_BYTES,
            "t-",
            |file| {
                file.version = STORE_VERSION;
                file.schedules.push(plan.clone());
            },
        )
        .unwrap();
        let loaded = crate::persist::with_locked_file::<HostScheduleFile, Vec<HostSchedule>>(
            &path,
            STORE_MAX_BYTES,
            "t-",
            |file| file.schedules.clone(),
        )
        .unwrap();
        assert_eq!(loaded, vec![plan]);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn claim_fields_are_camel_case_optional_and_backward_compatible() {
        let mut plan = schedule("compat", ScheduleKind::Interval { minutes: 5 });
        let legacy = serde_json::to_string(&plan).unwrap();
        assert!(!legacy.contains("claimId"), "{legacy}");
        assert!(!legacy.contains("claimedAt"), "{legacy}");
        let parsed: HostSchedule = serde_json::from_str(&legacy).unwrap();
        assert_eq!(parsed, plan);

        plan.claim_id = Some("claim-1".to_string());
        plan.claimed_at = Some(1_300);
        let json = serde_json::to_string(&plan).unwrap();
        assert!(json.contains("\"claimId\":\"claim-1\""), "{json}");
        assert!(json.contains("\"claimedAt\":1300"), "{json}");
        let parsed: HostSchedule = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, plan);
    }

    #[test]
    fn claim_holds_place_without_advancing_markers_and_confirm_commits_interval() {
        let path = temp_store("confirm-interval");
        seed(
            &path,
            vec![schedule("tick", ScheduleKind::Interval { minutes: 5 })],
        );
        assert!(collect_due_at(&path, 1_299, "2026-12-28", 0)
            .unwrap()
            .is_empty());

        let claimed = collect_due_at(&path, 1_300, "2026-12-28", 0).unwrap();
        assert_eq!(claimed.len(), 1);
        let claim_id = claimed[0].claim_id.clone().expect("claim id");
        assert_eq!(claimed[0].claimed_at, Some(1_300));
        assert_eq!(claimed[0].last_run_at, None);
        // Active claim blocks a second collect in the same period.
        assert!(collect_due_at(&path, 1_300, "2026-12-28", 0)
            .unwrap()
            .is_empty());
        // Markers stay untouched until confirm.
        assert_eq!(stored(&path)[0].last_run_at, None);
        assert_eq!(stored(&path)[0].last_run_day, None);

        assert!(!confirm_run_at(&path, "tick", "wrong", 1_301, "2026-12-28").unwrap());
        assert_eq!(stored(&path)[0].last_run_at, None);
        assert!(confirm_run_at(&path, "tick", &claim_id, 1_301, "2026-12-28").unwrap());
        let after = stored(&path);
        assert_eq!(after[0].last_run_at, Some(1_301));
        assert_eq!(after[0].last_run_day, None);
        assert_eq!(after[0].claim_id, None);
        assert_eq!(after[0].claimed_at, None);

        // The confirmed period is no longer due; the next period is.
        assert!(collect_due_at(&path, 1_301 + 299, "2026-12-28", 0)
            .unwrap()
            .is_empty());
        assert_eq!(
            collect_due_at(&path, 1_301 + 300, "2026-12-28", 0)
                .unwrap()
                .len(),
            1
        );
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn confirm_commits_daily_marker_and_same_day_is_not_due() {
        let path = temp_store("confirm-daily");
        seed(
            &path,
            vec![schedule(
                "morning",
                ScheduleKind::Daily {
                    time: "08:30".to_string(),
                },
            )],
        );
        let morning = 86_400;
        let today = "2026-12-28";
        let claimed = collect_due_at(&path, morning, today, 8 * 60 + 30).unwrap();
        assert_eq!(claimed.len(), 1);
        let claim_id = claimed[0].claim_id.clone().expect("claim id");
        assert_eq!(claimed[0].last_run_day, None);

        assert!(confirm_run_at(&path, "morning", &claim_id, morning, today).unwrap());
        let after = stored(&path);
        assert_eq!(after[0].last_run_day.as_deref(), Some(today));
        assert_eq!(after[0].last_run_at, Some(morning));
        assert_eq!(after[0].claim_id, None);

        assert!(collect_due_at(&path, morning + 3_600, today, 23 * 60)
            .unwrap()
            .is_empty());
        let tomorrow = morning + 86_400;
        assert!(collect_due_at(&path, tomorrow, "2026-12-29", 8 * 60 + 29)
            .unwrap()
            .is_empty());
        assert_eq!(
            collect_due_at(&path, tomorrow, "2026-12-29", 8 * 60 + 30)
                .unwrap()
                .len(),
            1
        );
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn release_keeps_markers_and_allows_next_tick_to_reclaim() {
        let path = temp_store("release");
        seed(
            &path,
            vec![schedule("tick", ScheduleKind::Interval { minutes: 5 })],
        );
        let first = collect_due_at(&path, 1_300, "2026-12-28", 0).unwrap();
        let first_id = first[0].claim_id.clone().expect("claim id");

        assert!(release_run_at(&path, "tick", &first_id, 1_301).unwrap());
        let after = stored(&path);
        assert_eq!(after[0].last_run_at, None);
        assert_eq!(after[0].last_run_day, None);
        assert_eq!(after[0].claim_id, None);
        assert_eq!(after[0].claimed_at, None);
        // A released claim can neither confirm nor release again.
        assert!(!release_run_at(&path, "tick", &first_id, 1_302).unwrap());
        assert!(!confirm_run_at(&path, "tick", &first_id, 1_302, "2026-12-28").unwrap());

        let second = collect_due_at(&path, 1_302, "2026-12-28", 0).unwrap();
        assert_eq!(second.len(), 1);
        assert_ne!(second[0].claim_id.as_deref(), Some(first_id.as_str()));
        assert_eq!(second[0].last_run_at, None);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn expired_lease_can_be_reclaimed_and_stale_claims_are_rejected() {
        let path = temp_store("lease");
        seed(
            &path,
            vec![schedule("tick", ScheduleKind::Interval { minutes: 5 })],
        );
        let t0 = 1_300;
        let first = collect_due_at(&path, t0, "2026-12-28", 0).unwrap();
        let first_id = first[0].claim_id.clone().expect("claim id");

        assert!(
            collect_due_at(&path, t0 + CLAIM_LEASE_SECS - 1, "2026-12-28", 0)
                .unwrap()
                .is_empty()
        );

        // Once the lease elapsed, even before a new collector arrives, the
        // stale holder can no longer confirm or release.
        let expired_at = t0 + CLAIM_LEASE_SECS;
        assert!(!confirm_run_at(&path, "tick", &first_id, expired_at, "2026-12-28").unwrap());
        assert!(!release_run_at(&path, "tick", &first_id, expired_at).unwrap());
        assert_eq!(stored(&path)[0].last_run_at, None);
        assert_eq!(
            stored(&path)[0].claim_id.as_deref(),
            Some(first_id.as_str())
        );

        let second = collect_due_at(&path, expired_at, "2026-12-28", 0).unwrap();
        assert_eq!(second.len(), 1);
        let second_id = second[0].claim_id.clone().expect("claim id");
        assert_ne!(second_id, first_id);
        assert_eq!(second[0].claimed_at, Some(expired_at));
        assert_eq!(second[0].last_run_at, None);

        // The superseded id stays rejected; the new holder can confirm.
        assert!(!confirm_run_at(&path, "tick", &first_id, expired_at + 1, "2026-12-28").unwrap());
        assert!(!release_run_at(&path, "tick", &first_id, expired_at + 1).unwrap());
        assert!(confirm_run_at(&path, "tick", &second_id, expired_at + 1, "2026-12-28").unwrap());
        let after = stored(&path);
        assert_eq!(after[0].last_run_at, Some(expired_at + 1));
        assert_eq!(after[0].claim_id, None);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn concurrent_collect_claims_each_plan_exactly_once() {
        use std::sync::{Arc, Barrier};

        let path = temp_store("concurrent-collect");
        seed(
            &path,
            vec![
                schedule("a", ScheduleKind::Interval { minutes: 5 }),
                schedule(
                    "b",
                    ScheduleKind::Daily {
                        time: "08:30".to_string(),
                    },
                ),
            ],
        );
        let workers = 8usize;
        let barrier = Arc::new(Barrier::new(workers));
        let mut handles = Vec::new();
        for _ in 0..workers {
            let path = path.clone();
            let barrier = Arc::clone(&barrier);
            handles.push(std::thread::spawn(move || {
                barrier.wait();
                collect_due_at(&path, 86_400, "2026-12-28", 8 * 60 + 30).unwrap()
            }));
        }
        let mut claimed_ids = Vec::new();
        for handle in handles {
            let claimed = handle.join().unwrap();
            for plan in claimed {
                claimed_ids.push((plan.id, plan.claim_id.expect("claim id")));
            }
        }
        claimed_ids.sort();
        assert_eq!(claimed_ids.len(), 2, "{claimed_ids:?}");
        assert_eq!(claimed_ids[0].0, "a");
        assert_eq!(claimed_ids[1].0, "b");
        assert_ne!(claimed_ids[0].1, claimed_ids[1].1);
        let stored = stored(&path);
        assert_eq!(stored.len(), 2);
        for plan in &stored {
            assert_eq!(plan.claimed_at, Some(86_400));
            assert_eq!(plan.last_run_at, None);
            assert_eq!(plan.last_run_day, None);
        }
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn run_now_and_collect_do_not_double_claim() {
        let path = temp_store("run-now");
        seed(
            &path,
            vec![schedule("tick", ScheduleKind::Interval { minutes: 5 })],
        );
        let run = claim_run_now_at(&path, "tick", 1_300).unwrap();
        let run_id = run.claim_id.clone().expect("claim id");
        assert_eq!(run.claimed_at, Some(1_300));
        assert_eq!(stored(&path)[0].last_run_at, None);
        assert!(collect_due_at(&path, 1_300, "2026-12-28", 0)
            .unwrap()
            .is_empty());
        let conflict = claim_run_now_at(&path, "tick", 1_300).unwrap_err();
        assert!(conflict.contains("正在执行中"), "{conflict}");
        assert!(conflict.contains("tick"), "{conflict}");

        assert!(confirm_run_at(&path, "tick", &run_id, 1_301, "2026-12-28").unwrap());
        assert_eq!(stored(&path)[0].last_run_at, Some(1_301));

        // Collect first blocks run_now on the same live claim.
        let next_due = 1_301 + 300;
        assert_eq!(
            collect_due_at(&path, next_due, "2026-12-28", 0)
                .unwrap()
                .len(),
            1
        );
        let conflict = claim_run_now_at(&path, "tick", next_due).unwrap_err();
        assert!(conflict.contains("正在执行中"), "{conflict}");

        let missing = claim_run_now_at(&path, "missing", next_due).unwrap_err();
        assert!(missing.contains("不存在"), "{missing}");

        // A plan that is not due yet can still be run manually.
        let manual_path = temp_store("run-now-manual");
        seed(
            &manual_path,
            vec![schedule("tick", ScheduleKind::Interval { minutes: 5 })],
        );
        assert!(collect_due_at(&manual_path, 1_100, "2026-12-28", 0)
            .unwrap()
            .is_empty());
        let manual = claim_run_now_at(&manual_path, "tick", 1_100).unwrap();
        assert!(manual.claim_id.is_some());
        assert_eq!(manual.claimed_at, Some(1_100));
        assert_eq!(manual.last_run_at, None);
        assert!(collect_due_at(&manual_path, 1_100, "2026-12-28", 0)
            .unwrap()
            .is_empty());
        std::fs::remove_file(&path).ok();
        std::fs::remove_file(&manual_path).ok();
    }

    #[test]
    fn paused_plan_is_skipped_by_collect_but_run_now_is_manual_and_claim_settles() {
        let path = temp_store("paused");
        let mut plan = schedule("paused", ScheduleKind::Interval { minutes: 5 });
        plan.paused = true;
        seed(&path, vec![plan]);
        assert!(collect_due_at(&path, 1_300, "2026-12-28", 0)
            .unwrap()
            .is_empty());

        let manual = claim_run_now_at(&path, "paused", 1_300).unwrap();
        assert!(manual.paused);
        let claim_id = manual.claim_id.clone().expect("claim id");
        assert_eq!(manual.claimed_at, Some(1_300));

        // Toggling paused never clears an in-flight claim.
        store_file_at(&path, |file| {
            let schedule = &mut file.schedules[0];
            assert_eq!(schedule.claim_id.as_deref(), Some(claim_id.as_str()));
            schedule.paused = false;
            schedule.paused = true;
        })
        .unwrap();
        assert!(confirm_run_at(&path, "paused", &claim_id, 1_301, "2026-12-28").unwrap());
        let after = stored(&path);
        assert!(after[0].paused);
        assert_eq!(after[0].last_run_at, Some(1_301));
        assert_eq!(after[0].claim_id, None);
        assert!(collect_due_at(&path, 10_000, "2026-12-28", 0)
            .unwrap()
            .is_empty());
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn saving_a_plan_clears_its_claim() {
        let path = temp_store("save-claim");
        let created = save_at(&path, save_input(None, "tick"), 1_000).unwrap();
        assert_eq!(created.id, "tick");
        assert_eq!(stored(&path)[0].claim_id, None);
        assert_eq!(stored(&path)[0].claimed_at, None);

        let claimed = collect_due_at(&path, 1_300, "2026-12-28", 0).unwrap();
        assert_eq!(claimed.len(), 1);
        let claim_id = claimed[0].claim_id.clone().expect("claim id");

        let updated = save_at(&path, save_input(Some("tick"), "renamed"), 1_400).unwrap();
        assert_eq!(updated.id, "tick");
        let after = stored(&path);
        assert_eq!(after[0].name, "renamed");
        assert_eq!(after[0].claim_id, None);
        assert_eq!(after[0].claimed_at, None);
        assert_eq!(after[0].last_run_at, None);
        assert!(!confirm_run_at(&path, "tick", &claim_id, 1_401, "2026-12-28").unwrap());
        assert!(!release_run_at(&path, "tick", &claim_id, 1_401).unwrap());
        // The edited plan is still due and can be claimed by the next tick.
        assert_eq!(
            collect_due_at(&path, 1_401, "2026-12-28", 0).unwrap().len(),
            1
        );
        let missing = save_at(&path, save_input(Some("ghost"), "ghost"), 1_500).unwrap_err();
        assert!(missing.contains("不存在"), "{missing}");
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn rejects_unknown_or_future_schedule_file_versions_without_rewriting_them() {
        let path = temp_store("future-version");
        let original = r#"{"version":99,"futureField":{"keep":true},"schedules":[]}"#;
        std::fs::write(&path, original).unwrap();

        let read_error = store_file_at(&path, |file| file.schedules.clone()).unwrap_err();
        assert!(
            read_error.contains("版本") && read_error.contains("99"),
            "{read_error}"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);

        let save_error = save_at(&path, save_input(None, "tick"), 1_000).unwrap_err();
        assert!(save_error.contains("版本"), "{save_error}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);

        let collect_error = collect_due_at(&path, 1_300, "2026-12-28", 0).unwrap_err();
        assert!(collect_error.contains("版本"), "{collect_error}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);

        let confirm_error =
            confirm_run_at(&path, "tick", "claim", 1_300, "2026-12-28").unwrap_err();
        assert!(confirm_error.contains("版本"), "{confirm_error}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);

        let release_error = release_run_at(&path, "tick", "claim", 1_300).unwrap_err();
        assert!(release_error.contains("版本"), "{release_error}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn migrates_missing_or_zero_schedule_file_version_to_current() {
        for (label, legacy_version) in [("missing", None), ("zero", Some(0u32))] {
            let path = temp_store(&format!("migrate-{label}"));
            let plan = schedule("legacy", ScheduleKind::Interval { minutes: 10 });
            let mut doc = serde_json::json!({ "schedules": [plan] });
            if let Some(version) = legacy_version {
                doc["version"] = serde_json::json!(version);
            }
            std::fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();

            let listed = store_file_at(&path, |file| file.schedules.clone()).unwrap();
            assert_eq!(listed.len(), 1, "{label}");
            assert_eq!(listed[0].name, "legacy", "{label}");

            let stored: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert_eq!(stored["version"], STORE_VERSION, "{label}");
            assert_eq!(stored["schedules"].as_array().unwrap().len(), 1, "{label}");
            std::fs::remove_file(&path).ok();
        }
    }

    #[test]
    fn rejects_oversized_schedule_files_without_rewriting_them() {
        let path = temp_store("oversize");
        let oversized = vec![b' '; STORE_MAX_BYTES + 1];
        std::fs::write(&path, &oversized).unwrap();
        let error = store_file_at(&path, |file| file.schedules.clone()).unwrap_err();
        assert!(error.contains("超过大小上限"), "{error}");
        assert_eq!(std::fs::read(&path).unwrap(), oversized);
        std::fs::remove_file(&path).ok();
    }
}
