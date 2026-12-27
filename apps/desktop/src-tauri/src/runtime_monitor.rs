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
        if state.active_backend().kind() != "stdio" || state.run_status() != BackendRunStatus::Ready
        {
            continue;
        }
        let mut guard = match state.external.lock() {
            Ok(guard) => guard,
            Err(_) => continue,
        };
        if !guard
            .as_mut()
            .is_some_and(|supervisor| !supervisor.is_running())
        {
            continue;
        }
        // Dropping the supervisor reaps the child and closes its job object.
        *guard = None;
        drop(guard);
        crate::log_error!("backend", "external backend exited on its own");
        state.set_status(BackendRunStatus::error("外部后端已退出"));
        state.mark_active_liveness(crate::backend_runtime::Liveness::Exited);
        let active_id = state.active_backend().id().to_string();
        state.bump_generation(&active_id);
        crate::bootstrap::emit_backend_changed(&handle, &state);
    });
}

/// Watches pooled stdio/SSH runtimes the same way the active backend is
/// watched: only actual child exit marks `exited` and tears the bridge down.
pub(crate) fn spawn_extra_runtime_monitor(app: &tauri::App) {
    let handle = app.handle().clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(1));
        let state = handle.state::<BackendState>();
        let mut exited: Vec<String> = Vec::new();
        if let Ok(mut guard) = state.extra_external.lock() {
            let dead: Vec<String> = guard
                .iter_mut()
                .filter_map(|(id, supervisor)| {
                    if supervisor.is_running() {
                        None
                    } else {
                        Some(id.clone())
                    }
                })
                .collect();
            for id in dead {
                guard.remove(&id);
                exited.push(id);
            }
        }
        if let Ok(mut guard) = state.extra_ssh.lock() {
            let dead: Vec<String> = guard
                .iter_mut()
                .filter_map(|(id, child)| {
                    if child.is_running() {
                        None
                    } else {
                        Some(id.clone())
                    }
                })
                .collect();
            for id in dead {
                guard.remove(&id);
                exited.push(id);
            }
        }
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
        let mut guard = match state.child.lock() {
            Ok(guard) => guard,
            // A poisoned lock means some other thread panicked while holding
            // it. Returning here would end the monitor for the rest of the
            // session: a sidecar that dies would no longer be noticed, the
            // stale port would stay in `state.port`, and the ticket proxy
            // would keep forwarding the UI's secret to a port another process
            // may have taken over. The other two monitors treat the same
            // error as a skip, so this one does too.
            Err(_) => continue,
        };
        if let Some(child) = guard.as_mut() {
            if child.try_wait().ok().flatten().is_some() {
                state.port.store(0, std::sync::atomic::Ordering::SeqCst);
                *guard = None;
            }
        }
    });
}
