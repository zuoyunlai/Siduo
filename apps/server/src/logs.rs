use serde::Serialize;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const MAX_READ_BYTES: usize = 1_000_000;

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LogFile {
    pub name: String,
    pub size: u64,
    pub day: u64,
}

fn logs_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("logs")
}

/// Only plain `.log` file names inside the logs directory are accepted: no
/// separators, no parent segments, and a bounded name.
fn valid_log_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && name.ends_with(".log")
}

pub fn list(data_dir: &Path) -> Result<Vec<LogFile>, String> {
    let dir = logs_dir(data_dir);
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("无法读取日志目录：{error}")),
    };
    let mut logs = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !valid_log_name(name) {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        // The desktop host names a file per day; the server writes one
        // `siduo-serve.log`. Use the modification day for ordering in both.
        let day = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs() / 86_400)
            .unwrap_or(0);
        logs.push(LogFile {
            name: name.to_string(),
            size: metadata.len(),
            day,
        });
    }
    logs.sort_by(|left, right| {
        right
            .day
            .cmp(&left.day)
            .then_with(|| left.name.cmp(&right.name))
    });
    Ok(logs)
}

pub fn read(data_dir: &Path, name: &str, max_bytes: Option<u64>) -> Result<String, String> {
    if !valid_log_name(name) {
        return Err("无效的日志文件名".to_string());
    }
    let path = logs_dir(data_dir).join(name);
    let limit = max_bytes
        .map(|value| value as usize)
        .unwrap_or(MAX_READ_BYTES)
        .min(MAX_READ_BYTES);
    read_tail_from(&path, limit).map_err(|error| format!("无法读取日志：{error}"))
}

fn read_tail_from(path: &Path, max_bytes: usize) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let len = file.seek(SeekFrom::End(0))?;
    let start = len.saturating_sub(max_bytes as u64);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::with_capacity((len - start) as usize);
    file.take(len - start).read_to_end(&mut bytes)?;
    let slice = bytes.as_slice();
    // Keep the first complete line when the tail starts mid-line.
    let slice = if start > 0 {
        match slice.iter().position(|byte| *byte == b'\n') {
            Some(position) => &slice[position + 1..],
            None => slice,
        }
    } else {
        slice
    };
    Ok(String::from_utf8_lossy(slice).into_owned())
}

/// Empties every log file. Files are truncated instead of removed so the
/// process's own open append handle (`LogSink`) keeps writing to the same path
/// instead of an unlinked inode.
pub fn clear(data_dir: &Path) -> Result<usize, String> {
    let dir = logs_dir(data_dir);
    let files = list(data_dir)?;
    let mut cleared = 0usize;
    for log in files {
        let path = dir.join(&log.name);
        match OpenOptions::new().write(true).truncate(true).open(&path) {
            Ok(mut file) => {
                let _ = file.flush();
                cleared += 1;
            }
            Err(_) => {
                if fs::remove_file(&path).is_ok() {
                    cleared += 1;
                }
            }
        }
    }
    Ok(cleared)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_reads_and_clears_logs() {
        let dir =
            std::env::temp_dir().join(format!("siduo-serve-logs-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let logs = dir.join("logs");
        fs::create_dir_all(&logs).unwrap();
        fs::write(logs.join("siduo-serve.log"), "alpha\nbeta\ngamma\n").unwrap();
        fs::write(logs.join("notes.txt"), "ignored").unwrap();

        let listed = list(&dir).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "siduo-serve.log");
        assert_eq!(listed[0].size, 17);

        // A tail starting mid-line drops the partial first line.
        let text = read(&dir, "siduo-serve.log", Some(12)).unwrap();
        assert_eq!(text, "beta\ngamma\n");
        assert!(read(&dir, "../escape.log", None).is_err());
        assert!(read(&dir, "notes.txt", None).is_err());

        // Clearing truncates while an append handle is open; later writes land.
        let mut held = OpenOptions::new()
            .create(true)
            .append(true)
            .open(logs.join("siduo-serve.log"))
            .unwrap();
        assert_eq!(clear(&dir).unwrap(), 1);
        let after_clear = read(&dir, "siduo-serve.log", None).unwrap();
        assert_eq!(after_clear, "");
        writeln!(held, "after-clear").unwrap();
        let text = read(&dir, "siduo-serve.log", None).unwrap();
        assert!(text.contains("after-clear"), "text={text}");
        assert_eq!(list(&dir).unwrap().len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_logs_directory_is_empty() {
        let dir =
            std::env::temp_dir().join(format!("siduo-serve-logs-missing-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert!(list(&dir).unwrap().is_empty());
        assert_eq!(clear(&dir).unwrap(), 0);
        let _ = fs::remove_dir_all(&dir);
    }
}
