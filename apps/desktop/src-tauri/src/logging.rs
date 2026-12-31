use crate::redaction::redact;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Error,
    Warn,
    Info,
    Debug,
}

impl Level {
    fn label(self) -> &'static str {
        match self {
            Level::Error => "ERROR",
            Level::Warn => "WARN",
            Level::Info => "INFO",
            Level::Debug => "DEBUG",
        }
    }
}

const RETENTION_DAYS: u64 = 7;
const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;
const MAX_LOG_PARTS: u32 = 3;
static MIN_LEVEL: OnceLock<Level> = OnceLock::new();
static LOG_DIR: OnceLock<PathBuf> = OnceLock::new();
static LOG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn init(dir: PathBuf) {
    let _ = fs::create_dir_all(&dir);
    let day = current_day();
    let _ = prune_logs(&dir, day);
    let level = std::env::var("SIDUO_LOG_LEVEL")
        .ok()
        .and_then(|value| parse_level(&value))
        .unwrap_or(Level::Info);
    let _ = MIN_LEVEL.set(level);
    let _ = LOG_DIR.set(dir);
}

pub fn parse_level(value: &str) -> Option<Level> {
    match value.trim().to_ascii_lowercase().as_str() {
        "error" => Some(Level::Error),
        "warn" | "warning" => Some(Level::Warn),
        "info" => Some(Level::Info),
        "debug" => Some(Level::Debug),
        _ => None,
    }
}

fn enabled(level: Level) -> bool {
    level <= *MIN_LEVEL.get().unwrap_or(&Level::Info)
}

pub fn format_line(scope: &str, message: &str) -> String {
    let redacted = redact(message);
    if redacted != message {
        // FR-013: the report lists redaction hits per surface, so the log face
        // counts only lines the redactor actually rewrote.
        crate::governance::audit::record_redaction_hit(
            crate::governance::audit::RedactionFace::Log,
        );
    }
    format!("[siduo:{scope}] {redacted}")
}

pub fn format_entry(level: Level, scope: &str, message: &str) -> String {
    format!("[{}] {}", level.label(), format_line(scope, message))
}

pub(crate) fn days_from_civil(year: i32, month: u32, day: u32) -> u64 {
    // Howard Hinnant's civil-date algorithm, days since 1970-01-01.
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = (year - era * 400) as u32;
    let month_prime = (month + 9) % 12;
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era as i64 * 146_097 + day_of_era as i64 - 719_468;
    days.max(0) as u64
}

fn leap_year(year: u32) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}

fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

fn parse_date(value: &str) -> Option<u64> {
    if value.len() != 10 || value.as_bytes()[4] != b'-' || value.as_bytes()[7] != b'-' {
        return None;
    }
    let year: i32 = value[0..4].parse().ok()?;
    let month: u32 = value[5..7].parse().ok()?;
    let day: u32 = value[8..10].parse().ok()?;
    if year < 0 || !(1..=12).contains(&month) || day < 1 {
        return None;
    }
    if day > days_in_month(year as u32, month) {
        return None;
    }
    Some(days_from_civil(year, month, day))
}

pub(crate) fn parse_log_day(name: &str) -> Option<u64> {
    let value = if let Some(rest) = name.strip_prefix("siduo-audit-") {
        rest.strip_suffix(".log")?
    } else {
        name.strip_prefix("siduo-")?.strip_suffix(".log")?
    };
    let base = match value.rsplit_once('.') {
        Some((base, part)) if !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()) => base,
        _ => value,
    };
    parse_date(base).or_else(|| base.parse().ok())
}

pub(crate) fn local_date() -> String {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::GetLocalTime;
        // SAFETY: SYSTEMTIME is plain-old-data, so zeroing is a valid value;
        // GetLocalTime then fills it through a valid out-pointer.
        let mut time = unsafe { std::mem::zeroed::<windows_sys::Win32::Foundation::SYSTEMTIME>() };
        // SAFETY: `time` is a live, correctly sized SYSTEMTIME.
        unsafe { GetLocalTime(&mut time) };
        format!("{:04}-{:02}-{:02}", time.wYear, time.wMonth, time.wDay)
    }
    #[cfg(unix)]
    {
        // Local wall clock from the C library, matching Windows' GetLocalTime.
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs() as libc::time_t)
            .unwrap_or(0);
        let mut local: libc::tm = unsafe { std::mem::zeroed() };
        // SAFETY: `now` and `local` are valid for the call; localtime_r is thread-safe.
        let result = unsafe { libc::localtime_r(&now, &mut local) };
        if result.is_null() {
            "1970-01-01".to_string()
        } else {
            format!(
                "{:04}-{:02}-{:02}",
                local.tm_year + 1900,
                local.tm_mon + 1,
                local.tm_mday
            )
        }
    }
    #[cfg(not(any(windows, unix)))]
    {
        "1970-01-01".to_string()
    }
}

