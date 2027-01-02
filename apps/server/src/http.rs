use crate::auth::Auth;
use crate::backends::BackendStore;
use crate::bridge;
use crate::config::HostFence;
use crate::logging::LogSink;
use crate::runtime_config::RuntimeConfig;
use crate::static_files::StaticFiles;
use crate::workspaces;
use crate::ws;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const MAX_HEAD: usize = 16 * 1024;
const MAX_PAIR_BODY: usize = 64 * 1024;
const MAX_SETTINGS_BODY: usize = 64 * 1024;
const MAX_WS_REGISTRY: usize = 128;

pub struct ServerState {
    pub auth: Auth,
    pub fence: HostFence,
    pub runtime: Mutex<RuntimeConfig>,
    pub log: Arc<LogSink>,
    pub static_files: StaticFiles,
    pub backend: PathBuf,
    pub backends: Arc<BackendStore>,
    pub workspace: Mutex<PathBuf>,
    pub workspace_root: PathBuf,
    pub data_dir: PathBuf,
    pub ws_active: AtomicUsize,
    pub max_ws: usize,
    pub ws_registry: Mutex<Vec<TcpStream>>,
    /// C5: VAPID public key for Web Push subscription.
    pub vapid_public_key: String,
}

impl ServerState {
    pub fn shutdown_websockets(&self) {
        if let Ok(list) = self.ws_registry.lock() {
            for stream in list.iter() {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
    }
}

struct Request {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    fn path(&self) -> &str {
        self.target.split('?').next().unwrap_or("/")
    }

    fn query_param(&self, name: &str) -> Option<String> {
        let (_, query) = self.target.split_once('?')?;
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            if key == name {
                return crate::static_files::percent_decode(value);
            }
        }
        None
    }

    fn bearer(&self) -> Option<&str> {
        let value = self.header("authorization")?;
        let (scheme, token) = value.split_once(' ')?;
        if scheme.eq_ignore_ascii_case("bearer") {
            let token = token.trim();
            if !token.is_empty() {
                return Some(token);
            }
        }
        None
    }

    fn wants_websocket(&self) -> bool {
        let upgrade = self
            .header("upgrade")
            .is_some_and(|value| value.eq_ignore_ascii_case("websocket"));
        let connection = self.header("connection").is_some_and(|value| {
            value
                .split(',')
                .any(|part| part.trim().eq_ignore_ascii_case("upgrade"))
        });
        upgrade && connection
    }
}

struct HttpError {
    status: u16,
    message: String,
}

impl HttpError {
    fn new(status: u16, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
}

fn read_head(stream: &mut TcpStream) -> Result<Request, HttpError> {
    let mut buffer: Vec<u8> = Vec::with_capacity(512);
    let mut byte = [0u8; 1];
    loop {
        match stream.read(&mut byte) {
            Ok(0) => return Err(HttpError::new(400, "连接提前关闭")),
            Ok(_) => {
                buffer.push(byte[0]);
                if buffer.len() > MAX_HEAD {
                    return Err(HttpError::new(431, "请求头过大"));
                }
                if buffer.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(HttpError::new(400, format!("读取请求失败：{error}"))),
        }
    }
    let text = String::from_utf8(buffer).map_err(|_| HttpError::new(400, "请求头不是 UTF-8"))?;
    let mut lines = text.split("\r\n");
    let request_line = lines
        .next()
        .ok_or_else(|| HttpError::new(400, "缺少请求行"))?;
    let mut parts = request_line.split_whitespace();
    let method = parts
        .next()
        .ok_or_else(|| HttpError::new(400, "缺少方法"))?
        .to_ascii_uppercase();
    let target = parts
        .next()
        .ok_or_else(|| HttpError::new(400, "缺少路径"))?
        .to_string();
    let mut headers = Vec::new();
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
        }
    }
    Ok(Request {
        method,
        target,
        headers,
    })
}

fn reason(status: u16) -> &'static str {
    match status {
        101 => "Switching Protocols",
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        426 => "Upgrade Required",
        431 => "Request Header Fields Too Large",
        401 => "Unauthorized",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "OK",
    }
}

fn respond(stream: &mut TcpStream, status: u16, content_type: &str, body: &[u8], head_only: bool) {
    let head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        reason(status),
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    if !head_only {
        let _ = stream.write_all(body);
    }
    let _ = stream.flush();
}

fn respond_json(stream: &mut TcpStream, status: u16, value: &Value) {
    let body = value.to_string();
    respond(
        stream,
        status,
        "application/json; charset=utf-8",
        body.as_bytes(),
        false,
    );
}

fn respond_text(stream: &mut TcpStream, status: u16, text: &str) {
    respond(
        stream,
        status,
        "text/plain; charset=utf-8",
        text.as_bytes(),
        false,
    );
}

