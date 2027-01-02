//! Tool-call governance gateway (ADR 0011 / ADR 0012).
//!
//! Host-side, in-process modules only: no new process, service or listening
//! socket. The gateway decides, the bridge executes the decision (writes the
//! approval answer) — the evaluator never touches a pipe.
//!
//! Cross-host shared logic (audit, config, intent, policy, bridge) lives in
//! `siduo_governance_core` and is re-exported here. Desktop-only modules
//! (hooks with Tauri events, proc with Win32, report/selfcheck commands) stay
//! in this crate.

// Re-export cross-host shared modules from governance-core.
pub(crate) use siduo_governance_core::audit;
pub(crate) use siduo_governance_core::bridge;
pub(crate) use siduo_governance_core::config;
pub(crate) use siduo_governance_core::intent;
pub(crate) use siduo_governance_core::policy;

// Desktop-only modules remain in this crate.
pub(crate) mod hooks;
pub(crate) mod proc;
pub(crate) mod report;
pub(crate) mod selfcheck;
