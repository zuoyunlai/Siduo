use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub(crate) struct CappedCommandOutput {
    pub status: std::process::ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub truncated: bool,
}

/// Runs `command` while draining stdout and stderr concurrently, capping both
/// buffers. If stdout exceeds `stdout_limit` the child is killed so a runaway
/// command cannot fill memory or block on a full stderr pipe. The child is
/// also killed at `deadline`: without it a hung `git` (credential shim,
/// antivirus lock, dead network drive) blocked the sidecar startup and the
/// Git panel forever (audit S10).
pub(crate) fn run_command_capped(
    mut command: std::process::Command,
    stdout_limit: usize,
    stderr_limit: usize,
    deadline: std::time::Instant,
) -> std::io::Result<CappedCommandOutput> {
    use std::process::Stdio;

    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn()?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| std::io::Error::other("无法读取子进程输出"))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| std::io::Error::other("无法读取子进程错误输出"))?;
    let kill = Arc::new(AtomicBool::new(false));
    let stderr_reader = spawn_capped_reader(stderr, stderr_limit, Arc::clone(&kill));
    let stdout_reader = spawn_capped_reader(stdout, stdout_limit, Arc::clone(&kill));
    let status = wait_for_child(&mut child, deadline, &kill)?;
    let stdout = stdout_reader.join().unwrap_or_default();
    let stderr = stderr_reader.join().unwrap_or_default();
    if let Some(error) = stdout.error {
        return Err(error);
    }
    if let Some(error) = stderr.error {
        return Err(error);
    }
    Ok(CappedCommandOutput {
        status,
        stdout: stdout.kept,
        stderr: stderr.kept,
        // Only stdout overflow marks `truncated`, matching the previous
        // semantics callers rely on (`git 输出过大`).
        truncated: stdout.truncated,
    })
}

#[derive(Default)]
struct CappedReaderOutput {
    kept: Vec<u8>,
    truncated: bool,
    error: Option<std::io::Error>,
}

fn spawn_capped_reader<R: std::io::Read + Send + 'static>(
    mut reader: R,
    limit: usize,
    kill: Arc<AtomicBool>,
) -> std::thread::JoinHandle<CappedReaderOutput> {
    std::thread::spawn(move || {
        let mut kept = Vec::new();
        let mut chunk = [0u8; 8192];
        let mut truncated = false;
        let mut error = None;
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => {
                    let remaining = limit.saturating_sub(kept.len());
                    if remaining == 0 {
                        truncated = true;
                        kill.store(true, Ordering::Relaxed);
                        break;
                    }
                    let take = read.min(remaining);
                    kept.extend_from_slice(&chunk[..take]);
                    if take < read {
                        truncated = true;
                        kill.store(true, Ordering::Relaxed);
                        break;
                    }
                }
                Err(io_error) => {
                    error = Some(io_error);
                    kill.store(true, Ordering::Relaxed);
                    break;
                }
            }
        }
        CappedReaderOutput {
            kept,
            truncated,
            error,
        }
    })
}

fn wait_for_child(
    child: &mut std::process::Child,
    deadline: std::time::Instant,
    kill: &AtomicBool,
) -> std::io::Result<std::process::ExitStatus> {
    use std::sync::atomic::Ordering;

    loop {
        if kill.load(Ordering::Relaxed) {
            let _ = child.kill();
        }
        match child.try_wait()? {
            Some(status) => return Ok(status),
            None if std::time::Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(std::io::Error::other("子进程执行超时"));
            }
            None => std::thread::sleep(std::time::Duration::from_millis(2)),
        }
    }
}

/// Directory handed to git as `core.hooksPath` so repo-local hooks never run.
///
/// `git checkout` runs `post-checkout`, and `.git/config` can point
/// `core.hooksPath` at a directory the backend is able to fill with hooks (plan
/// §7.3). The `-c core.hooksPath=…` override beats repo config, but it only
/// helps while the directory is ours: empty, not a reparse point and outside any
/// work tree (a `.git` on an ancestor means the governed side can write there).
/// Returning `None` makes `git_command` pass a path that does not exist, which
/// makes git run no hooks at all — never a fallback to repo config.
pub(crate) fn git_empty_hooks_dir(data_root: &std::path::Path) -> Option<std::path::PathBuf> {
    let dir = data_root.join("git-empty-hooks");
    std::fs::create_dir_all(&dir).ok()?;
    let metadata = std::fs::symlink_metadata(&dir).ok()?;
    if !metadata.is_dir() {
        return None;
    }
    if is_reparse_point(&metadata) {
        return None;
    }
    if dir
        .ancestors()
        .any(|ancestor| ancestor.join(".git").exists())
    {
        return None;
    }
    if std::fs::read_dir(&dir).ok()?.next().is_some() {
        return None;
    }
    Some(dir)
}

#[cfg(windows)]
fn is_reparse_point(metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;

    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_reparse_point(metadata: &std::fs::Metadata) -> bool {
    metadata.is_symlink()
}

/// Resolves the `core.hooksPath` value used by every hardened git call.
fn git_hooks_path() -> std::path::PathBuf {
    let root = match crate::data_root() {
        Ok(root) => root,
        Err(error) => {
            crate::log_warn!("git", "no app data root for the empty hooks dir: {error}");
            std::env::temp_dir()
        }
    };
    match git_empty_hooks_dir(&root) {
        Some(dir) => dir,
        None => {
            crate::log_warn!(
                "git",
                "empty hooks dir under {} is not usable; git will run no hooks",
                root.display()
            );
            root.join("git-empty-hooks").join("unusable")
        }
    }
}

/// Hardened `git` base command for every caller that points git at a
/// user-owned workspace. Repo-local config cannot inject executable helpers:
/// `core.fsmonitor=<command>` runs on plain `status`/`diff` (audit N1),
/// `log.showSignature=true` runs `gpg.program` on signed commits (audit
/// 2026-12-28) and `core.hooksPath` lets a repo run `post-checkout` (plan
/// §7.3); system/global config and `ext::` transports are excluded, and
/// `--no-optional-locks` keeps background index writes from touching the repo.
/// Callers add subcommand args (including `--no-show-signature`,
/// `--no-ext-diff` and `--no-textconv` for diff callers) and their own deadline;
/// per-call `-c` overrides still stack on top.
pub(crate) fn git_command() -> std::process::Command {
    let mut command = quiet_command("git");
    let hooks = git_hooks_path();
    command
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "log.showSignature=false",
            "-c",
            &format!("core.hooksPath={}", hooks.display()),
            "-c",
            "protocol.ext.allow=never",
            "--no-pager",
            "--no-optional-locks",
        ])
        .env("GIT_CONFIG_NOSYSTEM", "1");
    command
}