pub fn handle_connection(mut stream: TcpStream, state: Arc<ServerState>) -> std::io::Result<()> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(15)));
    let request = match read_head(&mut stream) {
        Ok(request) => request,
        Err(error) => {
            respond_text(&mut stream, error.status, &error.message);
            return Ok(());
        }
    };
    // Host/Origin fence on every request (FR-008).
    if !state.fence.host_allowed(request.header("host")) {
        respond_text(&mut stream, 403, "Host 不受信任");
        return Ok(());
    }
    if !state.fence.origin_allowed(request.header("origin")) {
        respond_text(&mut stream, 403, "Origin 不受信任");
        return Ok(());
    }
    let path = request.path().to_string();
    match (request.method.as_str(), path.as_str()) {
        ("POST", "/pair") => handle_pair(&mut stream, &request, &state),
        ("POST", "/api/settings") => handle_settings(&mut stream, &request, &state),
        ("POST", "/api/workspace") => handle_workspace(&mut stream, &request, &state, true),
        ("POST", "/api/workspace/active") => handle_workspace(&mut stream, &request, &state, false),
        ("GET", "/api/backends") => handle_backends(&mut stream, &request, &state, path.as_str()),
        ("POST", p) if p.starts_with("/api/backends/") => {
            handle_backends(&mut stream, &request, &state, p)
        }
        ("POST", p) if p.starts_with("/api/git/") => handle_git(&mut stream, &request, &state, p),
        ("POST", p) if p.starts_with("/api/files/") => {
            handle_files(&mut stream, &request, &state, p)
        }
        ("POST", p) if p.starts_with("/api/logs/") => handle_logs(&mut stream, &request, &state, p),
        ("POST", p) if p.starts_with("/api/prompts/") => {
            handle_prompts(&mut stream, &request, &state, p)
        }
        ("POST", p) if p.starts_with("/api/agents/") => {
            handle_agents(&mut stream, &request, &state, p)
        }
        ("POST", p) if p.starts_with("/api/engine/") => {
            handle_engine(&mut stream, &request, &state, p)
        }
        ("POST", p) if p.starts_with("/api/redaction/") => {
            handle_redaction(&mut stream, &request, &state, p)
        }
        ("POST", p) if p.starts_with("/api/hooks/") => {
            handle_hooks(&mut stream, &request, &state, p)
        }
        ("POST", p) if p.starts_with("/api/governance/") => {
            handle_governance(&mut stream, &request, &state, p)
        }
        ("GET", "/api/vapid-public-key") => {
            let key = &state.vapid_public_key;
            respond_json(&mut stream, 200, &serde_json::json!({ "publicKey": key }))
        }
        ("GET", "/config.json") => handle_config(&mut stream, &request, &state),
        ("GET", "/acp") => {
            handle_acp(stream, request, &state);
            return Ok(());
        }
        ("GET", _) => handle_static(&mut stream, &request, &state, false),
        ("HEAD", _) => handle_static(&mut stream, &request, &state, true),
        _ => respond_text(&mut stream, 405, "Method Not Allowed"),
    }
    Ok(())
}

fn handle_pair(stream: &mut TcpStream, request: &Request, state: &Arc<ServerState>) {
    let length = request
        .header("content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    if length > MAX_PAIR_BODY {
        respond_json(stream, 413, &json!({"error": "request body too large"}));
        return;
    }
    let mut body = vec![0u8; length];
    if length > 0 && stream.read_exact(&mut body).is_err() {
        respond_json(stream, 400, &json!({"error": "bad request"}));
        return;
    }
    let parsed: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(_) => {
            respond_json(stream, 400, &json!({"error": "bad request"}));
            return;
        }
    };
    let token = parsed.get("token").and_then(Value::as_str).unwrap_or("");
    if !state.auth.launch_matches(token) {
        state.log.warn("pair", "rejected an unknown launch token");
        respond_json(stream, 403, &json!({"error": "forbidden"}));
        return;
    }
    match state.auth.issue_client_token(&state.log) {
        Ok(client) => {
            state.log.info("pair", "issued a client token");
            respond_json(stream, 200, &json!({"token": client}));
        }
        Err(error) => {
            state
                .log
                .warn("pair", &format!("client token refused: {error}"));
            respond_json(stream, 503, &json!({"error": "too many clients"}));
        }
    }
}

fn handle_config(stream: &mut TcpStream, request: &Request, state: &Arc<ServerState>) {
    let valid = request
        .bearer()
        .is_some_and(|token| state.auth.is_client_token(token));
    let workspace = if valid {
        Some(current_workspace(state).to_string_lossy().to_string())
    } else {
        None
    };
    let runtime = match state.runtime.lock() {
        Ok(guard) => guard.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    };
    let mut value = runtime.to_json(workspace.as_deref());
    if valid {
        if let Some(object) = value.as_object_mut() {
            object.insert("server".to_string(), server_info(state));
            object.insert("backends".to_string(), state.backends.list_view());
        }
    }
    respond_json(stream, 200, &value);
}

fn server_info(state: &ServerState) -> Value {
    let mut info = serde_json::Map::new();
    info.insert(
        "workspacesRoot".to_string(),
        Value::String(state.workspace_root.to_string_lossy().to_string()),
    );
    if let Some(name) = state.backend.file_name().and_then(|name| name.to_str()) {
        info.insert("backend".to_string(), Value::String(name.to_string()));
    }
    for (key, env_name) in [("provider", "GOOSE_PROVIDER"), ("model", "GOOSE_MODEL")] {
        if let Ok(value) = std::env::var(env_name) {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                info.insert(key.to_string(), Value::String(trimmed.to_string()));
            }
        }
    }
    Value::Object(info)
}

