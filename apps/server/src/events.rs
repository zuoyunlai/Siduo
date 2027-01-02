//! C3: Shared event broadcast channel for the server host.
//!
//! Reuses the existing `/acp` WebSocket connection to push governance events
//! (decisions, snapshots, rollbacks) to connected clients. No separate
//! `/events` endpoint — events are sent as JSON-RPC notifications on the
//! same connection.
//!
//! TODO(C3-wiring): module is declared but not yet wired to the ACP bridge;
//! allow dead_code until the call sites land.

#![allow(dead_code)]

use serde::Serialize;
use std::sync::{Arc, Mutex};

/// A governance event that can be pushed to connected clients.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum GovernanceEvent {
    /// A permission decision was made (allow/prompt/forbidden).
    Decision {
        rule_id: String,
        outcome: String,
        intent_hash: String,
        ts: u64,
    },
    /// A checkpoint was created.
    Snapshot {
        checkpoint_id: String,
        workspace: String,
        ts: u64,
    },
    /// A rollback was performed.
    Rollback {
        checkpoint_id: String,
        restored_files: u32,
        ts: u64,
    },
    /// A redaction pattern hit was recorded.
    Redaction { pattern: String, ts: u64 },
}

/// A broadcast hub that holds weak references to all connected WebSocket writers.
/// When an event occurs, it is JSON-encoded and sent as a JSON-RPC notification
/// (`method: "governance/event"`) on each connection.
pub struct EventHub {
    /// List of (id, writer) pairs. Writers are Arc<Mutex<TcpStream>>; we use
    /// a simple Vec since connection count is small (≤128 clients).
    connections: Mutex<Vec<(u64, Arc<std::sync::Mutex<std::net::TcpStream>>)>>,
    next_id: Mutex<u64>,
}

impl EventHub {
    pub fn new() -> Self {
        Self {
            connections: Mutex::new(Vec::new()),
            next_id: Mutex::new(0),
        }
    }

    /// Register a new connection. Returns the connection ID.
    pub fn register(&self, writer: Arc<std::sync::Mutex<std::net::TcpStream>>) -> u64 {
        let id = {
            let mut next = self.next_id.lock().unwrap();
            *next += 1;
            *next
        };
        if let Ok(mut conns) = self.connections.lock() {
            conns.push((id, writer));
        }
        id
    }

    /// Remove a connection by ID (on disconnect).
    pub fn unregister(&self, id: u64) {
        if let Ok(mut conns) = self.connections.lock() {
            conns.retain(|(conn_id, _)| *conn_id != id);
        }
    }

    /// Broadcast an event to all connected clients.
    /// Sends `{"jsonrpc":"2.0","method":"governance/event","params":{...}}`.
    pub fn broadcast(&self, event: &GovernanceEvent) {
        let notification = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "governance/event",
            "params": event,
        })
        .to_string();

        if let Ok(conns) = self.connections.lock() {
            for (_, writer) in conns.iter() {
                if let Ok(mut stream) = writer.lock() {
                    // Best-effort: if a write fails, the connection is stale.
                    let _ = stream.write_all(format!("{notification}\n").as_bytes());
                }
            }
        }
    }
}

use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

/// Global event hub — initialized once at startup.
static EVENT_HUB: std::sync::OnceLock<Arc<EventHub>> = std::sync::OnceLock::new();

pub fn init_event_hub() {
    let _ = EVENT_HUB.set(Arc::new(EventHub::new()));
}

pub fn event_hub() -> Option<&'static Arc<EventHub>> {
    EVENT_HUB.get()
}

/// Current Unix timestamp in milliseconds.
pub fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