fn parse_pid_file(contents: &str) -> Option<(u32, PathBuf)> {
    let mut lines = contents.lines();
    let pid = lines.next()?.trim().parse().ok()?;
    let path = lines.next()?.trim();
    if path.is_empty() {
        None
    } else {
        Some((pid, PathBuf::from(path)))
    }
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;
    use std::fs;
    use std::io;
    use std::mem::zeroed;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, RawHandle};
    use std::path::{Path, PathBuf};
    use std::process::Child;

    use windows_sys::Wdk::Storage::FileSystem::{
        FileRenameInformation, NtSetInformationFile, RtlNtStatusToDosErrorNoTeb,
    };
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, SetHandleInformation, ERROR_ALREADY_EXISTS, GENERIC_READ,
        GENERIC_WRITE, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, TCP_TABLE_OWNER_PID_LISTENER,
    };
    use windows_sys::Win32::Networking::WinSock::AF_INET;
    use windows_sys::Win32::Security::{
        CreateRestrictedToken, CreateWellKnownSid, WinBuiltinAdministratorsSid,
        DISABLE_MAX_PRIVILEGE, LUA_TOKEN, SECURITY_ATTRIBUTES, SECURITY_MAX_SID_SIZE,
        SID_AND_ATTRIBUTES, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_QUERY,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FileAttributeTagInfo, FileDispositionInfo, GetFileInformationByHandleEx,
        GetFinalPathNameByHandleW, SetFileInformationByHandle, DELETE, FILE_ADD_FILE,
        FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO,
        FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
        FILE_SHARE_WRITE, FILE_TRAVERSE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOB_OBJECT_LIMIT_PROCESS_MEMORY,
    };
    use windows_sys::Win32::System::Pipes::CreatePipe;
    use windows_sys::Win32::System::Threading::{
        CreateMutexW, CreateProcessAsUserW, DeleteProcThreadAttributeList, GetCurrentProcess,
        GetExitCodeProcess, InitializeProcThreadAttributeList, OpenProcess, OpenProcessToken,
        QueryFullProcessImageNameW, TerminateProcess, UpdateProcThreadAttribute,
        WaitForSingleObject, CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT,
        PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
        PROC_THREAD_ATTRIBUTE_HANDLE_LIST, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    };
    use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, MessageBoxW, SetForegroundWindow, ShowWindow, MB_ICONERROR, MB_OK, SW_RESTORE,
    };

    const SYNCHRONIZE: u32 = 0x0010_0000;
    pub(super) const MAX_PID_FILE_BYTES: usize = 4 * 1024;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Parses a `MIB_TCPTABLE_OWNER_PID` image as returned for IPv4 listeners.
    /// `dwLocalPort` is stored network-byte-order in its low 16 bits.
    pub(super) fn listening_ports_from_table(bytes: &[u8], pid: u32) -> Vec<u16> {
        let Some(count) = bytes.get(..4) else {
            return Vec::new();
        };
        let count = u32::from_ne_bytes(count.try_into().unwrap()) as usize;
        let row_size = std::mem::size_of::<u32>() * 6;
        if bytes.len() < 4 + count * row_size {
            return Vec::new();
        }
        let mut ports = Vec::new();
        for index in 0..count {
            let row = &bytes[4 + index * row_size..4 + (index + 1) * row_size];
            let local_port = u32::from_ne_bytes(row[8..12].try_into().unwrap());
            let owning_pid = u32::from_ne_bytes(row[20..24].try_into().unwrap());
            if owning_pid == pid {
                let port = u16::from_be((local_port & 0xffff) as u16);
                if !ports.contains(&port) {
                    ports.push(port);
                }
            }
        }
        ports
    }

    pub fn find_listening_ports(pid: u32) -> Vec<u16> {
        let mut size = 0u32;
        // SAFETY: a null table with a valid size out-param is the documented
        // size-query form; the call only writes `size`.
        unsafe {
            GetExtendedTcpTable(
                std::ptr::null_mut(),
                &mut size,
                0,
                AF_INET as u32,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            );
        }
        if size == 0 {
            return Vec::new();
        }
        let mut buffer: Vec<u32> = vec![0; (size as usize).div_ceil(4)];
        // SAFETY: the buffer is sized from the queried byte count, so the API
        // writes at most `size` bytes and then reports the used length.
        let status = unsafe {
            GetExtendedTcpTable(
                buffer.as_mut_ptr().cast(),
                &mut size,
                0,
                AF_INET as u32,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        if status != 0 {
            return Vec::new();
        }
        let used = (size as usize).min(buffer.len() * 4);
        // SAFETY: `used` is clamped to the live allocation, and the slice does
        // not outlive `buffer`.
        let bytes = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast(), used) };
        listening_ports_from_table(bytes, pid)
    }

    fn within_root(path: &Path, root: &Path) -> bool {
        let path = path.to_string_lossy().to_lowercase();
        let root = root
            .to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_lowercase();
        path == root || path.starts_with(&format!("{root}\\"))
    }

    /// Pins a directory for the duration of a write. The handle deliberately
    /// omits `FILE_SHARE_DELETE`, so another process cannot swap the directory
    /// for a junction/symlink between the workspace check and the write.
    pub struct DirGuard(HANDLE);

    impl Drop for DirGuard {
        fn drop(&mut self) {
            // SAFETY: DirGuard exclusively owns the handle and is dropped once.
            unsafe { CloseHandle(self.0) };
        }
    }

    pub fn open_file_within(path: &Path, root: &Path) -> io::Result<fs::File> {
        let root = root.canonicalize()?;
        let file = fs::File::open(path)?;
        let handle = file.as_raw_handle() as HANDLE;
        let mut buffer = [0u16; 32768];
        // SAFETY: the handle is live for `file`; the buffer is writable and its
        // capacity is passed as the length.
        let length = unsafe {
            GetFinalPathNameByHandleW(handle, buffer.as_mut_ptr(), buffer.len() as u32, 0)
        };
        if length == 0 || length as usize >= buffer.len() {
            return Err(io::Error::last_os_error());
        }
        let actual = PathBuf::from(String::from_utf16_lossy(&buffer[..length as usize]));
        if !within_root(&actual, &root) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "文件路径已离开工作区",
            ));
        }
        Ok(file)
    }

    pub fn open_dir_guard(path: &Path, root: &Path) -> io::Result<DirGuard> {
        let path = wide(path.to_string_lossy().as_ref());
        // SAFETY: `path` is NUL-terminated and outlives the call; the remaining
        // arguments follow the CreateFileW contract for opening a directory.
        let handle = unsafe {
            CreateFileW(
                path.as_ptr(),
                FILE_READ_ATTRIBUTES,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let guard = DirGuard(handle);

        // SAFETY: FILE_ATTRIBUTE_TAG_INFO is plain-old-data; zeroing is a valid
        // initial value for the out-param.
        let mut info: FILE_ATTRIBUTE_TAG_INFO = unsafe { zeroed() };
        // SAFETY: `handle` is open and `info` matches the requested info class
        // and exact size.
        let ok = unsafe {
            GetFileInformationByHandleEx(
                handle,
                FileAttributeTagInfo,
                &mut info as *mut _ as *mut c_void,
                std::mem::size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        if info.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "父目录是符号链接或 junction",
            ));
        }

        let mut buffer = [0u16; 32768];
        // SAFETY: the buffer is a live writable array and its capacity is passed
        // as the length; the returned length is checked before slicing.
        let length = unsafe {
            GetFinalPathNameByHandleW(handle, buffer.as_mut_ptr(), buffer.len() as u32, 0)
        };
        if length == 0 || length as usize >= buffer.len() {
            return Err(io::Error::last_os_error());
        }
        let actual = PathBuf::from(String::from_utf16_lossy(&buffer[..length as usize]));
        if !within_root(&actual, root) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "路径必须位于工作区内",
            ));
        }
        Ok(guard)
    }

    /// Spawns console programs without flashing a console window from the GUI
    /// process (git, language servers, cmd shims).
    pub fn quiet_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
        use std::os::windows::process::CommandExt;

        let mut command = std::process::Command::new(program);
        command.creation_flags(0x0800_0000);
        command
    }

    /// Renames `source` into the pinned `target_parent` handle, so the target
    /// directory cannot be swapped between the workspace check and the rename.
    pub fn rename_relative(
        source: &Path,
        target: &Path,
        _target_parent: &DirGuard,
    ) -> io::Result<()> {
        #[repr(C)]
        #[allow(dead_code)]
        struct RenameInfo {
            replace: u32,
            root: HANDLE,
            name_length: u32,
            name: [u16; 1],
        }

        let name: Vec<u16> = target
            .file_name()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "路径为空"))?
            .encode_wide()
            .collect();
        if name.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "路径为空"));
        }

        let source = wide(source.to_string_lossy().as_ref());
        // SAFETY: `source` is NUL-terminated and outlives the call; the handle
        // is opened with delete access for the rename below.
        let handle = unsafe {
            CreateFileW(
                source.as_ptr(),
                DELETE | FILE_READ_ATTRIBUTES,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }

        let parent_path = target
            .parent()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "路径为空"))?;
        let parent_path = wide(parent_path.to_string_lossy().as_ref());
        // SAFETY: `parent_path` is NUL-terminated and outlives the call; the
        // directory is opened with the access rights needed for the rename.
        let target_root = unsafe {
            CreateFileW(
                parent_path.as_ptr(),
                FILE_LIST_DIRECTORY | FILE_ADD_FILE | FILE_TRAVERSE | FILE_READ_ATTRIBUTES,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                std::ptr::null_mut(),
            )
        };
        if target_root == INVALID_HANDLE_VALUE {
            let error = io::Error::last_os_error();
            // SAFETY: `handle` was opened above and is closed exactly once on
            // this error path.
            unsafe { CloseHandle(handle) };
            return Err(error);
        }

        let name_bytes = name.len() * std::mem::size_of::<u16>();
        let size = std::mem::offset_of!(RenameInfo, name) + name_bytes;
        let mut buffer = vec![0u64; size.div_ceil(std::mem::size_of::<u64>())];
        let base = buffer.as_mut_ptr().cast::<u8>();
        // SAFETY: `buffer` is a u64-aligned allocation of `size` bytes; every
        // unaligned write lands inside the RenameInfo layout, and the copied
        // name fits before the end because `size` includes it.
        unsafe {
            (base.add(std::mem::offset_of!(RenameInfo, replace)) as *mut u32).write_unaligned(0);
            (base.add(std::mem::offset_of!(RenameInfo, root)) as *mut HANDLE)
                .write_unaligned(target_root);
            (base.add(std::mem::offset_of!(RenameInfo, name_length)) as *mut u32)
                .write_unaligned(name_bytes as u32);
            std::ptr::copy_nonoverlapping(
                name.as_ptr().cast::<u8>(),
                base.add(std::mem::offset_of!(RenameInfo, name)),
                name_bytes,
            );
        }
        // SAFETY: `status_block` is writable, `base` points to `size`
        // initialized bytes in a live buffer, and `handle` is open.
        let result = unsafe {
            let mut status_block: IO_STATUS_BLOCK = zeroed();
            NtSetInformationFile(
                handle,
                &mut status_block,
                base.cast(),
                size as u32,
                FileRenameInformation,
            )
        };
        let error = if result >= 0 {
            None
        } else {
            Some(io::Error::from_raw_os_error(
                // SAFETY: pure NTSTATUS-to-Win32 conversion with no pointers.
                unsafe { RtlNtStatusToDosErrorNoTeb(result) } as i32,
            ))
        };
        // SAFETY: both handles were opened in this function and are not used
        // afterwards.
        unsafe {
            CloseHandle(target_root);
            CloseHandle(handle);
        }
        match error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// Deletes the object referenced by the opened handle instead of re-resolving
    /// its path, closing the final-component swap window.
    pub fn delete_object(path: &Path) -> io::Result<()> {
        let path = wide(path.to_string_lossy().as_ref());
        // SAFETY: `path` is NUL-terminated and outlives the call; the handle is
        // opened with delete access for the disposition request below.
        let handle = unsafe {
            CreateFileW(
                path.as_ptr(),
                DELETE | FILE_READ_ATTRIBUTES,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let info = FILE_DISPOSITION_INFO { DeleteFile: 1 };
        // SAFETY: `info` matches FileDispositionInfo, the pointer/size pair is
        // valid, and `handle` is open.
        let result = unsafe {
            SetFileInformationByHandle(
                handle,
                FileDispositionInfo,
                &info as *const _ as *const c_void,
                std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        };
        let error = io::Error::last_os_error();
        // SAFETY: `handle` was opened above and is closed exactly once.
        unsafe { CloseHandle(handle) };
        if result == 0 {
            Err(error)
        } else {
            Ok(())
        }
    }

    pub fn ensure_single_instance() -> bool {
        let name = wide("Local\\Siduo.SingleInstance");
        // SAFETY: `name` is NUL-terminated and outlives the call; null security
        // attributes means the default DACL.
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if handle.is_null() {
            show_error_dialog(
                "司舵启动失败",
                "无法创建单实例互斥体，已退出以避免多个实例同时操作后端。",
            );
            return false;
        }
        // SAFETY: GetLastError has no preconditions; it is read immediately
        // after CreateMutexW so it reflects that call.
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            // SAFETY: `handle` is non-null and is closed once on this path.
            unsafe { CloseHandle(handle) };
            focus_existing_window();
            return false;
        }
        true
    }

    fn focus_existing_window() {
        let title = wide("司舵");
        // SAFETY: `title` is NUL-terminated and only read by the call.
        let window = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
        if !window.is_null() {
            // SAFETY: `window` came from FindWindowW and is non-null; both calls
            // accept an arbitrary HWND.
            unsafe {
                ShowWindow(window, SW_RESTORE);
                SetForegroundWindow(window);
            }
        }
    }

    pub fn show_error_dialog(title: &str, message: &str) {
        let title = wide(title);
        let message = wide(message);
        // SAFETY: both strings are NUL-terminated and outlive the call.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                message.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
    }

    fn process_image_path(handle: HANDLE) -> Option<String> {
        let mut buffer = [0u16; 32768];
        let mut length = buffer.len() as u32;
        // SAFETY: `handle` is a live process handle and `buffer`/`length`
        // describe a valid writable region.
        let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut length) };
        if ok == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buffer[..length as usize]))
    }

    pub(super) fn image_matches(image: &str, expected: &Path) -> bool {
        if expected
            .parent()
            .is_none_or(|parent| parent.as_os_str().is_empty())
        {
            // Without an absolute recorded path, a recycled PID running any
            // executable with the same file name must not be terminated.
            return false;
        }
        image.eq_ignore_ascii_case(expected.to_string_lossy().as_ref())
    }

    fn kill_matching_process(pid: u32, expected: &Path) {
        if pid == std::process::id() {
            return;
        }
        let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | SYNCHRONIZE;
        // SAFETY: OpenProcess takes plain values and returns null on failure,
        // which is checked next.
        let handle = unsafe { OpenProcess(access, 0, pid) };
        if handle.is_null() {
            return;
        }

        let matches =
            process_image_path(handle).is_some_and(|image| image_matches(&image, expected));

        if matches {
            // SAFETY: `handle` was opened with PROCESS_TERMINATE|SYNCHRONIZE and
            // is non-null.
            unsafe {
                TerminateProcess(handle, 1);
                WaitForSingleObject(handle, 2000);
            }
        }
        // SAFETY: `handle` was opened above and is closed exactly once.
        unsafe { CloseHandle(handle) };
    }

    pub fn kill_stale_sidecar(pid_file: &Path) -> io::Result<()> {
        let temporary = PathBuf::from(format!("{}.tmp", pid_file.display()));
        let _ = fs::remove_file(temporary);
        let contents = match crate::fsutil::read_capped(pid_file, MAX_PID_FILE_BYTES) {
            Ok(crate::fsutil::CappedRead::Loaded(bytes)) => {
                String::from_utf8(bytes).unwrap_or_default()
            }
            Ok(crate::fsutil::CappedRead::Missing) => return Ok(()),
            Ok(crate::fsutil::CappedRead::TooLarge) => String::new(),
            Err(error) => return Err(error),
        };
        let Some((pid, expected)) = super::parse_pid_file(&contents) else {
            crate::log_error!(
                "platform",
                "unrecognized sidecar pid file {}; moving it aside for inspection",
                pid_file.display()
            );
            let backup = pid_file.with_extension("pid.invalid");
            let _ = fs::remove_file(&backup);
            let _ = fs::rename(pid_file, &backup);
            return Ok(());
        };
        kill_matching_process(pid, &expected);
        let _ = fs::remove_file(pid_file);
        Ok(())
    }

    pub fn record_sidecar_pid(pid_file: &Path, pid: u32, expected: &Path) -> io::Result<()> {
        if let Some(parent) = pid_file.parent() {
            fs::create_dir_all(parent)?;
        }
        let value = format!("{pid}\n{}\n", expected.display());
        crate::fsutil::atomic_write(pid_file, value.as_bytes())?;
        Ok(())
    }

    pub fn clear_sidecar_pid(pid_file: &Path) {
        let _ = fs::remove_file(pid_file);
    }

    // ---- process layer: one job factory + opt-in restricted token (FR-010) ----

    /// Resource caps carried by a child's job object. `KILL_ON_JOB_CLOSE` is
    /// always on, so closing the handle still takes the whole tree with it; the
    /// caps only bound how far a child may grow while it runs. `None` leaves that
    /// cap off (the bundled sidecar keeps no memory cap by default, FR-010).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct JobLimits {
        pub active_processes: Option<u32>,
        pub process_memory_bytes: Option<u64>,
    }

    /// What one stdio channel of a child attaches to.
    pub enum StdioMode {
        Null,
        Pipe,
        File(fs::File),
    }

    /// One program line, captured from the `Command` the caller already built
    /// (`backend_profile`, `goose`) so the plain path and the restricted-token
    /// path start exactly the same process. `inherit_env == false` reproduces
    /// `Command::env_clear()`: only `env` reaches the child.
    pub struct SpawnSpec {
        pub program: std::ffi::OsString,
        pub args: Vec<std::ffi::OsString>,
        pub cwd: Option<PathBuf>,
        pub env: Vec<(std::ffi::OsString, std::ffi::OsString)>,
        pub inherit_env: bool,
        pub creation_flags: u32,
        pub stdin: StdioMode,
        pub stdout: StdioMode,
        pub stderr: StdioMode,
    }

    /// Captures program, argv, working directory and the environment entries
    /// `command` set. Removals are not captured: no caller uses them and
    /// `inherit_env == false` already drops the parent environment.
    pub fn spawn_spec_from_command(
        command: &std::process::Command,
        inherit_env: bool,
        creation_flags: u32,
        stdin: StdioMode,
        stdout: StdioMode,
        stderr: StdioMode,
    ) -> SpawnSpec {
        SpawnSpec {
            program: command.get_program().to_os_string(),
            args: command.get_args().map(|arg| arg.to_os_string()).collect(),
            cwd: command.get_current_dir().map(Path::to_path_buf),
            env: command
                .get_envs()
                .filter_map(|(name, value)| {
                    value.map(|value| (name.to_os_string(), value.to_os_string()))
                })
                .collect(),
            inherit_env,
            creation_flags,
            stdin,
            stdout,
            stderr,
        }
    }

    /// A started child. `Std` is a plain `std::process::Child`; `Raw` is one
    /// created through `CreateProcessAsUserW`, i.e. the restricted-token path
    /// where std's spawner cannot be reused.
    pub struct ManagedChild {
        inner: ChildInner,
    }

    impl std::fmt::Debug for ManagedChild {
        fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter
                .debug_struct("ManagedChild")
                .field("pid", &self.id())
                .field("restricted", &self.is_restricted())
                .finish()
        }
    }

    /// Wraps an owned stdio handle in a `File`. The pipe types std hands out
    /// implement `IntoRawHandle` but not `From<..> for File`.
    pub fn file_from_handle(handle: impl std::os::windows::io::IntoRawHandle) -> fs::File {
        // SAFETY: the handle's ownership moves into the File exactly once.
        unsafe { fs::File::from_raw_handle(handle.into_raw_handle()) }
    }

    enum ChildInner {
        Std(Child),
        Raw(RawChild),
    }

    struct RawChild {
        /// Owned process handle; stored as an integer so the wrapper stays
        /// `Send`/`Sync` like `std::process::Child`.
        process: usize,
        pid: u32,
        stdout: Option<fs::File>,
        stdin: Option<fs::File>,
        stderr: Option<fs::File>,
    }

    impl Drop for RawChild {
        fn drop(&mut self) {
            // SAFETY: the handle is owned here and closed exactly once.
            unsafe { CloseHandle(self.process as HANDLE) };
        }
    }

    impl ManagedChild {
        pub fn from_std(child: Child) -> Self {
            Self {
                inner: ChildInner::Std(child),
            }
        }

        pub fn id(&self) -> u32 {
            match &self.inner {
                ChildInner::Std(child) => child.id(),
                ChildInner::Raw(child) => child.pid,
            }
        }

        /// True when the child was started with the restricted token.
        pub fn is_restricted(&self) -> bool {
            matches!(self.inner, ChildInner::Raw(_))
        }

        pub fn raw_handle(&self) -> HANDLE {
            match &self.inner {
                ChildInner::Std(child) => child.as_raw_handle() as HANDLE,
                ChildInner::Raw(child) => child.process as HANDLE,
            }
        }

        pub fn kill(&mut self) -> io::Result<()> {
            match &mut self.inner {
                ChildInner::Std(child) => child.kill(),
                ChildInner::Raw(child) => {
                    // SAFETY: the handle is live; the exit code matches std's.
                    let killed = unsafe { TerminateProcess(child.process as HANDLE, 1) };
                    if killed == 0 {
                        return Err(io::Error::last_os_error());
                    }
                    Ok(())
                }
            }
        }

        pub fn try_wait(&mut self) -> io::Result<Option<std::process::ExitStatus>> {
            match &mut self.inner {
                ChildInner::Std(child) => child.try_wait(),
                ChildInner::Raw(child) => raw_wait(child.process as HANDLE, 0),
            }
        }

        pub fn wait(&mut self) -> io::Result<std::process::ExitStatus> {
            match &mut self.inner {
                ChildInner::Std(child) => child.wait(),
                ChildInner::Raw(child) => raw_wait(child.process as HANDLE, INFINITE)
                    .and_then(|status| status.ok_or_else(std::io::Error::last_os_error)),
            }
        }

        pub fn take_stdout(&mut self) -> Option<fs::File> {
            match &mut self.inner {
                ChildInner::Std(child) => child.stdout.take().map(file_from_handle),
                ChildInner::Raw(child) => child.stdout.take(),
            }
        }

        pub fn take_stdin(&mut self) -> Option<fs::File> {
            match &mut self.inner {
                ChildInner::Std(child) => child.stdin.take().map(file_from_handle),
                ChildInner::Raw(child) => child.stdin.take(),
            }
        }

        pub fn take_stderr(&mut self) -> Option<fs::File> {
            match &mut self.inner {
                ChildInner::Std(child) => child.stderr.take().map(file_from_handle),
                ChildInner::Raw(child) => child.stderr.take(),
            }
        }

        /// Kills the child and waits for its exit. `Ok` is the only exit proof
        /// (P0 T005 / NFR-002), matching `process_util::kill_and_wait`.
        pub fn kill_and_wait(&mut self) -> Result<(), String> {
            let _ = self.kill();
            self.wait()
                .map(|_| ())
                .map_err(|error| format!("stop_unknown: {error}"))
        }
    }

    const INFINITE: u32 = 0xFFFF_FFFF;
    const WAIT_OBJECT_0: u32 = 0;
    const WAIT_TIMEOUT: u32 = 258;

    fn raw_wait(process: HANDLE, timeout: u32) -> io::Result<Option<std::process::ExitStatus>> {
        use std::os::windows::process::ExitStatusExt;

        // SAFETY: the process handle is live for the duration of the wait.
        match unsafe { WaitForSingleObject(process, timeout) } {
            WAIT_TIMEOUT => Ok(None),
            WAIT_OBJECT_0 => {
                let mut code: u32 = 0;
                // SAFETY: the handle is signalled, so the exit code is final.
                if unsafe { GetExitCodeProcess(process, &mut code) } == 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(Some(std::process::ExitStatus::from_raw(code)))
            }
            _ => Err(io::Error::last_os_error()),
        }
    }

    impl AsRawHandle for ManagedChild {
        fn as_raw_handle(&self) -> RawHandle {
            self.raw_handle() as RawHandle
        }
    }

    /// The only place Siduo creates a job object (FR-010): the stdio supervisor,
    /// the bundled sidecar, the SSH/SFTP children and the ConPTY terminal all
    /// call it, so they cannot drift apart. No flag lets a child break away.
    pub fn job_for(child: &impl AsRawHandle, limits: &JobLimits) -> io::Result<usize> {
        job_for_handle(child.as_raw_handle() as HANDLE, limits)
    }

    /// [`job_for`] for a raw process handle (the ConPTY path creates its process
    /// with `CreateProcessW` before it has a `ManagedChild`).
    pub fn job_for_handle(process: HANDLE, limits: &JobLimits) -> io::Result<usize> {
        // SAFETY: null name and security attributes select an anonymous job;
        // the returned handle is null-checked and closed on every error path.
        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }

        // SAFETY: the limits struct is plain-old-data, so zeroing produces a
        // valid value before the flags are set.
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { zeroed() };
        let mut flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if let Some(active) = limits.active_processes {
            flags |= JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
            info.BasicLimitInformation.ActiveProcessLimit = active;
        }
        if let Some(bytes) = limits.process_memory_bytes {
            flags |= JOB_OBJECT_LIMIT_PROCESS_MEMORY;
            info.ProcessMemoryLimit = bytes as usize;
        }
        info.BasicLimitInformation.LimitFlags = flags;
        // SAFETY: `info` matches JobObjectExtendedLimitInformation with its exact
        // size, and `job` is a live handle.
        let configured = unsafe {
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if configured == 0 {
            let error = io::Error::last_os_error();
            // SAFETY: `job` is non-null and is closed once on this error path.
            unsafe { CloseHandle(job) };
            return Err(error);
        }

        // SAFETY: `job` is live and `process` is a valid handle for the call.
        let assigned = unsafe { AssignProcessToJobObject(job, process) };
        if assigned == 0 {
            let error = io::Error::last_os_error();
            // SAFETY: `job` is non-null and is closed once on this error path.
            unsafe { CloseHandle(job) };
            return Err(error);
        }

        Ok(job as usize)
    }

    /// Closing the job handle kills its whole process tree.
    pub fn close_job(job: Option<usize>) {
        if let Some(job) = job {
            // SAFETY: closing the single stored job handle; callers pass it once.
            unsafe { CloseHandle(job as HANDLE) };
        }
    }

    /// Starts `spec`. `restricted` moves the child to a restricted token
    /// (`DISABLE_MAX_PRIVILEGE | LUA_TOKEN`, Administrators disabled); that
    /// needs `CreateProcessAsUserW`, so it is a separate path instead of
    /// `Command::spawn`. A failure to build the token is an error, never a
    /// silent full-privilege fallback.
    pub fn spawn(mut spec: SpawnSpec, restricted: bool) -> io::Result<ManagedChild> {
        if !restricted {
            return spawn_plain(spec).map(ManagedChild::from_std);
        }
        let token = restricted_token()?;
        let spawned = spawn_restricted(&mut spec, token);
        // SAFETY: the token is owned here and closed exactly once.
        unsafe { CloseHandle(token) };
        spawned
    }

    fn spawn_plain(spec: SpawnSpec) -> io::Result<Child> {
        let mut command = std::process::Command::new(&spec.program);
        command.args(&spec.args);
        if let Some(cwd) = &spec.cwd {
            command.current_dir(cwd);
        }
        if !spec.inherit_env {
            command.env_clear();
        }
        command.envs(spec.env.iter().map(|(name, value)| (name, value)));
        command
            .stdin(stdio_mode(spec.stdin))
            .stdout(stdio_mode(spec.stdout))
            .stderr(stdio_mode(spec.stderr));
        if spec.creation_flags != 0 {
            use std::os::windows::process::CommandExt;
            command.creation_flags(spec.creation_flags);
        }
        command.spawn()
    }

    fn stdio_mode(mode: StdioMode) -> std::process::Stdio {
        match mode {
            StdioMode::Null => std::process::Stdio::null(),
            StdioMode::Pipe => std::process::Stdio::piped(),
            StdioMode::File(file) => std::process::Stdio::from(file),
        }
    }

    /// Owns one handle until it is either handed to the child or dropped.
    struct OwnedHandle(HANDLE);

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: the handle is owned here and closed exactly once.
                unsafe { CloseHandle(self.0) };
            }
        }
    }

    impl OwnedHandle {
        /// Hands the handle to a new owner without closing it on drop.
        fn into_raw(mut self) -> HANDLE {
            let handle = self.0;
            self.0 = std::ptr::null_mut();
            handle
        }
    }

    /// One stdio attachment: the handle the child inherits, the parent-side end
    /// kept in [`ManagedChild`], and the `File` that owns the child end when the
    /// caller supplied one.
    struct Attachment {
        child_end: OwnedHandle,
        keeper: Option<fs::File>,
        parent: Option<fs::File>,
    }

    impl Attachment {
        fn handle(&self) -> HANDLE {
            match &self.keeper {
                Some(file) => file.as_raw_handle() as HANDLE,
                None => self.child_end.0,
            }
        }

        fn take_parent(&mut self) -> Option<fs::File> {
            self.parent.take()
        }
    }

    /// `parent_keeps_write` selects the pipe direction: stdin keeps the write end
    /// in the parent (the child reads), stdout/stderr keep the read end.
    fn attach(
        mode: StdioMode,
        inherit: &SECURITY_ATTRIBUTES,
        parent_keeps_write: bool,
    ) -> io::Result<Attachment> {
        match mode {
            StdioMode::Null => {
                let name = wide("NUL");
                // SAFETY: `name` is NUL-terminated and `inherit` outlives the call.
                let null = unsafe {
                    CreateFileW(
                        name.as_ptr(),
                        GENERIC_READ | GENERIC_WRITE,
                        FILE_SHARE_READ | FILE_SHARE_WRITE,
                        inherit,
                        OPEN_EXISTING,
                        FILE_ATTRIBUTE_NORMAL,
                        std::ptr::null_mut(),
                    )
                };
                if null == INVALID_HANDLE_VALUE {
                    return Err(io::Error::last_os_error());
                }
                Ok(Attachment {
                    child_end: OwnedHandle(null),
                    keeper: None,
                    parent: None,
                })
            }
            StdioMode::Pipe => {
                let mut read: HANDLE = std::ptr::null_mut();
                let mut write: HANDLE = std::ptr::null_mut();
                // SAFETY: both out-pointers are valid and `inherit` outlives the call.
                if unsafe { CreatePipe(&mut read, &mut write, inherit, 0) } == 0 {
                    return Err(io::Error::last_os_error());
                }
                let read = OwnedHandle(read);
                let write = OwnedHandle(write);
                let (child_end, parent_end) = if parent_keeps_write {
                    (read, write)
                } else {
                    (write, read)
                };
                // The parent end must not leak into the child.
                // SAFETY: `parent_end` is a live pipe handle.
                if unsafe { SetHandleInformation(parent_end.0, HANDLE_FLAG_INHERIT, 0) } == 0 {
                    return Err(io::Error::last_os_error());
                }
                // SAFETY: ownership of the raw handle moves into the File.
                let parent =
                    unsafe { fs::File::from_raw_handle(parent_end.into_raw() as RawHandle) };
                Ok(Attachment {
                    child_end,
                    keeper: None,
                    parent: Some(parent),
                })
            }
            StdioMode::File(file) => {
                // SAFETY: the handle belongs to `file`, which is kept alive below.
                let made_inheritable = unsafe {
                    SetHandleInformation(
                        file.as_raw_handle() as HANDLE,
                        HANDLE_FLAG_INHERIT,
                        HANDLE_FLAG_INHERIT,
                    )
                };
                if made_inheritable == 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(Attachment {
                    child_end: OwnedHandle(std::ptr::null_mut()),
                    keeper: Some(file),
                    parent: None,
                })
            }
        }
    }

    fn spawn_restricted(spec: &mut SpawnSpec, token: HANDLE) -> io::Result<ManagedChild> {
        // SAFETY: every handle opened below is either inherited by the child,
        // moved into `RawChild`, or closed when its owner drops; the startup
        // info and attribute list outlive `CreateProcessAsUserW`.
        unsafe {
            let inherit = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: std::ptr::null_mut(),
                bInheritHandle: 1,
            };
            let stdin_mode = std::mem::replace(&mut spec.stdin, StdioMode::Null);
            let stdout_mode = std::mem::replace(&mut spec.stdout, StdioMode::Null);
            let stderr_mode = std::mem::replace(&mut spec.stderr, StdioMode::Null);
            let mut stdin = attach(stdin_mode, &inherit, true)?;
            let mut stdout = attach(stdout_mode, &inherit, false)?;
            let mut stderr = attach(stderr_mode, &inherit, false)?;

            let mut startup: STARTUPINFOEXW = zeroed();
            startup.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
            startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            startup.StartupInfo.hStdInput = stdin.handle();
            startup.StartupInfo.hStdOutput = stdout.handle();
            startup.StartupInfo.hStdError = stderr.handle();

            // Only the three stdio handles may be inherited; without the list a
            // child would receive every inheritable handle this process owns.
            let inherited: [HANDLE; 3] = [stdin.handle(), stdout.handle(), stderr.handle()];
            let mut attribute_size = 0usize;
            InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut attribute_size);
            let words = attribute_size.div_ceil(std::mem::size_of::<usize>()).max(1);
            let mut attribute_buffer = vec![0usize; words];
            let attributes = attribute_buffer.as_mut_ptr() as *mut c_void;
            if InitializeProcThreadAttributeList(attributes, 1, 0, &mut attribute_size) == 0 {
                return Err(io::Error::last_os_error());
            }
            let updated = UpdateProcThreadAttribute(
                attributes,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                inherited.as_ptr() as *const c_void,
                std::mem::size_of::<HANDLE>() * inherited.len(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            if updated == 0 {
                DeleteProcThreadAttributeList(attributes);
                return Err(io::Error::last_os_error());
            }
            startup.lpAttributeList = attributes;

            let mut command_line = command_line(spec);
            let environment = environment_block(spec);
            let cwd = spec.cwd.as_ref().map(|path| wide(&path.to_string_lossy()));
            let mut process_info: PROCESS_INFORMATION = zeroed();
            let created = CreateProcessAsUserW(
                token,
                std::ptr::null(),
                command_line.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | spec.creation_flags,
                environment.as_ptr() as *const c_void,
                cwd.as_ref().map_or(std::ptr::null(), |cwd| cwd.as_ptr()),
                &startup.StartupInfo,
                &mut process_info,
            );
            DeleteProcThreadAttributeList(attributes);
            if created == 0 {
                return Err(io::Error::last_os_error());
            }
            CloseHandle(process_info.hThread);
            Ok(ManagedChild {
                inner: ChildInner::Raw(RawChild {
                    process: process_info.hProcess as usize,
                    pid: process_info.dwProcessId,
                    stdout: stdout.take_parent(),
                    stdin: stdin.take_parent(),
                    stderr: stderr.take_parent(),
                }),
            })
        }
    }

    fn command_line(spec: &SpawnSpec) -> Vec<u16> {
        let mut line: Vec<u16> = Vec::new();
        append_quoted(&mut line, &spec.program);
        for arg in &spec.args {
            line.push(u16::from(b' '));
            append_quoted(&mut line, arg);
        }
        line.push(0);
        line
    }

    /// MSVC/C runtime quoting, so a child's argv round-trips exactly (paths with
    /// spaces, embedded quotes and trailing backslashes included).
    fn append_quoted(line: &mut Vec<u16>, value: &std::ffi::OsStr) {
        let units: Vec<u16> = value.encode_wide().collect();
        let needs_quotes =
            units.is_empty() || units.iter().any(|unit| matches!(*unit, 0x20 | 0x09 | 0x22));
        if !needs_quotes {
            line.extend_from_slice(&units);
            return;
        }
        const BACKSLASH: u16 = b'\\' as u16;
        const QUOTE: u16 = b'"' as u16;
        line.push(QUOTE);
        let mut backslashes = 0usize;
        for unit in units {
            match unit {
                BACKSLASH => backslashes += 1,
                QUOTE => {
                    for _ in 0..(backslashes * 2 + 1) {
                        line.push(BACKSLASH);
                    }
                    backslashes = 0;
                    line.push(QUOTE);
                }
                _ => {
                    for _ in 0..backslashes {
                        line.push(BACKSLASH);
                    }
                    backslashes = 0;
                    line.push(unit);
                }
            }
        }
        for _ in 0..(backslashes * 2) {
            line.push(BACKSLASH);
        }
        line.push(QUOTE);
    }

    /// A sorted, double-NUL-terminated Unicode environment block; overrides
    /// replace inherited names case-insensitively, exactly like `Command::env`.
    fn environment_block(spec: &SpawnSpec) -> Vec<u16> {
        let mut pairs: Vec<(std::ffi::OsString, std::ffi::OsString)> = Vec::new();
        if spec.inherit_env {
            pairs.extend(std::env::vars_os());
        }
        for (name, value) in &spec.env {
            let wanted = name.to_string_lossy().to_lowercase();
            match pairs
                .iter()
                .position(|(existing, _)| existing.to_string_lossy().to_lowercase() == wanted)
            {
                Some(index) => pairs[index].1 = value.clone(),
                None => pairs.push((name.clone(), value.clone())),
            }
        }
        pairs.sort_by_cached_key(|(name, _)| name.to_string_lossy().to_lowercase());
        let mut block: Vec<u16> = Vec::new();
        for (name, value) in pairs {
            block.extend(name.encode_wide());
            block.push(u16::from(b'='));
            block.extend(value.encode_wide());
            block.push(0);
        }
        block.push(0);
        block
    }

    /// A restricted copy of our own token: maximum privileges removed, the
    /// Administrators group disabled, and (`LUA_TOKEN`) the token marked as a
    /// limited version of the user's own. `CreateProcessAsUserW` needs no
    /// `SE_ASSIGNPRIMARYTOKEN_NAME` for a restricted copy of the caller's token,
    /// so this works for a normal, non-elevated Siduo.
    pub fn restricted_token() -> io::Result<HANDLE> {
        // SAFETY: every handle is null-checked or owned by `OwnedHandle`; the
        // SID buffer outlives the `CreateRestrictedToken` call.
        unsafe {
            let mut current: HANDLE = std::ptr::null_mut();
            if OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY,
                &mut current,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let current = OwnedHandle(current);
            let mut administrators = [0u8; SECURITY_MAX_SID_SIZE as usize];
            let mut sid_size = SECURITY_MAX_SID_SIZE;
            if CreateWellKnownSid(
                WinBuiltinAdministratorsSid,
                std::ptr::null_mut(),
                administrators.as_mut_ptr() as *mut c_void,
                &mut sid_size,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let disable = [SID_AND_ATTRIBUTES {
                Sid: administrators.as_mut_ptr() as *mut c_void,
                Attributes: 0,
            }];
            let mut restricted: HANDLE = std::ptr::null_mut();
            let created = CreateRestrictedToken(
                current.0,
                DISABLE_MAX_PRIVILEGE | LUA_TOKEN,
                disable.len() as u32,
                disable.as_ptr(),
                0,
                std::ptr::null(),
                0,
                std::ptr::null(),
                &mut restricted,
            );
            if created == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(restricted)
        }
    }
}

