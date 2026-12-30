use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

const FETCH_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_MODELS_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const MAX_FETCHED_MODELS: usize = 500;
const MAX_MODEL_ID_CHARS: usize = 200;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelEntry {
    pub name: String,
    #[serde(default)]
    pub context_limit: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking_preservation_format: Option<String>,
    /// Hand-edited per-model keys kept in the file (e.g. `supports_vision`,
    /// `request_params`), exposed read-only so the settings page can show them.
    #[serde(skip_deserializing, default, skip_serializing_if = "Vec::is_empty")]
    pub extra_fields: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderSummary {
    pub id: String,
    pub file: String,
    pub display_name: String,
    pub base_url: String,
    pub api_key_env: String,
    pub key_account: String,
    pub builtin: bool,
    pub has_key: bool,
    pub models: Vec<ModelEntry>,
    pub timeout_seconds: Option<u64>,
    pub max_retries: Option<u64>,
    pub initial_retry_interval_ms: Option<u64>,
    pub max_retry_interval_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preserves_thinking: Option<bool>,
    pub requires_auth: bool,
}

/// A provider JSON file that could not be loaded, reported instead of being
/// silently skipped so the settings page can explain and remove it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InvalidProviderSummary {
    pub file: String,
    pub reason: String,
}

/// Provider/model a new chat should start with. Stored in Rust so it survives
/// a cleared webview cache and is not tied to localStorage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DefaultModel {
    pub provider_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderInput {
    pub id: String,
    #[serde(default)]
    pub original_file: Option<String>,
    pub display_name: String,
    pub base_url: String,
    pub api_key_env: String,
    pub models: Vec<ModelEntry>,
    #[serde(default)]
    pub timeout_seconds: Option<u64>,
    #[serde(default)]
    pub max_retries: Option<u64>,
    #[serde(default)]
    pub initial_retry_interval_ms: Option<u64>,
    #[serde(default)]
    pub max_retry_interval_ms: Option<u64>,
    #[serde(default)]
    pub preserves_thinking: Option<bool>,
    #[serde(default)]
    pub requires_auth: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BundledProvider {
    short: String,
    id: String,
    file: String,
    api_key_env: String,
    #[serde(default)]
    preset: Value,
}

#[derive(Debug, Deserialize)]
struct ProvidersManifest {
    #[allow(dead_code)]
    version: u32,
    providers: Vec<BundledProvider>,
}

const PROVIDERS_JSON: &str = include_str!("../../../../ui/src/settings/providers.json");

fn builtin_providers() -> &'static [BundledProvider] {
    static BUILTIN: std::sync::OnceLock<Vec<BundledProvider>> = std::sync::OnceLock::new();
    BUILTIN.get_or_init(|| {
        serde_json::from_str::<ProvidersManifest>(PROVIDERS_JSON)
            .map(|manifest| manifest.providers)
            .unwrap_or_default()
    })
}

pub(crate) fn builtin_provider_envs() -> Vec<(&'static str, &'static str)> {
    builtin_providers()
        .iter()
        .map(|provider| (provider.short.as_str(), provider.api_key_env.as_str()))
        .collect()
}

const RESERVED_API_KEY_ENVS: &[&str] = &[
    "TYPESAFE_API_KEY",
    "GOOSE_SERVER__SECRET_KEY",
    "SIDUO_SECRET_BROKER_TOKEN",
    "SIDUO_SECRET_BROKER_URL",
    "SIDUO_SECRET_ENV_NAMES",
];

const VALIDATION_CASES_JSON: &str =
    include_str!("../../../../ui/src/settings/providerValidationCases.json");

#[derive(Debug, Clone, Copy, Deserialize)]
struct RangeRule {
    min: u64,
    max: u64,
}

#[derive(Debug, Clone, Copy, Deserialize)]
struct NumberRules {
    timeout: RangeRule,
    retries: RangeRule,
    #[serde(rename = "retryInterval")]
    retry_interval: RangeRule,
    #[serde(rename = "contextLimitMin")]
    context_limit_min: u64,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LimitRules {
    max_models: usize,
    max_file_bytes: usize,
}

#[derive(Debug, Clone, Copy, Deserialize)]
struct ValidationRules {
    numbers: NumberRules,
    limits: LimitRules,
}

fn validation_rules() -> &'static ValidationRules {
    static RULES: std::sync::OnceLock<ValidationRules> = std::sync::OnceLock::new();
    RULES.get_or_init(|| {
        serde_json::from_str::<ValidationRules>(VALIDATION_CASES_JSON)
            .expect("providerValidationCases.json must be valid")
    })
}

fn max_file_bytes() -> usize {
    validation_rules().limits.max_file_bytes
}

const ERROR_PREFIX: &str = "siduo.provider.";
const ERROR_DETAIL_SEPARATOR: char = '\u{1f}';

/// User-visible wording lives in the UI (CLAUDE.md: Rust must not compose
/// user-facing copy). Errors crossing IPC carry a stable code plus an optional
/// detail separated by a unit separator; the UI maps the code to i18n text.
fn provider_error(code: &str) -> String {
    format!("{ERROR_PREFIX}{code}")
}

fn provider_error_with(code: &str, detail: impl std::fmt::Display) -> String {
    format!("{ERROR_PREFIX}{code}{ERROR_DETAIL_SEPARATOR}{detail}")
}

fn with_raw_detail(code: &str, error: String) -> String {
    if error.starts_with(ERROR_PREFIX) {
        error
    } else {
        provider_error_with(code, error)
    }
}

fn read_provider_text(path: &std::path::Path) -> Result<String, String> {
    match crate::fsutil::read_capped(path, max_file_bytes()) {
        Ok(crate::fsutil::CappedRead::Loaded(bytes)) => String::from_utf8(bytes)
            .map_err(|error| provider_error_with("config_unreadable", error)),
        Ok(crate::fsutil::CappedRead::TooLarge) => Err(provider_error("config_too_large")),
        Ok(crate::fsutil::CappedRead::Missing) => Err(provider_error("config_missing")),
        Err(error) => Err(provider_error_with("config_unreadable", error)),
    }
}

fn config_dir() -> Result<PathBuf, String> {
    Ok(crate::data_root()?
        .join("goose-home")
        .join("Block")
        .join("goose")
        .join("config"))
}

fn providers_dir() -> Result<PathBuf, String> {
    Ok(config_dir()?.join("custom_providers"))
}

fn preset_for_file(file: &str) -> Option<(&'static str, &'static str)> {
    builtin_providers()
        .iter()
        .find(|provider| provider.file == file)
        .map(|provider| (provider.short.as_str(), provider.id.as_str()))
}

fn preset_for_name(name: &str) -> Option<(&'static str, &'static str)> {
    builtin_providers()
        .iter()
        .find(|provider| provider.id == name)
        .map(|provider| (provider.short.as_str(), provider.file.as_str()))
}

fn key_for(account: &str) -> Option<zeroize::Zeroizing<String>> {
    crate::secrets::get_service_key_secret(account)
}

const RESERVED_KEY_ACCOUNTS: [&str; 2] = ["asr-openai", "typesafe"];

fn reserved_key_account(account: &str) -> bool {
    RESERVED_KEY_ACCOUNTS
        .iter()
        .any(|reserved| account.eq_ignore_ascii_case(reserved))
}

fn set_key(account: &str, key: &str) -> Result<(), String> {
    if reserved_key_account(account) {
        return Err(provider_error_with("reserved_account", account));
    }
    crate::secrets::set_service_key(account, key)
}

fn clear_key(account: &str) -> Result<(), String> {
    if reserved_key_account(account) {
        return Err(provider_error_with("reserved_account", account));
    }
    crate::secrets::clear_service_key(account)
}

