use keyring::Entry;

pub const SERVICE: &str = "siduo";
// Only the real keyring path reads the legacy service name; test builds use
// the in-memory store and never touch either service.
#[cfg(not(test))]
const LEGACY_SERVICE: &str = "rustcode";

/// In-memory credential store used only by unit tests. Without it every test
/// that exercises OAuth storage or MCP cleanup would write to (and delete from)
/// the real Windows credential manager. Accounts use the same account string as
/// production, so tests can target one account precisely: individual accounts
/// can be armed to fail a set or clear, and every operation is recorded so write
/// ordering and rollback can be asserted.
#[cfg(test)]
pub(crate) mod test_store {
    use std::collections::{HashMap, HashSet};
    use std::sync::{Mutex, MutexGuard, OnceLock};

    #[derive(Default)]
    struct Store {
        values: HashMap<String, String>,
        fail_set: HashSet<String>,
        fail_clear: HashSet<String>,
        ops: Vec<(String, String)>,
    }

    fn store() -> &'static Mutex<Store> {
        static STORE: OnceLock<Mutex<Store>> = OnceLock::new();
        STORE.get_or_init(|| Mutex::new(Store::default()))
    }

    fn lock() -> MutexGuard<'static, Store> {
        store()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn get(account: &str) -> Option<String> {
        lock().values.get(account).cloned()
    }

    pub(crate) fn set(account: &str, value: &str) -> Result<(), String> {
        let mut guard = lock();
        guard.ops.push(("set".to_string(), account.to_string()));
        if guard.fail_set.contains(account) {
            return Err("credential store unavailable".to_string());
        }
        guard.values.insert(account.to_string(), value.to_string());
        Ok(())
    }

    pub(crate) fn clear(account: &str) -> Result<(), String> {
        let mut guard = lock();
        guard.ops.push(("clear".to_string(), account.to_string()));
        if guard.fail_clear.contains(account) {
            return Err("credential store unavailable".to_string());
        }
        guard.values.remove(account);
        Ok(())
    }

    /// Makes every future set on `account` fail until [`unfail`] is called.
    pub(crate) fn fail_set(account: &str) {
        lock().fail_set.insert(account.to_string());
    }

    /// Makes every future clear on `account` fail until [`unfail`] is called.
    pub(crate) fn fail_clear(account: &str) {
        lock().fail_clear.insert(account.to_string());
    }

    pub(crate) fn unfail(account: &str) {
        let mut guard = lock();
        guard.fail_set.remove(account);
        guard.fail_clear.remove(account);
    }

    /// Recorded `(op, account)` pairs in order, filtered by account prefix so
    /// parallel tests with distinct host/server ids do not observe each other.
    pub(crate) fn ops_for(prefix: &str) -> Vec<(String, String)> {
        lock()
            .ops
            .iter()
            .filter(|(_, account)| account.starts_with(prefix))
            .cloned()
            .collect()
    }
}

pub fn provider_env_var(provider: &str) -> Option<&'static str> {
    crate::provider_models::builtin_provider_envs()
        .into_iter()
        .find(|(name, _)| *name == provider)
        .map(|(_, env_var)| env_var)
}

fn raw_entry(service: &str, account: &str) -> Result<Entry, String> {
    Entry::new(service, account).map_err(|error| error.to_string())
}

#[cfg(test)]
pub fn get_service_key_secret(account: &str) -> Option<zeroize::Zeroizing<String>> {
    test_store::get(account).map(zeroize::Zeroizing::new)
}

#[cfg(not(test))]
pub fn get_service_key_secret(account: &str) -> Option<zeroize::Zeroizing<String>> {
    let entry = raw_entry(SERVICE, account).ok()?;
    match entry.get_password() {
        Ok(password) => return Some(zeroize::Zeroizing::new(password)),
        Err(keyring::Error::NoEntry) => {}
        Err(error) => {
            crate::log_error!("secrets", "failed to read credential {account}: {error}");
            return None;
        }
    }

    let legacy = raw_entry(LEGACY_SERVICE, account).ok()?;
    let password = zeroize::Zeroizing::new(match legacy.get_password() {
        Ok(password) => password,
        Err(keyring::Error::NoEntry) => return None,
        Err(error) => {
            crate::log_error!(
                "secrets",
                "failed to read legacy credential {account}: {error}"
            );
            return None;
        }
    });
    if let Err(error) = entry.set_password(&password) {
        crate::log_error!("secrets", "failed to migrate credential {account}: {error}");
        return Some(password);
    }
    if let Err(error) = legacy.delete_credential() {
        if !matches!(error, keyring::Error::NoEntry) {
            crate::log_error!(
                "secrets",
                "failed to delete legacy credential {account}: {error}"
            );
        }
    }
    Some(password)
}

