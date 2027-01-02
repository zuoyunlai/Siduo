use regex::Regex;
use serde::Deserialize;
use std::collections::BTreeSet;
use std::sync::{LazyLock, RwLock};

/// Single source of truth — parsed at compile time from `scripts/redaction_patterns.json`.
/// Do not edit patterns inline; update the JSON file and rebuild.
#[derive(Deserialize)]
struct RedactionManifest {
    patterns: Vec<String>,
}

static DEFAULT_PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    let manifest: RedactionManifest =
        serde_json::from_str(include_str!("../../../../scripts/redaction_patterns.json"))
            .expect("valid redaction patterns manifest");
    manifest
        .patterns
        .iter()
        .map(|pattern| Regex::new(pattern).expect("valid redaction pattern"))
        .collect()
});

pub fn default_patterns() -> &'static [Regex] {
    &DEFAULT_PATTERNS
}

const MIN_REGISTERED_SECRET_CHARS: usize = 8;

static REGISTERED_SECRETS: LazyLock<RwLock<BTreeSet<String>>> =
    LazyLock::new(|| RwLock::new(BTreeSet::new()));

/// Registers a resolved credential value so every later `redact` /
/// `redact_if_secret` call masks it even when it matches no token regex.
/// Very short or mask-only values are ignored to avoid corrupting plain text.
pub fn register_secret(value: &str) {
    let trimmed = value.trim();
    if trimmed.chars().count() < MIN_REGISTERED_SECRET_CHARS {
        return;
    }
    if trimmed.chars().all(|ch| ch == '*' || ch.is_whitespace()) {
        return;
    }
    if let Ok(mut secrets) = REGISTERED_SECRETS.write() {
        secrets.insert(trimmed.to_string());
    }
}

#[cfg(test)]
pub fn clear_registered_secrets() {
    if let Ok(mut secrets) = REGISTERED_SECRETS.write() {
        secrets.clear();
    }
}

fn registered_secret_present(text: &str) -> bool {
    REGISTERED_SECRETS
        .read()
        .map(|secrets| secrets.iter().any(|secret| text.contains(secret)))
        .unwrap_or(false)
}

fn mask_registered_secrets(mut output: String) -> (String, usize) {
    let Ok(secrets) = REGISTERED_SECRETS.read() else {
        return (output, 0);
    };
    if secrets.is_empty() {
        return (output, 0);
    }
    let mut sorted: Vec<&String> = secrets.iter().collect();
    // Longest first so a shorter registered value cannot split a longer one.
    sorted.sort_by_key(|secret| std::cmp::Reverse(secret.chars().count()));
    let mut hits = 0;
    for secret in sorted {
        if output.contains(secret.as_str()) {
            hits += output.matches(secret.as_str()).count();
            output = output.replace(secret.as_str(), &"*".repeat(secret.chars().count()));
        }
    }
    (output, hits)
}

pub fn redact(text: &str) -> String {
    let patterns = crate::redaction_settings::active_patterns();
    let (masked, pattern_hits) = redact_with_hits(&patterns, text);
    let (output, registered_hits) = mask_registered_secrets(masked);
    let hits = pattern_hits + registered_hits;
    if hits > 0 {
        crate::audit_log::record_host(
            "redaction",
            serde_json::json!({
                "surface": "host",
                "hits": hits,
                "patternHits": pattern_hits,
                "registeredSecretHits": registered_hits,
            }),
        );
    }
    output
}

/// Cheap pre-filter used by the ACP bridge on every upstream frame to the UI.
/// A secret token format must be present before the regex pass runs, so the
/// common plain frame only pays a few `contains` checks (ADR 0008).
pub fn redact_if_secret(text: &str) -> std::borrow::Cow<'_, str> {
    const HINTS: [&str; 14] = [
        "sk-",
        "AIza",
        "AKIA",
        "ASIA",
        "github_pat_",
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "ghr_",
        "xox",
        "xapp-",
        "_live_",
        "eyJ",
    ];
    if HINTS.iter().any(|hint| text.contains(hint))
        || registered_secret_present(text)
        || crate::redaction_settings::has_custom_rules()
    {
        std::borrow::Cow::Owned(redact(text))
    } else {
        std::borrow::Cow::Borrowed(text)
    }
}

fn redact_with_hits(patterns: &[Regex], text: &str) -> (String, usize) {
    let mut output = text.to_owned();
    let mut hits = 0;
    for pattern in patterns {
        hits += pattern.find_iter(&output).count();
        output = pattern
            .replace_all(&output, |captures: &regex::Captures<'_>| {
                "*".repeat(captures[0].len())
            })
            .into_owned();
    }
    (output, hits)
}

pub fn redact_with(patterns: &[Regex], text: &str) -> String {
    redact_with_hits(patterns, text).0
}

#[cfg(test)]
mod tests {
    use super::{clear_registered_secrets, redact, redact_if_secret, redact_with, register_secret};
    use regex::Regex;

    const TOKENS: &[&str] = &[
        "sk-ant-api03-AbCdEfGhIjKlMnOpQrStUvWxYz0123456789",
        "sk-AbCdEfGhIjKlMnOpQrStUvWxYz012345",
        "sk-proj-AbCdEfGhIjKlMnOpQrStUvWxYz012345",
        "AIzaSyA1234567890abcdefghijklmnopqrstu",
        "AKIAIOSFODNN7EXAMPLE",
        "ghp_1234567890abcdefghijklmnopqrstuvwxyz",
        "github_pat_11ABCDEFG0123456789_abcdefghijklmnopqrstuvwxyz",
        "sk_live_1234567890abcdefghij",
        "xoxb-1234567890-abcdefghij",
        "xapp-1234567890-abcdefghij",
        "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U",
    ];