fn parse_models(value: &Value) -> Option<Vec<ModelEntry>> {
    let models = value.get("models")?.as_array()?;
    let mut parsed = Vec::new();
    for model in models {
        let Some(name) = model.get("name").and_then(Value::as_str) else {
            continue;
        };
        let mut extra_fields: Vec<String> = model
            .as_object()
            .map(|object| {
                object
                    .keys()
                    .filter(|key| {
                        !matches!(
                            key.as_str(),
                            "name" | "context_limit" | "thinking_preservation_format"
                        )
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        extra_fields.sort();
        parsed.push(ModelEntry {
            name: name.to_string(),
            context_limit: model.get("context_limit").and_then(|limit| limit.as_u64()),
            original_name: None,
            thinking_preservation_format: model
                .get("thinking_preservation_format")
                .and_then(Value::as_str)
                .map(str::to_string),
            extra_fields,
        });
    }
    Some(parsed)
}

fn summary_from_value(value: &Value, short: Option<&str>) -> Option<ProviderSummary> {
    let id = value.get("name")?.as_str()?.to_string();
    let display_name = value
        .get("display_name")
        .and_then(|name| name.as_str())
        .unwrap_or(&id)
        .to_string();
    let base_url = value
        .get("base_url")
        .and_then(|url| url.as_str())
        .unwrap_or_default()
        .to_string();
    let api_key_env = value
        .get("api_key_env")
        .and_then(|env| env.as_str())
        .unwrap_or_default()
        .to_string();
    let builtin = short.is_some();
    let key_account = short.unwrap_or(&id).to_string();
    let engine = value.get("engine").and_then(Value::as_str).unwrap_or("");
    let preserves_thinking = value
        .get("preserves_thinking")
        .and_then(Value::as_bool)
        .unwrap_or_else(|| engine.eq_ignore_ascii_case("openai"));

    Some(ProviderSummary {
        id,
        file: String::new(),
        display_name,
        base_url,
        api_key_env,
        key_account,
        builtin,
        has_key: false,
        models: parse_models(value).unwrap_or_default(),
        timeout_seconds: value.get("timeout_seconds").and_then(|v| v.as_u64()),
        max_retries: value.get("max_retries").and_then(|v| v.as_u64()),
        initial_retry_interval_ms: value
            .get("initial_retry_interval_ms")
            .and_then(|v| v.as_u64()),
        max_retry_interval_ms: value.get("max_retry_interval_ms").and_then(|v| v.as_u64()),
        preserves_thinking: Some(preserves_thinking),
        requires_auth: value
            .get("requires_auth")
            .and_then(Value::as_bool)
            .unwrap_or(true),
    })
}

fn read_provider_summary(
    path: &Path,
    file: &str,
    short: Option<&str>,
) -> Result<ProviderSummary, String> {
    let text = read_provider_text(path)?;
    let value = serde_json::from_str::<Value>(&text)
        .map_err(|error| provider_error_with("config_unparsable", error))?;
    let mut summary =
        summary_from_value(&value, short).ok_or_else(|| provider_error("config_name_missing"))?;
    summary.file = file.to_string();
    Ok(summary)
}

fn scan_dir(
    directory: &Path,
) -> Result<(Vec<ProviderSummary>, Vec<InvalidProviderSummary>), String> {
    scan_dir_with(directory, true)
}

fn scan_dir_with(
    directory: &Path,
    check_keys: bool,
) -> Result<(Vec<ProviderSummary>, Vec<InvalidProviderSummary>), String> {
    if !directory.is_dir() {
        return Ok((Vec::new(), Vec::new()));
    }

    let mut providers = Vec::new();
    let mut invalid = Vec::new();
    let entries = std::fs::read_dir(directory).map_err(|error| error.to_string())?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let file = entry.file_name().to_string_lossy().into_owned();
        let short = preset_for_file(&file).map(|(short, _)| short);
        match read_provider_summary(&path, &file, short) {
            Ok(mut summary) => {
                if check_keys {
                    summary.has_key = key_for(&summary.key_account).is_some();
                }
                providers.push(summary);
            }
            Err(reason) => {
                crate::log_error!("providers", "skipping provider file {file}: {reason}");
                invalid.push(InvalidProviderSummary { file, reason });
            }
        }
    }

    providers.sort_by(|left, right| {
        let defs = builtin_providers();
        let left_order = defs
            .iter()
            .position(|provider| provider.id == left.id)
            .unwrap_or(usize::MAX);
        let right_order = defs
            .iter()
            .position(|provider| provider.id == right.id)
            .unwrap_or(usize::MAX);
        left_order
            .cmp(&right_order)
            .then_with(|| left.display_name.cmp(&right.display_name))
    });
    invalid.sort_by(|left, right| left.file.cmp(&right.file));
    Ok((providers, invalid))
}

fn scan_providers() -> Result<(Vec<ProviderSummary>, Vec<InvalidProviderSummary>), String> {
    scan_dir(&providers_dir()?)
}

fn metadata_cache() -> &'static std::sync::Mutex<Option<Vec<ProviderSummary>>> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<Option<Vec<ProviderSummary>>>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(None))
}

/// Drops the cached provider metadata after any save/delete/import/reset.
fn invalidate_provider_cache() {
    let mut guard = metadata_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *guard = None;
}

/// Metadata-only provider list (no keyring reads) for broker lookups, cached
/// until a provider file changes.
fn cached_provider_metadata() -> Vec<ProviderSummary> {
    let mut guard = metadata_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(list) = guard.as_ref() {
        return list.clone();
    }
    let list = providers_dir()
        .ok()
        .and_then(|directory| scan_dir_with(&directory, false).ok())
        .map(|(providers, _)| providers)
        .unwrap_or_default();
    *guard = Some(list.clone());
    list
}

pub fn list_providers() -> Result<Vec<ProviderSummary>, String> {
    scan_providers().map(|(providers, _)| providers)
}

/// Env names the secret broker can serve. The goose-side broker client only
/// accepts `[A-Za-z0-9_]`, and `SIDUO_SECRET_ENV_NAMES` is a comma-joined list,
/// so anything else would save fine and then silently never deliver the key.
fn valid_api_key_env(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    chars.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

const WINDOWS_RESERVED_DEVICE_STEMS: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// `CON.json` and friends address Windows devices regardless of extension, so
/// they can never become provider files.
fn windows_reserved_device_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim()
        .to_ascii_uppercase();
    WINDOWS_RESERVED_DEVICE_STEMS.contains(&stem.as_str())
}

fn validate_input(input: &ProviderInput) -> Result<(), String> {
    let id = input.id.trim();
    if id.is_empty() {
        return Err(provider_error("id_required"));
    }
    if !id
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        return Err(provider_error("id_invalid"));
    }
    if windows_reserved_device_name(id) {
        return Err(provider_error_with("id_reserved_name", id));
    }
    if reserved_key_account(id) {
        return Err(provider_error_with("reserved_account", id));
    }
    if input.display_name.trim().is_empty() {
        return Err(provider_error("display_name_required"));
    }
    if input.base_url.trim().is_empty() {
        return Err(provider_error("base_url_required"));
    }
    models_endpoint(input.base_url.trim())?;
    if input.api_key_env.trim().is_empty() {
        return Err(provider_error("env_required"));
    }
    if !valid_api_key_env(input.api_key_env.trim()) {
        return Err(provider_error_with("env_invalid", input.api_key_env.trim()));
    }
    if RESERVED_API_KEY_ENVS
        .iter()
        .any(|reserved| input.api_key_env.trim().eq_ignore_ascii_case(reserved))
    {
        return Err(provider_error_with(
            "env_reserved",
            input.api_key_env.trim(),
        ));
    }
    if input.models.is_empty() {
        return Err(provider_error("models_required"));
    }
    let rules = validation_rules();
    if input.models.len() > rules.limits.max_models {
        return Err(provider_error_with(
            "models_too_many",
            rules.limits.max_models,
        ));
    }
    if let Some(timeout) = input.timeout_seconds {
        let rule = rules.numbers.timeout;
        if timeout < rule.min || timeout > rule.max {
            return Err(provider_error("timeout_invalid"));
        }
    }
    if let Some(retries) = input.max_retries {
        let rule = rules.numbers.retries;
        if retries < rule.min || retries > rule.max {
            return Err(provider_error("retries_invalid"));
        }
    }
    for interval in [input.initial_retry_interval_ms, input.max_retry_interval_ms]
        .into_iter()
        .flatten()
    {
        let rule = rules.numbers.retry_interval;
        if interval < rule.min || interval > rule.max {
            return Err(provider_error("retry_interval_invalid"));
        }
    }
    if let (Some(initial), Some(max)) =
        (input.initial_retry_interval_ms, input.max_retry_interval_ms)
    {
        if initial > max {
            return Err(provider_error("retry_interval_inverted"));
        }
    }
    let mut seen = std::collections::HashSet::new();
    for model in &input.models {
        let name = model.name.trim();
        if name.is_empty() {
            return Err(provider_error("model_name_required"));
        }
        if !seen.insert(name.to_string()) {
            return Err(provider_error_with("model_duplicate", name));
        }
        if let Some(limit) = model.context_limit {
            if limit < validation_rules().numbers.context_limit_min {
                return Err(provider_error_with("context_limit_invalid", name));
            }
        }
        if let Some(format) = model.thinking_preservation_format.as_deref() {
            if !format.is_empty()
                && !matches!(
                    format,
                    "reasoning_content" | "content_prepend" | "content_xml"
                )
            {
                return Err(provider_error_with("thinking_format_unknown", format));
            }
        }
    }
    Ok(())
}

fn provider_path(directory: &Path, id: &str) -> PathBuf {
    if let Some((_, file)) = preset_for_name(id) {
        directory.join(file)
    } else {
        directory.join(format!("{id}.json"))
    }
}

fn merge_models(value: &Value, models: &[ModelEntry]) -> Value {
    let existing: std::collections::HashMap<String, Value> = value
        .get("models")
        .and_then(|models| models.as_array())
        .map(|models| {
            models
                .iter()
                .filter_map(|model| {
                    let name = model.get("name")?.as_str()?.to_string();
                    Some((name, model.clone()))
                })
                .collect()
        })
        .unwrap_or_default();

    Value::Array(
        models
            .iter()
            .map(|model| {
                let name = model.name.trim();
                let source_name = model
                    .original_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|source| !source.is_empty())
                    .unwrap_or(name);
                let mut entry = existing
                    .get(source_name)
                    .and_then(|model| model.as_object().cloned())
                    .unwrap_or_default();
                entry.insert("name".to_string(), json!(name));
                entry.insert("context_limit".to_string(), json!(model.context_limit));
                match model.thinking_preservation_format.as_deref() {
                    Some("") => {
                        entry.remove("thinking_preservation_format");
                    }
                    Some(format) => {
                        entry.insert("thinking_preservation_format".to_string(), json!(format));
                    }
                    None => {}
                }
                Value::Object(entry)
            })
            .collect(),
    )
}

fn stored_provider_path(directory: &Path, file: &str) -> Result<PathBuf, String> {
    let name = file.trim();
    let mut components = Path::new(name).components();
    let valid = matches!(components.next(), Some(std::path::Component::Normal(_)))
        && components.next().is_none()
        && name.to_ascii_lowercase().ends_with(".json");
    if !valid {
        return Err(provider_error_with("file_name_invalid", name));
    }
    let path = directory.join(name);
    if !path.is_file() {
        return Err(provider_error_with("file_missing", name));
    }
    Ok(path)
}

fn write_provider_file(path: &Path, contents: &str) -> Result<(), String> {
    crate::fsutil::atomic_write(path, contents.as_bytes())
        .map_err(|error| provider_error_with("write_failed", error))
}

fn validate_api_key_env(
    directory: &Path,
    current_path: Option<&Path>,
    api_key_env: &str,
) -> Result<(), String> {
    let env_name = api_key_env.trim();
    if let Some(owner) = builtin_providers()
        .iter()
        .find(|provider| provider.api_key_env.eq_ignore_ascii_case(env_name))
    {
        let owner_short = owner.short.as_str();
        let editing_short = current_path
            .and_then(|path| path.file_name())
            .and_then(|file| file.to_str())
            .and_then(preset_for_file)
            .map(|(short, _)| short);
        if editing_short != Some(owner_short) {
            return Err(provider_error_with("env_builtin_used", env_name));
        }
    }
    let Ok(entries) = std::fs::read_dir(directory) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        if current_path.is_some_and(|current| current == path) {
            continue;
        }
        let Ok(text) = read_provider_text(&path) else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let Some(other_env) = value.get("api_key_env").and_then(Value::as_str) else {
            continue;
        };
        if other_env.eq_ignore_ascii_case(env_name) {
            let owner = value
                .get("name")
                .and_then(Value::as_str)
                .or_else(|| path.file_name().and_then(|file| file.to_str()))
                .unwrap_or_default();
            return Err(provider_error_with("env_in_use", owner));
        }
    }
    Ok(())
}

fn save_to_dir(directory: &Path, input: &ProviderInput) -> Result<(), String> {
    validate_input(input)?;
    std::fs::create_dir_all(directory)
        .map_err(|error| provider_error_with("write_failed", error))?;

    let id = input.id.trim();
    let mut overwrite_invalid = false;
    let path = match input
        .original_file
        .as_deref()
        .map(str::trim)
        .filter(|file| !file.is_empty())
    {
        Some(file) => stored_provider_path(directory, file)?,
        None => {
            if preset_for_name(id).is_some() {
                return Err(provider_error_with("builtin_conflict", id));
            }
            let stem = id.trim_end_matches(".json");
            let collides = builtin_providers().iter().any(|provider| {
                stem.eq_ignore_ascii_case(&provider.short)
                    || provider
                        .file
                        .trim_end_matches(".json")
                        .eq_ignore_ascii_case(stem)
            });
            if collides {
                return Err(provider_error_with("builtin_conflict", stem));
            }
            let path = provider_path(directory, id);
            if path.exists() {
                let usable = read_provider_text(&path)
                    .ok()
                    .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                    .and_then(|value| value.get("name").and_then(Value::as_str).map(|_| ()))
                    .is_some();
                if usable {
                    return Err(provider_error_with("provider_exists", id));
                }
                overwrite_invalid = true;
            }
            path
        }
    };
    validate_api_key_env(
        directory,
        if path.exists() {
            Some(path.as_path())
        } else {
            None
        },
        input.api_key_env.trim(),
    )?;
    let mut value: Value = if path.exists() && !overwrite_invalid {
        let text = read_provider_text(&path)?;
        let parsed = serde_json::from_str::<Value>(&text)
            .map_err(|error| provider_error_with("config_unparsable", error))?;
        let existing_name = parsed
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        if existing_name.is_empty() {
            return Err(provider_error("config_name_missing"));
        }
        if existing_name != id {
            return Err(provider_error_with("id_change_unsupported", id));
        }
        parsed
    } else {
        json!({
            "engine": "openai",
            "description": "Custom OpenAI-compatible provider",
            "supports_streaming": true,
            "requires_auth": true
        })
    };
    if let Some(models) = value.get("models").and_then(Value::as_array) {
        if models
            .iter()
            .any(|model| model.get("name").and_then(Value::as_str).is_none())
        {
            return Err(provider_error("models_unparsable"));
        }
    }

    value["name"] = json!(id);
    value["display_name"] = json!(input.display_name.trim());
    value["base_url"] = json!(input.base_url.trim());
    value["api_key_env"] = json!(input.api_key_env.trim());
    value["models"] = merge_models(&value, &input.models);
    if let Some(object) = value.as_object_mut() {
        match input.timeout_seconds {
            Some(timeout) => {
                object.insert("timeout_seconds".to_string(), json!(timeout));
            }
            None => {
                object.remove("timeout_seconds");
            }
        }
        match input.max_retries {
            Some(retries) => {
                object.insert("max_retries".to_string(), json!(retries));
            }
            None => {
                object.remove("max_retries");
            }
        }
        match input.initial_retry_interval_ms {
            Some(interval) => {
                object.insert("initial_retry_interval_ms".to_string(), json!(interval));
            }
            None => {
                object.remove("initial_retry_interval_ms");
            }
        }
        match input.max_retry_interval_ms {
            Some(interval) => {
                object.insert("max_retry_interval_ms".to_string(), json!(interval));
            }
            None => {
                object.remove("max_retry_interval_ms");
            }
        }
        if let Some(preserves) = input.preserves_thinking {
            object.insert("preserves_thinking".to_string(), json!(preserves));
        }
        if let Some(requires_auth) = input.requires_auth {
            object.insert("requires_auth".to_string(), json!(requires_auth));
        }
    }

    let output = serde_json::to_string_pretty(&value)
        .map_err(|error| provider_error_with("write_failed", error))?;
    if output.len() + 1 > max_file_bytes() {
        return Err(provider_error("config_too_large_write"));
    }
    if overwrite_invalid && path.exists() {
        let mut backup = path.as_os_str().to_os_string();
        backup.push(".corrupt");
        std::fs::copy(&path, std::path::PathBuf::from(&backup))
            .map_err(|error| provider_error_with("backup_failed", error))?;
    }
    invalidate_provider_cache();
    write_provider_file(&path, &format!("{output}\n"))
}

