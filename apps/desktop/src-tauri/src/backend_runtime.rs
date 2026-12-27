//! Per-backend runtime metadata for P0 (T001/T003/T004/T005/T009).
//!
//! One `BackendRuntime` entry exists per backend id. It tracks the public
//! reconnect generation, a monotonic incarnation (a new process/session
//! binding), liveness (only `exited` with proof), and a per-backend restart
//! gate so runtime commands on one backend never block another.

use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Mutex};

/// Process/session evidence, deliberately three-valued (NFR-002).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Liveness {
    Live,
    Unverifiable,
    Exited,
}

impl Liveness {
    pub fn name(self) -> &'static str {
        match self {
            Liveness::Live => "live",
            Liveness::Unverifiable => "unverifiable",
            Liveness::Exited => "exited",
        }
    }
}

/// Snapshot exposed to status/bootstrap views and tests.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeSnapshot {
    pub backend_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub generation: u64,
    pub incarnation: u64,
    pub liveness: Liveness,
}

/// One backend's runtime state (P0 T001/T002): metadata plus the loopback
/// `AcpBridge` it owns, so two runtimes keep independent ports and tickets.
pub struct BackendRuntime {
    kind: Option<String>,
    generation: u64,
    incarnation: u64,
    liveness: Liveness,
    proxy: Option<crate::acp_bridge::AcpBridge>,
}

impl Default for BackendRuntime {
    fn default() -> Self {
        Self {
            kind: None,
            generation: 0,
            incarnation: 0,
            // A backend that has not started yet has no exit proof.
            liveness: Liveness::Unverifiable,
            proxy: None,
        }
    }
}

/// Holds the per-backend restart gate until dropped.
pub struct RestartGuard {
    gate: Arc<AtomicBool>,
}