fn current_workspace(state: &ServerState) -> PathBuf {
    match state.workspace.lock() {
        Ok(guard) => guard.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
}

fn runtime_read_only(state: &ServerState) -> bool {
    state
        .runtime
        .lock()
        .map(|config| config.read_only)
        .unwrap_or(true)
}

fn reject_read_only(stream: &mut TcpStream, state: &ServerState, route: &str) -> bool {
    if runtime_read_only(state) {
        state.log.warn(
            "read-only",
            &format!("rejected write request while read-only: {route}"),
        );
        respond_json(
            stream,
            403,
            &json!({"error": "服务器处于只读模式".to_string()}),
        );
        return true;
    }
    false
}

fn handle_settings(stream: &mut TcpStream, request: &Request, state: &Arc<ServerState>) {
    let valid = request
        .bearer()
        .is_some_and(|token| state.auth.is_client_token(token));
    let length = request
        .header("content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    if length > MAX_SETTINGS_BODY {
        respond_json(stream, 413, &json!({"error": "request body too large"}));
        return;
    }
    let mut body = vec![0u8; length];
    if length > 0 && stream.read_exact(&mut body).is_err() {
        respond_json(stream, 400, &json!({"error": "bad request"}));
        return;
    }
    if !valid {
        state.log.warn(
            "settings",
            "rejected settings update without a valid client token",
        );
        respond_json(stream, 401, &json!({"error": "unauthorized"}));
        return;
    }
    let raw = match String::from_utf8(body) {
        Ok(text) => text,
        Err(_) => {
            respond_json(stream, 400, &json!({"error": "请求体不是 UTF-8"}));
            return;
        }
    };
    let workspace = current_workspace(state).to_string_lossy().to_string();
    let mut runtime = match state.runtime.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    match runtime.update_from_json(&raw, &state.data_dir) {
        Ok(()) => {
            let value = runtime.to_json(Some(&workspace));
            drop(runtime);
            state.log.info("settings", "updated runtime configuration");
            respond_json(stream, 200, &value);
        }
        Err(error) => {
            drop(runtime);
            state
                .log
                .warn("settings", &format!("rejected settings update: {error}"));
            respond_json(stream, 400, &json!({"error": error}));
        }
    }
}

fn handle_workspace(
    stream: &mut TcpStream,
    request: &Request,
    state: &Arc<ServerState>,
    create: bool,
) {
    let valid = request
        .bearer()
        .is_some_and(|token| state.auth.is_client_token(token));
    let length = request
        .header("content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    if length > MAX_SETTINGS_BODY {
        respond_json(stream, 413, &json!({"error": "request body too large"}));
        return;
    }
    let mut body = vec![0u8; length];
    if length > 0 && stream.read_exact(&mut body).is_err() {
        respond_json(stream, 400, &json!({"error": "bad request"}));
        return;
    }
    if !valid {
        state.log.warn(
            "workspace",
            "rejected workspace change without a valid client token",
        );
        respond_json(stream, 401, &json!({"error": "unauthorized"}));
        return;
    }
    if reject_read_only(
        stream,
        state,
        if create {
            "/api/workspace"
        } else {
            "/api/workspace/active"
        },
    ) {
        return;
    }
    let raw = match String::from_utf8(body) {
        Ok(text) => text,
        Err(_) => {
            respond_json(stream, 400, &json!({"error": "请求体不是 UTF-8"}));
            return;
        }
    };
    let parsed: Value = match serde_json::from_str(&raw) {
        Ok(value) => value,
        Err(_) => {
            respond_json(stream, 400, &json!({"error": "请求体不是合法 JSON"}));
            return;
        }
    };
    let Some(path_raw) = parsed.get("path").and_then(Value::as_str) else {
        respond_json(stream, 400, &json!({"error": "缺少 path 字段"}));
        return;
    };
    let result = if create {
        workspaces::create_workspace(&state.workspace_root, path_raw)
    } else {
        workspaces::activate_workspace(&state.workspace_root, path_raw)
    };
    match result {
        Ok(path) => {
            let text = path.to_string_lossy().to_string();
            match state.workspace.lock() {
                Ok(mut guard) => *guard = path,
                Err(poisoned) => *poisoned.into_inner() = path,
            }
            state.log.info(
                "workspace",
                if create {
                    "created a new active workspace"
                } else {
                    "switched the active workspace"
                },
            );
            respond_json(stream, 200, &json!({"path": text, "workspace": text}));
        }
        Err(error) => {
            state
                .log
                .warn("workspace", &format!("rejected workspace change: {error}"));
            respond_json(stream, 400, &json!({"error": error}));
        }
    }
}

fn handle_static(
    stream: &mut TcpStream,
    request: &Request,
    state: &Arc<ServerState>,
    head_only: bool,
) {
    let served = state.static_files.get(request.path());
    respond(
        stream,
        served.status,
        served.content_type,
        &served.body,
        head_only,
    );
}

fn handle_files(stream: &mut TcpStream, request: &Request, state: &Arc<ServerState>, path: &str) {
    let valid = request
        .bearer()
        .is_some_and(|token| state.auth.is_client_token(token));
    let length = request
        .header("content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    if length > MAX_SETTINGS_BODY {
        respond_json(stream, 413, &json!({"error": "request body too large"}));
        return;
    }
    let mut body_bytes = vec![0u8; length];
    if length > 0 && stream.read_exact(&mut body_bytes).is_err() {
        respond_json(stream, 400, &json!({"error": "bad request"}));
        return;
    }
    if !valid {
        state.log.warn(
            "files",
            "rejected files request without a valid client token",
        );
        respond_json(stream, 401, &json!({"error": "unauthorized"}));
        return;
    }
    if matches!(
        path,
        "/api/files/write" | "/api/files/create" | "/api/files/rename" | "/api/files/delete"
    ) && reject_read_only(stream, state, path)
    {
        return;
    }
    let raw = String::from_utf8_lossy(&body_bytes).to_string();
    let body: Value = if raw.trim().is_empty() {
        json!({})
    } else {
        match serde_json::from_str(&raw) {
            Ok(value) => value,
            Err(_) => {
                respond_json(stream, 400, &json!({"error": "请求体不是合法 JSON"}));
                return;
            }
        }
    };
    let workspace = current_workspace(state);
    let field = |key: &str| {
        body.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let result = match path {
        "/api/files/list" => crate::files::list(&workspace, &field("relative")),
        "/api/files/read" => {
            crate::files::read_text(&workspace, &field("relative")).map(Value::String)
        }
        "/api/files/image" => crate::files::read_image(&workspace, &field("relative")),
        "/api/files/meta" => crate::files::meta(&workspace, &field("relative")),
        "/api/files/search" => crate::files::search(&workspace, &field("query")),
        "/api/files/write" => match body.get("content").and_then(Value::as_str) {
            Some(content) => crate::files::write_text(&workspace, &field("relative"), content),
            None => Err("缺少 content 字段".to_string()),
        },
        "/api/files/create" => crate::files::create_entry(
            &workspace,
            &field("relative"),
            body.get("isDir").and_then(Value::as_bool).unwrap_or(false),
        ),
        "/api/files/rename" => crate::files::rename_entry(&workspace, &field("from"), &field("to")),
        "/api/files/delete" => crate::files::delete_entry(&workspace, &field("relative")),
        _ => Err(format!("未知文件接口：{path}")),
    };
    match result {
        Ok(value) => respond_json(stream, 200, &value),
        Err(error) => {
            state
                .log
                .warn("files", &format!("files request failed: {error}"));
            respond_json(stream, 400, &json!({"error": error}));
        }
    }
}

fn handle_logs(stream: &mut TcpStream, request: &Request, state: &Arc<ServerState>, path: &str) {
    let valid = request
        .bearer()
        .is_some_and(|token| state.auth.is_client_token(token));
    let length = request
        .header("content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    if length > MAX_SETTINGS_BODY {
        respond_json(stream, 413, &json!({"error": "request body too large"}));
        return;
    }
    let mut body_bytes = vec![0u8; length];
    if length > 0 && stream.read_exact(&mut body_bytes).is_err() {
        respond_json(stream, 400, &json!({"error": "bad request"}));
        return;
    }
    if !valid {
        state
            .log
            .warn("logs", "rejected logs request without a valid client token");
        respond_json(stream, 401, &json!({"error": "unauthorized"}));
        return;
    }
    let raw = String::from_utf8_lossy(&body_bytes).to_string();
    let body: Value = if raw.trim().is_empty() {
        json!({})
    } else {
        match serde_json::from_str(&raw) {
            Ok(value) => value,
            Err(_) => {
                respond_json(stream, 400, &json!({"error": "请求体不是合法 JSON"}));
                return;
            }
        }
    };
    let field = |key: &str| {
        body.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let result: Result<Value, String> = match path {
        "/api/logs/list" => crate::logs::list(&state.data_dir)
            .and_then(|logs| serde_json::to_value(logs).map_err(|error| error.to_string())),
        "/api/logs/read" => crate::logs::read(
            &state.data_dir,
            &field("name"),
            body.get("maxBytes").and_then(Value::as_u64),
        )
        .map(Value::String),
        "/api/logs/clear" => crate::logs::clear(&state.data_dir).map(|cleared| json!(cleared)),
        _ => Err(format!("未知日志接口：{path}")),
    };
    match result {
        Ok(value) => respond_json(stream, 200, &value),
        Err(error) => {
            state
                .log
                .warn("logs", &format!("logs request failed: {error}"));
            respond_json(stream, 400, &json!({"error": error}));
        }
    }
}

fn handle_prompts(stream: &mut TcpStream, request: &Request, state: &Arc<ServerState>, path: &str) {
    let valid = request
        .bearer()
        .is_some_and(|token| state.auth.is_client_token(token));
    let length = request
        .header("content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    if length > MAX_SETTINGS_BODY {
        respond_json(stream, 413, &json!({"error": "request body too large"}));
        return;
    }
    let mut body_bytes = vec![0u8; length];
    if length > 0 && stream.read_exact(&mut body_bytes).is_err() {
        respond_json(stream, 400, &json!({"error": "bad request"}));
        return;
    }
    if !valid {
        state.log.warn(
            "prompts",
            "rejected prompts request without a valid client token",
        );
        respond_json(stream, 401, &json!({"error": "unauthorized"}));
        return;
    }
    let raw = String::from_utf8_lossy(&body_bytes).to_string();
    let body: Value = if raw.trim().is_empty() {
        json!({})
    } else {
        match serde_json::from_str(&raw) {
            Ok(value) => value,
            Err(_) => {
                respond_json(stream, 400, &json!({"error": "请求体不是合法 JSON"}));
                return;
            }
        }
    };
    let field = |key: &str| {
        body.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let result: Result<Value, String> = (|| {
        let dir = crate::prompts::config_dir()?;
        match path {
            "/api/prompts/list" => {
                serde_json::to_value(crate::prompts::list(&dir)).map_err(|error| error.to_string())
            }
            "/api/prompts/save" => {
                crate::prompts::save(&dir, &field("name"), &field("content")).map(|()| json!(null))
            }
            "/api/prompts/reset" => {
                crate::prompts::reset(&dir, &field("name")).map(|()| json!(null))
            }
            _ => Err(format!("未知提示词接口：{path}")),
        }
    })();
    match result {
        Ok(value) => respond_json(stream, 200, &value),
        Err(error) => {
            state
                .log
                .warn("prompts", &format!("prompts request failed: {error}"));
            respond_json(stream, 400, &json!({"error": error}))
        }
    }
}

fn handle_agents(stream: &mut TcpStream, request: &Request, state: &Arc<ServerState>, path: &str) {
    let valid = request
        .bearer()
        .is_some_and(|token| state.auth.is_client_token(token));
    let length = request
        .header("content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    if length > MAX_SETTINGS_BODY {
        respond_json(stream, 413, &json!({"error": "request body too large"}));
        return;
    }
    let mut body_bytes = vec![0u8; length];
    if length > 0 && stream.read_exact(&mut body_bytes).is_err() {
        respond_json(stream, 400, &json!({"error": "bad request"}));
        return;
    }
    if !valid {
        state.log.warn(
            "agents",
            "rejected agents request without a valid client token",
        );
        respond_json(stream, 401, &json!({"error": "unauthorized"}));
        return;
    }
    let raw = String::from_utf8_lossy(&body_bytes).to_string();
    let body: Value = if raw.trim().is_empty() {
        json!({})
    } else {
        match serde_json::from_str(&raw) {
            Ok(value) => value,
            Err(_) => {
                respond_json(stream, 400, &json!({"error": "请求体不是合法 JSON"}));
                return;
            }
        }
    };
    let workspace = current_workspace(state);
    let home = std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from);
    let field = |key: &str| {
        body.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let parse_input = || -> Result<crate::claude_agents::NativeAgentInput, String> {
        let raw_input = body
            .get("input")
            .cloned()
            .ok_or_else(|| "缺少 input 字段".to_string())?;
        serde_json::from_value::<crate::claude_agents::NativeAgentInput>(raw_input)
            .map_err(|error| format!("代理输入无效：{error}"))
    };
    let result: Result<Value, String> = (|| match path {
        "/api/agents/list" => {
            serde_json::to_value(crate::claude_agents::list_in(&workspace, home.as_deref()))
                .map_err(|error| error.to_string())
        }
        "/api/agents/create" => {
            let input = parse_input()?;
            crate::claude_agents::create_in(&workspace, home.as_deref(), &input)
                .and_then(|agent| serde_json::to_value(agent).map_err(|error| error.to_string()))
        }
        "/api/agents/update" => {
            let input = parse_input()?;
            let global = body
                .get("global")
                .and_then(Value::as_bool)
                .unwrap_or(input.global);
            crate::claude_agents::update_in(
                &workspace,
                home.as_deref(),
                &field("path"),
                global,
                &input,
            )
            .and_then(|agent| serde_json::to_value(agent).map_err(|error| error.to_string()))
        }
        "/api/agents/delete" => {
            let global = body.get("global").and_then(Value::as_bool).unwrap_or(false);
            crate::claude_agents::delete_in(&workspace, home.as_deref(), &field("path"), global)
                .map(|()| json!(null))
        }
        _ => Err(format!("未知代理接口：{path}")),
    })();
    match result {
        Ok(value) => respond_json(stream, 200, &value),
        Err(error) => {
            state
                .log
                .warn("agents", &format!("agents request failed: {error}"));
            respond_json(stream, 400, &json!({"error": error}))
        }
    }
}

fn handle_engine(stream: &mut TcpStream, request: &Request, state: &Arc<ServerState>, path: &str) {
    let valid = request
        .bearer()
        .is_some_and(|token| state.auth.is_client_token(token));
    let length = request
        .header("content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    if length > MAX_SETTINGS_BODY {
        respond_json(stream, 413, &json!({"error": "request body too large"}));
        return;
    }
    let mut body_bytes = vec![0u8; length];
    if length > 0 && stream.read_exact(&mut body_bytes).is_err() {
        respond_json(stream, 400, &json!({"error": "bad request"}));
        return;
    }
    if !valid {
        state.log.warn(
            "engine",
            "rejected engine settings request without a valid client token",
        );
        respond_json(stream, 401, &json!({"error": "unauthorized"}));
        return;
    }
    let raw = String::from_utf8_lossy(&body_bytes).to_string();
    let body: Value = if raw.trim().is_empty() {
        json!({})
    } else {
        match serde_json::from_str(&raw) {
            Ok(value) => value,
            Err(_) => {
                respond_json(stream, 400, &json!({"error": "请求体不是合法 JSON"}));
                return;
            }
        }
    };
    let field = |key: &str| {
        body.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let result: Result<Value, String> = (|| {
        let config_path = crate::engine_settings::config_path()?;
        match path {
            "/api/engine/read" => crate::engine_settings::read(&config_path)
                .and_then(|values| serde_json::to_value(values).map_err(|error| error.to_string())),
            "/api/engine/save" => {
                crate::engine_settings::save(&config_path, &field("key"), &field("value"))
                    .map(|()| json!(null))
            }
            _ => Err(format!("未知引擎设置接口：{path}")),
        }
    })();
    match result {
        Ok(value) => respond_json(stream, 200, &value),
        Err(error) => {
            state
                .log
                .warn("engine", &format!("engine request failed: {error}"));
            respond_json(stream, 400, &json!({"error": error}))
        }
    }
}

fn handle_redaction(
    stream: &mut TcpStream,
    request: &Request,
    state: &Arc<ServerState>,
    path: &str,
) {
    let valid = request
        .bearer()
        .is_some_and(|token| state.auth.is_client_token(token));
    let length = request
        .header("content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    if length > MAX_SETTINGS_BODY {
        respond_json(stream, 413, &json!({"error": "request body too large"}));
        return;
    }
    let mut body_bytes = vec![0u8; length];
    if length > 0 && stream.read_exact(&mut body_bytes).is_err() {
        respond_json(stream, 400, &json!({"error": "bad request"}));
        return;
    }
    if !valid {
        state.log.warn(
            "redaction",
            "rejected redaction request without a valid client token",
        );
        respond_json(stream, 401, &json!({"error": "unauthorized"}));
        return;
    }
    let raw = String::from_utf8_lossy(&body_bytes).to_string();
    let body: Value = if raw.trim().is_empty() {
        json!({})
    } else {
        match serde_json::from_str(&raw) {
            Ok(value) => value,
            Err(_) => {
                respond_json(stream, 400, &json!({"error": "请求体不是合法 JSON"}));
                return;
            }
        }
    };
    let patterns: Vec<String> = body
        .get("patterns")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let result: Result<Value, String> = match path {
        "/api/redaction/get" => crate::redaction::get()
            .and_then(|info| serde_json::to_value(info).map_err(|error| error.to_string())),
        "/api/redaction/save" => crate::redaction::save(&patterns)
            .and_then(|info| serde_json::to_value(info).map_err(|error| error.to_string())),
        "/api/redaction/preview" => {
            let text = body.get("text").and_then(Value::as_str).unwrap_or("");
            crate::redaction::preview(text, &patterns).map(Value::String)
        }
        _ => Err(format!("未知脱敏接口：{path}")),
    };
    match result {
        Ok(value) => respond_json(stream, 200, &value),
        Err(error) => {
            state
                .log
                .warn("redaction", &format!("redaction request failed: {error}"));
            respond_json(stream, 400, &json!({"error": error}))
        }
    }
}

fn handle_hooks(stream: &mut TcpStream, request: &Request, state: &Arc<ServerState>, path: &str) {
    let valid = request
        .bearer()
        .is_some_and(|token| state.auth.is_client_token(token));
    let length = request
        .header("content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    if length > MAX_SETTINGS_BODY {
        respond_json(stream, 413, &json!({"error": "request body too large"}));
        return;
    }
    let mut body_bytes = vec![0u8; length];
    if length > 0 && stream.read_exact(&mut body_bytes).is_err() {
        respond_json(stream, 400, &json!({"error": "bad request"}));
        return;
    }
    if !valid {
        state.log.warn(
            "hooks",
            "rejected hooks request without a valid client token",
        );
        respond_json(stream, 401, &json!({"error": "unauthorized"}));
        return;
    }
    let raw = String::from_utf8_lossy(&body_bytes).to_string();
    let body: Value = if raw.trim().is_empty() {
        json!({})
    } else {
        match serde_json::from_str(&raw) {
            Ok(value) => value,
            Err(_) => {
                respond_json(stream, 400, &json!({"error": "请求体不是合法 JSON"}));
                return;
            }
        }
    };
    let field = |key: &str| {
        body.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let workspace = current_workspace(state);
    let home = std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from);
    let result: Result<Value, String> = match path {
        "/api/hooks/list" => {
            serde_json::to_value(crate::hooks::collect(&workspace, home.as_deref()))
                .map_err(|error| error.to_string())
        }
        "/api/hooks/add" => {
            let matcher = body.get("matcher").and_then(Value::as_str);
            crate::hooks::add(&workspace, &field("event"), matcher, &field("command"))
                .map(|()| json!(null))
        }
        "/api/hooks/delete" => {
            let matcher = body.get("matcher").and_then(Value::as_str);
            crate::hooks::delete(&workspace, &field("event"), matcher, &field("command"))
                .map(|removed| json!(removed))
        }
        _ => Err(format!("未知 Hook 接口：{path}")),
    };
    match result {
        Ok(value) => respond_json(stream, 200, &value),
        Err(error) => {
            state
                .log
                .warn("hooks", &format!("hooks request failed: {error}"));
            respond_json(stream, 400, &json!({"error": error}))
        }
    }
}

/// H8: Governance report export — `/api/governance/report` (JSON) and
/// `/api/governance/report.md` (Markdown).
fn handle_governance(
    stream: &mut TcpStream,
    request: &Request,
    state: &Arc<ServerState>,
    path: &str,
) {
    let valid = request
        .bearer()
        .is_some_and(|token| state.auth.is_client_token(token));
    if !valid {
        state.log.warn(
            "governance",
            "rejected governance request without a valid client token",
        );
        respond_json(stream, 401, &json!({"error": "unauthorized"}));
        return;
    }
    let report = crate::governance_report::build_report(&state.data_dir);
    match path {
        "/api/governance/report" => {
            respond_json(
                stream,
                200,
                &serde_json::to_value(&report).unwrap_or_default(),
            );
        }
        "/api/governance/report.md" => {
            let markdown = crate::governance_report::render_markdown(&report);
            let _ = stream.write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/markdown; charset=utf-8\r\nContent-Length: {}\r\n\r\n{}",
                    markdown.len(),
                    markdown
                )
                .as_bytes(),
            );
        }
        _ => respond_json(stream, 404, &json!({"error": "unknown governance route"})),
    }
}

fn handle_git(stream: &mut TcpStream, request: &Request, state: &Arc<ServerState>, path: &str) {
    let valid = request
        .bearer()
        .is_some_and(|token| state.auth.is_client_token(token));
    let length = request
        .header("content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    if length > MAX_SETTINGS_BODY {
        respond_json(stream, 413, &json!({"error": "request body too large"}));
        return;
    }
    let mut body_bytes = vec![0u8; length];
    if length > 0 && stream.read_exact(&mut body_bytes).is_err() {
        respond_json(stream, 400, &json!({"error": "bad request"}));
        return;
    }
    if !valid {
        state
            .log
            .warn("git", "rejected git request without a valid client token");
        respond_json(stream, 401, &json!({"error": "unauthorized"}));
        return;
    }
    if path == "/api/git/checkout" && reject_read_only(stream, state, path) {
        return;
    }
    let raw = String::from_utf8_lossy(&body_bytes).to_string();
    let body: Value = if raw.trim().is_empty() {
        json!({})
    } else {
        match serde_json::from_str(&raw) {
            Ok(value) => value,
            Err(_) => {
                respond_json(stream, 400, &json!({"error": "请求体不是合法 JSON"}));
                return;
            }
        }
    };
    let workspace = current_workspace(state);
    let result = match path {
        "/api/git/status" => crate::git::status(&workspace),
        "/api/git/log" => crate::git::log(&workspace, body.get("limit").and_then(Value::as_u64)),
        "/api/git/diff" => {
            let path = match body.get("path").and_then(Value::as_str) {
                Some(path) => path,
                None => {
                    respond_json(stream, 400, &json!({"error": "缺少 path 字段"}));
                    return;
                }
            };
            let staged = body.get("staged").and_then(Value::as_bool).unwrap_or(false);
            crate::git::diff(&workspace, path, staged)
        }
        "/api/git/branch" => crate::git::branch(&workspace),
        "/api/git/branches" => crate::git::branches(&workspace),
        "/api/git/checkout" => match body.get("branch").and_then(Value::as_str) {
            Some(branch) => crate::git::checkout(&workspace, branch),
            None => Err("缺少 branch 字段".to_string()),
        },
        _ => Err(format!("未知 Git 接口：{path}")),
    };
    match result {
        Ok(value) => respond_json(stream, 200, &value),
        Err(error) => {
            state
                .log
                .warn("git", &format!("git request failed: {error}"));
            respond_json(stream, 400, &json!({"error": error}));
        }
    }
}

fn backend_str<'a>(body: &'a Value, key: &str) -> Result<&'a str, String> {
    body.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("缺少 {key} 字段"))
}