fn deletable_provider_path(
    directory: &Path,
    id: &str,
    file: Option<&str>,
) -> Result<std::path::PathBuf, String> {
    let file = file.map(str::trim).filter(|file| !file.is_empty());
    let path = match file {
        Some(file) => stored_provider_path(directory, file)?,
        None => {
            if preset_for_name(id).is_some() {
                return Err(provider_error("builtin_undeletable"));
            }
            provider_path(directory, id)
        }
    };
    let builtin = match file {
        Some(file) => preset_for_file(file).is_some(),
        None => false,
    };
    if builtin {
        return Err(provider_error("builtin_undeletable"));
    }
    Ok(path)
}

fn remove_invalid_provider(directory: &Path, file: &str) -> Result<(), String> {
    let name = file.trim();
    let path = stored_provider_path(directory, name)?;
    if preset_for_file(name).is_some() {
        return Err(provider_error("builtin_undeletable"));
    }
    if read_provider_summary(&path, name, None).is_ok() {
        return Err(provider_error("file_not_invalid"));
    }
    std::fs::remove_file(&path).map_err(|error| provider_error_with("delete_failed", error))
}

fn builtin_preset_contents(file: &str) -> Option<String> {
    let provider = builtin_providers()
        .iter()
        .find(|provider| provider.file == file)?;
    let text = serde_json::to_string_pretty(&provider.preset).ok()?;
    Some(format!("{text}\n"))
}

/// Backs up a file next to itself with a non-`.json` extension so the
/// providers scanner ignores it.
fn backup_provider_file(path: &Path, suffix: &str) {
    if !path.exists() {
        return;
    }
    let mut backup = path.as_os_str().to_os_string();
    backup.push(suffix);
    if let Err(error) = std::fs::copy(path, PathBuf::from(&backup)) {
        crate::log_error!(
            "providers",
            "failed to back up provider file {}: {error}",
            path.display()
        );
    }
}

fn export_providers_from(directory: &Path) -> Result<String, String> {
    let (providers, _) = scan_dir(directory)?;
    let exported: Vec<Value> = providers
        .into_iter()
        .filter(|provider| !provider.builtin)
        .map(|provider| {
            json!({
                "id": provider.id,
                "displayName": provider.display_name,
                "baseUrl": provider.base_url,
                "apiKeyEnv": provider.api_key_env,
                "models": provider.models.iter().map(|model| json!({
                    "name": model.name,
                    "contextLimit": model.context_limit,
                    "thinkingPreservationFormat": model
                        .thinking_preservation_format
                        .clone()
                        .unwrap_or_default(),
                })).collect::<Vec<_>>(),
                "timeoutSeconds": provider.timeout_seconds,
                "maxRetries": provider.max_retries,
                "initialRetryIntervalMs": provider.initial_retry_interval_ms,
                "maxRetryIntervalMs": provider.max_retry_interval_ms,
                "preservesThinking": provider.preserves_thinking.unwrap_or(false),
                "requiresAuth": provider.requires_auth,
            })
        })
        .collect();
    serde_json::to_string_pretty(&json!({ "version": 1, "providers": exported }))
        .map_err(|error| provider_error_with("write_failed", error))
}

const MAX_IMPORT_PROVIDERS: usize = 50;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImportSummary {
    pub imported: usize,
    pub skipped: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportedProvider {
    id: String,
    display_name: String,
    base_url: String,
    api_key_env: String,
    models: Vec<ImportedModel>,
    #[serde(default)]
    timeout_seconds: Option<u64>,
    #[serde(default)]
    max_retries: Option<u64>,
    #[serde(default)]
    initial_retry_interval_ms: Option<u64>,
    #[serde(default)]
    max_retry_interval_ms: Option<u64>,
    #[serde(default)]
    preserves_thinking: Option<bool>,
    #[serde(default)]
    requires_auth: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportedModel {
    name: String,
    #[serde(default)]
    context_limit: Option<u64>,
    #[serde(default)]
    thinking_preservation_format: Option<String>,
}

fn import_providers_into(directory: &Path, payload: &str) -> Result<ImportSummary, String> {
    if payload.len() > max_file_bytes() {
        return Err(provider_error("config_too_large"));
    }
    let value: Value = serde_json::from_str(payload)
        .map_err(|error| provider_error_with("config_unparsable", error))?;
    let items = value
        .get("providers")
        .and_then(Value::as_array)
        .or_else(|| value.as_array())
        .ok_or_else(|| provider_error("import_invalid"))?;
    if items.len() > MAX_IMPORT_PROVIDERS {
        return Err(provider_error_with("import_too_many", MAX_IMPORT_PROVIDERS));
    }
    let mut inputs = Vec::new();
    let mut skipped = Vec::new();
    for item in items {
        let imported: ImportedProvider = serde_json::from_value(item.clone())
            .map_err(|error| provider_error_with("import_invalid", error))?;
        let input = ProviderInput {
            id: imported.id,
            original_file: None,
            display_name: imported.display_name,
            base_url: imported.base_url,
            api_key_env: imported.api_key_env,
            models: imported
                .models
                .into_iter()
                .map(|model| ModelEntry {
                    name: model.name,
                    context_limit: model.context_limit,
                    original_name: None,
                    thinking_preservation_format: model.thinking_preservation_format,
                    extra_fields: Vec::new(),
                })
                .collect(),
            timeout_seconds: imported.timeout_seconds,
            max_retries: imported.max_retries,
            initial_retry_interval_ms: imported.initial_retry_interval_ms,
            max_retry_interval_ms: imported.max_retry_interval_ms,
            preserves_thinking: imported.preserves_thinking,
            requires_auth: imported.requires_auth,
        };
        validate_input(&input)?;
        let path = provider_path(directory, input.id.trim());
        if path.exists() {
            let usable = read_provider_text(&path)
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                .and_then(|value| value.get("name").and_then(Value::as_str).map(|_| ()))
                .is_some();
            if usable {
                skipped.push(input.id.trim().to_string());
                continue;
            }
        }
        inputs.push(input);
    }
    for input in &inputs {
        save_to_dir(directory, input)?;
    }
    invalidate_provider_cache();
    Ok(ImportSummary {
        imported: inputs.len(),
        skipped,
    })
}

fn reset_builtin_provider_in(directory: &Path, file: &str) -> Result<(), String> {
    let name = file.trim();
    if preset_for_file(name).is_none() {
        return Err(provider_error_with("provider_not_builtin", name));
    }
    let contents = builtin_preset_contents(name)
        .ok_or_else(|| provider_error_with("provider_unknown", name))?;
    let path = directory.join(name);
    backup_provider_file(&path, ".bak");
    let written = write_provider_file(&path, &contents);
    invalidate_provider_cache();
    written
}

#[tauri::command]
pub fn export_model_providers() -> Result<String, String> {
    export_providers_from(&providers_dir()?)
}

#[tauri::command]
pub fn import_model_providers(payload: String) -> Result<ImportSummary, String> {
    import_providers_into(&providers_dir()?, &payload)
}

#[tauri::command]
pub fn reset_model_provider(file: String) -> Result<(), String> {
    reset_builtin_provider_in(&providers_dir()?, &file)
}

#[tauri::command]
pub fn list_model_providers() -> Result<Vec<ProviderSummary>, String> {
    list_providers()
}

#[tauri::command]
pub fn list_invalid_model_providers() -> Result<Vec<InvalidProviderSummary>, String> {
    scan_providers().map(|(_, invalid)| invalid)
}

fn validate_default_model(
    providers: &[ProviderSummary],
    provider_id: &str,
    model_id: Option<&str>,
) -> Result<DefaultModel, String> {
    let id = provider_id.trim();
    if id.is_empty() {
        return Err(provider_error("provider_required"));
    }
    let provider = providers
        .iter()
        .find(|provider| provider.id == id)
        .ok_or_else(|| provider_error_with("provider_unknown", id))?;
    let model = model_id.map(str::trim).filter(|model| !model.is_empty());
    if let Some(model) = model {
        if !provider.models.iter().any(|entry| entry.name == model) {
            return Err(provider_error_with("default_model_unknown", model));
        }
    }
    Ok(DefaultModel {
        provider_id: provider.id.clone(),
        model_id: model.map(str::to_string),
    })
}

fn default_model_path() -> Result<PathBuf, String> {
    Ok(config_dir()?.join("siduo_default_model.json"))
}

fn read_default_model_from(path: &Path) -> Option<DefaultModel> {
    let text = read_provider_text(path).ok()?;
    let model: DefaultModel = serde_json::from_str(&text).ok()?;
    if model.provider_id.trim().is_empty() {
        return None;
    }
    Some(model)
}

fn write_default_model_to(path: &Path, model: &DefaultModel) -> Result<(), String> {
    let output = serde_json::to_string_pretty(model)
        .map_err(|error| provider_error_with("write_failed", error))?;
    crate::fsutil::atomic_write(path, format!("{output}\n").as_bytes())
        .map_err(|error| provider_error_with("write_failed", error))
}

#[tauri::command]
pub fn get_default_model() -> Result<Option<DefaultModel>, String> {
    Ok(read_default_model_from(&default_model_path()?))
}

#[tauri::command]
pub fn set_default_model(provider_id: String, model_id: Option<String>) -> Result<(), String> {
    let providers = list_providers()?;
    let model = validate_default_model(&providers, &provider_id, model_id.as_deref())?;
    write_default_model_to(&default_model_path()?, &model)
}

#[tauri::command]
pub fn delete_invalid_model_provider(file: String) -> Result<(), String> {
    let directory = providers_dir()?;
    remove_invalid_provider(&directory, &file)
}

#[tauri::command]
pub fn save_model_provider(provider: ProviderInput) -> Result<(), String> {
    let directory = providers_dir()?;
    save_to_dir(&directory, &provider)
}

/// Deletes a provider file and its credential as one unit: the file is moved
/// aside first, so a failed credential clear can put the file back instead of
/// leaving a visible provider whose key is already gone.
fn delete_provider_file(path: &Path, account: &str, reserved: bool) -> Result<(), String> {
    backup_provider_file(path, ".bak");
    let mut staged = path.as_os_str().to_os_string();
    staged.push(".deleting");
    let staged = PathBuf::from(staged);
    std::fs::rename(path, &staged).map_err(|error| provider_error_with("delete_failed", error))?;
    if !reserved {
        if let Err(error) = clear_key(account) {
            let detail = match std::fs::rename(&staged, path) {
                Ok(()) => error,
                Err(restore_error) => format!("{error}; restore failed: {restore_error}"),
            };
            return Err(with_raw_detail("delete_key_clear_failed", detail));
        }
    }
    let removed =
        std::fs::remove_file(&staged).map_err(|error| provider_error_with("delete_failed", error));
    invalidate_provider_cache();
    removed
}

#[tauri::command]
pub fn delete_model_provider(id: String, file: Option<String>) -> Result<(), String> {
    let file = file
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let directory = providers_dir()?;
    let path = deletable_provider_path(&directory, &id, file)?;
    let account = find_provider(&id, file)
        .map(|provider| provider.key_account)
        .unwrap_or_else(|_| id.clone());
    // A legacy custom provider may still point at a reserved account; delete
    // its config without clearing the other module's credential.
    let reserved = reserved_key_account(&account);
    delete_provider_file(&path, &account, reserved)
}

fn find_provider(id: &str, file: Option<&str>) -> Result<ProviderSummary, String> {
    let file = file.map(str::trim).filter(|file| !file.is_empty());
    list_providers()?
        .into_iter()
        .find(|provider| match file {
            Some(file) => provider.file == file,
            None => provider.id == id,
        })
        .ok_or_else(|| provider_error_with("provider_unknown", id))
}

fn validate_provider_key(key: &str) -> Result<zeroize::Zeroizing<String>, String> {
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return Err(provider_error("key_required"));
    }
    Ok(zeroize::Zeroizing::new(trimmed.to_string()))
}

#[tauri::command]
pub fn set_model_provider_key(id: String, key: String, file: Option<String>) -> Result<(), String> {
    let key = validate_provider_key(&key)?;
    let provider = find_provider(&id, file.as_deref())?;
    set_key(&provider.key_account, &key).map_err(|error| with_raw_detail("key_save_failed", error))
}

#[tauri::command]
pub fn clear_model_provider_key(id: String, file: Option<String>) -> Result<(), String> {
    let provider = find_provider(&id, file.as_deref())?;
    clear_key(&provider.key_account).map_err(|error| with_raw_detail("key_clear_failed", error))
}

fn provider_for_env<'a>(
    providers: &'a [ProviderSummary],
    name: &str,
) -> Option<&'a ProviderSummary> {
    let mut matches = providers
        .iter()
        .filter(|provider| provider.api_key_env.eq_ignore_ascii_case(name));
    let first = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    Some(first)
}

