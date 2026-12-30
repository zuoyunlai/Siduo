//! OS-thread monitors for the three process-owned runtime shapes.
//!
//! Kept separate from `main.rs` so process ownership stays next to the runtime
//! state it observes (`BackendState` / `RuntimeRegistry`) instead of in the
//! command-registration entrypoint. Each monitor polls its own supervisor map
//! and turns an observed child exit into the matching status/liveness update.

use crate::goose::{BackendRunStatus, BackendState};
use tauri::{Emitter, Manager};

/// FR-015's crash floor for an externally started stdio backend: a child that
/// exits on its own turns the status into `error` instead of leaving the UI
/// dialing a dead bridge.
///
/// The `Ready` gate keeps a switch from being mistaken for a crash — a switch
/// sets `Starting` before it stops the old child. The generation bump drops a
/// reconnect that started against the backend that just died (TECH.md:107), so it
/// cannot be applied to a dead upstream; it deliberately leaves `apply_epoch`
/// alone, so it never supersedes an in-flight start. A WebSocket upstream's
/// disconnect status stays with EB T011/T035.
pub(crate) fn spawn_external_backend_monitor(app: &tauri::App) {
    let handle = app.handle().clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(1));
        let state = handle.state::<BackendState>();
        // Hold the runtime apply lock across observation + cleanup so a switch
        // cannot change the active backend between the check and the status write.
        let _guard = crate::bootstrap::lock_runtime();
        // The remote workspace session's ssh child is watched by the same 1 s
        // tick: converge a dead child and push `remote://changed` so the UI
        // leaves "connected" without waiting for a status read or remount.
        let remote_was_connected =
            crate::bootstrap::remote_status_view(&state).state == "connected";
        crate::bootstrap::reconcile_remote_liveness(&state);
        if remote_was_connected && crate::bootstrap::remote_status_view(&state).state != "connected"
        {
            crate::bootstrap::emit_remote_changed(&handle, &state);
        }
        // Bridge-reported failures (WebSocket handshake rejection / upstream
        // close) become the same visible error + diagnostics as a dead child.
        for (id, reason) in state.runtimes.take_upstream_errors() {
            if state.active_backend().id() != id || state.run_status() != BackendRunStatus::Ready {
                continue;
            }
            drop(state.runtimes.take_proxy(&id));
            crate::log_error!("backend", "upstream reported failure for backend {id}");
            state.set_status(BackendRunStatus::error(reason));
            state.mark_active_liveness(crate::backend_runtime::Liveness::Exited);
            state.bump_generation(&id);
            crate::bootstrap::emit_backend_changed(&handle, &state);
        }
        if state.run_status() != BackendRunStatus::Ready {
            continue;
        }
        let kind = state.active_backend().kind();
        if kind == "stdio" {
            // Drop the supervisor when its child is gone; dropping reaps the child
            // and closes its job object before the status is published.
            if !state.runtimes.take_exited_active_external() {
                continue;
            }
            let active_id = state.active_backend().id().to_string();
            // Detach the bridge too: a live loopback listener pointing at a dead
            // child would keep accepting reconnects against an empty upstream.
            drop(state.runtimes.take_proxy(&active_id));
            crate::log_error!("backend", "external backend exited on its own");
            state.set_status(BackendRunStatus::error("外部后端已退出"));
            state.mark_active_liveness(crate::backend_runtime::Liveness::Exited);
            state.bump_generation(&active_id);
            crate::bootstrap::emit_backend_changed(&handle, &state);
            continue;
        }
        if kind == "ssh" {
            let Some(mut supervisor) = state.runtimes.take_dead_remote_ssh() else {
                continue;
            };
            // The child's own stderr carries the reason (missing remote command,
            // auth failure, host key); classify and sanitize it before showing.
            let stderr = supervisor.drain_exit_stderr();
            let detail = crate::remote_ssh::sanitize_stderr(&stderr);
            let reason = if detail.trim().is_empty() {
                "SSH 后端已退出".to_string()
            } else {
                format!("SSH 后端已退出：{}", detail.trim())
            };
            let active_id = state.active_backend().id().to_string();
            drop(state.runtimes.take_proxy(&active_id));
            drop(supervisor);
            crate::log_error!("backend", "ssh backend exited on its own");
            state.set_status(BackendRunStatus::error(reason));
            state.mark_active_liveness(crate::backend_runtime::Liveness::Exited);
            state.bump_generation(&active_id);
            crate::bootstrap::emit_backend_changed(&handle, &state);
        }
    });
}

/// Watches pooled stdio/SSH runtimes the same way the active backend is
/// watched: only actual child exit marks `exited` and tears the bridge down.
pub(crate) fn spawn_extra_runtime_monitor(app: &tauri::App) {
    let handle = app.handle().clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(1));
        let state = handle.state::<BackendState>();
        let _guard = crate::bootstrap::lock_runtime();
        let exited = state.runtimes.take_exited_pooled();
        for id in exited {
            drop(state.runtimes.take_proxy(&id));
            state
                .runtimes
                .set_liveness(&id, crate::backend_runtime::Liveness::Exited);
            state.bump_generation(&id);
            let snapshot = state.runtime_snapshot(&id);
            let _ = handle.emit(
                "backend://runtime",
                serde_json::json!({
                    "backendId": id,
                    "generation": snapshot.generation,
                    "incarnation": snapshot.incarnation,
                    "liveness": snapshot.liveness.name(),
                }),
            );
        }
    });
}

/// Stops advertising a bundled sidecar that died on its own: the port goes back
/// to 0 so the ticket proxy never forwards the secret to a port that another
/// process may reuse.
///
/// Created for every plan, not only the bundled one: an app that starts external
/// and later switches to the built-in backend (EB T009) stores its first sidecar
/// long after startup. For an external backend `child` stays empty, so the thread
/// is a no-op until such a switch.
pub(crate) fn spawn_sidecar_monitor(app: &tauri::App) {
    let monitor = app.handle().clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(1));
        let state = monitor.state::<BackendState>();
        // A dead sidecar clears the child slot and the advertised port in one
        // registry call, so the ticket proxy can never forward the secret to a
        // port another process may reuse. A poisoned child lock is a skip (same
        // policy as the other monitors), not a permanent monitor exit.
        state.runtimes.poll_exited_sidecar();
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn external_monitor_converges_and_emits_remote_session_liveness() {
        let source = include_str!("runtime_monitor.rs").replace("\r\n", "\n");
        let production = &source[..source.find("#[cfg(test)]").unwrap()];
        let start = production
            .find("pub(crate) fn spawn_external_backend_monitor(")
            .expect("missing external backend monitor");
        let body = &production[start..];
        let poll = body
            .find("reconcile_remote_liveness(")
            .expect("monitor no longer polls the remote session child");
        let emit = body
            .find("emit_remote_changed(")
            .expect("monitor never emits the remote session death");
        assert!(
            poll < emit,
            "the remote death must be converged before it is emitted"
        );
    }
}