#[cfg(not(windows))]
mod fallback {
    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::process::Child;

    pub fn ensure_single_instance() -> bool {
        true
    }

    pub fn find_listening_ports(_pid: u32) -> Vec<u16> {
        Vec::new()
    }

    pub struct DirGuard;

    pub fn open_dir_guard(_path: &Path, _root: &Path) -> io::Result<DirGuard> {
        Ok(DirGuard)
    }

    pub fn open_file_within(path: &Path, root: &Path) -> io::Result<fs::File> {
        let file = fs::File::open(path)?;
        let root = root.canonicalize()?;
        let actual = path.canonicalize()?;
        if !actual.starts_with(&root) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "文件路径已离开工作区",
            ));
        }
        Ok(file)
    }

    pub fn quiet_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
        std::process::Command::new(program)
    }

    pub fn rename_relative(
        source: &Path,
        target: &Path,
        _target_parent: &DirGuard,
    ) -> io::Result<()> {
        fs::rename(source, target)
    }

    pub fn delete_object(path: &Path) -> io::Result<()> {
        fs::remove_file(path)
    }

    pub fn show_error_dialog(title: &str, message: &str) {
        crate::log_error!("platform", "{title}: {message}");
    }

    pub fn kill_stale_sidecar(pid_file: &Path) -> io::Result<()> {
        let temporary = PathBuf::from(format!("{}.tmp", pid_file.display()));
        let _ = fs::remove_file(temporary);
        match fs::remove_file(pid_file) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub fn record_sidecar_pid(pid_file: &Path, pid: u32, expected: &Path) -> io::Result<()> {
        if let Some(parent) = pid_file.parent() {
            fs::create_dir_all(parent)?;
        }
        let value = format!("{pid}\n{}\n", expected.display());
        crate::fsutil::atomic_write(pid_file, value.as_bytes())?;
        Ok(())
    }

    pub fn clear_sidecar_pid(pid_file: &Path) {
        let _ = fs::remove_file(pid_file);
    }

    pub fn keep_child_alive_with_app(_child: &Child) -> Option<usize> {
        None
    }

    pub fn keep_sidecar_alive_with_app(child: &Child) -> Option<usize> {
        keep_child_alive_with_app(child)
    }

    pub fn close_child_job(_job: Option<usize>) {}

    pub fn close_sidecar_job(job: Option<usize>) {
        close_child_job(job);
    }
}