pub fn env_key(name: &str) -> Option<String> {
    if name == "TYPESAFE_API_KEY" {
        return crate::secrets::get_service_key("typesafe");
    }
    let providers = cached_provider_metadata();
    let provider = provider_for_env(&providers, name)?;
    key_for(&provider.key_account).map(|key| key.to_string())
}

pub fn all_env_names() -> Vec<String> {
    let mut names: Vec<String> = cached_provider_metadata()
        .into_iter()
        .map(|provider| provider.api_key_env)
        .filter(|name| !name.is_empty())
        .collect();
    names.push("TYPESAFE_API_KEY".to_string());
    names
}

/// One model returned by the provider's OpenAI-compatible `GET /models`.
/// Context limit is present only when the provider reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchedModel {
    pub id: String,
    pub context_limit: Option<u64>,
}

/// Outcome of `test_model_provider_connection`: an authentication probe that
/// is separate from fetching the model list so the UI can show latency and a
/// classified failure reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionTestResult {
    pub ok: bool,
    pub latency_ms: u64,
    pub status: Option<u16>,
    pub error_kind: Option<String>,
    pub model_count: usize,
}

pub(crate) fn host_is_loopback(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    }
}

/// Derives the model-list endpoint from the provider's chat-completions URL.
///
/// `https://host/v1/chat/completions` → `https://host/v1/models`;
/// a bare origin gets `/v1/models`; any other path gets `/models` appended.
/// Query and fragment are dropped, and embedded credentials are rejected so a
/// provider URL can never smuggle them into the request.
pub fn models_endpoint(base_url: &str) -> Result<String, String> {
    let trimmed = base_url.trim();
    if trimmed.is_empty() {
        return Err(provider_error("base_url_required"));
    }
    let mut url = url::Url::parse(trimmed).map_err(|_| provider_error("url_invalid"))?;
    match url.scheme() {
        "http" | "https" => {}
        _ => return Err(provider_error("url_scheme")),
    }
    if url.host_str().is_none() {
        return Err(provider_error("url_no_host"));
    }
    if url.scheme() == "http" && !host_is_loopback(&url) {
        return Err(provider_error("url_https_required"));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(provider_error("url_credentials"));
    }
    let path = url.path().trim_end_matches('/').to_string();
    if let Some(prefix) = path.find("/openai/deployments/") {
        let base = &path[..prefix];
        let api_version = url
            .query_pairs()
            .find(|(key, _)| key == "api-version")
            .map(|(_, value)| value.into_owned());
        let mut next = url.clone();
        next.set_path(&format!("{base}/openai/models"));
        next.set_query(None);
        next.set_fragment(None);
        if let Some(version) = api_version {
            next.query_pairs_mut().append_pair("api-version", &version);
        }
        return Ok(next.to_string());
    }
    let models_path = if let Some(prefix) = path.strip_suffix("/chat/completions") {
        format!("{prefix}/models")
    } else if path.ends_with("/models") {
        path.clone()
    } else if path.ends_with("/v1") {
        format!("{path}/models")
    } else if path.is_empty() {
        "/v1/models".to_string()
    } else {
        format!("{path}/models")
    };
    url.set_path(&models_path);
    url.set_query(None);
    url.set_fragment(None);
    Ok(url.to_string())
}

fn positive_u64(value: &Value) -> Option<u64> {
    if let Some(number) = value.as_u64() {
        return (number > 0).then_some(number);
    }
    value
        .as_str()
        .and_then(|text| text.trim().parse::<u64>().ok())
        .filter(|number| *number > 0)
}

/// Reads a context limit a provider may attach to a model entry. Official
/// OpenAI-style responses omit it; gateways sometimes include one of the
/// common spellings, and some nest it under `top_provider`.
fn context_limit_of(entry: &Value) -> Option<u64> {
    const FIELDS: [&str; 5] = [
        "context_length",
        "context_window",
        "context_limit",
        "max_context_length",
        "max_model_len",
    ];
    for field in FIELDS {
        if let Some(limit) = entry.get(field).and_then(positive_u64) {
            return Some(limit);
        }
    }
    entry
        .get("top_provider")
        .and_then(|provider| provider.get("context_length"))
        .and_then(positive_u64)
}

