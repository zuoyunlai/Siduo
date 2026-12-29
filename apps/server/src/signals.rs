use std::sync::atomic::{AtomicBool, Ordering};

static STOP: AtomicBool = AtomicBool::new(false);

pub fn stop_requested() -> bool {
    STOP.load(Ordering::SeqCst)
}

/// Installs SIGINT/SIGTERM handlers (Unix) that only flip an atomic flag; the
/// accept loop polls it and performs an orderly shutdown. SIGPIPE is ignored so
/// writing to a client that already went away returns an error instead of
/// killing the server.
#[cfg(unix)]
pub fn install() {
    extern "C" fn handler(_signal: libc::c_int) {
        STOP.store(true, Ordering::SeqCst);
    }
    unsafe {
        let handler_fn: extern "C" fn(libc::c_int) = handler;
        let handler_ptr = handler_fn as usize as libc::sighandler_t;
        libc::signal(libc::SIGINT, handler_ptr);
        libc::signal(libc::SIGTERM, handler_ptr);
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
    }
}

#[cfg(not(unix))]
pub fn install() {}
