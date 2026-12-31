use std::collections::VecDeque;
use std::process::Child;
use std::time::{Duration, Instant};

pub(crate) const STDERR_LIMIT_BYTES: usize = 64 * 1024;

/// How a bounded reap ended. Only `Exited` is exit proof (NFR-002); the other
/// two variants exist so the caller can log which step ran out of time.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Reap {
    Exited,
    Unverifiable,
    TimedOut,
}

/// Polls `try_wait` until the child is proved gone or `budget` elapses. A child
/// that ignores `kill` must not block its caller — on the exit path that caller
/// is the whole application (FR-010).
pub(crate) fn reap_within(
    budget: Duration,
    mut try_wait: impl FnMut() -> std::io::Result<Option<std::process::ExitStatus>>,
) -> Reap {
    let deadline = Instant::now() + budget;
    loop {
        match try_wait() {
            Ok(Some(_)) => return Reap::Exited,
            // The handle no longer answers; waiting cannot turn that into proof.
            Err(_) => return Reap::Unverifiable,
            Ok(None) if Instant::now() >= deadline => return Reap::TimedOut,
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct StderrTail {
    bytes: VecDeque<u8>,
}

impl StderrTail {
    pub(crate) fn clear(&mut self) {
        self.bytes.clear();
    }

    pub(crate) fn push(&mut self, chunk: &[u8]) {
        self.bytes.extend(chunk.iter().copied());
        let excess = self.bytes.len().saturating_sub(STDERR_LIMIT_BYTES);
        if excess > 0 {
            self.bytes.drain(..excess);
        }
    }

    pub(crate) fn text(&self) -> String {
        let bytes: Vec<u8> = self.bytes.iter().copied().collect();
        // Trimming from the front can split a UTF-8 sequence; one replacement
        // character is preferable to losing the whole tail.
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

/// Kills the child and waits for its exit. `Ok` is the only exit proof; a failed
/// wait is reported as `stop_unknown` so callers never claim `exited` without it
/// (P0 T005 / NFR-002).
pub(crate) fn kill_and_wait(child: &mut Child) -> Result<(), String> {
    let _ = child.kill();
    child
        .wait()
        .map(|_| ())
        .map_err(|error| format!("stop_unknown: {error}"))
}

#[cfg(windows)]
pub(crate) fn pipe_available(
    pipe: &impl std::os::windows::io::AsRawHandle,
) -> std::io::Result<u32> {
    use windows_sys::Win32::System::Pipes::PeekNamedPipe;

    let mut available: u32 = 0;
    // SAFETY: the pipe handle outlives the call and every out-pointer is valid.
    let peeked = unsafe {
        PeekNamedPipe(
            pipe.as_raw_handle(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            &mut available,
            std::ptr::null_mut(),
        )
    };
    if peeked == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(available)
}

/// Non-Windows has no cheap pipe peek yet. Report `Unsupported` explicitly so a
/// caller fails fast instead of treating the pipe as permanently empty (which
/// would busy-wait to a timeout). Windows-only callers are unaffected.
#[cfg(not(windows))]
pub(crate) fn pipe_available<T>(_pipe: &T) -> std::io::Result<u32> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "pipe peek is not implemented on this platform",
    ))
}

#[cfg(test)]
mod tests {
    use super::StderrTail;
    use super::STDERR_LIMIT_BYTES;
    use std::time::{Duration, Instant};

    #[test]
    fn keeps_only_the_most_recent_stderr_bytes() {
        let mut tail = StderrTail::default();
        tail.push(&vec![b'a'; STDERR_LIMIT_BYTES + 5]);
        tail.push(b"tail");

        let text = tail.text();
        assert_eq!(text.len(), STDERR_LIMIT_BYTES);
        assert!(text.ends_with("tail"));
    }

    #[cfg(windows)]
    #[test]
    fn kill_and_wait_reports_exit_proof_after_the_child_exits() {
        let mut child = std::process::Command::new("cmd")
            .args(["/C", "exit", "0"])
            .spawn()
            .unwrap();
        // Either the kill lands or the child already exited; both must end in a
        // proved exit (`Ok`), never an error-free silent success without a wait.
        assert!(super::kill_and_wait(&mut child).is_ok());
    }

    #[test]
    fn reap_within_gives_up_when_the_child_never_exits() {
        let started = Instant::now();
        let outcome = super::reap_within(Duration::from_millis(50), || Ok(None));
        assert_eq!(outcome, super::Reap::TimedOut);
        // The budget is the ceiling; a busy-wait would blow past it.
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn reap_within_stops_polling_when_the_wait_errors() {
        let started = Instant::now();
        let outcome = super::reap_within(Duration::from_secs(5), || {
            Err(std::io::Error::other("handle closed"))
        });
        assert_eq!(outcome, super::Reap::Unverifiable);
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[cfg(windows)]
    #[test]
    fn reap_within_proves_a_real_exit() {
        let mut child = std::process::Command::new("cmd")
            .args(["/C", "exit", "0"])
            .spawn()
            .unwrap();
        assert_eq!(
            super::reap_within(Duration::from_secs(2), || child.try_wait()),
            super::Reap::Exited
        );
    }
}
