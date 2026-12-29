use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

pub(crate) fn fnv_hex(value: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in value.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

/// Drops the Windows verbatim prefix (`\\?\` / `\\?\UNC\`) that
/// `canonicalize` adds, so a path can be handed to other programs or shown to
/// the user as a normal drive/UNC path. Plain paths pass through unchanged.
pub(crate) fn plain_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

/// Reads a file with a hard byte cap enforced on the bytes actually consumed.
/// A metadata pre-check alone is racy: the file can grow between `metadata` and
/// `fs::read`, and `fs::read` pre-allocates the whole file. Returns `Missing`
/// for a missing file and `TooLarge` instead of returning oversized data.
pub(crate) enum CappedRead {
    Missing,
    TooLarge,
    Loaded(Vec<u8>),
}

pub(crate) fn read_open_file_capped(file: File, max_bytes: usize) -> io::Result<CappedRead> {
    let expected = file
        .metadata()
        .ok()
        .map(|metadata| metadata.len().min(max_bytes as u64) as usize)
        .unwrap_or(0);
    let mut bytes = Vec::with_capacity(expected);
    let limit = (max_bytes as u64).saturating_add(1);
    file.take(limit).read_to_end(&mut bytes)?;
    if bytes.len() > max_bytes {
        return Ok(CappedRead::TooLarge);
    }
    Ok(CappedRead::Loaded(bytes))
}

pub(crate) fn read_capped(path: &Path, max_bytes: usize) -> io::Result<CappedRead> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(CappedRead::Missing),
        Err(error) => return Err(error),
    };
    read_open_file_capped(file, max_bytes)
}

/// Returns the canonical path of `path` when it is a regular file (not a
/// symbolic link) whose real location is inside `root`. Used for workspace
/// config discovery so a checked-in link cannot point at data outside the
/// workspace.
pub(crate) fn regular_file_within(root: &Path, path: &Path) -> Option<std::path::PathBuf> {
    let metadata = fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return None;
    }
    let root = root.canonicalize().ok()?;
    if !root.is_dir() {
        return None;
    }
    let canonical = path.canonicalize().ok()?;
    canonical.starts_with(&root).then_some(canonical)
}

/// True for a symbolic link or a Windows reparse point (junction or directory
/// symlink). Shared by every Host asset module so link rejection cannot drift.
#[cfg(windows)]
pub(crate) fn is_reparse_metadata(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    metadata.file_type().is_symlink()
        || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
pub(crate) fn is_reparse_metadata(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

pub(crate) fn is_link_like(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|metadata| is_reparse_metadata(&metadata))
        .unwrap_or(false)
}

pub(crate) fn is_regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|metadata| metadata.is_file() && !is_reparse_metadata(&metadata))
        .unwrap_or(false)
}

/// True for an ordinary directory or a directory reparse point (junction /
/// directory symlink). `FileType::is_dir` is false for link metadata on
/// Windows, so the directory attribute is checked explicitly before removing
/// a link entry.
#[cfg(windows)]
pub(crate) fn is_directory_metadata(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
    metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_DIRECTORY != 0
}

#[cfg(not(windows))]
pub(crate) fn is_directory_metadata(metadata: &fs::Metadata) -> bool {
    metadata.is_dir()
}

/// Resolves an existing directory below `base` without following links, and
/// rejects any component that is a symlink/junction or escapes `base`.
pub(crate) fn existing_dir_under(
    base: &Path,
    relative: &str,
    label: &str,
) -> Result<Option<PathBuf>, String> {
    let mut current = base.to_path_buf();
    for part in relative.split(['/', '\\']) {
        if part.is_empty() {
            continue;
        }
        current = current.join(part);
        if !current.exists() {
            return Ok(None);
        }
        if is_link_like(&current) {
            return Err(format!("{label}目录位于符号链接或 junction 内，拒绝访问"));
        }
        if !current.is_dir() {
            return Ok(None);
        }
    }
    let canonical_base = base
        .canonicalize()
        .map_err(|error| format!("无法定位{label}根目录：{error}"))?;
    let canonical = current.canonicalize().map_err(|error| error.to_string())?;
    if !canonical.starts_with(&canonical_base) {
        return Err(format!("{label}目录逃出了允许的根目录"));
    }
    Ok(Some(canonical))
}