/// Extracts model entries from an OpenAI-compatible `/models` response. Accepts
/// `{ "data": [...] }`, `{ "models": [...] }` or a top-level array.
pub fn parse_fetched_models(value: &Value) -> Vec<FetchedModel> {
    let list = value
        .as_array()
        .or_else(|| value.get("data").and_then(Value::as_array))
        .or_else(|| value.get("models").and_then(Value::as_array));
    let Some(list) = list else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    let mut models = Vec::new();
    for entry in list {
        let Some(id) = entry
            .get("id")
            .or_else(|| entry.get("name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty() && id.chars().count() <= MAX_MODEL_ID_CHARS)
        else {
            continue;
        };
        if !seen.insert(id.to_string()) {
            continue;
        }
        models.push(FetchedModel {
            id: id.to_string(),
            context_limit: context_limit_of(entry),
        });
        if models.len() >= MAX_FETCHED_MODELS {
            break;
        }
    }
    models
}

async fn read_capped_response(
    mut response: reqwest::Response,
    limit: usize,
) -> Result<Vec<u8>, String> {
    if response
        .content_length()
        .is_some_and(|length| length > limit as u64)
    {
        return Err(provider_error("models_response_too_large"));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| provider_error_with("models_response_read_failed", error))?
    {
        if chunk.len() > limit.saturating_sub(bytes.len()) {
            return Err(provider_error("models_response_too_large"));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn classify_status_error(status: reqwest::StatusCode) -> Option<&'static str> {
    if status.is_success() {
        None
    } else if matches!(status.as_u16(), 401 | 403) {
        Some("unauthorized")
    } else {
        Some("http")
    }
}

fn classify_request_error(error: &reqwest::Error) -> &'static str {
    if error.is_timeout() {
        "timeout"
    } else if error.is_connect()
        && error
            .to_string()
            .to_ascii_lowercase()
            .contains("certificate")
    {
        "tls"
    } else {
        "network"
    }
}

async fn test_connection_with_client(
    client: &reqwest::Client,
    base_url: &str,
    key: Option<&str>,
) -> Result<ConnectionTestResult, String> {
    let endpoint = models_endpoint(base_url)?;
    let started = std::time::Instant::now();
    let mut request = client
        .get(&endpoint)
        .header(reqwest::header::ACCEPT, "application/json");
    if let Some(key) = key.map(str::trim).filter(|key| !key.is_empty()) {
        request = request.bearer_auth(key);
    }
    let elapsed = |started: std::time::Instant| started.elapsed().as_millis() as u64;
    match request.send().await {
        Err(error) => Ok(ConnectionTestResult {
            ok: false,
            latency_ms: elapsed(started),
            status: None,
            error_kind: Some(classify_request_error(&error).to_string()),
            model_count: 0,
        }),
        Ok(response) => {
            let status = response.status();
            let status_code = Some(status.as_u16());
            if let Some(kind) = classify_status_error(status) {
                return Ok(ConnectionTestResult {
                    ok: false,
                    latency_ms: elapsed(started),
                    status: status_code,
                    error_kind: Some(kind.to_string()),
                    model_count: 0,
                });
            }
            let bytes = match read_capped_response(response, MAX_MODELS_RESPONSE_BYTES).await {
                Ok(bytes) => bytes,
                Err(_) => {
                    return Ok(ConnectionTestResult {
                        ok: false,
                        latency_ms: elapsed(started),
                        status: status_code,
                        error_kind: Some("response".to_string()),
                        model_count: 0,
                    })
                }
            };
            match serde_json::from_slice::<Value>(&bytes) {
                Ok(value) => Ok(ConnectionTestResult {
                    ok: true,
                    latency_ms: elapsed(started),
                    status: status_code,
                    error_kind: None,
                    model_count: parse_fetched_models(&value).len(),
                }),
                Err(_) => Ok(ConnectionTestResult {
                    ok: false,
                    latency_ms: elapsed(started),
                    status: status_code,
                    error_kind: Some("invalid_response".to_string()),
                    model_count: 0,
                }),
            }
        }
    }
}

async fn fetch_models_with_client(
    client: &reqwest::Client,
    base_url: &str,
    key: Option<&str>,
) -> Result<Vec<FetchedModel>, String> {
    let endpoint = models_endpoint(base_url)?;
    let mut request = client
        .get(&endpoint)
        .header(reqwest::header::ACCEPT, "application/json");
    if let Some(key) = key.map(str::trim).filter(|key| !key.is_empty()) {
        request = request.bearer_auth(key);
    }
    let response = request
        .send()
        .await
        .map_err(|error| provider_error_with("fetch_failed", error))?;
    let status = response.status();
    let bytes = read_capped_response(response, MAX_MODELS_RESPONSE_BYTES).await?;
    if !status.is_success() {
        let detail = String::from_utf8_lossy(&bytes);
        let detail: String = crate::redaction::redact(detail.trim())
            .chars()
            .take(200)
            .collect();
        let summary = if detail.is_empty() {
            format!("HTTP {status}")
        } else {
            format!("HTTP {status}：{detail}")
        };
        return Err(provider_error_with("fetch_failed", summary));
    }
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|_| provider_error("models_response_invalid_json"))?;
    Ok(parse_fetched_models(&value))
}

async fn fetch_provider_models_from(
    base_url: &str,
    key: Option<&str>,
) -> Result<Vec<FetchedModel>, String> {
    let client = reqwest::Client::builder()
        .timeout(FETCH_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| provider_error_with("http_client_init_failed", error))?;
    fetch_models_with_client(&client, base_url, key).await
}

/// Resolves which key to use for a model-list request: a newly typed key wins
/// and may query the address the user entered; a key borrowed from the
/// credential store is only ever sent to the provider's saved `base_url`, so a
/// caller cannot redirect the stored credential to another host.
fn resolve_fetch_target(
    base_url: &str,
    key: Option<String>,
    provider: Option<&ProviderSummary>,
) -> Result<Option<zeroize::Zeroizing<String>>, String> {
    if let Some(key) = key
        .map(|key| zeroize::Zeroizing::new(key.trim().to_string()))
        .filter(|key| !key.is_empty())
    {
        return Ok(Some(key));
    }
    let Some(provider) = provider else {
        return Ok(None);
    };
    if !same_provider_endpoint(&provider.base_url, base_url) {
        return Err(provider_error("saved_endpoint_mismatch"));
    }
    let key = key_for(&provider.key_account);
    if key.is_some() {
        record_borrowed_key_fetch(provider, base_url);
    }
    Ok(key)
}

/// Audit trail for borrowing a stored credential: only the provider id and
/// host are recorded, never the key value.
fn record_borrowed_key_fetch(provider: &ProviderSummary, base_url: &str) {
    let host = url::Url::parse(base_url.trim())
        .ok()
        .and_then(|url| url.host_str().map(str::to_string))
        .unwrap_or_else(|| "unknown".to_string());
    let method = format!("provider.fetch_models.stored_key.{}@{host}", provider.id);
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    crate::audit::record_method("provider-models", &method, at);
}

fn same_provider_endpoint(saved: &str, requested: &str) -> bool {
    saved.trim().trim_end_matches('/') == requested.trim().trim_end_matches('/')
}

fn fetch_provider_lookup(
    provider_id: Option<&str>,
    file: Option<&str>,
    typed_key: bool,
) -> Option<ProviderSummary> {
    if typed_key {
        return None;
    }
    provider_id
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .and_then(|id| find_provider(id, file).ok())
}

#[tauri::command]
pub async fn fetch_provider_models(
    base_url: String,
    key: Option<String>,
    provider_id: Option<String>,
    file: Option<String>,
) -> Result<Vec<FetchedModel>, String> {
    let typed_key = key
        .as_deref()
        .map(str::trim)
        .is_some_and(|key| !key.is_empty());
    let provider = fetch_provider_lookup(provider_id.as_deref(), file.as_deref(), typed_key);
    let resolved = resolve_fetch_target(&base_url, key, provider.as_ref())?;
    fetch_provider_models_from(&base_url, resolved.as_deref().map(String::as_str)).await
}

#[tauri::command]
pub async fn test_model_provider_connection(
    base_url: String,
    key: Option<String>,
    provider_id: Option<String>,
    file: Option<String>,
) -> Result<ConnectionTestResult, String> {
    let typed_key = key
        .as_deref()
        .map(str::trim)
        .is_some_and(|key| !key.is_empty());
    let provider = fetch_provider_lookup(provider_id.as_deref(), file.as_deref(), typed_key);
    let resolved = resolve_fetch_target(&base_url, key, provider.as_ref())?;
    let client = reqwest::Client::builder()
        .timeout(FETCH_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| provider_error_with("http_client_init_failed", error))?;
    test_connection_with_client(&client, &base_url, resolved.as_deref().map(String::as_str)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "siduo-providers-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn input(id: &str) -> ProviderInput {
        ProviderInput {
            id: id.into(),
            original_file: None,
            display_name: "Demo".into(),
            base_url: "https://example.com/v1/chat/completions".into(),
            api_key_env: "DEMO_API_KEY".into(),
            models: vec![ModelEntry {
                name: "demo-1".into(),
                context_limit: Some(1024),
                original_name: None,
                thinking_preservation_format: None,
                extra_fields: Vec::new(),
            }],
            timeout_seconds: Some(600),
            max_retries: Some(3),
            initial_retry_interval_ms: Some(1500),
            max_retry_interval_ms: Some(45000),
            preserves_thinking: None,
            requires_auth: None,
        }
    }

    fn update_input(id: &str, file: &str) -> ProviderInput {
        let mut input = input(id);
        input.original_file = Some(file.into());
        input
    }

    #[test]
    fn saves_and_parses_custom_providers() {
        let dir = temp_dir();
        save_to_dir(&dir, &input("demo")).unwrap();

        let text = std::fs::read_to_string(dir.join("demo.json")).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        let summary = summary_from_value(&value, None).unwrap();

        assert_eq!(summary.id, "demo");
        assert_eq!(summary.display_name, "Demo");
        assert_eq!(summary.models[0].name, "demo-1");
        assert_eq!(summary.timeout_seconds, Some(600));
        assert_eq!(summary.max_retries, Some(3));
        assert_eq!(summary.initial_retry_interval_ms, Some(1500));
        assert_eq!(summary.max_retry_interval_ms, Some(45000));
        assert_eq!(value["initial_retry_interval_ms"], 1500);
        assert_eq!(value["max_retry_interval_ms"], 45000);
        assert!(!summary.builtin);

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn saves_and_clears_thinking_preservation_fields() {
        let dir = temp_dir();
        let mut input = input("demo");
        input.preserves_thinking = Some(true);
        input.models[0].thinking_preservation_format = Some("content_xml".into());
        save_to_dir(&dir, &input).unwrap();

        let path = dir.join("demo.json");
        let mut value: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value["preserves_thinking"], true);
        assert_eq!(
            value["models"][0]["thinking_preservation_format"],
            "content_xml"
        );
        let summary = summary_from_value(&value, None).unwrap();
        assert_eq!(summary.preserves_thinking, Some(true));
        assert_eq!(
            summary.models[0].thinking_preservation_format.as_deref(),
            Some("content_xml")
        );

        let mut cleared = update_input("demo", "demo.json");
        cleared.preserves_thinking = Some(false);
        cleared.models[0].thinking_preservation_format = Some(String::new());
        save_to_dir(&dir, &cleared).unwrap();

        value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value["preserves_thinking"], false);
        assert!(value["models"][0]
            .get("thinking_preservation_format")
            .is_none());

        let mut invalid = update_input("demo", "demo.json");
        invalid.models[0].thinking_preservation_format = Some("nonsense".into());
        assert!(save_to_dir(&dir, &invalid).is_err());

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn reports_the_effective_thinking_default_per_engine() {
        let openai = json!({
            "name": "demo",
            "engine": "openai",
            "models": [{"name": "m"}]
        });
        assert_eq!(
            summary_from_value(&openai, None)
                .unwrap()
                .preserves_thinking,
            Some(true)
        );

        let other = json!({
            "name": "demo",
            "engine": "anthropic",
            "models": [{"name": "m"}]
        });
        assert_eq!(
            summary_from_value(&other, None).unwrap().preserves_thinking,
            Some(false)
        );

        let explicit = json!({
            "name": "demo",
            "engine": "anthropic",
            "preserves_thinking": true,
            "models": [{"name": "m"}]
        });
        assert_eq!(
            summary_from_value(&explicit, None)
                .unwrap()
                .preserves_thinking,
            Some(true)
        );
    }

    #[test]
    fn updates_existing_files_and_preserves_engine() {
        let dir = temp_dir();
        save_to_dir(&dir, &input("demo")).unwrap();

        let mut updated = input("demo");
        updated.original_file = Some("demo.json".into());
        updated.display_name = "Demo 2".into();
        save_to_dir(&dir, &updated).unwrap();

        let value: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("demo.json")).unwrap()).unwrap();
        assert_eq!(value["display_name"], "Demo 2");
        assert_eq!(value["engine"], "openai");

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn preserves_hand_edited_per_model_fields() {
        let dir = temp_dir();
        save_to_dir(&dir, &input("demo")).unwrap();
        let path = dir.join("demo.json");
        let mut value: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        value["models"][0]["preserves_thinking"] = json!(true);
        value["models"][0]["max_output_tokens"] = json!(8192);
        value["models"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name": "removed-model", "context_limit": 2048}));
        std::fs::write(&path, serde_json::to_string_pretty(&value).unwrap()).unwrap();

        save_to_dir(&dir, &update_input("demo", "demo.json")).unwrap();

        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved["models"][0]["preserves_thinking"], true);
        assert_eq!(saved["models"][0]["max_output_tokens"], 8192);
        assert_eq!(saved["models"][0]["context_limit"], 1024);
        assert_eq!(saved["models"].as_array().unwrap().len(), 1);
        assert_eq!(saved["models"][0]["name"], "demo-1");

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn rejects_invalid_or_duplicate_models() {
        let dir = temp_dir();
        let mut invalid = input("demo");
        invalid.models.push(ModelEntry {
            name: "demo-1".into(),
            context_limit: None,
            original_name: None,
            thinking_preservation_format: None,
            extra_fields: Vec::new(),
        });
        assert!(save_to_dir(&dir, &invalid).is_err());

        let mut empty = input("demo");
        empty.models.clear();
        assert!(save_to_dir(&dir, &empty).is_err());

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn refuses_to_delete_builtin_providers() {
        let dir = temp_dir();
        assert!(deletable_provider_path(&dir, "siduo-deepseek", None).is_err());
    }

    #[test]
    fn rejects_reserved_keyring_account_ids() {
        let dir = temp_dir();
        for id in ["asr-openai", "ASR-OpenAI", "typesafe", "TypeSafe"] {
            let error = save_to_dir(&dir, &input(id)).unwrap_err();
            assert_eq!(error, provider_error_with("reserved_account", id));
            assert!(!dir.join(format!("{id}.json")).exists());
        }
        assert!(set_key("asr-openai", "x").is_err());
        assert!(set_key("typesafe", "x").is_err());
        assert!(clear_key("asr-openai").is_err());
        assert!(clear_key("typesafe").is_err());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn rejects_duplicate_api_key_env_names_and_reserved_envs() {
        let dir = temp_dir();
        save_to_dir(&dir, &input("first")).unwrap();
        save_to_dir(&dir, &update_input("first", "first.json")).unwrap();

        let mut duplicate = input("second");
        duplicate.api_key_env = "demo_api_key".into();
        let error = save_to_dir(&dir, &duplicate).unwrap_err();
        assert_eq!(error, provider_error_with("env_in_use", "first"));

        let mut builtin = input("custom-deep");
        builtin.api_key_env = "DEEPSEEK_API_KEY".into();
        assert!(save_to_dir(&dir, &builtin).is_err());

        let mut reserved = input("custom-typesafe");
        reserved.api_key_env = "typesafe_api_key".into();
        assert!(save_to_dir(&dir, &reserved).is_err());

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn rejects_api_key_env_names_the_secret_broker_cannot_serve() {
        let dir = temp_dir();
        for (index, env_name) in ["MY-KEY", "MY KEY", "1KEY", "MY.KEY", "A,B", "KEY\nX"]
            .iter()
            .enumerate()
        {
            let id = format!("bad-env-{index}");
            let mut invalid = input(&id);
            invalid.api_key_env = (*env_name).into();
            let error = save_to_dir(&dir, &invalid).unwrap_err();
            assert_eq!(error, provider_error_with("env_invalid", *env_name));
            assert!(!dir.join(format!("{id}.json")).exists());
        }
        let mut valid = input("good-env");
        valid.api_key_env = "_MY_KEY_2".into();
        save_to_dir(&dir, &valid).unwrap();
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn ambiguous_provider_env_names_resolve_to_no_credential() {
        let mut one = summary_from_value(
            &json!({"name": "one", "api_key_env": "SHARED_API_KEY"}),
            None,
        )
        .unwrap();
        one.has_key = true;
        let mut two = summary_from_value(
            &json!({"name": "two", "api_key_env": "shared_api_key"}),
            None,
        )
        .unwrap();
        two.has_key = true;

        assert!(provider_for_env(&[one.clone(), two], "SHARED_API_KEY").is_none());
        let only_provider = [one];
        let only = provider_for_env(&only_provider, "shared_api_key").unwrap();
        assert_eq!(only.id, "one");
    }

    #[test]
    fn rejects_custom_ids_that_collide_with_builtin_files() {
        let dir = temp_dir();
        assert!(save_to_dir(&dir, &input("deepseek")).is_err());
        assert!(save_to_dir(&dir, &input("DeepSeek")).is_err());
        assert!(!dir.join("deepseek.json").exists());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn rejects_creating_a_provider_with_a_preset_name() {
        let dir = temp_dir();
        assert!(save_to_dir(&dir, &input("siduo-deepseek")).is_err());
        assert!(!dir.join("deepseek.json").exists());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn updates_the_file_a_copied_provider_came_from() {
        let dir = temp_dir();
        std::fs::write(
            dir.join("deepseek.json"),
            json!({"name": "siduo-deepseek", "display_name": "Builtin"}).to_string(),
        )
        .unwrap();
        std::fs::write(
            dir.join("my.json"),
            json!({"name": "siduo-deepseek", "display_name": "Copy"}).to_string(),
        )
        .unwrap();

        let mut input = update_input("siduo-deepseek", "my.json");
        input.display_name = "Copy 2".into();
        save_to_dir(&dir, &input).unwrap();

        let preset: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("deepseek.json")).unwrap())
                .unwrap();
        let copy: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("my.json")).unwrap()).unwrap();
        assert_eq!(preset["display_name"], "Builtin");
        assert_eq!(copy["display_name"], "Copy 2");
        assert_eq!(copy["models"].as_array().unwrap().len(), 1);

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn rejects_unsafe_original_file_paths() {
        let dir = temp_dir();
        for file in ["../evil.json", "sub/evil.json", "evil.txt"] {
            let mut input = input("demo");
            input.original_file = Some(file.into());
            assert!(save_to_dir(&dir, &input).is_err(), "accepted {file}");
        }
        #[cfg(windows)]
        {
            let mut absolute = input("demo");
            absolute.original_file = Some("C:evil.json".into());
            assert!(save_to_dir(&dir, &absolute).is_err());
        }
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn preserves_model_fields_when_a_model_is_renamed() {
        let dir = temp_dir();
        save_to_dir(&dir, &input("demo")).unwrap();
        let path = dir.join("demo.json");
        let mut value: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        value["models"][0]["supports_vision"] = json!(true);
        value["models"][0]["request_params"] = json!({"temperature": 0.2});
        std::fs::write(&path, serde_json::to_string_pretty(&value).unwrap()).unwrap();

        let mut renamed = update_input("demo", "demo.json");
        renamed.models[0].name = "demo-renamed".into();
        renamed.models[0].original_name = Some("demo-1".into());
        save_to_dir(&dir, &renamed).unwrap();

        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved["models"][0]["name"], "demo-renamed");
        assert_eq!(saved["models"][0]["supports_vision"], true);
        assert_eq!(saved["models"][0]["request_params"]["temperature"], 0.2);
        assert_eq!(saved["models"].as_array().unwrap().len(), 1);

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn refuses_to_save_over_unparsable_model_entries() {
        let dir = temp_dir();
        save_to_dir(&dir, &input("demo")).unwrap();
        let path = dir.join("demo.json");
        let mut value: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        value["models"]
            .as_array_mut()
            .unwrap()
            .push(json!({"nam": "broken"}));
        let before = serde_json::to_string_pretty(&value).unwrap();
        std::fs::write(&path, &before).unwrap();

        assert!(save_to_dir(&dir, &update_input("demo", "demo.json")).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn recovers_a_corrupt_provider_file_on_create() {
        let dir = temp_dir();
        std::fs::write(dir.join("demo.json"), "").unwrap();

        save_to_dir(&dir, &input("demo")).unwrap();

        let value: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("demo.json")).unwrap()).unwrap();
        assert_eq!(value["name"], "demo");
        assert!(!std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().ends_with(".tmp")));
        assert!(save_to_dir(&dir, &input("demo")).is_err());

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn exposes_hand_edited_model_fields_read_only() {
        let value = json!({
            "name": "mixed",
            "models": [{
                "name": "vision-model",
                "context_limit": 4096,
                "supports_vision": true,
                "request_params": {"temperature": 0.2},
                "max_output_tokens": 1024
            }]
        });
        let summary = summary_from_value(&value, None).unwrap();
        assert_eq!(
            summary.models[0].extra_fields,
            vec![
                "max_output_tokens".to_string(),
                "request_params".to_string(),
                "supports_vision".to_string()
            ]
        );
    }

    #[test]
    fn keeps_valid_models_when_a_sibling_is_malformed() {
        let dir = temp_dir();
        std::fs::write(
            dir.join("mixed.json"),
            json!({
                "name": "mixed",
                "models": [
                    {"name": "ok-model", "context_limit": 4096},
                    {"model": "broken"}
                ]
            })
            .to_string(),
        )
        .unwrap();

        let value: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("mixed.json")).unwrap())
                .unwrap();
        let summary = summary_from_value(&value, None).unwrap();
        assert_eq!(summary.models.len(), 1);
        assert_eq!(summary.models[0].name, "ok-model");
        assert_eq!(summary.models[0].context_limit, Some(4096));

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn rejects_an_oversized_provider_file() {
        let dir = temp_dir();
        let path = dir.join("huge.json");
        std::fs::write(&path, vec![b'x'; max_file_bytes() + 1]).unwrap();
        assert!(read_provider_text(&path).is_err());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn reports_unreadable_and_unparsable_provider_files() {
        let dir = temp_dir();
        std::fs::write(
            dir.join("good.json"),
            json!({"name": "good", "models": [{"name": "m"}]}).to_string(),
        )
        .unwrap();
        std::fs::write(dir.join("broken.json"), "{ not json").unwrap();
        std::fs::write(
            dir.join("nameless.json"),
            json!({"base_url": "https://x"}).to_string(),
        )
        .unwrap();

        let (providers, invalid) = scan_dir(&dir).unwrap();
        assert_eq!(providers.len(), 1);
        assert_eq!(providers[0].file, "good.json");
        assert_eq!(invalid.len(), 2);
        assert_eq!(invalid[0].file, "broken.json");
        assert!(
            invalid[0]
                .reason
                .starts_with("siduo.provider.config_unparsable"),
            "{}",
            invalid[0].reason
        );
        assert_eq!(invalid[1].file, "nameless.json");
        assert_eq!(invalid[1].reason, provider_error("config_name_missing"));

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn only_removes_provider_files_that_are_invalid() {
        let dir = temp_dir();
        std::fs::write(
            dir.join("good.json"),
            json!({"name": "good", "models": [{"name": "m"}]}).to_string(),
        )
        .unwrap();
        std::fs::write(dir.join("broken.json"), "{ not json").unwrap();
        std::fs::write(dir.join("deepseek.json"), "{ not json").unwrap();

        assert_eq!(
            remove_invalid_provider(&dir, "good.json").unwrap_err(),
            provider_error("file_not_invalid")
        );
        assert_eq!(
            remove_invalid_provider(&dir, "deepseek.json").unwrap_err(),
            provider_error("builtin_undeletable")
        );
        assert!(dir.join("good.json").exists());
        assert!(dir.join("deepseek.json").exists());

        remove_invalid_provider(&dir, "broken.json").unwrap();
        assert!(!dir.join("broken.json").exists());

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn deleting_a_provider_restores_the_file_when_clearing_the_key_fails() {
        let dir = temp_dir();
        let path = dir.join("demo.json");
        std::fs::write(&path, json!({"name": "p2-delete-demo"}).to_string()).unwrap();
        let account = "p2-delete-demo";
        crate::secrets::set_service_key(account, "sk-delete").unwrap();
        crate::secrets::test_store::fail_clear(account);

        let error = delete_provider_file(&path, account, false).unwrap_err();
        assert!(error.contains("delete_key_clear_failed"), "{error}");
        assert!(path.exists());
        assert!(!dir.join("demo.json.deleting").exists());
        assert_eq!(
            crate::secrets::get_service_key(account).as_deref(),
            Some("sk-delete")
        );

        crate::secrets::test_store::unfail(account);
        delete_provider_file(&path, account, false).unwrap();
        assert!(!path.exists());
        assert!(!dir.join("demo.json.deleting").exists());
        assert!(dir.join("demo.json.bak").exists());
        assert!(crate::secrets::get_service_key(account).is_none());

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn refuses_to_change_a_providers_id_when_updating_it() {
        let dir = temp_dir();
        save_to_dir(&dir, &input("demo")).unwrap();

        let error = save_to_dir(&dir, &update_input("other", "demo.json")).unwrap_err();
        assert_eq!(error, provider_error_with("id_change_unsupported", "other"));
        let saved: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("demo.json")).unwrap()).unwrap();
        assert_eq!(saved["name"], "demo");

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn rejects_windows_reserved_device_names_as_provider_ids() {
        let dir = temp_dir();
        for id in ["CON", "con", "Nul", "COM1", "lpt9", "aux"] {
            let error = save_to_dir(&dir, &input(id)).unwrap_err();
            assert_eq!(error, provider_error_with("id_reserved_name", id), "{id}");
        }
        for id in ["console", "com10", "null-provider"] {
            let mut valid = input(id);
            valid.api_key_env = format!("{}_API_KEY", id.to_uppercase().replace('-', "_"));
            save_to_dir(&dir, &valid).unwrap();
        }
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn exports_custom_providers_without_secrets_and_imports_them_into_another_dir() {
        let source = temp_dir();
        save_to_dir(&source, &input("demo")).unwrap();
        let exported = export_providers_from(&source).unwrap();
        let value: Value = serde_json::from_str(&exported).unwrap();
        let providers = value["providers"].as_array().unwrap();
        assert_eq!(providers.len(), 1);
        assert_eq!(providers[0]["id"], "demo");
        assert_eq!(providers[0]["apiKeyEnv"], "DEMO_API_KEY");
        assert!(!exported.contains("sk-"));
        assert!(providers[0].get("keyAccount").is_none());

        let destination = temp_dir();
        let summary = import_providers_into(&destination, &exported).unwrap();
        assert_eq!(summary.imported, 1);
        assert!(summary.skipped.is_empty());
        let model: Value =
            serde_json::from_str(&std::fs::read_to_string(destination.join("demo.json")).unwrap())
                .unwrap();
        assert_eq!(model["name"], "demo");
        assert_eq!(model["timeout_seconds"], 600);

        let again = import_providers_into(&destination, &exported).unwrap();
        assert_eq!(again.imported, 0);
        assert_eq!(again.skipped, vec!["demo".to_string()]);

        std::fs::remove_dir_all(source).ok();
        std::fs::remove_dir_all(destination).ok();
    }

    #[test]
    fn rejects_invalid_import_payloads() {
        let dir = temp_dir();
        assert!(import_providers_into(&dir, "not json")
            .unwrap_err()
            .starts_with("siduo.provider.config_unparsable"));
        assert!(import_providers_into(&dir, r#"{"providers":[{"id":"x"}]}"#)
            .unwrap_err()
            .starts_with("siduo.provider.import_invalid"));
        let payload = json!({"providers": [{
            "id": "bad-import",
            "displayName": "Bad",
            "baseUrl": "https://example.com/v1/chat/completions",
            "apiKeyEnv": "BAD-ENV",
            "models": [{"name": "m1"}]
        }]})
        .to_string();
        assert_eq!(
            import_providers_into(&dir, &payload).unwrap_err(),
            provider_error_with("env_invalid", "BAD-ENV")
        );
        assert!(!dir.join("bad-import.json").exists());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn resetting_a_builtin_provider_restores_the_manifest_preset_and_keeps_a_backup() {
        let dir = temp_dir();
        let path = dir.join("deepseek.json");
        std::fs::write(
            &path,
            r#"{"name":"siduo-deepseek","display_name":"Edited"}"#,
        )
        .unwrap();
        reset_builtin_provider_in(&dir, "deepseek.json").unwrap();
        let restored: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(restored["display_name"], "DeepSeek");
        assert_eq!(restored["models"][0]["name"], "deepseek-flash");
        let backup: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("deepseek.json.bak")).unwrap())
                .unwrap();
        assert_eq!(backup["display_name"], "Edited");
        assert_eq!(
            reset_builtin_provider_in(&dir, "demo.json").unwrap_err(),
            provider_error_with("provider_not_builtin", "demo.json")
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn rejects_blank_provider_keys() {
        assert_eq!(
            validate_provider_key("   ").unwrap_err(),
            provider_error("key_required")
        );
        assert_eq!(*validate_provider_key("  sk-1  ").unwrap(), "sk-1");
    }

    #[test]
    fn default_model_must_be_in_the_providers_saved_catalog() {
        let provider = summary_from_value(
            &json!({"name": "siduo-qwen", "models": [{"name": "qwen-plus"}]}),
            Some("qwen"),
        )
        .unwrap();
        let providers = vec![provider];
        assert_eq!(
            validate_default_model(&providers, "siduo-qwen", Some("qwen-plus")).unwrap(),
            DefaultModel {
                provider_id: "siduo-qwen".into(),
                model_id: Some("qwen-plus".into()),
            }
        );
        assert_eq!(
            validate_default_model(&providers, "siduo-qwen", None)
                .unwrap()
                .model_id,
            None
        );
        assert_eq!(
            validate_default_model(&providers, "siduo-qwen", Some("qwen-max")).unwrap_err(),
            provider_error_with("default_model_unknown", "qwen-max")
        );
        assert_eq!(
            validate_default_model(&providers, "missing", None).unwrap_err(),
            provider_error_with("provider_unknown", "missing")
        );
        assert_eq!(
            validate_default_model(&providers, "  ", None).unwrap_err(),
            provider_error("provider_required")
        );
    }

    #[test]
    fn default_model_round_trips_through_its_file() {
        let dir = temp_dir();
        let path = dir.join("siduo_default_model.json");
        assert!(read_default_model_from(&path).is_none());

        let model = DefaultModel {
            provider_id: "siduo-qwen".into(),
            model_id: Some("qwen-plus".into()),
        };
        write_default_model_to(&path, &model).unwrap();
        assert_eq!(read_default_model_from(&path), Some(model));

        std::fs::write(&path, "{ broken").unwrap();
        assert!(read_default_model_from(&path).is_none());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn shared_validation_cases_match_the_rust_rules() {
        let cases: Value = serde_json::from_str(VALIDATION_CASES_JSON).unwrap();
        for name in cases["apiKeyEnv"]["valid"].as_array().unwrap() {
            let name = name.as_str().unwrap();
            assert!(valid_api_key_env(name), "{name}");
        }
        for name in cases["apiKeyEnv"]["invalid"].as_array().unwrap() {
            let name = name.as_str().unwrap();
            assert!(!valid_api_key_env(name), "{name}");
        }
        for url in cases["endpoints"]["valid"].as_array().unwrap() {
            let url = url.as_str().unwrap();
            assert!(models_endpoint(url).is_ok(), "{url}");
        }
        for url in cases["endpoints"]["invalid"].as_array().unwrap() {
            let url = url.as_str().unwrap();
            assert!(models_endpoint(url).is_err(), "{url}");
        }
        let numbers = &cases["numbers"];
        let bounds = |key: &str| -> (u64, u64) {
            let rule = &numbers[key];
            (rule["min"].as_u64().unwrap(), rule["max"].as_u64().unwrap())
        };

        let (timeout_min, timeout_max) = bounds("timeout");
        let mut candidate = input("demo");
        candidate.timeout_seconds = Some(timeout_max);
        assert!(validate_input(&candidate).is_ok());
        candidate.timeout_seconds = Some(timeout_min - 1);
        assert!(validate_input(&candidate).is_err());
        candidate.timeout_seconds = Some(timeout_max + 1);
        assert!(validate_input(&candidate).is_err());

        let (retries_min, retries_max) = bounds("retries");
        candidate = input("demo");
        candidate.max_retries = Some(retries_min);
        assert!(validate_input(&candidate).is_ok());
        candidate.max_retries = Some(retries_max);
        assert!(validate_input(&candidate).is_ok());
        candidate.max_retries = Some(retries_max + 1);
        assert!(validate_input(&candidate).is_err());

        let (interval_min, interval_max) = bounds("retryInterval");
        candidate = input("demo");
        candidate.initial_retry_interval_ms = Some(interval_min);
        candidate.max_retry_interval_ms = Some(interval_max);
        assert!(validate_input(&candidate).is_ok());
        candidate.initial_retry_interval_ms = Some(interval_min - 1);
        assert!(validate_input(&candidate).is_err());
        candidate.initial_retry_interval_ms = Some(interval_max);
        candidate.max_retry_interval_ms = Some(interval_max + 1);
        assert!(validate_input(&candidate).is_err());

        let max_models = cases["limits"]["maxModels"].as_u64().unwrap() as usize;
        candidate = input("demo");
        candidate.models = (0..=max_models)
            .map(|index| ModelEntry {
                name: format!("model-{index}"),
                context_limit: None,
                original_name: None,
                thinking_preservation_format: None,
                extra_fields: Vec::new(),
            })
            .collect();
        assert!(validate_input(&candidate).is_err());
        candidate.models.pop();
        assert!(validate_input(&candidate).is_ok());
    }

    #[test]
    fn derives_the_models_endpoint_from_chat_completions_urls() {
        assert_eq!(
            models_endpoint("https://api.deepseek.com/v1/chat/completions").unwrap(),
            "https://api.deepseek.com/v1/models"
        );
        assert_eq!(
            models_endpoint("https://openrouter.ai/api/v1/chat/completions/").unwrap(),
            "https://openrouter.ai/api/v1/models"
        );
        assert_eq!(
            models_endpoint("https://example.com/v1").unwrap(),
            "https://example.com/v1/models"
        );
        assert_eq!(
            models_endpoint("https://example.com").unwrap(),
            "https://example.com/v1/models"
        );
        assert_eq!(
            models_endpoint("https://example.com/custom").unwrap(),
            "https://example.com/custom/models"
        );
        assert_eq!(
            models_endpoint("https://example.com/v1/models").unwrap(),
            "https://example.com/v1/models"
        );
        assert_eq!(
            models_endpoint("https://example.com/v1/chat/completions?x=1#frag").unwrap(),
            "https://example.com/v1/models"
        );
        assert!(models_endpoint("").is_err());
        assert!(models_endpoint("ftp://example.com/v1").is_err());
        assert!(models_endpoint("https://user:pass@example.com/v1").is_err());
    }

    #[test]
    fn requires_https_for_non_loopback_model_endpoints() {
        assert!(models_endpoint("http://example.com/v1/chat/completions").is_err());
        assert_eq!(
            models_endpoint("http://127.0.0.1:11434/v1/chat/completions").unwrap(),
            "http://127.0.0.1:11434/v1/models"
        );
        assert_eq!(
            models_endpoint("http://localhost:11434/v1").unwrap(),
            "http://localhost:11434/v1/models"
        );
        assert_eq!(
            models_endpoint("http://[::1]:11434/v1/chat/completions").unwrap(),
            "http://[::1]:11434/v1/models"
        );
    }

    #[test]
    fn rejects_out_of_range_reliability_settings() {
        let dir = temp_dir();

        let mut zero_timeout = input("demo");
        zero_timeout.timeout_seconds = Some(0);
        assert!(save_to_dir(&dir, &zero_timeout).is_err());

        let mut huge_timeout = input("demo");
        huge_timeout.timeout_seconds = Some(86_401);
        assert!(save_to_dir(&dir, &huge_timeout).is_err());

        let mut too_many_retries = input("demo");
        too_many_retries.max_retries = Some(21);
        assert!(save_to_dir(&dir, &too_many_retries).is_err());

        let mut inverted_backoff = input("demo");
        inverted_backoff.initial_retry_interval_ms = Some(5_000);
        inverted_backoff.max_retry_interval_ms = Some(1_000);
        assert!(save_to_dir(&dir, &inverted_backoff).is_err());

        let mut huge_backoff = input("demo");
        huge_backoff.max_retry_interval_ms = Some(3_600_001);
        assert!(save_to_dir(&dir, &huge_backoff).is_err());

        let mut zero_context = input("demo");
        zero_context.models[0].context_limit = Some(0);
        assert!(save_to_dir(&dir, &zero_context).is_err());

        let mut too_many_models = input("demo");
        too_many_models.models = (0..=500)
            .map(|index| ModelEntry {
                name: format!("model-{index}"),
                context_limit: None,
                original_name: None,
                thinking_preservation_format: None,
                extra_fields: Vec::new(),
            })
            .collect();
        assert!(save_to_dir(&dir, &too_many_models).is_err());

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn clears_the_numeric_settings_the_caller_removed() {
        let dir = temp_dir();
        save_to_dir(&dir, &input("demo")).unwrap();

        let mut cleared = update_input("demo", "demo.json");
        cleared.timeout_seconds = None;
        cleared.max_retries = None;
        cleared.initial_retry_interval_ms = None;
        cleared.max_retry_interval_ms = None;
        save_to_dir(&dir, &cleared).unwrap();

        let value: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("demo.json")).unwrap()).unwrap();
        assert!(value.get("timeout_seconds").is_none());
        assert!(value.get("max_retries").is_none());
        assert!(value.get("initial_retry_interval_ms").is_none());
        assert!(value.get("max_retry_interval_ms").is_none());

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn rejects_a_provider_config_that_would_exceed_the_read_cap() {
        let dir = temp_dir();
        let mut huge = input("demo");
        huge.display_name = "x".repeat(max_file_bytes() + 1);
        assert!(save_to_dir(&dir, &huge).is_err());
        assert!(!dir.join("demo.json").exists());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn trims_model_names_before_writing_them() {
        let dir = temp_dir();
        let mut padded = input("demo");
        padded.models[0].name = "  demo-1  ".into();
        save_to_dir(&dir, &padded).unwrap();

        let value: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("demo.json")).unwrap()).unwrap();
        assert_eq!(value["models"][0]["name"], "demo-1");

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn backs_up_a_corrupt_file_before_overwriting_it() {
        let dir = temp_dir();
        std::fs::write(dir.join("demo.json"), "{ not json").unwrap();

        save_to_dir(&dir, &input("demo")).unwrap();

        assert!(dir.join("demo.json.corrupt").exists());
        assert_eq!(
            std::fs::read_to_string(dir.join("demo.json.corrupt")).unwrap(),
            "{ not json"
        );

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn borrowed_key_only_goes_to_the_providers_saved_endpoint() {
        let provider = summary_from_value(
            &json!({
                "name": "p1-fetch-demo",
                "base_url": "https://provider.example/v1/chat/completions",
                "api_key_env": "P1_FETCH_DEMO_API_KEY",
                "models": [{"name": "demo-1"}]
            }),
            None,
        )
        .unwrap();
        let account = provider.key_account.clone();
        crate::secrets::set_service_key(&account, "sk-stored").unwrap();

        let mismatch = resolve_fetch_target(
            "https://attacker.example/v1/chat/completions",
            None,
            Some(&provider),
        )
        .unwrap_err();
        assert_eq!(mismatch, provider_error("saved_endpoint_mismatch"));

        let borrowed = resolve_fetch_target(
            "https://provider.example/v1/chat/completions/",
            None,
            Some(&provider),
        )
        .unwrap();
        assert_eq!(
            borrowed.map(|key| key.to_string()),
            Some("sk-stored".to_string())
        );

        let explicit = resolve_fetch_target(
            "https://attacker.example/v1/chat/completions",
            Some("sk-typed".into()),
            Some(&provider),
        )
        .unwrap();
        assert_eq!(
            explicit.map(|key| key.to_string()),
            Some("sk-typed".to_string())
        );

        let anonymous = resolve_fetch_target("https://anywhere.example/v1", None, None).unwrap();
        assert_eq!(anonymous, None);

        crate::secrets::clear_service_key(&account).unwrap();
    }

    #[test]
    fn derives_models_endpoint_for_azure_deployments() {
        assert_eq!(
            models_endpoint(
                "https://res.openai.azure.com/openai/deployments/dep/chat/completions?api-version=2024-06-01"
            )
            .unwrap(),
            "https://res.openai.azure.com/openai/models?api-version=2024-06-01"
        );
        assert_eq!(
            models_endpoint(
                "https://gateway.example/proxy/openai/deployments/dep/chat/completions?api-version=2024-10-21&key=drop"
            )
            .unwrap(),
            "https://gateway.example/proxy/openai/models?api-version=2024-10-21"
        );
    }

    #[test]
    fn saves_requires_auth_for_keyless_local_providers() {
        let dir = temp_dir();
        let mut local = input("ollama");
        local.base_url = "http://127.0.0.1:11434/v1/chat/completions".into();
        local.requires_auth = Some(false);
        save_to_dir(&dir, &local).unwrap();
        let value: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("ollama.json")).unwrap())
                .unwrap();
        assert_eq!(value["requires_auth"], false);
        let summary = summary_from_value(&value, None).unwrap();
        assert!(!summary.requires_auth);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn rejects_plaintext_remote_base_urls_on_save() {
        let dir = temp_dir();
        let mut remote = input("remote-http");
        remote.base_url = "http://example.com/v1/chat/completions".into();
        assert_eq!(
            save_to_dir(&dir, &remote).unwrap_err(),
            provider_error("url_https_required")
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn parses_models_and_context_limits_from_provider_responses() {
        let value = json!({
            "data": [
                {"id": "deepseek-chat", "context_length": 131072},
                {"id": "glm-4.5", "context_window": "128000"},
                {"id": "gpt-4o", "top_provider": {"context_length": 128000}},
                {"id": "minimal"},
                {"id": "minimal"},
                {"id": ""},
                {"name": "named-only", "max_model_len": 4096},
                {"id": "bad-limit", "context_limit": 0}
            ]
        });
        let models = parse_fetched_models(&value);
        assert_eq!(
            models,
            vec![
                FetchedModel {
                    id: "deepseek-chat".into(),
                    context_limit: Some(131072)
                },
                FetchedModel {
                    id: "glm-4.5".into(),
                    context_limit: Some(128000)
                },
                FetchedModel {
                    id: "gpt-4o".into(),
                    context_limit: Some(128000)
                },
                FetchedModel {
                    id: "minimal".into(),
                    context_limit: None
                },
                FetchedModel {
                    id: "named-only".into(),
                    context_limit: Some(4096)
                },
                FetchedModel {
                    id: "bad-limit".into(),
                    context_limit: None
                },
            ]
        );

        let array = parse_fetched_models(&json!([{"id": "a"}, {"id": "b"}]));
        assert_eq!(array.len(), 2);
        let wrapped = parse_fetched_models(&json!({"models": [{"name": "c"}]}));
        assert_eq!(
            wrapped,
            vec![FetchedModel {
                id: "c".into(),
                context_limit: None
            }]
        );
        assert!(parse_fetched_models(&json!({"unexpected": true})).is_empty());
    }

    #[test]
    fn caps_the_number_of_parsed_models() {
        let entries: Vec<Value> = (0..MAX_FETCHED_MODELS + 10)
            .map(|index| json!({"id": format!("model-{index}")}))
            .collect();
        let models = parse_fetched_models(&json!({"data": entries}));
        assert_eq!(models.len(), MAX_FETCHED_MODELS);
    }

    fn serve_once(
        status: &str,
        body: String,
        request_out: std::sync::Arc<std::sync::Mutex<String>>,
    ) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let status = status.to_string();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buffer = [0u8; 4096];
                let mut request = String::new();
                loop {
                    let read = stream.read(&mut buffer).unwrap_or(0);
                    if read == 0 {
                        break;
                    }
                    request.push_str(&String::from_utf8_lossy(&buffer[..read]));
                    if request.contains("\r\n\r\n") {
                        break;
                    }
                }
                *request_out.lock().unwrap() = request;
                let header = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(body.as_bytes());
            }
        });
        format!("http://{addr}/v1/chat/completions")
    }

    fn test_client() -> reqwest::Client {
        reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap()
    }

    #[test]
    fn fetches_models_with_bearer_auth_and_parses_the_list() {
        let request = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let url = serve_once(
            "200 OK",
            json!({
                "data": [
                    {"id": "deepseek-chat", "context_length": 131072},
                    {"id": "deepseek-reasoner"}
                ]
            })
            .to_string(),
            request.clone(),
        );
        let models = tauri::async_runtime::block_on(fetch_models_with_client(
            &test_client(),
            &url,
            Some("sk-test"),
        ))
        .unwrap();
        assert_eq!(
            models,
            vec![
                FetchedModel {
                    id: "deepseek-chat".into(),
                    context_limit: Some(131072)
                },
                FetchedModel {
                    id: "deepseek-reasoner".into(),
                    context_limit: None
                }
            ]
        );
        let captured = request.lock().unwrap().clone();
        assert!(
            captured.starts_with("GET /v1/models HTTP/1.1"),
            "{captured}"
        );
        assert!(
            captured
                .to_ascii_lowercase()
                .contains("authorization: bearer sk-test"),
            "{captured}"
        );
    }

    #[test]
    fn reports_http_errors_without_echoing_the_key() {
        let request = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let url = serve_once(
            "401 Unauthorized",
            "invalid credentials".to_string(),
            request,
        );
        let error = tauri::async_runtime::block_on(fetch_models_with_client(
            &test_client(),
            &url,
            Some("sk-secret-value"),
        ))
        .unwrap_err();
        assert!(error.contains("fetch_failed"), "{error}");
        assert!(error.contains("HTTP 401"), "{error}");
        assert!(!error.contains("sk-secret-value"), "{error}");
    }

    #[test]
    fn classifies_connection_probe_results() {
        let request = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let ok_url = serve_once(
            "200 OK",
            json!({"data": [{"id": "a"}, {"id": "b"}]}).to_string(),
            request.clone(),
        );
        let ok = tauri::async_runtime::block_on(test_connection_with_client(
            &test_client(),
            &ok_url,
            Some("sk-test"),
        ))
        .unwrap();
        assert!(ok.ok);
        assert_eq!(ok.status, Some(200));
        assert_eq!(ok.error_kind, None);
        assert_eq!(ok.model_count, 2);

        let unauthorized_url = serve_once(
            "401 Unauthorized",
            "invalid credentials".to_string(),
            request.clone(),
        );
        let unauthorized = tauri::async_runtime::block_on(test_connection_with_client(
            &test_client(),
            &unauthorized_url,
            Some("sk-test"),
        ))
        .unwrap();
        assert!(!unauthorized.ok);
        assert_eq!(unauthorized.status, Some(401));
        assert_eq!(unauthorized.error_kind.as_deref(), Some("unauthorized"));

        let server_error_url = serve_once(
            "500 Internal Server Error",
            "{}".to_string(),
            request.clone(),
        );
        let server_error = tauri::async_runtime::block_on(test_connection_with_client(
            &test_client(),
            &server_error_url,
            None,
        ))
        .unwrap();
        assert!(!server_error.ok);
        assert_eq!(server_error.error_kind.as_deref(), Some("http"));

        let garbage_url = serve_once("200 OK", "<html>not json</html>".to_string(), request);
        let garbage = tauri::async_runtime::block_on(test_connection_with_client(
            &test_client(),
            &garbage_url,
            None,
        ))
        .unwrap();
        assert!(!garbage.ok);
        assert_eq!(garbage.error_kind.as_deref(), Some("invalid_response"));
    }

    #[test]
    fn connection_probe_reports_network_failures() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let url = format!("http://{address}/v1/chat/completions");
        let result =
            tauri::async_runtime::block_on(test_connection_with_client(&test_client(), &url, None))
                .unwrap();
        assert!(!result.ok);
        assert_eq!(result.status, None);
        assert!(matches!(
            result.error_kind.as_deref(),
            Some("network") | Some("timeout")
        ));
    }

    #[test]
    fn rejects_an_oversized_models_response() {
        let request = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let body = "x".repeat(MAX_MODELS_RESPONSE_BYTES + 1);
        let url = serve_once("200 OK", body, request);
        let error =
            tauri::async_runtime::block_on(fetch_models_with_client(&test_client(), &url, None))
                .unwrap_err();
        assert_eq!(error, provider_error("models_response_too_large"));
    }
}
