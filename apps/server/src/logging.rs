use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

/// Small append-only log sink for the server process. Every line is scrubbed of
/// registered secrets (tokens, API keys from the environment) before it reaches
/// stderr or the log file.
pub struct LogSink {
    file: Mutex<Option<File>>,
    secrets: Mutex<Vec<String>>,
}

impl LogSink {
    pub fn new(data_dir: &Path) -> Self {
        let dir = data_dir.join("logs");
        let file = fs::create_dir_all(&dir).ok().and_then(|_| {
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join("siduo-serve.log"))
                .ok()
        });
        Self {
            file: Mutex::new(file),
            secrets: Mutex::new(Vec::new()),
        }
    }

    pub fn add_secret(&self, secret: &str) {
        let trimmed = secret.trim();
        if trimmed.len() < 6 {
            return;
        }
        if let Ok(mut secrets) = self.secrets.lock() {
            if !secrets.iter().any(|existing| existing == trimmed) {
                secrets.push(trimmed.to_string());
            }
        }
    }

    /// Registers every environment value whose variable name looks sensitive, so
    /// backend stderr that echoes a key cannot leak into the log file.
    pub fn scrub_env_secrets(&self) {
        for (name, value) in std::env::vars() {
            let upper = name.to_ascii_uppercase();
            let sensitive = upper.contains("KEY")
                || upper.contains("TOKEN")
                || upper.contains("SECRET")
                || upper.contains("PASSWORD");
            if sensitive && value.len() >= 8 {
                self.add_secret(&value);
            }
        }
    }

    pub fn redact(&self, text: &str) -> String {
        let mut output = text.to_string();
        if let Ok(secrets) = self.secrets.lock() {
            for secret in secrets.iter() {
                if !secret.is_empty() {
                    output = output.replace(secret.as_str(), "***");
                }
            }
        }
        crate::redaction::redact_text(&output)
    }

    pub fn line(&self, level: &str, scope: &str, message: &str) {
        let text = self.redact(&format!("[{level}] [{scope}] {message}"));
        eprintln!("{text}");
        if let Ok(mut guard) = self.file.lock() {
            if let Some(file) = guard.as_mut() {
                let _ = writeln!(file, "{text}");
                let _ = file.flush();
            }
        }
    }

    pub fn info(&self, scope: &str, message: &str) {
        self.line("INFO", scope, message);
    }

    pub fn warn(&self, scope: &str, message: &str) {
        self.line("WARN", scope, message);
    }

    pub fn error(&self, scope: &str, message: &str) {
        self.line("ERROR", scope, message);
    }
}

#[cfg(test)]
mod tests {
    use super::LogSink;

    #[test]
    fn redacts_registered_secrets() {
        let dir = std::env::temp_dir().join(format!("siduo-serve-log-test-{}", std::process::id()));
        let sink = LogSink::new(&dir);
        sink.add_secret("super-secret-token-value");
        assert_eq!(
            sink.redact("token=super-secret-token-value ok"),
            "token=*** ok"
        );
        assert_eq!(sink.redact("nothing here"), "nothing here");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
