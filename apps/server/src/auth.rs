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

/// Token table: one launch token (printed in the startup URL) and client
/// tokens issued by `POST /pair`. With a store path the client tokens are
/// persisted so a paired browser survives a server restart; the launch token
/// is always fresh per process.
pub struct Auth {
    launch_token: String,
    client_tokens: Mutex<VecDeque<String>>,
    max_clients: usize,
    store_path: Option<PathBuf>,
}

impl Auth {
    #[cfg(test)]
    pub fn new(launch_token: String, max_clients: usize) -> Self {
        Self {
            launch_token,
            client_tokens: Mutex::new(VecDeque::new()),
            max_clients: max_clients.max(1),
            store_path: None,
        }
    }

    /// Restores previously paired client tokens from `store_path`. A missing,
    /// unreadable or malformed file starts with no clients instead of blocking
    /// startup; the file is rewritten after the next successful pairing.
    pub fn with_store(launch_token: String, max_clients: usize, store_path: PathBuf) -> Self {
        let max_clients = max_clients.max(1);
        let mut tokens: VecDeque<String> = VecDeque::new();
        if let Ok(raw) = fs::read_to_string(&store_path) {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(list) = value.get("tokens").and_then(|tokens| tokens.as_array()) {
                    for entry in list {
                        let Some(token) = entry.as_str() else {
                            continue;
                        };
                        if valid_client_token(token) && !tokens.iter().any(|seen| seen == token) {
                            tokens.push_back(token.to_string());
                        }
                    }
                }
            }
        }
        while tokens.len() > max_clients {
            tokens.pop_front();
        }
        Self {
            launch_token,
            client_tokens: Mutex::new(tokens),
            max_clients,
            store_path: Some(store_path),
        }
    }

    pub fn launch_matches(&self, candidate: &str) -> bool {
        constant_time_eq(&self.launch_token, candidate)
    }

    pub fn issue_client_token(&self, log: &LogSink) -> Result<String, String> {
        let token = generate_token()?;
        let mut guard = self
            .client_tokens
            .lock()
            .map_err(|_| "客户端 token 表不可用".to_string())?;
        while guard.len() >= self.max_clients {
            guard.pop_front();
        }
        guard.push_back(token.clone());
        if let Some(path) = &self.store_path {
            if let Err(error) = persist_tokens(path, &guard) {
                log.warn("auth", &format!("无法持久化客户端访问令牌：{error}"));
            }
        }
        log.add_secret(&token);
        Ok(token)
    }

    pub fn is_client_token(&self, candidate: &str) -> bool {
        match self.client_tokens.lock() {
            Ok(guard) => guard
                .iter()
                .any(|stored| constant_time_eq(stored, candidate)),
            Err(_) => false,
        }
    }
}

fn persist_tokens(path: &Path, tokens: &VecDeque<String>) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let body = serde_json::json!({ "version": 1, "tokens": tokens });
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
        let auth = Auth::with_store(generate_token().unwrap(), 2, path.clone());
        let first = auth.issue_client_token(&log).unwrap();
        let second = auth.issue_client_token(&log).unwrap();
        // A fresh process keeps the paired clients.
        let restarted = Auth::with_store(generate_token().unwrap(), 2, path.clone());
        assert!(restarted.is_client_token(&first));
        assert!(restarted.is_client_token(&second));
        assert!(!restarted.is_client_token("nope"));
        // Over capacity, the oldest is evicted and the newest still works.
        let third = restarted.issue_client_token(&log).unwrap();
        assert!(!restarted.is_client_token(&first));
        assert!(restarted.is_client_token(&second));
        assert!(restarted.is_client_token(&third));
        let again = Auth::with_store(generate_token().unwrap(), 2, path.clone());
        assert!(!again.is_client_token(&first));
        assert!(again.is_client_token(&second));
        assert!(again.is_client_token(&third));
        // Malformed file falls back to an empty table.
        fs::write(&path, b"not json").unwrap();
        let broken = Auth::with_store(generate_token().unwrap(), 2, path.clone());
        assert!(!broken.is_client_token(&third));
        let _ = fs::remove_dir_all(&dir);
    }
}