impl Drop for RestartGuard {
    fn drop(&mut self) {
        self.gate.store(false, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct RuntimePools {
    external: HashMap<String, crate::backend::StdioSupervisor>,
    ssh: HashMap<String, crate::remote_ssh::SshSupervisor>,
}

#[derive(Default)]
pub struct RuntimeRegistry {
    entries: Mutex<HashMap<String, BackendRuntime>>,
    gates: Mutex<HashMap<String, Arc<AtomicBool>>>,
    /// The active stdio supervisor (bundled has its own sidecar handle).
    /// Owned here so promotion/demotion and the death monitor go through one
    /// registry instead of locking a `BackendState` field.
    active_external: Mutex<Option<crate::backend::StdioSupervisor>>,
    /// The SSH child for the active remote workspace connection (T004).
    remote_ssh: Mutex<Option<crate::remote_ssh::SshSupervisor>>,
    /// Bundled sidecar's readiness port, child handle and Job Object handle.
    sidecar_port: Arc<AtomicU16>,
    sidecar_child: Mutex<Option<std::process::Child>>,
    sidecar_job: Mutex<Option<usize>>,
    /// Supervisors for pooled (currently non-active) stdio and SSH runtimes.
    /// The registry is the single owner of these maps; callers go through the
    /// methods below instead of locking fields on `BackendState`.
    pools: Mutex<RuntimePools>,
}

impl RuntimeRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    fn with_entry<R>(&self, backend_id: &str, f: impl FnOnce(&mut BackendRuntime) -> R) -> R {
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let entry = entries.entry(backend_id.to_string()).or_default();
        f(entry)
    }

    pub fn ensure(&self, backend_id: &str) {
        self.with_entry(backend_id, |_| {});
    }

    pub fn set_kind(&self, backend_id: &str, kind: &str) {
        self.with_entry(backend_id, |entry| {
            entry.kind = Some(kind.to_string());
        });
    }

    pub fn generation(&self, backend_id: &str) -> u64 {
        self.with_entry(backend_id, |entry| entry.generation)
    }

    /// Bumps and returns the public reconnect generation for one backend.
    pub fn bump_generation(&self, backend_id: &str) -> u64 {
        self.with_entry(backend_id, |entry| {
            entry.generation = entry.generation.wrapping_add(1);
            entry.generation
        })
    }

    #[cfg(test)]
    pub fn set_generation(&self, backend_id: &str, value: u64) {
        self.with_entry(backend_id, |entry| entry.generation = value);
    }

    pub fn incarnation(&self, backend_id: &str) -> u64 {
        self.with_entry(backend_id, |entry| entry.incarnation)
    }

    /// Starts a new runtime instance: bumps the incarnation and marks liveness
    /// unverifiable until the start reports a live process or an exit proof.
    pub fn begin_incarnation(&self, backend_id: &str) -> u64 {
        self.with_entry(backend_id, |entry| {
            entry.incarnation = entry.incarnation.wrapping_add(1);
            entry.liveness = Liveness::Unverifiable;
            entry.incarnation
        })
    }

    pub fn set_liveness(&self, backend_id: &str, liveness: Liveness) {
        self.with_entry(backend_id, |entry| entry.liveness = liveness);
    }

    pub fn liveness(&self, backend_id: &str) -> Liveness {
        self.with_entry(backend_id, |entry| entry.liveness)
    }

    /// The loopback bridge owned by this backend runtime, if one is up.
    pub fn proxy_target(&self, backend_id: &str) -> Option<(u16, String)> {
        self.with_entry(backend_id, |entry| {
            entry
                .proxy
                .as_ref()
                .map(|bridge| (bridge.port, bridge.ticket.clone()))
        })
    }

    pub fn proxy_port(&self, backend_id: &str) -> Option<u16> {
        self.with_entry(backend_id, |entry| {
            entry.proxy.as_ref().map(|bridge| bridge.port)
        })
    }

    pub fn set_proxy(&self, backend_id: &str, bridge: Option<crate::acp_bridge::AcpBridge>) {
        self.with_entry(backend_id, |entry| entry.proxy = bridge);
    }

    /// Takes the bridge out of this backend runtime; dropping it closes the
    /// listener and every tunnel that pointed at that upstream.
    pub fn take_proxy(&self, backend_id: &str) -> Option<crate::acp_bridge::AcpBridge> {
        self.with_entry(backend_id, |entry| entry.proxy.take())
    }

    /// Drops every runtime's bridge (used on application exit so each loopback
    /// listener and live tunnel is closed even for pooled runtimes).
    pub fn drop_all_proxies(&self) {
        let proxies: Vec<crate::acp_bridge::AcpBridge> = {
            let mut entries = self
                .entries
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            entries
                .values_mut()
                .filter_map(|entry| entry.proxy.take())
                .collect()
        };
        drop(proxies);
    }

    pub fn snapshot(&self, backend_id: &str) -> RuntimeSnapshot {
        self.with_entry(backend_id, |entry| RuntimeSnapshot {
            backend_id: backend_id.to_string(),
            kind: entry.kind.clone(),
            generation: entry.generation,
            incarnation: entry.incarnation,
            liveness: entry.liveness,
        })
    }

    fn gate(&self, backend_id: &str) -> Arc<AtomicBool> {
        self.gates
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .entry(backend_id.to_string())
            .or_insert_with(|| Arc::new(AtomicBool::new(false)))
            .clone()
    }

    /// Claims the one runtime command slot for `backend_id`. Other backends keep
    /// their own slots.
    pub fn try_enter(&self, backend_id: &str) -> Option<RestartGuard> {
        let gate = self.gate(backend_id);
        gate.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| RestartGuard { gate })
    }

    #[cfg(test)]
    pub fn is_gate_held(&self, backend_id: &str) -> bool {
        self.gate(backend_id).load(Ordering::SeqCst)
    }

    fn pools(&self) -> std::sync::MutexGuard<'_, RuntimePools> {
        self.pools
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn remote_ssh_slot(
        &self,
    ) -> std::sync::MutexGuard<'_, Option<crate::remote_ssh::SshSupervisor>> {
        self.remote_ssh
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn sidecar_port_arc(&self) -> Arc<AtomicU16> {
        Arc::clone(&self.sidecar_port)
    }

    pub fn sidecar_port_load(&self) -> u16 {
        self.sidecar_port.load(Ordering::SeqCst)
    }

    pub fn sidecar_port_store(&self, port: u16) {
        self.sidecar_port.store(port, Ordering::SeqCst);
    }

    pub fn replace_sidecar_job(&self, job: Option<usize>) -> Result<Option<usize>, String> {
        let mut guard = self
            .sidecar_job
            .lock()
            .map_err(|_| "后端进程状态不可用".to_string())?;
        Ok(std::mem::replace(&mut *guard, job))
    }

    pub fn take_sidecar_job(&self) -> Option<usize> {
        self.sidecar_job
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
    }

    pub fn set_sidecar_child(&self, child: Option<std::process::Child>) -> Result<(), String> {
        let mut guard = self
            .sidecar_child
            .lock()
            .map_err(|_| "后端进程状态不可用".to_string())?;
        *guard = child;
        Ok(())
    }

    pub fn take_sidecar_child(&self) -> Option<std::process::Child> {
        self.sidecar_child
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
    }

    /// Polls the bundled sidecar child; when it has exited, clears the child
    /// slot and the advertised port so the ticket proxy cannot forward to a
    /// port another process may reuse. Returns true only when this call observed
    /// that exit.
    pub fn poll_exited_sidecar(&self) -> bool {
        let Ok(mut guard) = self.sidecar_child.lock() else {
            // Poisoned lock: skip this poll, same policy as the other monitors.
            return false;
        };
        if let Some(child) = guard.as_mut() {
            if child.try_wait().ok().flatten().is_some() {
                self.sidecar_port.store(0, Ordering::SeqCst);
                *guard = None;
                return true;
            }
        }
        false
    }

    pub fn has_sidecar_child(&self) -> bool {
        self.sidecar_child
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_some()
    }

    pub fn set_remote_ssh(&self, child: Option<crate::remote_ssh::SshSupervisor>) {
        *self.remote_ssh_slot() = child;
    }

    pub fn take_remote_ssh(&self) -> Option<crate::remote_ssh::SshSupervisor> {
        self.remote_ssh_slot().take()
    }

    /// Removes and returns the remote SSH supervisor when it is missing or its
    /// child is no longer running. A live child stays in the slot and yields None.
    pub fn take_dead_remote_ssh(&self) -> Option<crate::remote_ssh::SshSupervisor> {
        let mut slot = self.remote_ssh_slot();
        let alive = slot
            .as_mut()
            .is_some_and(|supervisor| supervisor.is_running());
        if alive {
            None
        } else {
            slot.take()
        }
    }

    #[cfg(test)]
    pub fn has_remote_ssh(&self) -> bool {
        self.remote_ssh_slot().is_some()
    }

    fn active_external_slot(
        &self,
    ) -> std::sync::MutexGuard<'_, Option<crate::backend::StdioSupervisor>> {
        self.active_external
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn set_active_external(&self, supervisor: Option<crate::backend::StdioSupervisor>) {
        *self.active_external_slot() = supervisor;
    }

    pub fn take_active_external(&self) -> Option<crate::backend::StdioSupervisor> {
        self.active_external_slot().take()
    }

    #[cfg(test)]
    pub fn has_active_external(&self) -> bool {
        self.active_external_slot().is_some()
    }

    /// Removes the active stdio supervisor when its child has exited. Returns
    /// true exactly when this call observed and cleared a dead supervisor.
    pub fn take_exited_active_external(&self) -> bool {
        let mut slot = self.active_external_slot();
        let dead = slot
            .as_mut()
            .is_some_and(|supervisor| !supervisor.is_running());
        if dead {
            *slot = None;
        }
        dead
    }

    #[cfg(test)]
    pub fn active_external_running(&self) -> bool {
        let mut slot = self.active_external_slot();
        slot.as_mut()
            .is_some_and(|supervisor| supervisor.is_running())
    }

    #[cfg(test)]
    pub fn active_external_pid(&self) -> Option<u32> {
        let mut slot = self.active_external_slot();
        slot.as_mut().and_then(|supervisor| supervisor.pid())
    }

    pub fn insert_pooled_external(
        &self,
        backend_id: String,
        supervisor: crate::backend::StdioSupervisor,
    ) {
        self.pools().external.insert(backend_id, supervisor);
    }

    pub fn insert_pooled_ssh(&self, backend_id: String, child: crate::remote_ssh::SshSupervisor) {
        self.pools().ssh.insert(backend_id, child);
    }

    pub fn has_pooled_external(&self, backend_id: &str) -> bool {
        self.pools().external.contains_key(backend_id)
    }

    pub fn has_pooled_ssh(&self, backend_id: &str) -> bool {
        self.pools().ssh.contains_key(backend_id)
    }

    pub fn take_pooled_external(
        &self,
        backend_id: &str,
    ) -> Option<crate::backend::StdioSupervisor> {
        self.pools().external.remove(backend_id)
    }

    pub fn take_pooled_ssh(&self, backend_id: &str) -> Option<crate::remote_ssh::SshSupervisor> {
        self.pools().ssh.remove(backend_id)
    }

    /// Every id currently held in either pool, sorted for deterministic
    /// shutdown order.
    pub fn pooled_runtime_ids(&self) -> Vec<String> {
        let pools = self.pools();
        let mut ids: Vec<String> = pools
            .external
            .keys()
            .chain(pools.ssh.keys())
            .cloned()
            .collect();
        ids.sort();
        ids.dedup();
        ids
    }

    pub fn drain_pooled_external(&self) -> Vec<crate::backend::StdioSupervisor> {
        self.pools()
            .external
            .drain()
            .map(|(_, supervisor)| supervisor)
            .collect()
    }

    pub fn drain_pooled_ssh(&self) -> Vec<crate::remote_ssh::SshSupervisor> {
        self.pools().ssh.drain().map(|(_, child)| child).collect()
    }

    /// Removes and returns every pooled runtime whose supervisor reports that
    /// its child is no longer running. Used by the extra-runtime monitor; the
    /// caller drops the returned ids' bridges and publishes runtime events.
    pub fn take_exited_pooled(&self) -> Vec<String> {
        let mut pools = self.pools();
        let mut exited: Vec<String> = pools
            .external
            .iter_mut()
            .filter_map(|(id, supervisor)| (!supervisor.is_running()).then(|| id.clone()))
            .collect();
        exited.extend(
            pools
                .ssh
                .iter_mut()
                .filter_map(|(id, child)| (!child.is_running()).then(|| id.clone())),
        );
        for id in &exited {
            pools.external.remove(id);
            pools.ssh.remove(id);
        }
        exited
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generations_and_incarnations_are_per_backend() {
        let registry = RuntimeRegistry::new();
        assert_eq!(registry.generation("a"), 0);
        assert_eq!(registry.bump_generation("a"), 1);
        assert_eq!(registry.bump_generation("a"), 2);
        assert_eq!(registry.generation("b"), 0);
        assert_eq!(registry.generation("a"), 2);

        assert_eq!(registry.begin_incarnation("a"), 1);
        assert_eq!(registry.incarnation("a"), 1);
        assert_eq!(registry.incarnation("b"), 0);
        assert_eq!(registry.begin_incarnation("a"), 2);
    }

    #[test]
    fn liveness_is_three_valued_and_never_inferred_from_silence() {
        let registry = RuntimeRegistry::new();
        assert_eq!(registry.liveness("a"), Liveness::Unverifiable);
        registry.set_liveness("a", Liveness::Live);
        assert_eq!(registry.liveness("a"), Liveness::Live);
        assert_eq!(registry.begin_incarnation("a"), 1);
        assert_eq!(registry.liveness("a"), Liveness::Unverifiable);
        registry.set_liveness("a", Liveness::Exited);
        assert_eq!(registry.snapshot("a").liveness, Liveness::Exited);
        assert_eq!(Liveness::Live.name(), "live");
    }

    #[test]
    fn restart_gate_is_per_backend_and_released_on_drop() {
        let registry = RuntimeRegistry::new();
        let guard_a = registry.try_enter("a").expect("first claim on a");
        assert!(registry.try_enter("a").is_none());
        assert!(registry.is_gate_held("a"));
        // Another backend is not blocked by A's in-flight command.
        let guard_b = registry.try_enter("b").expect("b is independent");
        assert!(registry.is_gate_held("b"));
        drop(guard_a);
        assert!(!registry.is_gate_held("a"));
        assert!(registry.try_enter("a").is_some());
        drop(guard_b);
    }
}