fn dispatch_backends(
    state: &ServerState,
    path: &str,
    body: &Value,
) -> Result<Value, (u16, String)> {
    let bad = |error: String| (400u16, error);
    match path {
        "/api/backends" => Ok(state.backends.list_view()),
        "/api/backends/save" => {
            let profile = body
                .get("profile")
                .ok_or_else(|| bad("缺少 profile 字段".to_string()))?;
            state.backends.save(profile).map_err(bad)
        }
        "/api/backends/delete" => {
            let id = backend_str(body, "id").map_err(bad)?;
            state.backends.delete(id).map_err(bad)
        }
        "/api/backends/select" => {
            let id = backend_str(body, "id").map_err(bad)?;
            state.backends.select(id).map_err(bad)
        }
        "/api/backends/set-default" => {
            let id = backend_str(body, "id").map_err(bad)?;
            state.backends.set_default(id).map_err(bad)
        }
        "/api/backends/test" => {
            let profile = body
                .get("profile")
                .ok_or_else(|| bad("缺少 profile 字段".to_string()))?;
            Ok(state.backends.test(profile, &current_workspace(state)))
        }
        "/api/backends/env/set" => {
            let profile_id = backend_str(body, "profileId").map_err(bad)?;
            let name = backend_str(body, "name").map_err(bad)?;
            let value = backend_str(body, "value").map_err(bad)?;
            state
                .backends
                .set_env(profile_id, name, value)
                .map_err(bad)?;
            Ok(json!({}))
        }
        "/api/backends/env/clear" => {
            let profile_id = backend_str(body, "profileId").map_err(bad)?;
            let name = backend_str(body, "name").map_err(bad)?;
            state.backends.clear_env(profile_id, name).map_err(bad)?;
            Ok(json!({}))
        }
        "/api/backends/env/present" => {
            let profile_id = backend_str(body, "profileId").map_err(bad)?;
            let name = backend_str(body, "name").map_err(bad)?;
            Ok(Value::Bool(state.backends.env_present(profile_id, name)))
        }
        "/api/backends/token/set" => {
            let profile_id = backend_str(body, "profileId").map_err(bad)?;
            let token = backend_str(body, "token").map_err(bad)?;
            state.backends.set_token(profile_id, token).map_err(bad)?;
            Ok(json!({}))
        }
        "/api/backends/token/clear" => {
            let profile_id = backend_str(body, "profileId").map_err(bad)?;
            state.backends.clear_token(profile_id).map_err(bad)?;
            Ok(json!({}))
        }
        "/api/backends/token/present" => {
            let profile_id = backend_str(body, "profileId").map_err(bad)?;
            Ok(Value::Bool(state.backends.token_present(profile_id)))
        }
        "/api/backends/discover" => Ok(state.backends.discover()),
        "/api/backends/presets/probe" => Ok(state.backends.probe_presets()),
        "/api/backends/presets/resolve" => {
            let id = backend_str(body, "id").map_err(bad)?;
            state.backends.resolve_preset(id).map_err(bad)
        }
        "/api/backends/status" => Ok(state.backends.status_view()),
        _ => Err((404, format!("未知后端接口：{path}"))),
    }
}