/// Creates/resolves a directory below `base` one component at a time,
/// rejecting symlinks/junctions and any component that escapes `base`.
pub(crate) fn ensure_dir_under(
    base: &Path,
    relative: &str,
    label: &str,
) -> Result<PathBuf, String> {
    let canonical_base = base
        .canonicalize()
        .map_err(|error| format!("无法定位{label}根目录：{error}"))?;
    let mut current = canonical_base.clone();
    for part in relative.split(['/', '\\']) {
        if part.is_empty() {
            continue;
        }
        let next = current.join(part);
        if next.exists() {
            if is_link_like(&next) {
                return Err(format!("{label}目录位于符号链接或 junction 内，拒绝访问"));
            }
            if !next.is_dir() {
                return Err(format!("{label}路径不是文件夹"));
            }
        } else {
            fs::create_dir(&next).map_err(|error| format!("无法创建{label}目录：{error}"))?;
        }
        current = next.canonicalize().map_err(|error| error.to_string())?;
        if !current.starts_with(&canonical_base) {
            return Err(format!("{label}目录逃出了允许的根目录"));
        }
    }
    Ok(current)
}

pub(crate) fn backup_corrupt(path: &Path, backup: &Path) -> io::Result<()> {
    if fs::rename(path, backup).is_ok() {
        return Ok(());
    }
    // An open handle can block the rename; keep a copy and drop the original.
    fs::copy(path, backup)?;
    let _ = fs::remove_file(path);
    Ok(())
}

/// Replaces `destination` with `source` (both in the same directory).
///
/// `fs::rename` calls `MoveFileExW` without `MOVEFILE_COPY_ALLOWED`. When the
/// directory sits under an EFS-encrypted profile, Windows rejects even a
/// same-directory move with `ERROR_NOT_SAME_DEVICE` (os error 17). Retry only
/// that error with `MOVEFILE_COPY_ALLOWED` so Windows copies then deletes the
/// temp file; any other refusal (e.g. a sharing violation from an open handle)
/// is returned as-is and leaves the destination untouched.
fn replace_file(source: &Path, destination: &Path) -> io::Result<()> {
    const ERROR_NOT_SAME_DEVICE: i32 = 17;
    match fs::rename(source, destination) {
        Err(error) if error.raw_os_error() == Some(ERROR_NOT_SAME_DEVICE) => {
            move_file_copy_allowed(source, destination)
        }
        other => other,
    }
}

#[cfg(windows)]
fn move_file_copy_allowed(source: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_COPY_ALLOWED, MOVEFILE_REPLACE_EXISTING,
    };

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    let source = wide(source);
    let destination = wide(destination);
    // SAFETY: both buffers are NUL-terminated and live for the whole call.
    let moved = unsafe {
        MoveFileExW(
            source.as_ptr(),
            destination.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_COPY_ALLOWED,
        )
    };
    if moved != 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(windows))]
fn move_file_copy_allowed(source: &Path, destination: &Path) -> io::Result<()> {
    fs::rename(source, destination)
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    // A shared temp name would let two concurrent writers interleave into the
    // same file; every call gets its own.
    let temp = parent.join(format!("{name}.{}.tmp", crate::goose::generate_token()));
    let result = (|| {
        let mut file = File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        // An atomic replace either succeeds or reports failure. Copying over the
        // target would expose a half-written file and let existing readers see
        // partial bytes, so the target stays untouched when rename is refused.
        replace_file(&temp, path)
    })();
    let _ = fs::remove_file(&temp);
    result
}