fn current_day() -> u64 {
    parse_date(&local_date()).unwrap_or(0)
}

fn log_path(dir: &Path, date: &str) -> PathBuf {
    dir.join(format!("siduo-{date}.log"))
}

fn part_path(dir: &Path, date: &str, part: u32) -> PathBuf {
    dir.join(format!("siduo-{date}.{part}.log"))
}

fn rotate_log(dir: &Path, date: &str) -> std::io::Result<()> {
    let _ = fs::remove_file(part_path(dir, date, MAX_LOG_PARTS));
    for part in (1..MAX_LOG_PARTS).rev() {
        let from = part_path(dir, date, part);
        if from.exists() {
            let to = part_path(dir, date, part + 1);
            let _ = fs::remove_file(&to);
            fs::rename(&from, &to)?;
        }
    }
    fs::rename(log_path(dir, date), part_path(dir, date, 1))
}

pub fn write_entry(dir: &Path, date: &str, entry: &str) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let path = log_path(dir, date);
    if fs::metadata(&path).is_ok_and(|metadata| metadata.len() >= MAX_LOG_BYTES) {
        // Never drop the entry because rotation failed; keep appending instead.
        let _ = rotate_log(dir, date);
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{entry}")
}

pub fn prune_logs(dir: &Path, today: u64) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let Ok(entry) = entry else { continue };
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(day) = parse_log_day(name) else {
            continue;
        };
        if day + RETENTION_DAYS < today {
            let _ = fs::remove_file(entry.path());
        }
    }
    Ok(())
}

pub fn log(level: Level, scope: &str, message: &str) {
    if !enabled(level) {
        return;
    }
    let entry = format_entry(level, scope, message);
    write_console(std::io::stderr().lock(), &entry);
    if let Some(dir) = LOG_DIR.get() {
        let date = local_date();
        let _guard = LOG_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _ = write_entry(dir, &date, &entry);
    }
}

/// Mirrors one entry to the inherited stderr without panicking when that
/// stream is gone. A launch from a short-lived parent can leave the child with
/// a closed pipe; `eprintln!` would panic on the first log call (before the
/// file write), aborting whatever protocol/connection task logged it.
fn write_console<W: Write>(mut out: W, entry: &str) {
    let _ = writeln!(out, "{entry}");
}

pub fn error(scope: &str, message: &str) {
    log(Level::Error, scope, message);
}

pub fn warn(scope: &str, message: &str) {
    log(Level::Warn, scope, message);
}

pub fn info(scope: &str, message: &str) {
    log(Level::Info, scope, message);
}

pub fn debug(scope: &str, message: &str) {
    log(Level::Debug, scope, message);
}

#[macro_export]
macro_rules! log_info {
    ($scope:expr, $($arg:tt)*) => {
        $crate::logging::info($scope, &format!($($arg)*))
    };
}

#[macro_export]
macro_rules! log_warn {
    ($scope:expr, $($arg:tt)*) => {
        $crate::logging::warn($scope, &format!($($arg)*))
    };
}

#[macro_export]
macro_rules! log_debug {
    ($scope:expr, $($arg:tt)*) => {
        $crate::logging::debug($scope, &format!($($arg)*))
    };
}

#[macro_export]
macro_rules! log_error {
    ($scope:expr, $($arg:tt)*) => {
        $crate::logging::error($scope, &format!($($arg)*))
    };
}

#[cfg(test)]
mod tests {
    use super::{
        days_from_civil, format_entry, format_line, parse_level, parse_log_day, prune_logs,
        write_console, write_entry, Level, MAX_LOG_BYTES,
    };
    use std::io::Write;
    use std::path::PathBuf;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("siduo-logging-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    struct ClosedPipe;

    impl Write for ClosedPipe {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "closed",
            ))
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn console_mirror_writes_a_line_and_ignores_a_closed_pipe() {
        let mut buffer = Vec::new();
        write_console(&mut buffer, "entry");
        assert_eq!(String::from_utf8(buffer).unwrap(), "entry\n");
        // A broken inherited stderr must never panic a logging caller.
        write_console(ClosedPipe, "entry");
    }

