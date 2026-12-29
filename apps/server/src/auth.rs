use crate::logging::LogSink;
use std::collections::HashSet;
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

/// In-memory token table: one launch token (printed in the startup URL) and
/// client tokens issued by `POST /pair`.
pub struct Auth {
    launch_token: String,
    client_tokens: Mutex<HashSet<String>>,
    max_clients: usize,
}

impl Auth {
    pub fn new(launch_token: String, max_clients: usize) -> Self {
        Self {
            launch_token,
            client_tokens: Mutex::new(HashSet::new()),
            max_clients: max_clients.max(1),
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
        if guard.len() >= self.max_clients {
            return Err("客户端 token 数量已达上限".to_string());
        }
        guard.insert(token.clone());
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
}