/// Copies `source` to `destination` through a unique temp file in the same
/// directory, syncing before the atomic rename. Forced-undo backups use this so
/// a large user file is streamed instead of read into one `Vec<u8>`.
pub fn atomic_copy(source: &Path, destination: &Path) -> io::Result<()> {
    let parent = destination.parent().unwrap_or_else(|| Path::new("."));
    let name = destination
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    let temp = parent.join(format!("{name}.{}.tmp", crate::goose::generate_token()));
    let result = (|| {
        let mut input = File::open(source)?;
        let mut output = File::create(&temp)?;
        io::copy(&mut input, &mut output)?;
        output.sync_all()?;
        replace_file(&temp, destination)
    })();
    let _ = fs::remove_file(&temp);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_replaces_without_leaving_temp_files() {
        let dir = std::env::temp_dir().join(format!(
            "siduo-fsutil-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.yaml");
        atomic_write(&path, b"first\n").unwrap();
        atomic_write(&path, b"second\n").unwrap();

        assert_eq!(fs::read_to_string(&path).unwrap(), "second\n");
        assert!(!fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().ends_with(".tmp")));
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn plain_path_drops_the_windows_verbatim_prefix() {
        assert_eq!(
            plain_path(Path::new(r"\\?\C:\Users\me\work")),
            PathBuf::from(r"C:\Users\me\work")
        );
        assert_eq!(
            plain_path(Path::new(r"\\?\UNC\server\share\work")),
            PathBuf::from(r"\\server\share\work")
        );
        assert_eq!(
            plain_path(Path::new(r"C:\already\plain")),
            PathBuf::from(r"C:\already\plain")
        );
    }

    #[cfg(windows)]
    #[test]
    fn rename_failure_keeps_the_original_file_intact() {
        use std::fs::OpenOptions;
        use std::os::windows::fs::OpenOptionsExt;

        const FILE_SHARE_READ: u32 = 0x1;
        const FILE_SHARE_WRITE: u32 = 0x2;
        let dir = std::env::temp_dir().join(format!(
            "siduo-fsutil-blocked-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        atomic_write(&path, b"old complete contents").unwrap();
        let blocking = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(&path)
            .unwrap();

        let result = atomic_write(&path, b"new contents");
        assert!(
            result.is_err(),
            "a rename refused by an open handle must not fall back to copying"
        );
        drop(blocking);
        assert_eq!(fs::read_to_string(&path).unwrap(), "old complete contents");
        assert!(!fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().ends_with(".tmp")));
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn concurrent_writes_do_not_interleave() {
        let dir = std::env::temp_dir().join(format!(
            "siduo-fsutil-race-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        let first = vec![b'a'; 64 * 1024];
        let second = vec![b'b'; 64 * 1024];
        let writer = |data: Vec<u8>| {
            let path = path.clone();
            std::thread::spawn(move || {
                for _ in 0..20 {
                    atomic_write(&path, &data).unwrap();
                }
            })
        };
        let left = writer(first.clone());
        let right = writer(second.clone());
        left.join().unwrap();
        right.join().unwrap();

        let bytes = fs::read(&path).unwrap();
        assert!(bytes == first || bytes == second);
        assert!(!fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().ends_with(".tmp")));
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn read_capped_returns_missing_loaded_and_too_large() {
        let dir = std::env::temp_dir().join(format!(
            "siduo-fsutil-capped-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let missing = dir.join("missing.json");
        assert!(matches!(
            read_capped(&missing, 8).unwrap(),
            CappedRead::Missing
        ));

        let path = dir.join("data.json");
        fs::write(&path, b"12345678").unwrap();
        assert!(matches!(
            read_capped(&path, 8).unwrap(),
            CappedRead::Loaded(bytes) if bytes == b"12345678"
        ));
        assert!(matches!(
            read_capped(&path, 7).unwrap(),
            CappedRead::TooLarge
        ));
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn atomic_copy_streams_and_replaces_without_leaving_temp_files() {
        let dir = std::env::temp_dir().join(format!(
            "siduo-fsutil-copy-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let source = dir.join("source.bin");
        let destination = dir.join("destination.bin");
        let data = vec![b'z'; 256 * 1024];
        fs::write(&source, &data).unwrap();
        fs::write(&destination, b"old").unwrap();

        atomic_copy(&source, &destination).unwrap();
        assert_eq!(fs::read(&destination).unwrap(), data);
        assert!(!fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().ends_with(".tmp")));
        fs::remove_dir_all(dir).ok();
    }

    /// On an EFS-encrypted directory Windows rejects even a same-directory
    /// `MoveFileExW` without COPY_ALLOWED with ERROR_NOT_SAME_DEVICE (17), which
    /// used to abort startup while `prepare_goose_home` rewrote `AGENTS.md`.
    #[cfg(windows)]
    #[test]
    fn atomic_write_replaces_files_inside_an_efs_encrypted_directory() {
        use std::os::windows::ffi::OsStrExt;

        let dir = std::env::temp_dir().join(format!(
            "siduo-fsutil-efs-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let wide: Vec<u16> = dir
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // EFS requires a user certificate; a machine without one skips the case.
        // SAFETY: `wide` is NUL-terminated and lives for the call.
        let encrypted =
            unsafe { windows_sys::Win32::Storage::FileSystem::EncryptFileW(wide.as_ptr()) };
        if encrypted == 0 {
            eprintln!("skipping: EFS is not available on this machine");
            fs::remove_dir_all(&dir).ok();
            return;
        }

        let path = dir.join("AGENTS.md");
        atomic_write(&path, b"first\n").unwrap();
        atomic_write(&path, b"second\n")
            .expect("atomic_write must replace files inside an encrypted directory");
        assert_eq!(fs::read_to_string(&path).unwrap(), "second\n");
        assert!(!fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().ends_with(".tmp")));
        fs::remove_dir_all(dir).ok();
    }

    /// The EFS fallback path: `MoveFileExW` with `MOVEFILE_REPLACE_EXISTING |
    /// MOVEFILE_COPY_ALLOWED` replaces an existing destination and removes the
    /// temp source.
    #[cfg(windows)]
    #[test]
    fn copy_allowed_replace_overwrites_the_destination() {
        let dir = std::env::temp_dir().join(format!(
            "siduo-fsutil-copy-allowed-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let source = dir.join("source.tmp");
        let destination = dir.join("destination.json");
        fs::write(&source, b"new contents").unwrap();
        fs::write(&destination, b"old contents").unwrap();

        move_file_copy_allowed(&source, &destination).unwrap();

        assert!(!source.exists());
        assert_eq!(fs::read(&destination).unwrap(), b"new contents");
        fs::remove_dir_all(dir).ok();
    }

    fn temp_fsutil_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "siduo-fsutil-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn shared_helpers_classify_regular_files_directories_and_missing_paths() {
        let dir = temp_fsutil_dir("classify");
        let file = dir.join("skill.md");
        fs::write(&file, b"body").unwrap();
        assert!(is_regular_file(&file));
        assert!(!is_link_like(&file));
        assert!(!is_regular_file(&dir));
        assert!(!is_link_like(&dir));
        assert!(!is_regular_file(&dir.join("missing.md")));
        assert!(!is_link_like(&dir.join("missing")));
        let metadata = fs::symlink_metadata(&dir).unwrap();
        assert!(is_directory_metadata(&metadata));
        assert!(!is_reparse_metadata(&metadata));
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn shared_dir_helpers_create_and_resolve_within_the_root() {
        let base = temp_fsutil_dir("root");
        let root = ensure_dir_under(&base, ".siduo/library/apps", "测试库").unwrap();
        assert!(root.starts_with(base.canonicalize().unwrap()));
        assert_eq!(
            existing_dir_under(&base, ".siduo/library/apps", "测试库")
                .unwrap()
                .unwrap(),
            root
        );
        assert!(
            existing_dir_under(&base, ".siduo/library/missing", "测试库")
                .unwrap()
                .is_none()
        );
        fs::remove_dir_all(base).ok();
    }

    #[test]
    fn shared_dir_helpers_reject_escaping_relative_paths() {
        let parent = temp_fsutil_dir("escape");
        let base = parent.join("base");
        let outside = parent.join("outside");
        fs::create_dir_all(&base).unwrap();
        fs::create_dir_all(&outside).unwrap();
        assert!(ensure_dir_under(&base, "../outside", "测试库").is_err());
        assert!(existing_dir_under(&base, "../outside", "测试库").is_err());
        assert!(ensure_dir_under(&base, "..\\outside", "测试库").is_err());
        fs::remove_dir_all(parent).ok();
    }

    #[cfg(windows)]
    #[test]
    fn shared_dir_helpers_reject_windows_junctions() {
        let parent = temp_fsutil_dir("junction");
        let base = parent.join("base");
        let outside = parent.join("outside");
        fs::create_dir_all(&base).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let link = base.join("linked");
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &link.to_string_lossy(),
                &outside.to_string_lossy(),
            ])
            .status()
            .unwrap();
        if !status.success() {
            eprintln!("skipping junction test: could not create junction");
            fs::remove_dir_all(parent).ok();
            return;
        }
        assert!(is_link_like(&link));
        assert!(existing_dir_under(&base, "linked", "测试库").is_err());
        assert!(ensure_dir_under(&base, "linked", "测试库").is_err());
        let _ = fs::remove_dir(&link);
        fs::remove_dir_all(parent).ok();
    }

    #[cfg(windows)]
    #[test]
    fn shared_helpers_reject_windows_symlinks_when_privilege_allows() {
        let parent = temp_fsutil_dir("winsymlink");
        let base = parent.join("base");
        let outside = parent.join("outside");
        fs::create_dir_all(&base).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let dir_link = base.join("dirlink");
        if std::os::windows::fs::symlink_dir(&outside, &dir_link).is_err() {
            eprintln!("skipping symlink test: symlink privilege unavailable");
            fs::remove_dir_all(parent).ok();
            return;
        }
        assert!(is_link_like(&dir_link));
        assert!(existing_dir_under(&base, "dirlink", "测试库").is_err());
        assert!(ensure_dir_under(&base, "dirlink", "测试库").is_err());

        let target = base.join("target.txt");
        fs::write(&target, b"data").unwrap();
        let file_link = base.join("link.txt");
        std::os::windows::fs::symlink_file(&target, &file_link).unwrap();
        assert!(is_link_like(&file_link));
        assert!(!is_regular_file(&file_link));
        assert!(is_regular_file(&target));
        let _ = fs::remove_file(&file_link);
        let _ = fs::remove_dir(&dir_link);
        fs::remove_dir_all(parent).ok();
    }

    #[cfg(unix)]
    #[test]
    fn shared_helpers_reject_unix_symlinks() {
        let parent = temp_fsutil_dir("symlink");
        let base = parent.join("base");
        let outside = parent.join("outside");
        fs::create_dir_all(&base).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let link = base.join("linked");
        if std::os::unix::fs::symlink(&outside, &link).is_err() {
            eprintln!("skipping symlink test: could not create symlink");
            fs::remove_dir_all(parent).ok();
            return;
        }
        assert!(is_link_like(&link));
        assert!(existing_dir_under(&base, "linked", "测试库").is_err());
        assert!(ensure_dir_under(&base, "linked", "测试库").is_err());
        fs::remove_dir_all(parent).ok();
    }
}
