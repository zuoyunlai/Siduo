//! Siduo governance gateway core — cross-host shared logic.
//!
//! This crate contains the pure governance logic shared between the desktop
//! host (Tauri/Windows) and the server host (siduo-serve/Linux). It has no
//! Tauri, no Win32 and no platform-specific dependencies.
//!
//! Modules:
//! - [`audit`]: JSONL decision event stream.
//! - [`config`]: governance config file (gray-release switches).
//! - [`intent`]: normalized tool-call intent from ACP requests.
//! - [`policy`]: the single evaluator (rules + built-in set, fail-closed).
//! - [`bridge`]: turns a decision into the approval answer / notice.

pub mod audit;
pub mod config;
pub mod intent;
pub mod policy;
pub mod bridge;

/// Logging sink trait — hosts inject their own implementation.
/// Desktop uses Tauri's logging; server uses its own stderr logger.
pub trait LogSink: Send + Sync + 'static {
    fn warn(&self, scope: &str, message: &str);
}

/// Global log sink, set by the host at startup.
static LOG_SINK: std::sync::OnceLock<Box<dyn LogSink>> = std::sync::OnceLock::new();

/// Set the global log sink. Must be called once at host startup.
pub fn set_log_sink(sink: Box<dyn LogSink>) {
    let _ = LOG_SINK.set(sink);
}

/// Emit a warning through the global log sink (if set).
pub fn log_warn(scope: &str, message: &str) {
    if let Some(sink) = LOG_SINK.get() {
        sink.warn(scope, message);
    }
}

/// FNV-1a 64-bit hash, hex-encoded. Used for intent hashing.
pub fn fnv_hex(value: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in value.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}