#[cfg(windows)]
pub use windows::*;

#[cfg(not(windows))]
pub use fallback::*;

#[cfg(test)]
mod tests {
    use super::*;

    /// True when running under a CI environment known to pre-apply a restricted token
    /// on the test process (currently GitHub windows-latest runners).
    fn ci_windows_runner() -> bool {
        std::env::var("GITHUB_ACTIONS").is_ok() && std::env::consts::OS == "windows"
    }

    #[test]
    fn open_file_within_refuses_a_path_outside_the_root() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("siduo-root-{}-{stamp}", std::process::id()));
        let outside =
            std::env::temp_dir().join(format!("siduo-out-{}-{stamp}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let secret = outside.join("secret.txt");
        std::fs::write(&secret, b"secret").unwrap();
        std::fs::write(root.join("inside.txt"), b"inside").unwrap();

        assert!(super::open_file_within(&root.join("inside.txt"), &root).is_ok());
        assert!(super::open_file_within(&secret, &root).is_err());
        std::fs::remove_dir_all(root).ok();
        std::fs::remove_dir_all(outside).ok();
    }

    #[test]
    fn parses_pid_file() {
        assert_eq!(
            parse_pid_file("123\nC:\\Tools\\goose.exe\n"),
            Some((123, PathBuf::from("C:\\Tools\\goose.exe")))
        );
        assert_eq!(parse_pid_file("nope\n"), None);
        assert_eq!(parse_pid_file(""), None);
    }

    #[cfg(windows)]
    #[test]
    fn a_child_that_ignores_the_deadline_is_killed() {
        let started = std::time::Instant::now();
        let mut command = quiet_command(system32("ping.exe"));
        command.args(["-n", "5", "127.0.0.1"]);
        let result = run_command_capped(
            command,
            4096,
            4096,
            started + std::time::Duration::from_millis(300),
        );
        assert!(result.is_err(), "a hung child must surface a timeout error");
        assert!(
            started.elapsed() < std::time::Duration::from_secs(3),
            "the deadline must actually stop the wait: {:?}",
            started.elapsed()
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_child_that_finishes_in_time_is_kept() {
        let mut command = quiet_command(system32("cmd.exe"));
        command.args(["/C", "echo hi"]);
        let output = run_command_capped(
            command,
            4096,
            4096,
            std::time::Instant::now() + std::time::Duration::from_secs(10),
        )
        .unwrap();
        assert!(output.status.success());
        assert!(!output.truncated);
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "hi");
    }

    #[cfg(windows)]
    #[test]
    fn stdout_overflow_still_kills_the_child_and_marks_truncated() {
        let mut command = quiet_command(system32("cmd.exe"));
        command.args([
            "/C",
            "echo aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        ]);
        let output = run_command_capped(
            command,
            16,
            4096,
            std::time::Instant::now() + std::time::Duration::from_secs(10),
        )
        .unwrap();
        assert!(output.truncated);
        assert!(output.stdout.len() <= 16);
    }

    #[test]
    fn git_command_carries_the_fsmonitor_override() {
        // The overrides are observable end to end via the workspace/review
        // regression tests; here we pin both `-c` pairs on the shared base so a
        // future edit cannot silently drop the repo-config exec hardening.
        let args: Vec<String> = git_command()
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(
            args.windows(2)
                .any(|pair| pair[0] == "-c" && pair[1] == "core.fsmonitor=false"),
            "git_command lost the fsmonitor override: {args:?}"
        );
        assert!(
            args.windows(2)
                .any(|pair| pair[0] == "-c" && pair[1] == "log.showSignature=false"),
            "git_command lost the log.showSignature override: {args:?}"
        );
        let mut command = git_command();
        command.arg("--version");
        let output = run_command_capped(
            command,
            4096,
            4096,
            std::time::Instant::now() + std::time::Duration::from_secs(10),
        )
        .unwrap();
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).starts_with("git version"));
    }

    /// Plan §7.3: the shared base must also neutralise repo hooks and `ext::`
    /// transports, and must not leave optional locks behind.
    #[test]
    fn git_command_carries_the_hooks_and_transport_hardening() {
        let args: Vec<String> = git_command()
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(
            args.windows(2).any(|pair| pair[0] == "-c"
                && pair[1].starts_with("core.hooksPath=")
                && !pair[1].ends_with("git-empty-hooks\\unusable")),
            "git_command lost the hooksPath override: {args:?}"
        );
        assert!(
            args.windows(2)
                .any(|pair| pair[0] == "-c" && pair[1] == "protocol.ext.allow=never"),
            "git_command lost the ext transport ban: {args:?}"
        );
        assert!(args.iter().any(|arg| arg == "--no-pager"));
        assert!(args.iter().any(|arg| arg == "--no-optional-locks"));
    }

    #[test]
    fn an_empty_hooks_dir_outside_a_work_tree_is_usable() {
        let root = std::env::temp_dir().join(format!("siduo-hooks-{}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(&root).unwrap();
        let hooks = git_empty_hooks_dir(&root).expect("fresh data root must expose a hooks dir");
        assert_eq!(hooks, root.join("git-empty-hooks"));
        assert!(
            std::fs::read_dir(&hooks).unwrap().next().is_none(),
            "the hooks dir must stay empty"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_dirty_or_untrusted_hooks_dir_is_refused() {
        let root = std::env::temp_dir().join(format!("siduo-hooks-dirty-{}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(root.join("git-empty-hooks")).unwrap();
        std::fs::write(root.join("git-empty-hooks/post-checkout"), b"evil").unwrap();
        assert!(
            git_empty_hooks_dir(&root).is_none(),
            "a hooks dir with files must be refused"
        );

        // A data root that itself lives in a work tree hands write access to the
        // governed side, so the override must be dropped there too.
        std::fs::remove_dir_all(root.join("git-empty-hooks")).ok();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        assert!(
            git_empty_hooks_dir(&root).is_none(),
            "a hooks dir inside a work tree must be refused"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[cfg(windows)]
    #[test]
    fn matches_only_the_recorded_executable_path() {
        use std::path::Path;

        let expected = PathBuf::from(r"C:\Tools\siduo-engine.exe");
        assert!(windows::image_matches(
            r"C:\TOOLS\SIDUO-ENGINE.EXE",
            &expected
        ));
        assert!(!windows::image_matches(
            r"D:\Other\siduo-engine.exe",
            &expected
        ));
        assert!(!windows::image_matches(
            r"C:\Tools\goose.exe",
            Path::new("goose")
        ));
        assert!(!windows::image_matches(
            r"C:\Tools\other.exe",
            Path::new("goose")
        ));
    }

    #[cfg(windows)]
    fn table_bytes(rows: &[(u32, u16)]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&(rows.len() as u32).to_ne_bytes());
        for &(pid, port) in rows {
            bytes.extend_from_slice(&2u32.to_ne_bytes());
            bytes.extend_from_slice(&0u32.to_ne_bytes());
            bytes.extend_from_slice(&(port.swap_bytes() as u32).to_ne_bytes());
            bytes.extend_from_slice(&0u32.to_ne_bytes());
            bytes.extend_from_slice(&0u32.to_ne_bytes());
            bytes.extend_from_slice(&pid.to_ne_bytes());
        }
        bytes
    }

    #[cfg(windows)]
    #[test]
    fn parses_listening_ports_by_owning_pid() {
        let bytes = table_bytes(&[(10, 5000), (42, 8080), (42, 5000)]);

        assert_eq!(
            windows::listening_ports_from_table(&bytes, 42),
            vec![8080, 5000]
        );
        assert_eq!(windows::listening_ports_from_table(&bytes, 10), vec![5000]);
        assert!(windows::listening_ports_from_table(&bytes, 99).is_empty());
        assert!(windows::listening_ports_from_table(&[], 42).is_empty());
        let mut truncated = bytes;
        truncated.truncate(20);
        assert!(windows::listening_ports_from_table(&truncated, 42).is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn finds_this_process_listening_ports() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();

        assert!(find_listening_ports(std::process::id()).contains(&port));
    }

    #[cfg(windows)]
    use std::fs;
    #[cfg(windows)]
    use std::path::Path;
    #[cfg(windows)]
    use std::process::{Child, Command, Stdio};

    #[cfg(windows)]
    fn temp_dir(name: &str) -> PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("siduo-platform-{name}-{stamp}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(windows)]
    fn system32(name: &str) -> PathBuf {
        PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string()))
            .join("System32")
            .join(name)
    }

    #[cfg(windows)]
    struct KillOnDrop(Child);

    #[cfg(windows)]
    impl Drop for KillOnDrop {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[cfg(windows)]
    fn spawn_ping() -> KillOnDrop {
        let child = Command::new(system32("ping.exe"))
            .args(["-n", "60", "127.0.0.1"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        KillOnDrop(child)
    }

    #[cfg(windows)]
    #[test]
    fn records_and_clears_sidecar_pid() {
        let dir = temp_dir("record");
        let pid_file = dir.join("goose-sidecar.pid");
        let child = spawn_ping();
        let expected = system32("ping.exe");

        record_sidecar_pid(pid_file.as_path(), child.0.id(), &expected).unwrap();
        let contents = fs::read_to_string(&pid_file).unwrap();
        assert!(contents.starts_with(&child.0.id().to_string()));

        clear_sidecar_pid(&pid_file);
        assert!(!pid_file.exists());
        fs::remove_dir_all(dir).ok();
    }

    #[cfg(windows)]
    #[test]
    fn kills_a_matching_stale_sidecar() {
        let dir = temp_dir("kill");
        let pid_file = dir.join("goose-sidecar.pid");
        let mut child = spawn_ping();
        let expected = system32("ping.exe");

        record_sidecar_pid(pid_file.as_path(), child.0.id(), &expected).unwrap();
        kill_stale_sidecar(&pid_file).unwrap();

        assert!(child.0.try_wait().unwrap().is_some());
        assert!(!pid_file.exists());
        fs::remove_dir_all(dir).ok();
    }

    #[cfg(windows)]
    #[test]
    fn preserves_an_unreadable_pid_file_for_inspection() {
        let dir = temp_dir("invalid-pid");
        let pid_file = dir.join("goose-sidecar.pid");
        fs::write(&pid_file, "not-a-pid\nC:\\Tools\\goose.exe\n").unwrap();

        kill_stale_sidecar(&pid_file).unwrap();

        assert!(!pid_file.exists());
        assert!(pid_file.with_extension("pid.invalid").exists());
        fs::remove_dir_all(dir).ok();
    }

    #[cfg(windows)]
    #[test]
    fn moves_aside_an_oversized_pid_file() {
        let dir = temp_dir("oversized-pid");
        let pid_file = dir.join("goose-sidecar.pid");
        fs::write(&pid_file, vec![b'9'; windows::MAX_PID_FILE_BYTES + 1]).unwrap();

        kill_stale_sidecar(&pid_file).unwrap();

        assert!(!pid_file.exists());
        assert!(pid_file.with_extension("pid.invalid").exists());
        fs::remove_dir_all(dir).ok();
    }

    #[cfg(windows)]
    #[test]
    fn leaves_non_matching_processes_alone() {
        let dir = temp_dir("skip");
        let pid_file = dir.join("goose-sidecar.pid");
        let mut child = spawn_ping();
        let expected = system32("notepad.exe");

        record_sidecar_pid(pid_file.as_path(), child.0.id(), &expected).unwrap();
        kill_stale_sidecar(&pid_file).unwrap();

        assert!(child.0.try_wait().unwrap().is_none());
        assert!(!pid_file.exists());
        fs::remove_dir_all(dir).ok();
    }

    // ---- process layer: job caps and the restricted token (FR-010/AC-010) ----

    #[cfg(windows)]
    fn spec(program: &Path, args: &[&str]) -> SpawnSpec {
        SpawnSpec {
            program: program.as_os_str().to_os_string(),
            args: args.iter().map(|arg| (*arg).into()).collect(),
            cwd: None,
            env: Vec::new(),
            inherit_env: true,
            creation_flags: 0x0800_0000,
            stdin: StdioMode::Null,
            stdout: StdioMode::Pipe,
            stderr: StdioMode::Null,
        }
    }

    /// Runs `program` and returns its stdout plus exit status.
    #[cfg(windows)]
    fn run(
        program: &Path,
        args: &[&str],
        restricted: bool,
    ) -> std::io::Result<(String, std::process::ExitStatus)> {
        use std::io::Read;

        let mut child = spawn(spec(program, args), restricted)?;
        let Some(mut stdout) = child.take_stdout() else {
            return Err(std::io::Error::other("no stdout pipe"));
        };
        let mut buffer = vec![0u8; 64 * 1024];
        let mut text = String::new();
        loop {
            match stdout.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => text.push_str(&String::from_utf8_lossy(&buffer[..count])),
                Err(_) => break,
            }
        }
        let status = child.wait()?;
        Ok((text, status))
    }

    #[cfg(windows)]
    #[test]
    fn a_restricted_child_runs_and_keeps_its_stdout() {
        // GitHub's windows-latest runner already executes the test process under a
        // restricted token; CreateRestrictedToken() on top of that returns a token
        // that cannot spawn cmd.exe (os error 10061-style child failures). These tests
        // prove the restricted-token path on real developer Windows boxes, where the
        // test process runs with normal privileges.
        if ci_windows_runner() {
            eprintln!("skip: windows-latest runner already runs under a restricted token");
            return;
        }
        let (text, status) =
            run(&system32("cmd.exe"), &["/C", "echo", "restricted-ok"], true).expect("restricted");
        assert!(status.success(), "exit {status}");
        assert!(text.contains("restricted-ok"), "stdout was {text:?}");
    }

    #[cfg(windows)]
    #[test]
    fn the_restricted_token_drops_privileges() {
        if ci_windows_runner() {
            eprintln!("skip: windows-latest runner already runs under a restricted token");
            return;
        }
        let privileges = |text: &str| text.lines().filter(|line| line.contains("Se")).count();
        let (plain, _) = run(&system32("whoami.exe"), &["/priv"], false).unwrap();
        let (restricted, status) = run(&system32("whoami.exe"), &["/priv"], true).unwrap();
        assert!(status.success());
        assert!(
            privileges(&restricted) < privileges(&plain),
            "restricted={restricted:?} plain={plain:?}"
        );
    }

    /// AC-010: a derivation past the active-process cap is refused. The control
    /// run proves the derivation would otherwise happen.
    #[cfg(windows)]
    #[test]
    fn the_job_factory_refuses_derivations_past_the_active_limit() {
        use std::io::Read;

        let run_once = |limit: Option<u32>| {
            let mut child = spawn(
                spec(
                    &system32("cmd.exe"),
                    &["/C", "ping -n 1 127.0.0.1 && echo MARKER"],
                ),
                false,
            )
            .unwrap();
            let job = job_for(
                &child,
                &JobLimits {
                    active_processes: limit,
                    process_memory_bytes: None,
                },
            )
            .unwrap();
            let mut raw = Vec::new();
            if let Some(mut stdout) = child.take_stdout() {
                let _ = stdout.read_to_end(&mut raw);
            }
            let text = String::from_utf8_lossy(&raw).into_owned();
            let status = child.wait().ok();
            close_job(Some(job));
            (text, status)
        };
        let (control, control_status) = run_once(None);
        assert!(
            control.contains("MARKER"),
            "the control run must spawn its child (status {control_status:?}, stdout {control:?})"
        );
        let (limited, limited_status) = run_once(Some(1));
        assert!(
            !limited.contains("MARKER"),
            "a second process in the job must be refused at the limit \
             (status {limited_status:?}, stdout {limited:?})"
        );
    }

    /// FR-010: stdio backends, the sidecar, SSH/SFTP children and ConPTY all use
    /// one factory; a second `CreateJobObjectW` anywhere else would drift.
    #[cfg(windows)]
    #[test]
    fn every_spawn_path_goes_through_the_single_job_factory() {
        let terminal = include_str!("terminal.rs");
        assert!(terminal.contains("crate::platform::job_for_handle("));
        assert!(!terminal.contains("CreateJobObjectW"));
        for (name, source) in [
            ("backend.rs", include_str!("backend.rs")),
            ("bootstrap.rs", include_str!("bootstrap.rs")),
            ("remote_ssh.rs", include_str!("remote_ssh.rs")),
            ("remote_fs.rs", include_str!("remote_fs.rs")),
        ] {
            assert!(
                source.contains("crate::platform::job_for("),
                "{name} must use the shared job factory"
            );
            assert!(
                !source.contains("CreateJobObjectW"),
                "{name} must not create its own job object"
            );
        }
    }

    /// The §11.4 row-2 experiment, run for real: node, npx, git, `%APPDATA%`, the
    /// credential manager and the bundled sidecar under the restricted token.
    /// Programs that are not installed are reported as missing, not failed.
    #[cfg(windows)]
    #[test]
    fn restricted_token_smoke_reports_real_results() {
        if ci_windows_runner() {
            eprintln!("skip: windows-latest runner already runs under a restricted token");
            return;
        }
        let cmd = system32("cmd.exe");
        let probes: Vec<(&str, PathBuf, Vec<&str>)> = vec![
            ("node", PathBuf::from("node.exe"), vec!["--version"]),
            ("npx", cmd.clone(), vec!["/C", "npx --version"]),
            ("git", PathBuf::from("git.exe"), vec!["--version"]),
            ("appdata", cmd.clone(), vec!["/C", "echo %APPDATA%"]),
            ("credentials", cmd.clone(), vec!["/C", "cmdkey /list"]),
            ("terminal", cmd.clone(), vec!["/C", "echo siduo-terminal"]),
        ];
        for (name, program, args) in probes {
            match run(&program, &args, true) {
                Ok((text, status)) => {
                    println!("smoke {name}: exit {status}, {} bytes", text.len());
                    assert!(status.success(), "{name} failed under the restricted token");
                }
                Err(error) if error.raw_os_error() == Some(2) => {
                    println!("smoke {name}: not installed");
                }
                Err(error) => panic!("smoke {name}: {error}"),
            }
        }
        if let Ok(binary) = crate::goose::resolve_goose_binary() {
            let (text, status) = run(&binary, &["--version"], true).expect("sidecar under token");
            println!("smoke goose: exit {status}, {text:?}");
            assert!(
                status.success(),
                "the sidecar must start under the restricted token"
            );
        }
    }
}
