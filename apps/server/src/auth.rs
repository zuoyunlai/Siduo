use crate::logging::LogSink;
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// 32 random bytes rendered as 64 hex characters (≥ 128 bits entropy).
pub fn generate_token() -> Result<String, String> {
    use rand::TryRngCore;
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng
        .try_fill_bytes(&mut bytes)
        .map_err(|error| format!("系统随机源不可用：{error}"))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub fn constant_time_eq(left: &str, right: &str) -> bool {
    let left = left.as_bytes();
    let right = right.as_bytes();
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in left.iter().zip(right.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

fn valid_client_token(token: &str) -> bool {
    token.len() == 64 && token.chars().all(|c| c.is_ascii_hexdigit())
}

/// Per-client metadata stored alongside the token.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientEntry {
    pub token: String,
    #[serde(default)]
    pub read_only: bool,
    /// When the token was issued (Unix millis).
    #[serde(default)]
    pub issued_at: u64,
}

/// Token table: one launch token (printed in the startup URL) and client
/// tokens issued by `POST /pair`. With a store path the client tokens are
/// persisted so a paired browser survives a server restart; the launch token
/// is always fresh per process.
pub struct Auth {
    launch_token: String,
    clients: Mutex<VecDeque<ClientEntry>>,
    max_clients: usize,
    store_path: Option<PathBuf>,
    /// C4: global default read-only flag for newly paired clients.
    /// Existing clients keep their own per-client `read_only` value.
    default_read_only: bool,
}

impl Auth {
    #[cfg(test)]
    pub fn new(launch_token: String, max_clients: usize) -> Self {
        Self {
            launch_token,
            clients: Mutex::new(VecDeque::new()),
            max_clients: max_clients.max(1),
            store_path: None,
            default_read_only: false,
        }
    }

    /// Restores previously paired client tokens from `store_path`. A missing,
    /// unreadable or malformed file starts with no clients instead of blocking
    /// startup; the file is rewritten after the next successful pairing.
    ///
    /// C4: `default_read_only` is the global default for newly paired clients.
    pub fn with_store(
        launch_token: String,
        max_clients: usize,
        store_path: PathBuf,
        default_read_only: bool,
    ) -> Self {
        let max_clients = max_clients.max(1);
        let mut clients: VecDeque<ClientEntry> = VecDeque::new();
        if let Ok(raw) = fs::read_to_string(&store_path) {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) {
                // New format: {"version": 2, "clients": [{"token": "...", "readOnly": true}]}
                if let Some(list) = value.get("clients").and_then(|c| c.as_array()) {
                    for entry in list {
                        let token = entry
                            .get("token")
                            .and_then(|t| t.as_str())
                            .unwrap_or("");
                        if !valid_client_token(token) {
                            continue;
                        }
                        let read_only = entry
                            .get("readOnly")
                            .and_then(|r| r.as_bool())
                            .unwrap_or(false);
                        let issued_at = entry
                            .get("issuedAt")
                            .and_then(|i| i.as_u64())
                            .unwrap_or(0);
                        if !clients.iter().any(|c| c.token == token) {
                            clients.push_back(ClientEntry {
                                token: token.to_string(),
                                read_only,
                                issued_at,
                            });
                        }
                    }
                }
                // Legacy format: {"version": 1, "tokens": ["..."]}
                else if let Some(list) = value.get("tokens").and_then(|tokens| tokens.as_array()) {
                    for entry in list {
                        let Some(token) = entry.as_str() else {
                            continue;
                        };
                        if valid_client_token(token) && !clients.iter().any(|c| c.token == token) {
                            clients.push_back(ClientEntry {
                                token: token.to_string(),
                                read_only: false,
                                issued_at: 0,
                            });
                        }
                    }
                }
            }
        }
        while clients.len() > max_clients {
            clients.pop_front();
        }
        Self {
            launch_token,
            clients: Mutex::new(clients),
            max_clients,
            store_path: Some(store_path),
            default_read_only,
        }
    }

    pub fn launch_matches(&self, candidate: &str) -> bool {
        constant_time_eq(&self.launch_token, candidate)
    }

    pub fn issue_client_token(&self, log: &LogSink) -> Result<String, String> {
        let token = generate_token()?;
        let mut guard = self
            .clients
            .lock()
            .map_err(|_| "客户端 token 表不可用".to_string())?;
        while guard.len() >= self.max_clients {
            guard.pop_front();
        }
        let entry = ClientEntry {
            token: token.clone(),
            read_only: self.default_read_only,
            issued_at: crate::events::now_millis(),
        };
        guard.push_back(entry);
        if let Some(path) = &self.store_path {
            if let Err(error) = persist_clients(path, &guard) {
                log.warn("auth", &format!("无法持久化客户端访问令牌：{error}"));
            }
        }
        log.add_secret(&token);
        Ok(token)
    }

    pub fn is_client_token(&self, candidate: &str) -> bool {
        match self.clients.lock() {
            Ok(guard) => guard
                .iter()
                .any(|entry| constant_time_eq(&entry.token, candidate)),
            Err(_) => false,
        }
    }

    /// C4: check if a specific client token is in read-only mode.
    #[allow(dead_code)] // TODO(C4-wiring): read-only enforcement not yet wired
    pub fn is_read_only(&self, candidate: &str) -> bool {
        match self.clients.lock() {
            Ok(guard) => guard
                .iter()
                .find(|entry| constant_time_eq(&entry.token, candidate))
                .map(|entry| entry.read_only)
                .unwrap_or(false),
            Err(_) => false,
        }
    }

    /// C4: set the per-client read-only flag. Returns false if the token is unknown.
    #[allow(dead_code)] // TODO(C4-wiring): read-only enforcement not yet wired
    pub fn set_read_only(&self, token: &str, read_only: bool, log: &LogSink) -> bool {
        let Ok(mut guard) = self.clients.lock() else {
            return false;
        };
        let found = guard
            .iter_mut()
            .find(|entry| constant_time_eq(&entry.token, token));
        let Some(entry) = found else {
            return false;
        };
        entry.read_only = read_only;
        if let Some(path) = &self.store_path {
            if let Err(error) = persist_clients(path, &guard) {
                log.warn("auth", &format!("无法持久化客户端只读设置：{error}"));
            }
        }
        true
    }
}

fn persist_clients(path: &Path, clients: &VecDeque<ClientEntry>) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let body = serde_json::json!({ "version": 2, "clients": clients });
    fs::write(path, serde_json::to_vec_pretty(&body).unwrap_or_default())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_is_64_hex_chars_and_tokens_are_accepted() {
        let dir =
            std::env::temp_dir().join(format!("siduo-serve-auth-test-{}", std::process::id()));
        let log = LogSink::new(&dir);
        let launch = generate_token().unwrap();
        assert_eq!(launch.len(), 64);
        assert!(launch.chars().all(|c| c.is_ascii_hexdigit()));
        let auth = Auth::new(launch.clone(), 4);
        assert!(auth.launch_matches(&launch));
        assert!(!auth.launch_matches("wrong"));
        let client = auth.issue_client_token(&log).unwrap();
        assert!(auth.is_client_token(&client));
        assert!(!auth.is_client_token(&launch));
        assert!(!auth.is_client_token("nope"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn constant_time_eq_is_length_sensitive() {
        assert!(constant_time_eq("abc", "abc"));
        assert!(!constant_time_eq("abc", "abd"));
        assert!(!constant_time_eq("abc", "ab"));
        assert!(!constant_time_eq("", "x"));
    }

    #[test]
    fn client_tokens_survive_a_restart_and_oldest_are_evicted() {
        let dir = std::env::temp_dir().join(format!(
            "siduo-serve-auth-store-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let log = LogSink::new(&dir);
        let path = dir.join("clients.json");
        let auth = Auth::with_store(generate_token().unwrap(), 2, path.clone(), false);
        let first = auth.issue_client_token(&log).unwrap();
        let second = auth.issue_client_token(&log).unwrap();
        // A fresh process keeps the paired clients.
        let restarted = Auth::with_store(generate_token().unwrap(), 2, path.clone(), false);
        assert!(restarted.is_client_token(&first));
        assert!(restarted.is_client_token(&second));
        assert!(!restarted.is_client_token("nope"));
        // Over capacity, the oldest is evicted and the newest still works.
        let third = restarted.issue_client_token(&log).unwrap();
        assert!(!restarted.is_client_token(&first));
        assert!(restarted.is_client_token(&second));
        assert!(restarted.is_client_token(&third));
        let again = Auth::with_store(generate_token().unwrap(), 2, path.clone(), false);
        assert!(!again.is_client_token(&first));
        assert!(again.is_client_token(&second));
        assert!(again.is_client_token(&third));
        // Malformed file falls back to an empty table.
        fs::write(&path, b"not json").unwrap();
        let broken = Auth::with_store(generate_token().unwrap(), 2, path.clone(), false);
        assert!(!broken.is_client_token(&third));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn per_client_read_only_flag_stored_and_restored() {
        let dir = std::env::temp_dir().join(format!(
            "siduo-serve-auth-ro-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let log = LogSink::new(&dir);
        let path = dir.join("clients.json");
        // New clients default to read-write (default_read_only=false).
        let auth = Auth::with_store(generate_token().unwrap(), 4, path.clone(), false);
        let token = auth.issue_client_token(&log).unwrap();
        assert!(!auth.is_read_only(&token));
        // Set read-only for this client.
        assert!(auth.set_read_only(&token, true, &log));
        assert!(auth.is_read_only(&token));
        // Restart: per-client flag survives.
        let restarted = Auth::with_store(generate_token().unwrap(), 4, path.clone(), false);
        assert!(restarted.is_read_only(&token));
        // New client is not read-only (default is false).
        let other = restarted.issue_client_token(&log).unwrap();
        assert!(!restarted.is_read_only(&other));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_read_only_applies_to_new_clients() {
        let dir = std::env::temp_dir().join(format!(
            "siduo-serve-auth-default-ro-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let log = LogSink::new(&dir);
        let path = dir.join("clients.json");
        let auth = Auth::with_store(generate_token().unwrap(), 4, path.clone(), true);
        // All new clients default to read-only.
        let token = auth.issue_client_token(&log).unwrap();
        assert!(auth.is_read_only(&token));
        let _ = fs::remove_dir_all(&dir);
    }
}