fn handle_backends(
    stream: &mut TcpStream,
    request: &Request,
    state: &Arc<ServerState>,
    path: &str,
) {
    let valid = request
        .bearer()
        .is_some_and(|token| state.auth.is_client_token(token));
    let length = request
        .header("content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    if length > MAX_SETTINGS_BODY {
        respond_json(stream, 413, &json!({"error": "request body too large"}));
        return;
    }
    let mut body = vec![0u8; length];
    if length > 0 && stream.read_exact(&mut body).is_err() {
        respond_json(stream, 400, &json!({"error": "bad request"}));
        return;
    }
    if !valid {
        state.log.warn(
            "backends",
            "rejected backend request without a valid client token",
        );
        respond_json(stream, 401, &json!({"error": "unauthorized"}));
        return;
    }
    let raw = match String::from_utf8(body) {
        Ok(text) => text,
        Err(_) => {
            respond_json(stream, 400, &json!({"error": "请求体不是 UTF-8"}));
            return;
        }
    };
    let parsed: Value = if raw.trim().is_empty() {
        json!({})
    } else {
        match serde_json::from_str(&raw) {
            Ok(value) => value,
            Err(_) => {
                respond_json(stream, 400, &json!({"error": "请求体不是合法 JSON"}));
                return;
            }
        }
    };
    match dispatch_backends(state, path, &parsed) {
        Ok(value) => respond_json(stream, 200, &value),
        Err((status, error)) => {
            state
                .log
                .warn("backends", &format!("backend request failed: {error}"));
            respond_json(stream, status, &json!({"error": error}));
        }
    }
}