/// In-crate callers that only forward the key should use the zeroizing
/// variant; this plain wrapper exists for callers whose API already returns a
/// plain `String` (HTTP responses, legacy commands).
#[cfg(test)]
pub fn get_service_key(account: &str) -> Option<String> {
    test_store::get(account)
}

#[cfg(not(test))]
pub fn get_service_key(account: &str) -> Option<String> {
    get_service_key_secret(account).map(|value| value.to_string())
}

#[cfg(test)]
pub fn set_service_key(account: &str, key: &str) -> Result<(), String> {
    test_store::set(account, key)
}

#[cfg(not(test))]
pub fn set_service_key(account: &str, key: &str) -> Result<(), String> {
    raw_entry(SERVICE, account)?
        .set_password(key)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
pub fn clear_service_key(account: &str) -> Result<(), String> {
    test_store::clear(account)
}

#[cfg(not(test))]
pub fn clear_service_key(account: &str) -> Result<(), String> {
    let mut failure = None;
    for service in [SERVICE, LEGACY_SERVICE] {
        match raw_entry(service, account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => {}
            Err(error) => failure = Some(error.to_string()),
        }
    }
    match failure {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// The account holding one environment value of an external backend profile:
/// `siduo.backend.<profileId>.env.<name>` (TECH.md:68). `backends.json` stores
/// only the name, so this string is the whole reference.
pub fn backend_env_account(profile_id: &str, name: &str) -> String {
    format!("{SERVICE}.backend.{profile_id}.env.{name}")
}

/// The account holding a profile's WebSocket token:
/// `siduo.backend.<profileId>.ws.token`. The profile's `token_ref` stays the
/// reference marker the file stores; the value always lives here.
pub fn backend_token_account(profile_id: &str) -> String {
    format!("{SERVICE}.backend.{profile_id}.ws.token")
}

/// Messages name the field only, never a value.
fn check_backend_id(profile_id: &str) -> Result<(), String> {
    if profile_id.is_empty() {
        return Err("backend credential profile id must not be empty".to_string());
    }
    Ok(())
}

fn check_backend_env_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("backend environment variable name must not be empty".to_string());
    }
    Ok(())
}

/// Reads one stored environment value. `None` when the id/name is unusable or
/// nothing was saved; the value is never logged.
pub fn get_backend_env(profile_id: &str, name: &str) -> Option<String> {
    check_backend_id(profile_id).ok()?;
    check_backend_env_name(name).ok()?;
    get_service_key(&backend_env_account(profile_id, name))
}

pub fn set_backend_env(profile_id: &str, name: &str, value: &str) -> Result<(), String> {
    check_backend_id(profile_id)?;
    check_backend_env_name(name)?;
    set_service_key(&backend_env_account(profile_id, name), value)
}

pub fn clear_backend_env(profile_id: &str, name: &str) -> Result<(), String> {
    check_backend_id(profile_id)?;
    check_backend_env_name(name)?;
    clear_service_key(&backend_env_account(profile_id, name))
}

/// Presence only: the value never leaves this module for an IPC call.
/// A vault read failure is reported as `false` too (`get_service_key` maps any
/// non-`NoEntry` error to `None`), so `false` is not proof the vault is empty
/// when the credential store is unavailable.
pub fn has_backend_env(profile_id: &str, name: &str) -> bool {
    get_backend_env(profile_id, name).is_some()
}

pub fn get_backend_token(profile_id: &str) -> Option<String> {
    check_backend_id(profile_id).ok()?;
    get_service_key(&backend_token_account(profile_id))
}

pub fn set_backend_token(profile_id: &str, token: &str) -> Result<(), String> {
    check_backend_id(profile_id)?;
    set_service_key(&backend_token_account(profile_id), token)
}

pub fn clear_backend_token(profile_id: &str) -> Result<(), String> {
    check_backend_id(profile_id)?;
    clear_service_key(&backend_token_account(profile_id))
}

/// Presence only: the token never leaves this module for an IPC call.
/// A vault read failure is reported as `false` too (`get_service_key` maps any
/// non-`NoEntry` error to `None`), so `false` is not proof the vault is empty
/// when the credential store is unavailable.
pub fn has_backend_token(profile_id: &str) -> bool {
    get_backend_token(profile_id).is_some()
}

/// Best-effort deletion of everything a removed profile could have stored: every
/// declared environment value plus the WebSocket token. Every account is tried —
/// one failure does not skip the rest — and the last failure is the one returned.
pub fn clear_backend_credentials(profile_id: &str, env_names: &[String]) -> Result<(), String> {
    check_backend_id(profile_id)?;
    let mut failure = None;
    for name in env_names {
        // An unusable name never had an account of its own.
        if check_backend_env_name(name).is_err() {
            continue;
        }
        if let Err(error) = clear_backend_env(profile_id, name) {
            failure = Some(error);
        }
    }
    if let Err(error) = clear_backend_token(profile_id) {
        failure = Some(error);
    }
    match failure {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

fn entry(provider: &str) -> Result<Entry, String> {
    if provider_env_var(provider).is_none() {
        return Err(format!("unsupported provider: {provider}"));
    }
    raw_entry(SERVICE, provider)
}

pub fn set_provider_key(provider: &str, key: &str) -> Result<(), String> {
    entry(provider)?;
    set_service_key(provider, key)
}

pub fn get_provider_key(provider: &str) -> Option<String> {
    entry(provider).ok()?;
    get_service_key(provider)
}

pub fn clear_provider_key(provider: &str) -> Result<(), String> {
    entry(provider)?;
    clear_service_key(provider)
}

/// Per-server MCP credential account (P2 T025): values live only in the
/// Windows credential manager; the registry stores names, never values.
///
/// v2 account names length-prefix host/server ids so ids containing dots can
/// never collide across different `(host, server)` pairs. Reads still fall
/// back to the legacy dot-joined account for credentials stored before v2.
pub fn mcp_secret_account(host_id: &str, server_id: &str, field: &str) -> String {
    format!(
        "{SERVICE}.mcp.v2.{}.{host_id}.{}.{server_id}.secret.{field}",
        host_id.len(),
        server_id.len()
    )
}

fn legacy_mcp_secret_account(host_id: &str, server_id: &str, field: &str) -> String {
    format!("{SERVICE}.mcp.{host_id}.{server_id}.{field}")
}

pub fn mcp_oauth_account(host_id: &str, server_id: &str, kind: &str) -> String {
    format!(
        "{SERVICE}.mcp.v2.{}.{host_id}.{}.{server_id}.oauth.{kind}",
        host_id.len(),
        server_id.len()
    )
}

fn legacy_mcp_oauth_account(host_id: &str, server_id: &str, kind: &str) -> String {
    format!("{SERVICE}.mcp.{host_id}.{server_id}.oauth.{kind}")
}

pub(crate) fn valid_mcp_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn valid_mcp_field(field: &str) -> bool {
    let Some(name) = field
        .strip_prefix("env.")
        .or_else(|| field.strip_prefix("header."))
    else {
        return false;
    };
    !name.is_empty()
        && field.len() <= 128
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

fn valid_mcp_oauth_kind(kind: &str) -> bool {
    !kind.is_empty()
        && kind.len() <= 64
        && kind
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

pub fn get_mcp_secret(host_id: &str, server_id: &str, field: &str) -> Option<String> {
    if !valid_mcp_id(host_id) || !valid_mcp_id(server_id) || !valid_mcp_field(field) {
        return None;
    }
    let value = get_service_key(&mcp_secret_account(host_id, server_id, field))
        .or_else(|| get_service_key(&legacy_mcp_secret_account(host_id, server_id, field)))?;
    crate::redaction::register_secret(&value);
    Some(value)
}

pub fn set_mcp_secret(
    host_id: &str,
    server_id: &str,
    field: &str,
    value: &str,
) -> Result<(), String> {
    if !valid_mcp_id(host_id) || !valid_mcp_id(server_id) {
        return Err("MCP 凭据目标标识不合法".to_string());
    }
    if !valid_mcp_field(field) {
        return Err("MCP 凭据字段不合法".to_string());
    }
    set_service_key(&mcp_secret_account(host_id, server_id, field), value)?;
    let legacy = legacy_mcp_secret_account(host_id, server_id, field);
    if get_service_key(&legacy).is_some() {
        let _ = clear_service_key(&legacy);
    }
    Ok(())
}

pub fn clear_mcp_secret(host_id: &str, server_id: &str, field: &str) -> Result<(), String> {
    if !valid_mcp_id(host_id) || !valid_mcp_id(server_id) || !valid_mcp_field(field) {
        return Err("MCP 凭据目标不合法".to_string());
    }
    let legacy = legacy_mcp_secret_account(host_id, server_id, field);
    let legacy_present = get_service_key(&legacy).is_some();
    let primary = clear_service_key(&mcp_secret_account(host_id, server_id, field));
    let legacy_result = if legacy_present {
        clear_service_key(&legacy)
    } else {
        Ok(())
    };
    primary.and(legacy_result)
}

pub fn has_mcp_secret(host_id: &str, server_id: &str, field: &str) -> bool {
    get_mcp_secret(host_id, server_id, field).is_some()
}

pub fn get_mcp_oauth(host_id: &str, server_id: &str, kind: &str) -> Option<String> {
    if !valid_mcp_id(host_id) || !valid_mcp_id(server_id) || !valid_mcp_oauth_kind(kind) {
        return None;
    }
    let value = get_service_key(&mcp_oauth_account(host_id, server_id, kind))
        .or_else(|| get_service_key(&legacy_mcp_oauth_account(host_id, server_id, kind)))?;
    if matches!(kind, "token" | "refresh" | "client_secret") {
        crate::redaction::register_secret(&value);
    }
    Some(value)
}

pub fn set_mcp_oauth(
    host_id: &str,
    server_id: &str,
    kind: &str,
    value: &str,
) -> Result<(), String> {
    if !valid_mcp_id(host_id) || !valid_mcp_id(server_id) || !valid_mcp_oauth_kind(kind) {
        return Err("MCP OAuth 凭据目标不合法".to_string());
    }
    set_service_key(&mcp_oauth_account(host_id, server_id, kind), value)?;
    let legacy = legacy_mcp_oauth_account(host_id, server_id, kind);
    if get_service_key(&legacy).is_some() {
        let _ = clear_service_key(&legacy);
    }
    Ok(())
}

pub fn clear_mcp_oauth(host_id: &str, server_id: &str, kind: &str) -> Result<(), String> {
    if !valid_mcp_id(host_id) || !valid_mcp_id(server_id) || !valid_mcp_oauth_kind(kind) {
        return Err("MCP OAuth 凭据目标不合法".to_string());
    }
    let legacy = legacy_mcp_oauth_account(host_id, server_id, kind);
    let legacy_present = get_service_key(&legacy).is_some();
    let primary = clear_service_key(&mcp_oauth_account(host_id, server_id, kind));
    let legacy_result = if legacy_present {
        clear_service_key(&legacy)
    } else {
        Ok(())
    };
    primary.and(legacy_result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_provider_short_names_to_env_vars() {
        assert_eq!(provider_env_var("deepseek"), Some("DEEPSEEK_API_KEY"));
        assert_eq!(provider_env_var("qwen"), Some("DASHSCOPE_API_KEY"));
        assert_eq!(provider_env_var("glm"), Some("ZHIPU_API_KEY"));
        assert_eq!(provider_env_var("kimi"), Some("MOONSHOT_API_KEY"));
        assert_eq!(provider_env_var("doubao"), Some("ARK_API_KEY"));
        assert_eq!(provider_env_var("minimax"), Some("MINIMAX_API_KEY"));
        assert_eq!(provider_env_var("unknown"), None);
    }

    #[test]
    fn rejects_unknown_provider_keys() {
        assert!(set_provider_key("unknown", "secret").is_err());
        assert!(get_provider_key("unknown").is_none());
        assert!(clear_provider_key("unknown").is_err());
    }

    // ---- EB T019: backend credentials -------------------------------------

    #[test]
    fn builds_the_documented_backend_credential_accounts() {
        assert_eq!(
            backend_env_account("local-goose", "GOOSE_MODE"),
            "siduo.backend.local-goose.env.GOOSE_MODE"
        );
        assert_eq!(
            backend_env_account("remote", "OPENAI_API_KEY"),
            "siduo.backend.remote.env.OPENAI_API_KEY"
        );
        assert_eq!(
            backend_token_account("remote"),
            "siduo.backend.remote.ws.token"
        );
    }

    /// Every entry point refuses an empty id or name before touching the keyring,
    /// so these stay keyring-free.
    #[test]
    fn rejects_empty_backend_ids_and_names() {
        assert!(set_backend_env("", "TOKEN", "value").is_err());
        assert!(set_backend_env("local", "", "value").is_err());
        assert!(clear_backend_env("", "TOKEN").is_err());
        assert!(clear_backend_env("local", "").is_err());
        assert!(get_backend_env("", "TOKEN").is_none());
        assert!(get_backend_env("local", "").is_none());
        assert!(!has_backend_env("", "TOKEN"));

        assert!(set_backend_token("", "value").is_err());
        assert!(clear_backend_token("").is_err());
        assert!(get_backend_token("").is_none());
        assert!(!has_backend_token(""));

        assert!(clear_backend_credentials("", &[]).is_err());
    }

    #[test]
    fn mcp_secret_targets_validate_ids_and_field_prefix() {
        let host = format!("mcp-validate-{}", std::process::id());
        assert!(set_mcp_secret("local", "foo", "oauth.token", "x").is_err());
        assert!(get_mcp_secret("local", "foo", "oauth.token").is_none());
        assert!(set_mcp_secret("bad host", "foo", "env.API_KEY", "x").is_err());
        assert!(set_mcp_secret("local", "bad/server", "env.API_KEY", "x").is_err());
        assert!(set_mcp_secret("local", "foo", "env.", "x").is_err());
        assert!(set_mcp_secret("local", "foo", "env.A B", "x").is_err());
        assert!(set_mcp_secret("local", "foo", "header.Authorization", "x").is_ok());
        assert!(set_mcp_secret(&host, "foo", "env.API_KEY", "x").is_ok());

        // Length-prefixed v2 accounts cannot collide across id/field splits.
        assert_ne!(
            mcp_secret_account("a.b", "c", "env.X"),
            mcp_secret_account("a", "b.c", "env.X")
        );
        assert_ne!(
            mcp_secret_account("local", "foo", "oauth.token"),
            mcp_oauth_account("local", "foo", "token")
        );
        assert!(get_mcp_oauth("bad host", "foo", "token").is_none());
        assert!(set_mcp_oauth("local", "foo", "bad kind!", "x").is_err());

        // Credentials written before v2 remain readable and migrate on write.
        let field = "env.LEGACY_KEY";
        let legacy = format!("{SERVICE}.mcp.{host}.foo.{field}");
        set_service_key(&legacy, "legacy-value").unwrap();
        assert_eq!(
            get_mcp_secret(&host, "foo", field).as_deref(),
            Some("legacy-value")
        );
        set_mcp_secret(&host, "foo", field, "new-value").unwrap();
        assert_eq!(
            get_mcp_secret(&host, "foo", field).as_deref(),
            Some("new-value")
        );
        assert_eq!(get_service_key(&legacy), None);
        clear_mcp_secret(&host, "foo", field).unwrap();
        assert_eq!(
            get_service_key(&mcp_secret_account(&host, "foo", field)),
            None
        );
    }

    #[test]
    #[ignore]
    fn stores_key_from_env() {
        let Ok(key) = std::env::var("DEEPSEEK_API_KEY") else {
            return;
        };
        set_provider_key("deepseek", &key).unwrap();
        assert!(get_provider_key("deepseek").is_some());
    }
}