    #[test]
    fn masks_each_builtin_token_with_equal_length_stars() {
        for token in TOKENS {
            let output = redact(&format!("before {token} after"));
            assert!(!output.contains(token), "token leaked: {output}");
            assert!(
                output.contains(&"*".repeat(token.len())),
                "wrong mask for {token}: {output}"
            );
        }
    }

    #[test]
    fn leaves_identifiers_phones_and_paths_alone() {
        let text = "uuid 123e4567-e89b-12d3-a456-426614174000 phone 13800138000 path C:\\work\\src\\main.ts commit 0123456789abcdef0123456789abcdef01234567 任务描述";
        assert_eq!(redact(text), text);
    }

    #[test]
    fn masks_several_tokens_in_one_string() {
        let output = redact(&format!("{} and {}", TOKENS[0], TOKENS[4]));
        assert!(!output.contains(TOKENS[0]), "{output}");
        assert!(!output.contains(TOKENS[4]), "{output}");
    }

    #[test]
    fn redact_if_secret_only_allocates_for_token_like_input() {
        let plain = "{\"method\":\"session/update\",\"params\":{\"text\":\"hello\"}}";
        assert!(matches!(
            redact_if_secret(plain),
            std::borrow::Cow::Borrowed(_)
        ));
        let secret = format!("{{\"text\":\"{}\"}}", TOKENS[0]);
        let masked = redact_if_secret(&secret);
        assert!(matches!(masked, std::borrow::Cow::Owned(_)));
        assert!(!masked.contains(TOKENS[0]));
        assert!(masked.contains(&"*".repeat(TOKENS[0].len())));
    }

    #[test]
    fn custom_patterns_are_applied() {
        let pattern = Regex::new(r"secret-[0-9]{4}").unwrap();
        assert_eq!(
            redact_with(&[pattern], "value secret-1234 end"),
            "value *********** end"
        );
    }

    #[test]
    fn redacts_100kb_quickly() {
        let chunk = "key=ghp_1234567890abcdefghijklmnopqrstuvwxyz path=/tmp/a plain text\n";
        let text = chunk.repeat(100 * 1024 / chunk.len() + 1);
        assert!(text.len() >= 100 * 1024);

        let started = std::time::Instant::now();
        let output = redact(&text);
        let elapsed = started.elapsed();

        assert!(output.contains(&"*".repeat(40)));
        assert!(
            elapsed < std::time::Duration::from_millis(100),
            "redacting 100 KB took {elapsed:?}"
        );
    }

    #[test]
    fn registered_secret_is_masked_even_without_a_token_pattern() {
        let secret = "plain-credential-value-9f3a";
        register_secret(secret);
        let output = redact(&format!("credential={secret} end"));
        assert!(!output.contains(secret), "{output}");
        assert!(output.contains(&"*".repeat(secret.len())), "{output}");
        let framed = format!("value {secret}");
        let masked = redact_if_secret(&framed);
        assert!(matches!(masked, std::borrow::Cow::Owned(_)));
        assert!(!masked.contains(secret), "{masked}");
        assert!(!crate::logging::format_line("test", &format!("value {secret}")).contains(secret));
        clear_registered_secrets();

        // Too-short values are not registered and do not cause broad masking.
        register_secret("short");
        assert_eq!(redact("a short value"), "a short value");
        clear_registered_secrets();
    }

    #[test]
    fn custom_rules_apply_to_redact_and_reload_after_save() {
        let dir =
            std::env::temp_dir().join(format!("siduo-redaction-engine-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let path = dir.join("redaction.yaml");
        crate::redaction_settings::set_rules_path_override(Some(path.clone()));
        crate::redaction_settings::invalidate_custom_cache();
        std::fs::write(&path, "patterns:\n  - 'siduo-custom-[0-9]{5}'\n").unwrap();
        crate::redaction_settings::invalidate_custom_cache();

        let output = redact("before siduo-custom-12345 after");
        assert!(!output.contains("siduo-custom-12345"), "{output}");
        assert!(output.contains(&"*".repeat("siduo-custom-12345".len())));
        assert!(
            !crate::logging::format_line("test", "value siduo-custom-12345")
                .contains("siduo-custom-12345")
        );
        let builtin = redact(&format!("{} siduo-custom-12345", TOKENS[0]));
        assert!(!builtin.contains(TOKENS[0]), "{builtin}");
        assert!(!builtin.contains("siduo-custom-12345"), "{builtin}");

        // Saving new rules from the settings command applies without restart.
        crate::redaction_settings::save_redaction_rules(vec!["siduo-next-[a-z]{4}".to_string()])
            .unwrap();
        let updated = redact("siduo-next-abcd and siduo-custom-12345");
        assert!(!updated.contains("siduo-next-abcd"), "{updated}");
        assert!(updated.contains("siduo-custom-12345"), "{updated}");

        // Corrupt rules fall back to built-in patterns instead of failing.
        std::fs::write(&path, "patterns: [").unwrap();
        crate::redaction_settings::invalidate_custom_cache();
        let fallback = redact("siduo-next-abcd");
        assert!(fallback.contains("siduo-next-abcd"), "{fallback}");
        assert!(!redact(TOKENS[0]).contains(TOKENS[0]));

        crate::redaction_settings::set_rules_path_override(None);
        crate::redaction_settings::invalidate_custom_cache();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
