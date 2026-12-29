use crate::logging::LogSink;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

pub const BUNDLED_ID: &str = "bundled";
const BACKENDS_FILE: &str = "backends.json";
const SECRETS_FILE: &str = "backend-secrets.json";
const BACKENDS_VERSION: u32 = 1;
const MAX_CONFIG_BYTES: usize = 64 * 1024;

/// Environment inherited by external stdio backends (mirrors the desktop
/// allowlist plus the POSIX essentials; everything else must be declared by the
/// profile and stored as a secret).
const BASE_ENV: [&str; 20] = [
    "PATH",
    "PATHEXT",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LC_ALL",
    "TZ",
    "TMPDIR",
    "TMP",
    "TEMP",
    "SystemRoot",
    "ComSpec",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "NO_PROXY",
    "no_proxy",
    "SSL_CERT_FILE",
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum BackendTransport {
    Bundled,
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        cwd: String,
        #[serde(default)]
        env_names: Vec<String>,
    },
    WebSocket {
        #[serde(default)]
        url: String,
        #[serde(default)]
        token_ref: Option<String>,
    },
    Terminal {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        cwd: String,
        #[serde(default)]
        env_names: Vec<String>,
    },
    Ssh {
        host: String,
        user: String,
        #[serde(default)]
        port: u16,
        #[serde(default)]
        identity_file: Option<String>,
        #[serde(default)]
        remote_command: String,
        #[serde(default)]
        remote_workspace: String,
        #[serde(default)]
        connect_timeout_ms: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendProfile {
    pub id: String,
    pub name: String,
    pub transport: BackendTransport,
    #[serde(default)]
    pub trusted_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendsFile {
    pub version: u32,
    pub active_id: String,
    /// Backend used when the server starts (and shown as the default in the UI).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_id: Option<String>,
    #[serde(default)]
    pub profiles: Vec<BackendProfile>,
}

impl Default for BackendsFile {
    fn default() -> Self {
        Self {
            version: BACKENDS_VERSION,
            active_id: BUNDLED_ID.to_string(),
            default_id: None,
            profiles: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct SecretsFile {
    #[serde(default)]
    env: BTreeMap<String, BTreeMap<String, String>>,
    #[serde(default)]
    token: BTreeMap<String, String>,
}

struct Inner {
    file: BackendsFile,
    secrets: SecretsFile,
}

/// The launch recipe for one `/acp` connection.
#[derive(Clone, Debug)]
pub struct BackendLaunch {
    pub id: String,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env_clear: bool,
    pub envs: Vec<(String, String)>,
    /// `Some((url, token))` when the backend is an upstream ACP WebSocket.
    pub websocket: Option<(String, Option<String>)>,
}

pub struct BackendStore {
    root: PathBuf,
    bundled: PathBuf,
    log: Arc<LogSink>,
    inner: Mutex<Inner>,
}

struct Preset {
    id: &'static str,
    label: &'static str,
    command: &'static str,
    args: &'static [&'static str],
    deps: &'static [&'static str],
}

const PRESETS: [Preset; 9] = [
    Preset {
        id: "goose",
        label: "Goose ACP",
        command: "goose",
        args: &["acp"],
        deps: &["goose"],
    },
    Preset {
        id: "claude-code",
        label: "Claude Code",
        command: "npx",
        args: &["-y", "@agentclientprotocol/claude-agent-acp@0.116.0"],
        deps: &["node", "npx"],
    },
    Preset {
        id: "codex",
        label: "Codex",
        command: "npx",
        args: &["-y", "@agentclientprotocol/codex-acp@2.13.0"],
        deps: &["node", "npx"],
    },
    Preset {
        id: "gemini",
        label: "Gemini CLI",
        command: "gemini",
        args: &["--acp"],
        deps: &["gemini"],
    },
    Preset {
        id: "kimi",
        label: "Kimi Code CLI",
        command: "kimi",
        args: &["acp"],
        deps: &["kimi"],
    },
    Preset {
        id: "qwen-code",
        label: "Qwen Code",
        command: "qwen",
        args: &["--acp"],
        deps: &["qwen"],
    },
    Preset {
        id: "qoder",
        label: "Qoder CLI",
        command: "qoder",
        args: &["--acp"],
        deps: &["qoder"],
    },
    Preset {
        id: "codebuddy",
        label: "CodeBuddy Code",
        command: "codebuddy",
        args: &["--acp"],
        deps: &["codebuddy"],
    },
    Preset {
        id: "antigravity",
        label: "Antigravity CLI",
        command: "agy",
        args: &["acp"],
        deps: &["agy"],
    },
];

fn find_in_path(program: &str) -> Vec<String> {
    let mut found = Vec::new();
    let Some(path) = std::env::var_os("PATH") else {
        return found;
    };
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(program);
        if candidate.is_file() {
            found.push(candidate.to_string_lossy().to_string());
        }
        #[cfg(windows)]
        for ext in ["exe", "cmd", "bat"] {
            let with_ext = dir.join(format!("{program}.{ext}"));
            if with_ext.is_file() {
                found.push(with_ext.to_string_lossy().to_string());
            }
        }
    }
    found
}

fn lock_inner<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
        && id != BUNDLED_ID
}

fn valid_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    name.len() <= 128 && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

fn profile_hash(profile: &BackendProfile) -> String {
    let canonical = json!({
        "name": profile.name,
        "transport": profile.transport,
        "preset": profile.preset,
    });
    let mut hasher = Sha1::new();
    hasher.update(canonical.to_string().as_bytes());
    let digest = hasher.finalize();
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn validate_profile(profile: &BackendProfile) -> Result<(), String> {
    if !valid_id(&profile.id) {
        return Err("后端 id 不合法（1–64 位字母数字 . _ -，且不能为 bundled）".to_string());
    }
    let name = profile.name.trim();
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return Err("后端名称不合法".to_string());
    }
    if let Some(preset) = profile.preset.as_deref() {
        if preset.is_empty()
            || preset.len() > 64
            || !preset
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
        {
            return Err("后端 preset 不合法".to_string());
        }
    }
    match &profile.transport {
        BackendTransport::Bundled => Err("不能保存内置后端".to_string()),
        BackendTransport::Stdio {
            command,
            args,
            cwd,
            env_names,
        } => {
            if command.trim().is_empty() || command.len() > 1024 {
                return Err("后端命令不能为空且不超过 1024 字符".to_string());
            }
            if args.len() > 64
                || args
                    .iter()
                    .any(|arg| arg.len() > 4096 || arg.contains('\0'))
            {
                return Err("后端参数不合法（最多 64 个、单个不超过 4096 字符）".to_string());
            }
            if cwd.len() > 1024 || cwd.contains('\0') {
                return Err("后端工作目录不合法".to_string());
            }
            if env_names.len() > 64 || env_names.iter().any(|name| !valid_env_name(name)) {
                return Err("后端环境变量名不合法".to_string());
            }
            Ok(())
        }
        BackendTransport::WebSocket { url, token_ref } => {
            let trimmed = url.trim();
            let rest = trimmed
                .strip_prefix("ws://")
                .or_else(|| trimmed.strip_prefix("wss://"))
                .ok_or_else(|| "WebSocket 地址必须以 ws:// 或 wss:// 开头".to_string())?;
            if rest.is_empty()
                || rest.starts_with('/')
                || rest.chars().any(|ch| ch.is_control() || ch.is_whitespace())
            {
                return Err("WebSocket 地址不合法".to_string());
            }
            if token_ref
                .as_deref()
                .is_some_and(|value| value.len() > 128 || value.chars().any(char::is_control))
            {
                return Err("tokenRef 不合法".to_string());
            }
            Ok(())
        }
        BackendTransport::Terminal { .. } => Err("服务器模式当前不支持终端托管后端".to_string()),
        BackendTransport::Ssh { .. } => Err("服务器模式当前不支持 SSH 远程后端".to_string()),
    }
}

impl BackendStore {
    pub fn load(root: &Path, bundled: PathBuf, log: Arc<LogSink>) -> Self {
        let mut file = match fs::read_to_string(root.join(BACKENDS_FILE)) {
            Ok(raw) => match serde_json::from_str::<BackendsFile>(&raw) {
                Ok(file) if file.version == BACKENDS_VERSION => file,
                _ => {
                    log.warn("backends", "backends.json 配置非法，已回退为仅内置后端");
                    BackendsFile::default()
                }
            },
            Err(_) => BackendsFile::default(),
        };
        // Startup activates the default backend; an unknown default falls back
        // to whatever active id the file carries.
        let valid_default = file
            .default_id
            .as_deref()
            .filter(|id| *id == BUNDLED_ID || file.profiles.iter().any(|profile| profile.id == *id))
            .map(str::to_string);
        match valid_default {
            Some(default_id) => file.active_id = default_id,
            None => file.default_id = Some(file.active_id.clone()),
        }
        let secrets = match fs::read_to_string(root.join(SECRETS_FILE)) {
            Ok(raw) => serde_json::from_str::<SecretsFile>(&raw).unwrap_or_default(),
            Err(_) => SecretsFile::default(),
        };
        for values in secrets.env.values() {
            for value in values.values() {
                log.add_secret(value);
            }
        }
        for token in secrets.token.values() {
            log.add_secret(token);
        }
        Self {
            root: root.to_path_buf(),
            bundled,
            log,
            inner: Mutex::new(Inner { file, secrets }),
        }
    }

    fn persist_file(&self, file: &BackendsFile) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(file)
            .map_err(|error| format!("无法序列化后端配置：{error}"))?;
        if bytes.len() > MAX_CONFIG_BYTES {
            return Err("后端配置超过 64 KiB 上限".to_string());
        }
        fs::create_dir_all(&self.root).map_err(|error| format!("无法创建数据目录：{error}"))?;
        fs::write(self.root.join(BACKENDS_FILE), bytes)
            .map_err(|error| format!("无法写入后端配置：{error}"))
    }

    fn persist_secrets(&self, secrets: &SecretsFile) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(secrets)
            .map_err(|error| format!("无法序列化后端凭据：{error}"))?;
        fs::create_dir_all(&self.root).map_err(|error| format!("无法创建数据目录：{error}"))?;
        let path = self.root.join(SECRETS_FILE);
        fs::write(&path, bytes).map_err(|error| format!("无法写入后端凭据：{error}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    fn list_from(file: &BackendsFile) -> Value {
        let active_id = file.active_id.clone();
        let mut profiles: Vec<Value> = vec![json!({
            "id": BUNDLED_ID,
            "name": "goose",
            "transport": {"kind": "bundled"},
            "trustedHash": null,
            "builtin": true,
            "trusted": true,
            "providerConfig": true,
            "preset": "goose",
        })];
        for profile in file.profiles.iter().filter(|item| item.id != BUNDLED_ID) {
            profiles.push(json!({
                "id": profile.id,
                "name": profile.name,
                "transport": profile.transport,
                "trustedHash": profile.trusted_hash,
                "builtin": false,
                "trusted": true,
                "providerConfig": false,
                "preset": profile.preset,
            }));
        }
        profiles.sort_by(|left, right| {
            let left_active = left["id"].as_str() == Some(active_id.as_str());
            let right_active = right["id"].as_str() == Some(active_id.as_str());
            right_active
                .cmp(&left_active)
                .then_with(|| {
                    left["name"]
                        .as_str()
                        .unwrap_or("")
                        .to_lowercase()
                        .cmp(&right["name"].as_str().unwrap_or("").to_lowercase())
                })
                .then_with(|| {
                    left["id"]
                        .as_str()
                        .unwrap_or("")
                        .cmp(right["id"].as_str().unwrap_or(""))
                })
        });
        json!({
            "version": file.version,
            "activeId": active_id,
            "defaultId": file.default_id.clone().unwrap_or_else(|| file.active_id.clone()),
            "profiles": profiles,
        })
    }

    pub fn list_view(&self) -> Value {
        let inner = lock_inner(&self.inner);
        Self::list_from(&inner.file)
    }

    fn has_profile(file: &BackendsFile, id: &str) -> bool {
        id == BUNDLED_ID || file.profiles.iter().any(|profile| profile.id == id)
    }

    pub fn save(&self, raw_profile: &Value) -> Result<Value, String> {
        let profile: BackendProfile = serde_json::from_value(raw_profile.clone())
            .map_err(|error| format!("后端配置不合法：{error}"))?;
        validate_profile(&profile)?;
        let mut inner = lock_inner(&self.inner);
        let mut next = inner.file.clone();
        let stored = BackendProfile {
            trusted_hash: Some(profile_hash(&profile)),
            ..profile
        };
        if let Some(existing) = next.profiles.iter_mut().find(|item| item.id == stored.id) {
            *existing = stored;
        } else {
            next.profiles.push(stored);
        }
        self.persist_file(&next)?;
        inner.file = next;
        Ok(Self::list_from(&inner.file))
    }

    pub fn delete(&self, id: &str) -> Result<Value, String> {
        if id == BUNDLED_ID {
            return Err("内置后端不能删除".to_string());
        }
        let mut inner = lock_inner(&self.inner);
        let mut next = inner.file.clone();
        let before = next.profiles.len();
        next.profiles.retain(|profile| profile.id != id);
        if next.profiles.len() == before {
            return Err(format!("后端不存在：{id}"));
        }
        if next.active_id == id {
            next.active_id = BUNDLED_ID.to_string();
        }
        if next.default_id.as_deref() == Some(id) {
            next.default_id = Some(if next.active_id == BUNDLED_ID {
                BUNDLED_ID.to_string()
            } else {
                next.active_id.clone()
            });
        }
        let mut secrets = inner.secrets.clone();
        secrets.env.remove(id);
        secrets.token.remove(id);
        self.persist_file(&next)?;
        self.persist_secrets(&secrets)?;
        inner.file = next;
        inner.secrets = secrets;
        self.log.info("backends", &format!("deleted backend {id}"));
        Ok(Self::list_from(&inner.file))
    }

    fn set_active(&self, id: &str) -> Result<Value, String> {
        let mut inner = lock_inner(&self.inner);
        if !Self::has_profile(&inner.file, id) {
            return Err(format!("后端不存在：{id}"));
        }
        if id != BUNDLED_ID {
            let profile = inner
                .file
                .profiles
                .iter()
                .find(|profile| profile.id == id)
                .cloned()
                .ok_or_else(|| format!("后端不存在：{id}"))?;
            match &profile.transport {
                BackendTransport::Stdio { .. } | BackendTransport::Bundled => {}
                BackendTransport::WebSocket { url, .. } if url.trim().starts_with("ws://") => {}
                _ => {
                    return Err(
                        "服务器模式当前仅支持内置 goose、外部 stdio 与 ws:// 外部 WebSocket 后端"
                            .to_string(),
                    )
                }
            }
        }
        let mut next = inner.file.clone();
        next.active_id = id.to_string();
        self.persist_file(&next)?;
        inner.file = next;
        Ok(Self::list_from(&inner.file))
    }

    pub fn select(&self, id: &str) -> Result<Value, String> {
        self.set_active(id)
    }

    pub fn set_default(&self, id: &str) -> Result<Value, String> {
        let mut inner = lock_inner(&self.inner);
        if !Self::has_profile(&inner.file, id) {
            return Err(format!("后端不存在：{id}"));
        }
        if id != BUNDLED_ID {
            let profile = inner
                .file
                .profiles
                .iter()
                .find(|profile| profile.id == id)
                .cloned()
                .ok_or_else(|| format!("后端不存在：{id}"))?;
            match &profile.transport {
                BackendTransport::Stdio { .. } | BackendTransport::Bundled => {}
                BackendTransport::WebSocket { url, .. } if url.trim().starts_with("ws://") => {}
                _ => {
                    return Err(
                        "服务器模式当前仅支持内置 goose、外部 stdio 与 ws:// 外部 WebSocket 后端"
                            .to_string(),
                    )
                }
            }
        }
        let mut next = inner.file.clone();
        next.default_id = Some(id.to_string());
        self.persist_file(&next)?;
        inner.file = next;
        Ok(Self::list_from(&inner.file))
    }

    pub fn test(&self, raw_profile: &Value, workspace: &Path) -> Value {
        let parsed: Result<BackendProfile, _> = serde_json::from_value(raw_profile.clone());
        match parsed {
            Err(error) => json!({
                "ok": false,
                "problems": [format!("后端配置不合法：{error}")],
                "resolved": null,
                "hash": "",
                "confirmed": false,
            }),
            Ok(profile) => {
                let problems: Vec<String> = match validate_profile(&profile) {
                    Ok(()) => Vec::new(),
                    Err(error) => vec![error],
                };
                let hash = profile_hash(&profile);
                let confirmed = profile.trusted_hash.as_deref() == Some(hash.as_str());
                let resolved = match &profile.transport {
                    BackendTransport::Stdio { command, .. } => Some(command.clone()),
                    _ => None,
                };
                if !problems.is_empty() {
                    return json!({
                        "ok": false,
                        "problems": problems,
                        "resolved": resolved,
                        "hash": hash,
                        "confirmed": confirmed,
                    });
                }
                if !confirmed {
                    return json!({
                        "ok": true,
                        "problems": problems,
                        "resolved": resolved,
                        "hash": hash,
                        "confirmed": false,
                        "reason": "仅执行静态检查（未确认指纹）",
                    });
                }
                let stdio = matches!(profile.transport, BackendTransport::Stdio { .. });
                if !stdio {
                    return json!({
                        "ok": true,
                        "problems": problems,
                        "resolved": resolved,
                        "hash": hash,
                        "confirmed": true,
                    });
                }
                match self.launch_for_profile(&profile, workspace) {
                    Err(error) => json!({
                        "ok": false,
                        "problems": [error],
                        "resolved": resolved,
                        "hash": hash,
                        "confirmed": true,
                    }),
                    Ok(launch) => {
                        let (live, reason, elapsed_ms) = probe_live(&launch);
                        let ok = live.is_some();
                        json!({
                            "ok": ok,
                            "problems": problems,
                            "resolved": resolved,
                            "hash": hash,
                            "confirmed": true,
                            "live": live,
                            "reason": reason,
                            "elapsedMs": elapsed_ms,
                        })
                    }
                }
            }
        }
    }

    pub fn probe_presets(&self) -> Value {
        let mut tokens: Vec<&str> = Vec::new();
        for preset in &PRESETS {
            for dep in preset.deps {
                if !tokens.contains(dep) {
                    tokens.push(dep);
                }
            }
        }
        Value::Array(
            tokens
                .into_iter()
                .map(|token| {
                    let resolved = find_in_path(token);
                    json!({
                        "token": token,
                        "available": !resolved.is_empty(),
                        "resolved": resolved,
                    })
                })
                .collect(),
        )
    }

    pub fn discover(&self) -> Value {
        let inner = lock_inner(&self.inner);
        Value::Array(
            PRESETS
                .iter()
                .map(|preset| {
                    let deps: Vec<Value> = preset
                        .deps
                        .iter()
                        .map(|token| {
                            let resolved = find_in_path(token);
                            json!({
                                "token": token,
                                "available": !resolved.is_empty(),
                                "resolved": resolved,
                            })
                        })
                        .collect();
                    let available = deps.iter().all(|dep| dep["available"] == json!(true));
                    let any = deps.iter().any(|dep| dep["available"] == json!(true));
                    let configured = inner
                        .file
                        .profiles
                        .iter()
                        .any(|profile| profile.preset.as_deref() == Some(preset.id));
                    let group = if configured {
                        "configured"
                    } else if available {
                        "discovered"
                    } else if any {
                        "needs-dependency"
                    } else {
                        "not-found"
                    };
                    let resolved = if available {
                        find_in_path(preset.command).into_iter().next()
                    } else {
                        None
                    };
                    json!({
                        "presetId": preset.id,
                        "label": preset.label,
                        "command": preset.command,
                        "args": preset.args,
                        "available": available,
                        "group": group,
                        "resolved": resolved,
                        "dependencies": deps,
                        "minVersion": null,
                        "surface": "structured",
                        "authHint": null,
                        "sourceUrl": null,
                        "verified": {"status": "unverified"},
                    })
                })
                .collect(),
        )
    }

    pub fn resolve_preset(&self, id: &str) -> Result<Value, String> {
        let preset = PRESETS
            .iter()
            .find(|preset| preset.id == id)
            .ok_or_else(|| format!("未知预设：{id}"))?;
        let missing: Vec<&str> = preset
            .deps
            .iter()
            .filter(|token| find_in_path(token).is_empty())
            .copied()
            .collect();
        if !missing.is_empty() {
            return Err(format!("缺少依赖：{}", missing.join("、")));
        }
        let command = find_in_path(preset.command)
            .into_iter()
            .next()
            .ok_or_else(|| format!("未找到命令：{}", preset.command))?;
        Ok(json!({"command": command, "args": preset.args}))
    }

    pub fn set_env(&self, profile_id: &str, name: &str, value: &str) -> Result<(), String> {
        if !valid_env_name(name) {
            return Err("环境变量名不合法".to_string());
        }
        if value.contains('\0') || value.len() > 8192 {
            return Err("环境变量值不合法".to_string());
        }
        let mut inner = lock_inner(&self.inner);
        let profile = inner
            .file
            .profiles
            .iter()
            .find(|profile| profile.id == profile_id)
            .cloned()
            .ok_or_else(|| format!("后端不存在：{profile_id}"))?;
        match &profile.transport {
            BackendTransport::Stdio { env_names, .. } => {
                if !env_names.iter().any(|declared| declared == name) {
                    return Err(format!("环境变量 {name} 未在后端声明中列出"));
                }
            }
            _ => return Err("只有 stdio 后端支持环境变量凭据".to_string()),
        }
        let mut secrets = inner.secrets.clone();
        secrets
            .env
            .entry(profile_id.to_string())
            .or_default()
            .insert(name.to_string(), value.to_string());
        self.persist_secrets(&secrets)?;
        inner.secrets = secrets;
        self.log.add_secret(value);
        Ok(())
    }

    pub fn clear_env(&self, profile_id: &str, name: &str) -> Result<(), String> {
        let mut inner = lock_inner(&self.inner);
        let mut secrets = inner.secrets.clone();
        if let Some(values) = secrets.env.get_mut(profile_id) {
            values.remove(name);
            if values.is_empty() {
                secrets.env.remove(profile_id);
            }
        }
        self.persist_secrets(&secrets)?;
        inner.secrets = secrets;
        Ok(())
    }

    pub fn env_present(&self, profile_id: &str, name: &str) -> bool {
        let inner = lock_inner(&self.inner);
        inner
            .secrets
            .env
            .get(profile_id)
            .is_some_and(|values| values.contains_key(name))
    }

    pub fn set_token(&self, profile_id: &str, token: &str) -> Result<(), String> {
        let mut inner = lock_inner(&self.inner);
        if !inner.file.profiles.iter().any(|p| p.id == profile_id) {
            return Err(format!("后端不存在：{profile_id}"));
        }
        let mut secrets = inner.secrets.clone();
        secrets
            .token
            .insert(profile_id.to_string(), token.to_string());
        self.persist_secrets(&secrets)?;
        inner.secrets = secrets;
        self.log.add_secret(token);
        Ok(())
    }

    pub fn clear_token(&self, profile_id: &str) -> Result<(), String> {
        let mut inner = lock_inner(&self.inner);
        let mut secrets = inner.secrets.clone();
        secrets.token.remove(profile_id);
        self.persist_secrets(&secrets)?;
        inner.secrets = secrets;
        Ok(())
    }

    pub fn token_present(&self, profile_id: &str) -> bool {
        lock_inner(&self.inner)
            .secrets
            .token
            .contains_key(profile_id)
    }

    pub fn status_view(&self) -> Value {
        let inner = lock_inner(&self.inner);
        let active_id = inner.file.active_id.clone();
        let kind = inner
            .file
            .profiles
            .iter()
            .find(|profile| profile.id == active_id)
            .map(|profile| match profile.transport {
                BackendTransport::Stdio { .. } => "stdio",
                BackendTransport::WebSocket { .. } => "websocket",
                BackendTransport::Terminal { .. } => "terminal",
                BackendTransport::Ssh { .. } => "ssh",
                BackendTransport::Bundled => "bundled",
            })
            .unwrap_or("bundled");
        json!({
            "generation": 0,
            "incarnation": 0,
            "liveness": "live",
            "activeId": active_id,
            "kind": kind,
            "state": "ready",
        })
    }

    /// Builds the spawn recipe for `requested` (or the active backend when
    /// omitted). Unknown ids are rejected without touching anything.
    pub fn launch(
        &self,
        requested: Option<&str>,
        workspace: &Path,
    ) -> Result<BackendLaunch, String> {
        let id = {
            let inner = lock_inner(&self.inner);
            requested
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| inner.file.active_id.clone())
        };
        if id == BUNDLED_ID {
            return Ok(BackendLaunch {
                id,
                program: self.bundled.clone(),
                args: Vec::new(),
                cwd: workspace.to_path_buf(),
                env_clear: false,
                envs: Vec::new(),
                websocket: None,
            });
        }
        let profile = {
            let inner = lock_inner(&self.inner);
            inner
                .file
                .profiles
                .iter()
                .find(|profile| profile.id == id)
                .cloned()
                .ok_or_else(|| format!("后端不存在：{id}"))?
        };
        self.launch_for_profile(&profile, workspace)
    }

    fn launch_for_profile(
        &self,
        profile: &BackendProfile,
        workspace: &Path,
    ) -> Result<BackendLaunch, String> {
        let inner = lock_inner(&self.inner);
        match &profile.transport {
            BackendTransport::Stdio {
                command,
                args,
                cwd,
                env_names,
            } => {
                let command = command.trim();
                if command.is_empty() {
                    return Err("后端命令为空".to_string());
                }
                let cwd_path = {
                    let trimmed = cwd.trim();
                    if trimmed.is_empty() {
                        workspace.to_path_buf()
                    } else {
                        let path = PathBuf::from(trimmed);
                        if path.is_absolute() {
                            path
                        } else {
                            workspace.join(path)
                        }
                    }
                };
                if !cwd_path.is_dir() {
                    return Err(format!("后端工作目录不存在：{}", cwd_path.display()));
                }
                let mut envs = Vec::new();
                for name in BASE_ENV {
                    if let Some(value) = std::env::var_os(name) {
                        envs.push((name.to_string(), value.to_string_lossy().to_string()));
                    }
                }
                if let Some(values) = inner.secrets.env.get(&profile.id) {
                    for name in env_names {
                        if let Some(value) = values.get(name) {
                            envs.push((name.clone(), value.clone()));
                        }
                    }
                }
                Ok(BackendLaunch {
                    id: profile.id.clone(),
                    program: PathBuf::from(command),
                    args: args.clone(),
                    cwd: cwd_path,
                    env_clear: true,
                    envs,
                    websocket: None,
                })
            }
            BackendTransport::WebSocket { url, .. } => {
                let trimmed = url.trim();
                if !trimmed.starts_with("ws://") {
                    return Err(
                        "服务器模式暂不支持 wss:// 后端（当前无 TLS 客户端），请改用 ws:// 或本地隧道"
                            .to_string(),
                    );
                }
                let token = inner.secrets.token.get(&profile.id).cloned();
                Ok(BackendLaunch {
                    id: profile.id.clone(),
                    program: PathBuf::new(),
                    args: Vec::new(),
                    cwd: workspace.to_path_buf(),
                    env_clear: false,
                    envs: Vec::new(),
                    websocket: Some((trimmed.to_string(), token)),
                })
            }
            _ => Err(
                "服务器模式当前仅支持内置 goose、外部 stdio 与 ws:// 外部 WebSocket 后端"
                    .to_string(),
            ),
        }
    }
}

/// Spawns the backend once, sends a single ACP `initialize` request and waits
/// for its reply (5 s budget). The child is always killed before returning.
fn probe_live(launch: &BackendLaunch) -> (Option<Value>, Option<String>, u64) {
    use std::io::{BufRead, BufReader, Write};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let start = Instant::now();
    let mut command = Command::new(&launch.program);
    command
        .args(&launch.args)
        .current_dir(&launch.cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if launch.env_clear {
        command.env_clear();
    }
    for (name, value) in &launch.envs {
        command.env(name, value);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            return (
                None,
                Some(format!("无法启动后端：{error}")),
                start.elapsed().as_millis() as u64,
            );
        }
    };
    let initialize = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": 1,
            "clientCapabilities": {
                "fs": {"readTextFile": false, "writeTextFile": false},
                "terminal": false,
                "elicitation": {"form": {}},
            },
            "clientInfo": {"name": "Siduo-serve", "version": env!("CARGO_PKG_VERSION")},
        },
    })
    .to_string()
        + "\n";
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(initialize.as_bytes());
        let _ = stdin.flush();
    }
    let stdout = child.stdout.take();
    let (tx, rx) = mpsc::channel::<String>();
    let _reader = std::thread::spawn(move || {
        if let Some(stdout) = stdout {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        }
    });
    let budget = Duration::from_secs(5);
    let mut result: Option<Value> = None;
    let mut reason: Option<String> = None;
    loop {
        let remaining = budget
            .checked_sub(start.elapsed())
            .unwrap_or(Duration::ZERO);
        match rx.recv_timeout(remaining) {
            Ok(line) => {
                let Ok(message) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if message.get("id") != Some(&json!(1)) {
                    continue;
                }
                if let Some(value) = message.get("result") {
                    result = Some(value.clone());
                } else if let Some(error) = message.get("error") {
                    reason = Some(format!(
                        "initialize 失败：{}",
                        error
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown")
                    ));
                }
                break;
            }
            Err(_) => {
                reason = Some("ACP initialize 探测超时或后端提前退出".to_string());
                break;
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    let elapsed_ms = start.elapsed().as_millis() as u64;
    match result {
        Some(res) => {
            let info = res.get("agentInfo");
            let live = json!({
                "agentName": info.and_then(|value| value.get("name")).cloned().unwrap_or(Value::Null),
                "agentVersion": info.and_then(|value| value.get("version")).cloned().unwrap_or(Value::Null),
                "protocolVersion": res.get("protocolVersion").cloned().unwrap_or(Value::Null),
                "capabilities": res.get("agentCapabilities").cloned().unwrap_or(Value::Null),
            });
            (Some(live), None, elapsed_ms)
        }
        None => (
            None,
            reason.or_else(|| Some("后端未返回 initialize 响应".to_string())),
            elapsed_ms,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(tag: &str) -> (BackendStore, PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("siduo-backends-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let log = Arc::new(LogSink::new(&dir));
        let store = BackendStore::load(&dir, PathBuf::from("/usr/bin/goose-acp"), log);
        (store, dir)
    }

    fn stdio_profile() -> Value {
        json!({
            "id": "ext-a",
            "name": "External A",
            "transport": {
                "kind": "stdio",
                "command": "/bin/echo",
                "args": ["hello"],
                "cwd": "",
                "envNames": ["EXT_KEY"],
            }
        })
    }

    #[test]
    fn lists_bundled_and_persists_saved_profiles() {
        let (store, dir) = store("save");
        let list = store.list_view();
        assert_eq!(list["activeId"], "bundled");
        assert_eq!(list["profiles"][0]["builtin"], true);
        assert_eq!(list["profiles"][0]["id"], "bundled");

        let saved = store.save(&stdio_profile()).unwrap();
        assert_eq!(saved["profiles"].as_array().unwrap().len(), 2);
        let external = saved["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == "ext-a")
            .unwrap();
        assert_eq!(external["trusted"], true);
        assert!(external["trustedHash"].as_str().is_some());
        assert!(dir.join("backends.json").is_file());

        // Reload from disk sees the same profile.
        let log = Arc::new(LogSink::new(&dir));
        let reloaded = BackendStore::load(&dir, PathBuf::from("/usr/bin/goose-acp"), log);
        assert_eq!(
            reloaded.list_view()["profiles"].as_array().unwrap().len(),
            2
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_builtin_save_unknown_ids_and_unsupported_transports() {
        let (store, dir) = store("reject");
        assert!(store
            .save(&json!({"id":"bundled","name":"x","transport":{"kind":"bundled"}}))
            .is_err());
        assert!(store.select("missing").is_err());
        assert!(store.delete("bundled").is_err());
        assert!(store
            .save(&json!({"id":"ws","name":"WS","transport":{"kind":"webSocket","url":"http://x"}}))
            .is_err());
        assert!(store
            .save(&json!({"id":"ws","name":"WS","transport":{"kind":"webSocket","url":"ws://127.0.0.1:1/acp"}}))
            .is_ok());
        assert!(store
            .save(&json!({"id":"wss","name":"WSS","transport":{"kind":"webSocket","url":"wss://example.com/acp"}}))
            .is_ok());
        // wss:// needs a TLS client which the server does not ship yet.
        assert!(store.select("wss").is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn select_delete_and_secrets_are_present_only() {
        let (store, dir) = store("secret");
        store.save(&stdio_profile()).unwrap();
        store
            .set_env("ext-a", "EXT_KEY", "super-secret-value")
            .unwrap();
        assert!(store.env_present("ext-a", "EXT_KEY"));
        // Undeclared env names are refused.
        assert!(store.set_env("ext-a", "OTHER", "x").is_err());

        let selected = store.select("ext-a").unwrap();
        assert_eq!(selected["activeId"], "ext-a");
        assert_eq!(store.status_view()["kind"], "stdio");
        let secrets = fs::read_to_string(dir.join("backend-secrets.json")).unwrap();
        assert!(secrets.contains("super-secret-value"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(dir.join("backend-secrets.json"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        let launch = store.launch(None, &dir).unwrap();
        assert_eq!(launch.id, "ext-a");
        assert!(launch.env_clear);
        assert!(launch
            .envs
            .iter()
            .any(|(name, value)| name == "EXT_KEY" && value == "super-secret-value"));
        // Requesting an explicit backend overrides the active one.
        assert_eq!(store.launch(Some("bundled"), &dir).unwrap().id, "bundled");

        let after_delete = store.delete("ext-a").unwrap();
        assert_eq!(after_delete["activeId"], "bundled");
        assert_eq!(after_delete["profiles"].as_array().unwrap().len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_view_is_static_and_hashes_the_profile() {
        let (store, dir) = store("test");
        let view = store.test(&stdio_profile(), &dir);
        assert_eq!(view["ok"], true);
        assert_eq!(view["confirmed"], false);
        assert_eq!(view["hash"].as_str().map(str::len), Some(40));
        let bad = store.test(
            &json!({"id":"x","name":"X","transport":{"kind":"bundled"}}),
            &dir,
        );
        assert_eq!(bad["ok"], false);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn live_test_reads_agent_info_from_a_confirmed_stdio_backend() {
        use std::os::unix::fs::PermissionsExt;
        let (store, dir) = store("live");
        let script = dir.join("fake-acp.sh");
        fs::write(
            &script,
            "#!/bin/sh\nwhile IFS= read -r line; do\n  printf '%s\\n' '{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"protocolVersion\":1,\"agentInfo\":{\"name\":\"fake-agent\",\"version\":\"1.2\"},\"agentCapabilities\":{}}}'\ndone\n",
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let mut profile = stdio_profile();
        profile["transport"]["command"] = json!(script.to_string_lossy());
        let static_view = store.test(&profile, &dir);
        let hash = static_view["hash"].as_str().unwrap().to_string();
        profile["trustedHash"] = json!(hash);
        let view = store.test(&profile, &dir);
        assert_eq!(view["ok"], true, "view={view}");
        assert_eq!(view["confirmed"], true);
        assert_eq!(view["live"]["agentName"], "fake-agent");
        assert_eq!(view["live"]["agentVersion"], "1.2");
        assert_eq!(view["live"]["protocolVersion"], 1);
        assert!(view["elapsedMs"].is_number());
        let _ = fs::remove_dir_all(&dir);
    }
}