    #[test]
    fn prefixes_the_scope() {
        assert_eq!(
            format_line("acp-proxy", "connection failed"),
            "[siduo:acp-proxy] connection failed"
        );
    }

    #[test]
    fn redacts_tokens_in_the_message() {
        let output = format_line(
            "goose",
            "env GITHUB_TOKEN=ghp_1234567890abcdefghijklmnopqrstuvwxyz",
        );
        assert!(!output.contains("ghp_1234567890abcdefghijklmnopqrstuvwxyz"));
        assert!(output.contains(&"*".repeat(40)));
    }

    #[test]
    fn log_face_counts_only_rewritten_lines() {
        // Other tests log in parallel and bump the same counter, so look for a
        // window in which a clean line moves nothing: a bug that counted every
        // line would show a +1 delta on all of them.
        let mut clean_windows = 0;
        for _ in 0..50 {
            let before = crate::governance::audit::redaction_hits_by_face()[1];
            format_line("goose", "connection failed");
            if crate::governance::audit::redaction_hits_by_face()[1] == before {
                clean_windows += 1;
            }
        }
        assert!(
            clean_windows > 0,
            "a clean line must not be counted as a redaction hit"
        );
        let before = crate::governance::audit::redaction_hits_by_face()[1];
        format_line("goose", "token ghp_1234567890abcdefghijklmnopqrstuvwxyz");
        assert!(
            crate::governance::audit::redaction_hits_by_face()[1] > before,
            "a rewritten line must be counted"
        );
    }

    #[test]
    fn parses_levels_case_insensitively() {
        assert_eq!(parse_level("ERROR"), Some(Level::Error));
        assert_eq!(parse_level("warn"), Some(Level::Warn));
        assert_eq!(parse_level("Info"), Some(Level::Info));
        assert_eq!(parse_level("debug"), Some(Level::Debug));
        assert_eq!(parse_level("trace"), None);
    }

    #[test]
    fn entries_carry_the_level_and_are_redacted() {
        let output = format_entry(
            Level::Warn,
            "store",
            "token ghp_1234567890abcdefghijklmnopqrstuvwxyz",
        );
        assert!(output.starts_with("[WARN]"));
        assert!(output.contains("[siduo:store]"));
        assert!(!output.contains("ghp_1234567890abcdefghijklmnopqrstuvwxyz"));
    }

    #[test]
    fn parses_local_date_names_and_legacy_days() {
        assert_eq!(
            parse_log_day("siduo-2026-12-07.log"),
            Some(days_from_civil(2026, 12, 7))
        );
        assert_eq!(parse_log_day("siduo-10.log"), Some(10));
        assert_eq!(parse_log_day("siduo-2026-02-30.log"), None);
        assert_eq!(parse_log_day("siduo-2026-13-01.log"), None);
        assert_eq!(parse_log_day("../siduo-2026-12-07.log"), None);
        assert_eq!(
            parse_log_day("siduo-2026-12-07.1.log"),
            Some(days_from_civil(2026, 12, 7))
        );
        assert_eq!(parse_log_day("siduo-10.2.log"), Some(10));
        assert_eq!(parse_log_day("siduo-2026-12-07.x.log"), None);
    }

    #[test]
    fn writes_daily_files_and_prunes_expired_ones() {
        let dir = temp_dir("rotate");
        write_entry(&dir, "1970-04-06", "first line").expect("write entry");
        std::fs::write(dir.join("siduo-1970-01-01.log"), "old").expect("seed old log");
        std::fs::write(dir.join("siduo-1970-01-01.1.log"), "old part").expect("seed rotated log");

        prune_logs(&dir, 100).expect("prune");

        let current = std::fs::read_to_string(dir.join("siduo-1970-04-06.log")).expect("read log");
        assert_eq!(current, "first line\n");
        assert!(!dir.join("siduo-1970-01-01.log").exists());
        assert!(!dir.join("siduo-1970-01-01.1.log").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotates_a_daily_file_that_reaches_the_size_cap() {
        let dir = temp_dir("size");
        let path = dir.join("siduo-1970-04-06.log");
        let file = std::fs::File::create(&path).expect("seed log");
        file.set_len(MAX_LOG_BYTES).expect("grow log");
        drop(file);

        write_entry(&dir, "1970-04-06", "after rotation").expect("write entry");

        assert_eq!(
            std::fs::read_to_string(&path).expect("read current"),
            "after rotation\n"
        );
        assert!(dir.join("siduo-1970-04-06.1.log").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
