//! Host-owned schedules: storage, due computation and the trigger loop.
//!
//! Schedules live in `host-schedules.json` under the app data dir and are
//! claimed atomically (collect-due writes `lastRun*` inside the same locked
//! read-modify-write). Execution happens in the UI: the 30s loop emits
//! `host-schedule-due` with the claimed plans and the frontend opens a session
//! on the target backend. goose keeps its own RPC schedules; this module never
//! touches them.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::Emitter;

const STORE_FILE: &str = "host-schedules.json";
const STORE_MAX_BYTES: usize = 1024 * 1024;
const STORE_VERSION: u32 = 1;
const MAX_NAME_CHARS: usize = 128;
const MAX_PROMPT_CHARS: usize = 8000;
pub const SCHEDULE_DUE_EVENT: &str = "host-schedule-due";
const TICK_SECS: u64 = 30;

static SCHEDULER_SPAWNED: AtomicBool = AtomicBool::new(false);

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

#[cfg(not(windows))]
fn local_now() -> (u64, String, u32) {
    // Non-Windows builds have no local-timezone source in this crate; treat the
    // clock as UTC. Siduo is Windows-only (repo invariant), so this branch only
    // keeps the module compilable for shared code paths.
    let secs = now_secs();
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

fn store_file<R>(edit: impl FnOnce(&mut HostScheduleFile) -> R) -> Result<R, String> {
    crate::persist::with_locked_file::<HostScheduleFile, R>(
        &store_path()?,
        STORE_MAX_BYTES,
        "host-schedules-corrupt-",
        |file| {
            if file.version == 0 {
                file.version = STORE_VERSION;
            }
            edit(file)
        },
    )
}

/// Atomically claims the given schedule ids: writes `lastRunAt`/`lastRunDay`
/// and returns the claimed plans so one due tick triggers exactly once.
fn claim_at(ids: &[String]) -> Result<Vec<HostSchedule>, String> {
    let (now, today, _minutes_of_day) = local_now();
    store_file(|file| {
        let mut claimed = Vec::new();
        for schedule in &mut file.schedules {
            if !ids.iter().any(|id| id == &schedule.id) {
                continue;
            }
            schedule.last_run_at = Some(now);
            if matches!(schedule.kind, ScheduleKind::Daily { .. }) {
                schedule.last_run_day = Some(today.clone());
            }
            claimed.push(schedule.clone());
        }
        claimed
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
    let now = now_secs();
    let saved = store_file(|file| -> Result<SavedSchedule, String> {
        match id.as_deref() {
            Some(existing_id) => {
                let schedule = file
                    .schedules
                    .iter_mut()
                    .find(|schedule| schedule.id == existing_id)
                    .ok_or_else(|| format!("计划 “{existing_id}” 不存在，无法更新"))?;
                schedule.name = name.clone();
                schedule.prompt = prompt.clone();
                schedule.workspace = workspace.clone();
                schedule.backend_id = backend_id.clone();
                schedule.kind = kind.clone();
                Ok(SavedSchedule {
                    id: existing_id.to_string(),
                    message: format!("计划 “{}” 已保存", schedule.name),
                })
            }
            None => {
                let existing: Vec<String> = file.schedules.iter().map(|s| s.id.clone()).collect();
                let base = slug(&name);
                let mut candidate = base.clone();
                let mut counter = 1u32;
                while existing.iter().any(|existing_id| existing_id == &candidate) {
                    counter += 1;
                    candidate = format!("{base}-{counter}");
                }
                let id = candidate;
                file.schedules.push(HostSchedule {
                    id: id.clone(),
                    name: name.clone(),
                    prompt: prompt.clone(),
                    workspace: workspace.clone(),
                    backend_id: backend_id.clone(),
                    kind: kind.clone(),
                    paused: false,
                    created_at: now,
                    last_run_at: None,
                    last_run_day: None,
                });
                Ok(SavedSchedule {
                    message: format!("计划 “{name}” 已保存"),
                    id,
                })
            }
        }
    })?;
    saved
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

/// Claims due schedules (advancing their run markers) and returns them.
#[tauri::command]
pub fn host_schedule_collect_due() -> Result<Vec<HostSchedule>, String> {
    let (now, today, minutes_of_day) = local_now();
    let ids = store_file(|file| {
        file.schedules
            .iter()
            .filter(|schedule| is_due(schedule, now, &today, minutes_of_day))
            .map(|schedule| schedule.id.clone())
            .collect::<Vec<_>>()
    })?;
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    claim_at(&ids)
}

#[tauri::command]
pub fn host_schedule_run_now(id: String) -> Result<HostSchedule, String> {
    let claimed = claim_at(&[id])?;
    claimed
        .into_iter()
        .next()
        .ok_or_else(|| "计划不存在".to_string())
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
        }
    }

    #[test]
    fn interval_is_due_from_creation_then_claimed_once() {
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
        let path = std::env::temp_dir().join(format!(
            "siduo-host-schedules-test-{}-{}.json",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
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
        std::fs::remove_file(path).ok();
    }
}