fn handle_acp(mut stream: TcpStream, request: Request, state: &Arc<ServerState>) {
    if !request.wants_websocket() {
        respond_text(&mut stream, 400, "websocket only");
        return;
    }
    let token = request.query_param("token").unwrap_or_default();
    if !state.auth.is_client_token(&token) {
        state
            .log
            .warn("acp", "rejected WebSocket with an invalid client token");
        respond_text(&mut stream, 403, "forbidden");
        return;
    }
    let workspace = current_workspace(state);
    let launch = match state
        .backends
        .launch(request.query_param("backend").as_deref(), &workspace)
    {
        Ok(launch) => launch,
        Err(error) => {
            state
                .log
                .warn("acp", &format!("rejected backend selection: {error}"));
            respond_text(&mut stream, 400, &error);
            return;
        }
    };
    let Some(key) = request
        .header("sec-websocket-key")
        .map(|value| value.trim().to_string())
    else {
        respond_text(&mut stream, 400, "missing Sec-WebSocket-Key");
        return;
    };
    if !ws::is_valid_client_key(&key) {
        respond_text(&mut stream, 400, "invalid Sec-WebSocket-Key");
        return;
    }
    if request.header("sec-websocket-version") != Some("13") {
        respond_text(&mut stream, 426, "unsupported WebSocket version");
        return;
    }

    // Concurrency slot (released when handle_acp returns).
    let mut current = state.ws_active.load(Ordering::SeqCst);
    loop {
        if current >= state.max_ws {
            respond_text(&mut stream, 503, "too many WebSocket sessions");
            return;
        }
        match state.ws_active.compare_exchange(
            current,
            current + 1,
            Ordering::SeqCst,
            Ordering::SeqCst,
        ) {
            Ok(_) => break,
            Err(observed) => current = observed,
        }
    }
    struct SlotGuard<'a>(&'a AtomicUsize);
    impl Drop for SlotGuard<'_> {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }
    let _guard = SlotGuard(&state.ws_active);

    let response = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
        ws::accept_key(&key)
    );
    if stream.write_all(response.as_bytes()).is_err() || stream.flush().is_err() {
        return;
    }
    let _ = stream.set_read_timeout(None);
    let _ = stream.set_write_timeout(None);
    if let Ok(clone) = stream.try_clone() {
        if let Ok(mut registry) = state.ws_registry.lock() {
            if registry.len() >= MAX_WS_REGISTRY {
                registry.remove(0);
            }
            registry.push(clone);
        }
    }
    let log = state.log.clone();
    if let Some((url, token)) = &launch.websocket {
        bridge::run_acp_websocket(stream, url, token.as_deref(), log);
    } else {
        bridge::run_acp_session_with(stream, &launch, log);
    }
}
