//! OAuth 2.1 + PKCE flow for HTTP MCP servers (P2 T030/T031).
//!
//! Tokens and refresh tokens are stored only in the Windows credential manager
//! (`secrets::mcp_oauth_account`), never in files, logs or ACP messages. The
//! authorization code flow uses a single-use loopback callback on a random
//! port, with a pasted-callback fallback; `state` and PKCE S256 are always
//! verified before exchanging a code.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use url::Url;

pub const CALLBACK_TIMEOUT_SECS: u64 = 120;
pub const EXPIRY_SKEW_SECS: u64 = 60;
const MAX_RESPONSE_BYTES: usize = 512 * 1024;

#[derive(Debug, PartialEq, Eq)]
enum BoundedReadError {
    TooLarge,
    Transport(String),
}

struct BodyBudget {
    bytes: Vec<u8>,
    limit: usize,
}

impl BodyBudget {
    fn new(limit: usize, expected: Option<u64>) -> Self {
        let capacity = expected.unwrap_or(0).min(limit as u64) as usize;
        Self {
            bytes: Vec::with_capacity(capacity),
            limit,
        }
    }

    fn push(&mut self, chunk: &[u8]) -> Result<(), BoundedReadError> {
        if chunk.len() > self.limit.saturating_sub(self.bytes.len()) {
            return Err(BoundedReadError::TooLarge);
        }
        self.bytes.extend_from_slice(chunk);
        Ok(())
    }

    fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

/// Streams an async response body while enforcing the cap on bytes actually
/// received. Checking `content_length` alone is insufficient because a server
/// may omit it or lie about it, and `Response::bytes()` buffers the whole body
/// before returning.
async fn read_limited_response(
    mut response: reqwest::Response,
    limit: usize,
) -> Result<Vec<u8>, BoundedReadError> {
    let expected = response.content_length();
    if expected.is_some_and(|len| len > limit as u64) {
        return Err(BoundedReadError::TooLarge);
    }
    let mut budget = BodyBudget::new(limit, expected);
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| BoundedReadError::Transport(error.to_string()))?
    {
        budget.push(&chunk)?;
    }
    Ok(budget.into_bytes())
}

/// Blocking counterpart of [`read_limited_response`] for the bridge refresh
/// path. Reads at most `limit + 1` bytes so an oversized body cannot be
/// buffered before the check.
fn read_limited_blocking(
    mut response: reqwest::blocking::Response,
    limit: usize,
) -> Result<Vec<u8>, BoundedReadError> {
    let expected = response.content_length();
    if expected.is_some_and(|len| len > limit as u64) {
        return Err(BoundedReadError::TooLarge);
    }
    let mut budget = BodyBudget::new(limit, expected);
    let mut buffer = [0u8; 16 * 1024];
    loop {
        let read = response
            .read(&mut buffer)
            .map_err(|error| BoundedReadError::Transport(error.to_string()))?;
        if read == 0 {
            break;
        }
        budget.push(&buffer[..read])?;
    }
    Ok(budget.into_bytes())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthStart {
    pub auth_url: String,
    pub redirect_uri: String,
    pub state: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OAuthStatus {
    pub signed_in: bool,
    pub expires_at: Option<u64>,
    pub needs_reauth: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenSet {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TokenAction {
    Usable,
    NeedsRefresh,
    NeedsReauth,
}

#[derive(Clone, Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
}

#[derive(Clone, Debug)]
struct Metadata {
    authorization_endpoint: String,
    token_endpoint: String,
    registration_endpoint: Option<String>,
    revocation_endpoint: Option<String>,
}

#[derive(Debug)]
struct PendingFlow {
    host_id: String,
    server_id: String,
    verifier: String,
    redirect_uri: String,
    client_id: String,
    client_secret: Option<String>,
    token_endpoint: String,
    listener: Option<TcpListener>,
    /// Audit batch 3: flows the user never finished used to keep their PKCE
    /// verifier and bound loopback listener alive until the process exited.
    started_at: std::time::Instant,
}

/// A flow that was never completed is swept after twice the callback window:
/// the verifier is dead weight and the bound port is a local resource.
const PENDING_FLOW_TTL: std::time::Duration =
    std::time::Duration::from_secs(2 * CALLBACK_TIMEOUT_SECS);

/// Drops expired flows (closing their loopback listeners) before the caller
/// touches the map.
fn sweep_expired_flows(map: &mut HashMap<String, PendingFlow>) {
    let expired: Vec<String> = map
        .iter()
        .filter(|(_, flow)| flow.started_at.elapsed() >= PENDING_FLOW_TTL)
        .map(|(state, _)| state.clone())
        .collect();
    for state in expired {
        if let Some(mut flow) = map.remove(&state) {
            flow.listener.take();
        }
    }
}

#[derive(Clone, Debug)]
struct FlowSnapshot {
    host_id: String,
    server_id: String,
    verifier: String,
    redirect_uri: String,
    client_id: String,
    client_secret: Option<String>,
    token_endpoint: String,
}

fn pending_flows() -> &'static Mutex<HashMap<String, PendingFlow>> {
    static FLOWS: OnceLock<Mutex<HashMap<String, PendingFlow>>> = OnceLock::new();
    FLOWS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn random_bytes(len: usize) -> Vec<u8> {
    let mut bytes = vec![0u8; len];
    rand::rng().fill_bytes(&mut bytes);
    bytes
}

pub fn code_challenge(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

pub fn pkce_pair() -> (String, String) {
    let verifier = URL_SAFE_NO_PAD.encode(random_bytes(32));
    let challenge = code_challenge(&verifier);
    (verifier, challenge)
}

pub fn random_state() -> String {
    URL_SAFE_NO_PAD.encode(random_bytes(24))
}

pub fn parse_callback(input: &str, expected_state: &str) -> Result<String, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("回调地址为空".to_string());
    }
    let url = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        Url::parse(trimmed).map_err(|_| "回调地址不是有效的 URL".to_string())?
    } else {
        let query = trimmed.trim_start_matches('?');
        Url::parse(&format!("http://127.0.0.1/callback?{query}"))
            .map_err(|_| "回调内容不是有效的 URL".to_string())?
    };
    let mut code = None;
    let mut state = None;
    let mut error = None;
    for (key, value) in url.query_pairs() {
        match key.as_ref() {
            "code" => code = Some(value.into_owned()),
            "state" => state = Some(value.into_owned()),
            "error" => error = Some(value.into_owned()),
            _ => {}
        }
    }
    if let Some(error) = error {
        return Err(format!("授权服务器拒绝：{error}"));
    }
    if state.as_deref() != Some(expected_state) {
        return Err("state 不匹配，已拒绝回调".to_string());
    }
    code.filter(|value| !value.is_empty())
        .ok_or_else(|| "回调缺少 code".to_string())
}

pub fn parse_token_response(body: &str, now: u64) -> Result<TokenSet, String> {
    let parsed: TokenResponse =
        serde_json::from_str(body).map_err(|_| "授权服务器返回了无效的令牌响应".to_string())?;
    if parsed.access_token.is_empty() {
        return Err("授权服务器返回了空令牌".to_string());
    }
    Ok(TokenSet {
        access_token: parsed.access_token,
        refresh_token: parsed.refresh_token.filter(|value| !value.is_empty()),
        expires_at: parsed.expires_in.map(|seconds| now.saturating_add(seconds)),
    })
}

pub fn token_action(expires_at: Option<u64>, has_refresh: bool, now: u64) -> TokenAction {
    match expires_at {
        None => TokenAction::Usable,
        Some(expires_at) if expires_at > now.saturating_add(EXPIRY_SKEW_SECS) => {
            TokenAction::Usable
        }
        Some(_) if has_refresh => TokenAction::NeedsRefresh,
        Some(_) => TokenAction::NeedsReauth,
    }
}

fn valid_endpoint(endpoint: &str) -> bool {
    let Ok(url) = Url::parse(endpoint) else {
        return false;
    };
    match url.scheme() {
        "https" => true,
        "http" => matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "::1")),
        _ => false,
    }
}

fn build_authorize_url(
    metadata: &Metadata,
    client_id: &str,
    redirect_uri: &str,
    state: &str,
    challenge: &str,
) -> Result<String, String> {
    let mut url = Url::parse(&metadata.authorization_endpoint)
        .map_err(|_| "授权端点不是有效的 URL".to_string())?;
    if !valid_endpoint(&metadata.authorization_endpoint) {
        return Err("授权端点必须使用 HTTPS".to_string());
    }
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("state", state)
        .append_pair("code_challenge", challenge)
        .append_pair("code_challenge_method", "S256");
    Ok(url.into())
}

async fn fetch_json(client: &reqwest::Client, url: &str) -> Result<serde_json::Value, String> {
    if !valid_endpoint(url) {
        return Err("元数据地址必须使用 HTTPS".to_string());
    }
    let response = client
        .get(url)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|error| format!("无法获取授权元数据：{error}"))?;
    if !response.status().is_success() {
        return Err(format!("授权元数据请求失败：{}", response.status()));
    }
    let bytes = read_limited_response(response, MAX_RESPONSE_BYTES)
        .await
        .map_err(|error| match error {
            BoundedReadError::TooLarge => "授权元数据过大".to_string(),
            BoundedReadError::Transport(message) => {
                format!("无法读取授权元数据：{message}")
            }
        })?;
    serde_json::from_slice(&bytes).map_err(|_| "授权元数据不是有效的 JSON".to_string())
}

async fn discover_metadata(client: &reqwest::Client, server_url: &str) -> Result<Metadata, String> {
    let server = Url::parse(server_url).map_err(|_| "MCP 地址不是有效的 URL".to_string())?;
    if !valid_endpoint(server_url) {
        return Err("MCP 地址必须使用 HTTPS".to_string());
    }
    let origin = format!(
        "{}://{}{}",
        server.scheme(),
        server.host_str().unwrap_or_default(),
        server
            .port()
            .map(|port| format!(":{port}"))
            .unwrap_or_default()
    );
    let resource_meta_url = format!("{origin}/.well-known/oauth-protected-resource");
    let issuer = match fetch_json(client, &resource_meta_url).await {
        Ok(value) => value
            .get("authorization_servers")
            .and_then(|servers| servers.as_array())
            .and_then(|servers| servers.first())
            .and_then(|server| server.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| origin.clone()),
        Err(_) => origin.clone(),
    };
    let issuer = issuer.trim_end_matches('/').to_string();
    let candidates = [
        format!("{issuer}/.well-known/oauth-authorization-server"),
        format!("{issuer}/.well-known/openid-configuration"),
    ];
    let mut last_error = "未找到授权服务器元数据".to_string();
    for candidate in candidates {
        match fetch_json(client, &candidate).await {
            Ok(value) => {
                let authorization_endpoint = value
                    .get("authorization_endpoint")
                    .and_then(|item| item.as_str())
                    .unwrap_or("")
                    .to_string();
                let token_endpoint = value
                    .get("token_endpoint")
                    .and_then(|item| item.as_str())
                    .unwrap_or("")
                    .to_string();
                if authorization_endpoint.is_empty() || token_endpoint.is_empty() {
                    last_error = "授权服务器元数据缺少端点".to_string();
                    continue;
                }
                if !valid_endpoint(&token_endpoint) {
                    return Err("令牌端点必须使用 HTTPS".to_string());
                }
                return Ok(Metadata {
                    authorization_endpoint,
                    token_endpoint,
                    registration_endpoint: value
                        .get("registration_endpoint")
                        .and_then(|item| item.as_str())
                        .map(str::to_string),
                    revocation_endpoint: value
                        .get("revocation_endpoint")
                        .and_then(|item| item.as_str())
                        .map(str::to_string),
                });
            }
            Err(error) => last_error = error,
        }
    }
    Err(last_error)
}

async fn register_client(
    client: &reqwest::Client,
    metadata: &Metadata,
    redirect_uri: &str,
) -> Result<(String, Option<String>), String> {
    let endpoint = metadata
        .registration_endpoint
        .as_deref()
        .ok_or_else(|| "授权服务器不支持动态客户端注册".to_string())?;
    // Audit C11: every other endpoint from the metadata goes through this
    // check; the registration POST (which carries the redirect_uri) did not.
    if !valid_endpoint(endpoint) {
        return Err("注册端点无效".to_string());
    }
    let response = client
        .post(endpoint)
        .timeout(Duration::from_secs(10))
        .json(&serde_json::json!({
            "client_name": "Siduo",
            "redirect_uris": [redirect_uri],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none"
        }))
        .send()
        .await
        .map_err(|error| format!("动态客户端注册失败：{error}"))?;
    if !response.status().is_success() {
        return Err(format!("动态客户端注册失败：{}", response.status()));
    }
    let bytes = read_limited_response(response, MAX_RESPONSE_BYTES)
        .await
        .map_err(|error| match error {
            BoundedReadError::TooLarge => "客户端注册响应过大".to_string(),
            BoundedReadError::Transport(message) => {
                format!("无法读取客户端注册响应：{message}")
            }
        })?;
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|_| "客户端注册响应无效".to_string())?;
    let client_id = value
        .get("client_id")
        .and_then(|item| item.as_str())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "客户端注册响应缺少 client_id".to_string())?
        .to_string();
    let client_secret = value
        .get("client_secret")
        .and_then(|item| item.as_str())
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    Ok((client_id, client_secret))
}

async fn post_token(
    client: &reqwest::Client,
    token_endpoint: &str,
    form: &[(&str, &str)],
    client_secret: Option<&str>,
) -> Result<TokenSet, String> {
    let mut request = client
        .post(token_endpoint)
        .timeout(Duration::from_secs(15))
        .form(form);
    if let Some(secret) = client_secret {
        request = request.basic_auth(
            form.iter()
                .find(|(key, _)| *key == "client_id")
                .map(|(_, value)| *value)
                .unwrap_or_default(),
            Some(secret),
        );
    }
    let response = request
        .send()
        .await
        .map_err(|error| format!("令牌请求失败：{error}"))?;
    let status = response.status();
    let bytes = read_limited_response(response, MAX_RESPONSE_BYTES)
        .await
        .map_err(|error| match error {
            BoundedReadError::TooLarge => "令牌响应过大".to_string(),
            BoundedReadError::Transport(message) => {
                format!("无法读取令牌响应：{message}")
            }
        })?;
    let body = String::from_utf8_lossy(&bytes);
    if !status.is_success() {
        return Err(format!("令牌请求被拒绝：{status}"));
    }
    parse_token_response(&body, now_secs())
}

/// Every credential kind written for an OAuth MCP server. Sign-out and entry
/// deletion clear all of them, collecting failures per kind.
const TOKEN_KINDS: [&str; 7] = [
    "token",
    "refresh",
    "expires_at",
    "client_id",
    "client_secret",
    "token_endpoint",
    "revocation_endpoint",
];

/// Restores one credential field to its previous stored value (`None` clears
/// it). Used only to roll back a partially applied [`store_tokens`].
fn restore_oauth_value(
    host_id: &str,
    server_id: &str,
    kind: &str,
    previous: Option<&str>,
) -> Result<(), String> {
    match previous {
        Some(value) => crate::secrets::set_mcp_oauth(host_id, server_id, kind, value),
        None => crate::secrets::clear_mcp_oauth(host_id, server_id, kind),
    }
}

/// Writes a token set without leaving a half-updated triple behind.
///
/// Order matters (FR-034): the rotated refresh token first (only when the
/// response carries one that differs from what is stored), then the access
/// token, and expiry last. That way a new access token is never written before
/// its refresh token, and it is never left paired with the old `expires_at`
/// (which would make a fresh token look expired). Any failure rolls the
/// already-written fields back to their previous values. Error messages name
/// only the field/op, never a token value.
fn store_tokens(host_id: &str, server_id: &str, tokens: &TokenSet) -> Result<(), String> {
    let previous_token = crate::secrets::get_mcp_oauth(host_id, server_id, "token");
    let previous_refresh = crate::secrets::get_mcp_oauth(host_id, server_id, "refresh");
    let rotated_refresh = tokens
        .refresh_token
        .as_deref()
        .filter(|refresh| previous_refresh.as_deref() != Some(*refresh));

    // 1) Rotated refresh token.
    if let Some(refresh) = rotated_refresh {
        if let Err(error) = crate::secrets::set_mcp_oauth(host_id, server_id, "refresh", refresh) {
            // A failed set leaves the previous refresh in place; nothing else
            // was written, so there is no half-update to undo.
            return Err(format!("写入 OAuth 刷新令牌失败：{error}"));
        }
    }

    // 2) Access token.
    if let Err(error) =
        crate::secrets::set_mcp_oauth(host_id, server_id, "token", &tokens.access_token)
    {
        let mut message = format!("写入 OAuth 访问令牌失败：{error}");
        if rotated_refresh.is_some() {
            if let Err(rollback) =
                restore_oauth_value(host_id, server_id, "refresh", previous_refresh.as_deref())
            {
                message.push_str(&format!("；回滚刷新令牌失败：{rollback}"));
            }
        }
        return Err(message);
    }

    // 3) Expiry last; `None` clears the previous expiry.
    let expiry_result = match tokens.expires_at {
        Some(expires_at) => {
            crate::secrets::set_mcp_oauth(host_id, server_id, "expires_at", &expires_at.to_string())
        }
        None => crate::secrets::clear_mcp_oauth(host_id, server_id, "expires_at"),
    };
    if let Err(error) = expiry_result {
        // A failed set/clear leaves the previous expiry in place, so roll the
        // freshly written token/refresh back to match it instead of leaving a
        // new token judged expired against the old `expires_at`.
        let mut message = format!("写入 OAuth 过期时间失败：{error}");
        if let Err(rollback) =
            restore_oauth_value(host_id, server_id, "token", previous_token.as_deref())
        {
            message.push_str(&format!("；回滚访问令牌失败：{rollback}"));
        }
        if rotated_refresh.is_some() {
            if let Err(rollback) =
                restore_oauth_value(host_id, server_id, "refresh", previous_refresh.as_deref())
            {
                message.push_str(&format!("；回滚刷新令牌失败：{rollback}"));
            }
        }
        return Err(message);
    }
    Ok(())
}

/// Clears every stored OAuth kind for one server. Every kind is attempted so a
/// single failure does not skip the rest; failures are aggregated into a
/// readable error naming the kinds (never the secret values). Retrying is
/// idempotent: kinds already cleared succeed without a stored entry.
pub(crate) fn clear_tokens(host_id: &str, server_id: &str) -> Result<(), String> {
    let mut failures = Vec::new();
    for kind in TOKEN_KINDS {
        if let Err(error) = crate::secrets::clear_mcp_oauth(host_id, server_id, kind) {
            failures.push(format!("{kind}（{error}）"));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "清理 {host_id}/{server_id} 的 OAuth 凭据失败：{}",
            failures.join("；")
        ))
    }
}

fn cached_metadata(
    host_id: &str,
    server_id: &str,
) -> Option<(String, String, Option<String>, Option<String>)> {
    let client_id = crate::secrets::get_mcp_oauth(host_id, server_id, "client_id")?;
    let token_endpoint = crate::secrets::get_mcp_oauth(host_id, server_id, "token_endpoint")?;
    let client_secret = crate::secrets::get_mcp_oauth(host_id, server_id, "client_secret");
    let revocation_endpoint =
        crate::secrets::get_mcp_oauth(host_id, server_id, "revocation_endpoint");
    Some((
        client_id,
        token_endpoint,
        client_secret,
        revocation_endpoint,
    ))
}

fn accept_loopback(listener: TcpListener, expected_state: &str) -> Result<String, String> {
    let deadline = std::time::Instant::now() + Duration::from_secs(CALLBACK_TIMEOUT_SECS);
    loop {
        let remaining = deadline
            .checked_duration_since(std::time::Instant::now())
            .ok_or_else(|| "等待授权回调超时".to_string())?;
        let listener = listener.try_clone().map_err(|error| error.to_string())?;
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        match listener.accept() {
            Ok((mut stream, _)) => {
                stream.set_nonblocking(false).ok();
                stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
                let head = crate::local_http::read_head(&mut stream).unwrap_or_default();
                let target = crate::local_http::request_line(&head)
                    .map(|(_, target)| target.to_string())
                    .unwrap_or_default();
                let query = target.split_once('?').map(|(_, query)| query).unwrap_or("");
                let body =
                    "<!doctype html><meta charset=\"utf-8\"><p>授权完成，可以关闭此窗口。</p>";
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
                return parse_callback(query, expected_state);
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(25).min(remaining));
            }
            Err(error) => return Err(format!("等待授权回调失败：{error}")),
        }
    }
}

/// Opens a URL in the default browser. Only HTTPS authorization URLs are
/// accepted so a malformed endpoint can never launch an arbitrary scheme.
#[cfg(windows)]
pub fn open_browser(url: &str) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let parsed = Url::parse(url).map_err(|_| "授权地址无效".to_string())?;
    if parsed.scheme() != "https" {
        return Err("只允许打开 HTTPS 授权地址".to_string());
    }
    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let wide: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: both strings are NUL-terminated UTF-16 buffers that outlive the call.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            wide.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    if result as isize > 32 {
        Ok(())
    } else {
        Err("无法打开默认浏览器".to_string())
    }
}

/// Non-Windows counterpart: hand the URL to the platform opener. The HTTPS-only
/// rule matches the Windows implementation above.
#[cfg(not(windows))]
pub fn open_browser(url: &str) -> Result<(), String> {
    let parsed = Url::parse(url).map_err(|_| "授权地址无效".to_string())?;
    if parsed.scheme() != "https" {
        return Err("只允许打开 HTTPS 授权地址".to_string());
    }
    let program = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program)
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("无法打开默认浏览器：{error}"))
}

#[tauri::command]
pub async fn mcp_oauth_begin(host_id: String, server_id: String) -> Result<AuthStart, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    let registry = crate::mcp_registry::load_registry(&crate::data_root()?)?;
    let entry = registry
        .entries
        .iter()
        .find(|entry| entry.host_id == host_id && entry.server_id == server_id)
        .ok_or_else(|| "MCP 服务器不存在".to_string())?;
    if entry.transport != "http" || entry.url.is_empty() {
        return Err("只有 HTTP MCP 服务器支持 OAuth".to_string());
    }
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| error.to_string())?;
    let metadata = discover_metadata(&client, &entry.url).await?;
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|error| error.to_string())?;
    let port = listener
        .local_addr()
        .map_err(|error| error.to_string())?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");
    let (client_id, client_secret) = register_client(&client, &metadata, &redirect_uri).await?;
    let (verifier, challenge) = pkce_pair();
    let state = random_state();
    let auth_url = build_authorize_url(&metadata, &client_id, &redirect_uri, &state, &challenge)?;
    crate::secrets::set_mcp_oauth(&host_id, &server_id, "client_id", &client_id)?;
    if let Some(secret) = client_secret.as_deref() {
        crate::secrets::set_mcp_oauth(&host_id, &server_id, "client_secret", secret)?;
    }
    crate::secrets::set_mcp_oauth(
        &host_id,
        &server_id,
        "token_endpoint",
        &metadata.token_endpoint,
    )?;
    if let Some(revocation) = metadata.revocation_endpoint.as_deref() {
        crate::secrets::set_mcp_oauth(&host_id, &server_id, "revocation_endpoint", revocation)?;
    }
    let mut map = pending_flows()
        .lock()
        .map_err(|_| "OAuth 状态锁不可用".to_string())?;
    sweep_expired_flows(&mut map);
    map.insert(
        state.clone(),
        PendingFlow {
            host_id,
            server_id,
            verifier,
            redirect_uri: redirect_uri.clone(),
            client_id,
            client_secret,
            token_endpoint: metadata.token_endpoint,
            listener: Some(listener),
            started_at: std::time::Instant::now(),
        },
    );
    open_browser(&auth_url)?;
    Ok(AuthStart {
        auth_url,
        redirect_uri,
        state,
    })
}

async fn finish_flow(state: &str, callback: &str) -> Result<OAuthStatus, String> {
    let flow = {
        let guard = pending_flows()
            .lock()
            .map_err(|_| "OAuth 状态锁不可用".to_string())?;
        let pending = guard
            .get(state)
            .ok_or_else(|| "授权流程已过期或不存在".to_string())?;
        FlowSnapshot {
            host_id: pending.host_id.clone(),
            server_id: pending.server_id.clone(),
            verifier: pending.verifier.clone(),
            redirect_uri: pending.redirect_uri.clone(),
            client_id: pending.client_id.clone(),
            client_secret: pending.client_secret.clone(),
            token_endpoint: pending.token_endpoint.clone(),
        }
    };
    let code = parse_callback(callback, state)?;
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| error.to_string())?;
    let form = [
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("redirect_uri", flow.redirect_uri.as_str()),
        ("client_id", flow.client_id.as_str()),
        ("code_verifier", flow.verifier.as_str()),
    ];
    let tokens = post_token(
        &client,
        &flow.token_endpoint,
        &form,
        flow.client_secret.as_deref(),
    )
    .await?;
    store_tokens(&flow.host_id, &flow.server_id, &tokens)?;
    pending_flows()
        .lock()
        .map_err(|_| "OAuth 状态锁不可用".to_string())?
        .remove(state);
    status_for(&flow.host_id, &flow.server_id)
}

fn status_for(host_id: &str, server_id: &str) -> Result<OAuthStatus, String> {
    let token = crate::secrets::get_mcp_oauth(host_id, server_id, "token");
    let refresh = crate::secrets::get_mcp_oauth(host_id, server_id, "refresh").is_some();
    let expires_at = crate::secrets::get_mcp_oauth(host_id, server_id, "expires_at")
        .and_then(|value| value.parse::<u64>().ok());
    let signed_in = token.is_some();
    let action = if signed_in {
        token_action(expires_at, refresh, now_secs())
    } else {
        TokenAction::NeedsReauth
    };
    Ok(OAuthStatus {
        signed_in,
        expires_at,
        needs_reauth: signed_in && action == TokenAction::NeedsReauth,
    })
}

#[tauri::command]
pub async fn mcp_oauth_complete_loopback(state: String) -> Result<OAuthStatus, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    let listener = pending_flows()
        .lock()
        .map_err(|_| "OAuth 状态锁不可用".to_string())?
        .get_mut(&state)
        .and_then(|flow| flow.listener.take())
        .ok_or_else(|| "没有等待中的回环回调".to_string())?;
    let expected = state.clone();
    let callback =
        tauri::async_runtime::spawn_blocking(move || accept_loopback(listener, &expected))
            .await
            .map_err(|error| error.to_string())??;
    finish_flow(&state, &callback).await
}

#[tauri::command]
pub async fn mcp_oauth_complete_paste(
    state: String,
    callback: String,
) -> Result<OAuthStatus, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    finish_flow(&state, &callback).await
}

/// Everything one refresh attempt needs after the stored metadata is read.
/// Deliberately not `Debug`: it carries the refresh token and client secret.
struct RefreshRequest {
    token_endpoint: String,
    client_id: String,
    client_secret: Option<String>,
    refresh_token: String,
}

/// The network half of a refresh; injectable so tests can count requests and
/// drive overlap without touching the network.
type RefreshFetch = dyn Fn(&RefreshRequest) -> Result<TokenSet, String> + Send + Sync;

/// One in-flight refresh shared by every caller for the same
/// `(host_id, server_id)`: the leader performs the refresh and stores the
/// result; followers wait on the condvar and receive a clone of the same
/// `Result<TokenSet, String>` (including the same error string on failure).
/// Async and blocking paths share this table, so they single-flight together.
struct RefreshFlight {
    result: Mutex<Option<Result<TokenSet, String>>>,
    ready: Condvar,
    /// Test-only observer: how many callers joined this flight as followers.
    #[cfg(test)]
    followers: std::sync::atomic::AtomicUsize,
}

type RefreshKey = (String, String);
type RefreshFlightTable = HashMap<RefreshKey, Arc<RefreshFlight>>;

fn refresh_flights() -> &'static Mutex<RefreshFlightTable> {
    static FLIGHTS: OnceLock<Mutex<RefreshFlightTable>> = OnceLock::new();
    FLIGHTS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lock_flights() -> std::sync::MutexGuard<'static, RefreshFlightTable> {
    refresh_flights()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Publishes the leader's result once and removes the entry when dropped. If
/// the leader unwinds (panic), the drop guard still publishes an error so
/// followers never wait forever.
struct RefreshLeader {
    key: (String, String),
    flight: Arc<RefreshFlight>,
    published: bool,
}

impl RefreshLeader {
    fn publish(&mut self, result: Result<TokenSet, String>) {
        if self.published {
            return;
        }
        self.published = true;
        {
            let mut slot = self
                .flight
                .result
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if slot.is_none() {
                *slot = Some(result);
            }
        }
        self.flight.ready.notify_all();
    }

    fn finish(mut self, result: Result<TokenSet, String>) -> Result<TokenSet, String> {
        self.publish(result.clone());
        result
    }
}

impl Drop for RefreshLeader {
    fn drop(&mut self) {
        if !self.published {
            self.publish(Err("刷新令牌失败：刷新任务被中断".to_string()));
        }
        let mut flights = lock_flights();
        if flights
            .get(&self.key)
            .is_some_and(|current| Arc::ptr_eq(current, &self.flight))
        {
            flights.remove(&self.key);
        }
    }
}

fn wait_for_flight(flight: &RefreshFlight) -> Result<TokenSet, String> {
    let mut slot = flight
        .result
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    while slot.is_none() {
        slot = flight
            .ready
            .wait(slot)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
    }
    slot.clone()
        .expect("refresh result is published before notifying")
}

fn refresh_single_flight_with(
    host_id: &str,
    server_id: &str,
    fetch: Arc<RefreshFetch>,
) -> Result<TokenSet, String> {
    let key = (host_id.to_string(), server_id.to_string());
    // Hold the in-flight table lock only long enough to join or create the
    // entry; never while fetching or waiting. The secrets store is never
    // locked here either, so different servers refresh independently.
    let (flight, is_leader) = {
        let mut flights = lock_flights();
        match flights.get(&key) {
            Some(existing) => {
                #[cfg(test)]
                existing
                    .followers
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                (Arc::clone(existing), false)
            }
            None => {
                let flight = Arc::new(RefreshFlight {
                    result: Mutex::new(None),
                    ready: Condvar::new(),
                    #[cfg(test)]
                    followers: std::sync::atomic::AtomicUsize::new(0),
                });
                flights.insert(key.clone(), Arc::clone(&flight));
                (flight, true)
            }
        }
    };
    if is_leader {
        let leader = RefreshLeader {
            key,
            flight,
            published: false,
        };
        let result = perform_refresh(host_id, server_id, fetch.as_ref());
        leader.finish(result)
    } else {
        wait_for_flight(&flight)
    }
}

fn latest_stored_tokens(
    host_id: &str,
    server_id: &str,
    current_refresh: Option<&str>,
) -> Result<TokenSet, String> {
    let Some(access_token) = crate::secrets::get_mcp_oauth(host_id, server_id, "token") else {
        return Err("刷新结果已被并发刷新取代，且当前没有可用令牌".to_string());
    };
    let expires_at = crate::secrets::get_mcp_oauth(host_id, server_id, "expires_at")
        .and_then(|value| value.parse::<u64>().ok());
    Ok(TokenSet {
        access_token,
        refresh_token: current_refresh.map(str::to_string),
        expires_at,
    })
}

fn perform_refresh(
    host_id: &str,
    server_id: &str,
    fetch: &RefreshFetch,
) -> Result<TokenSet, String> {
    // Remember which refresh token this attempt is derived from before the
    // network call so we can tell afterwards whether another refresh replaced
    // it while we were in flight.
    let Some(previous_refresh) = crate::secrets::get_mcp_oauth(host_id, server_id, "refresh")
    else {
        return Err("需要重新授权：没有可用的刷新令牌".to_string());
    };
    let Some((client_id, token_endpoint, client_secret, _)) = cached_metadata(host_id, server_id)
    else {
        return Err("需要重新授权：缺少客户端信息".to_string());
    };
    if !valid_endpoint(&token_endpoint) {
        return Err("令牌端点无效".to_string());
    }
    let request = RefreshRequest {
        token_endpoint,
        client_id,
        client_secret,
        refresh_token: previous_refresh.clone(),
    };
    let tokens = fetch(&request)?;
    // Compare-and-swap on the stored refresh token. If another refresh (or a
    // sign-out) changed it while this request was in flight, the newer stored
    // credentials win: this stale result is discarded, never written. The
    // caller gets the latest stored tokens; if no usable token remains we
    // return an error saying the refresh was superseded.
    let current_refresh = crate::secrets::get_mcp_oauth(host_id, server_id, "refresh");
    if current_refresh.as_deref() != Some(previous_refresh.as_str()) {
        return latest_stored_tokens(host_id, server_id, current_refresh.as_deref());
    }
    store_tokens(host_id, server_id, &tokens)?;
    Ok(tokens)
}

fn fetch_refresh_network(request: &RefreshRequest) -> Result<TokenSet, String> {
    let client = reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|error| error.to_string())?;
    let mut builder = client.post(&request.token_endpoint).form(&[
        ("grant_type", "refresh_token"),
        ("refresh_token", request.refresh_token.as_str()),
        ("client_id", request.client_id.as_str()),
    ]);
    if let Some(secret) = request.client_secret.as_deref() {
        builder = builder.basic_auth(&request.client_id, Some(secret));
    }
    let response = builder
        .send()
        .map_err(|error| format!("刷新令牌请求失败：{error}"))?;
    let status = response.status();
    let bytes =
        read_limited_blocking(response, MAX_RESPONSE_BYTES).map_err(|error| match error {
            BoundedReadError::TooLarge => "令牌响应过大".to_string(),
            BoundedReadError::Transport(message) => {
                format!("无法读取刷新响应：{message}")
            }
        })?;
    if !status.is_success() {
        return Err("需要重新授权：刷新令牌被拒绝".to_string());
    }
    parse_token_response(&String::from_utf8_lossy(&bytes), now_secs())
}

/// Blocking refresh used by the ACP bridge (which runs on its own OS threads
/// outside the async runtime) before wiring an HTTP MCP session. Shares the
/// process-wide single-flight entry for `(host_id, server_id)` with
/// [`refresh_for`].
pub fn refresh_blocking(host_id: &str, server_id: &str) -> Result<TokenSet, String> {
    refresh_single_flight_with(host_id, server_id, Arc::new(fetch_refresh_network))
}

fn token_for_bridge_with(
    host_id: &str,
    server_id: &str,
    fetch: Arc<RefreshFetch>,
) -> Option<String> {
    let token = crate::secrets::get_mcp_oauth(host_id, server_id, "token")?;
    let refresh = crate::secrets::get_mcp_oauth(host_id, server_id, "refresh").is_some();
    let expires_at = crate::secrets::get_mcp_oauth(host_id, server_id, "expires_at")
        .and_then(|value| value.parse::<u64>().ok());
    match token_action(expires_at, refresh, now_secs()) {
        TokenAction::Usable => Some(token),
        TokenAction::NeedsRefresh => refresh_single_flight_with(host_id, server_id, fetch)
            .ok()
            .map(|tokens| tokens.access_token),
        TokenAction::NeedsReauth => None,
    }
}

/// Token provider for the ACP bridge: usable tokens are returned as-is;
/// expired tokens are refreshed first, and an unrecoverable failure resolves to
/// `None` so the session request is rejected instead of carrying a stale token.
pub fn token_for_bridge(host_id: &str, server_id: &str) -> Option<String> {
    token_for_bridge_with(host_id, server_id, Arc::new(fetch_refresh_network))
}

#[tauri::command]
pub fn mcp_oauth_status(host_id: String, server_id: String) -> Result<OAuthStatus, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    status_for(&host_id, &server_id)
}

#[cfg(test)]
async fn refresh_for_with(
    host_id: &str,
    server_id: &str,
    fetch: Arc<RefreshFetch>,
) -> Result<TokenSet, String> {
    let host = host_id.to_string();
    let server = server_id.to_string();
    // The shared flight waits on a condvar; run it on the blocking pool so
    // async callers never block a tokio worker while another refresh is in
    // flight.
    tauri::async_runtime::spawn_blocking(move || refresh_single_flight_with(&host, &server, fetch))
        .await
        .map_err(|error| format!("刷新令牌任务失败：{error}"))?
}

pub async fn refresh_for(host_id: &str, server_id: &str) -> Result<TokenSet, String> {
    let host = host_id.to_string();
    let server = server_id.to_string();
    tauri::async_runtime::spawn_blocking(move || refresh_blocking(&host, &server))
        .await
        .map_err(|error| format!("刷新令牌任务失败：{error}"))?
}

#[tauri::command]
pub async fn mcp_oauth_refresh(host_id: String, server_id: String) -> Result<OAuthStatus, String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    refresh_for(&host_id, &server_id).await?;
    status_for(&host_id, &server_id)
}

#[tauri::command]
pub async fn mcp_oauth_sign_out(host_id: String, server_id: String) -> Result<(), String> {
    crate::features::require(crate::features::SHARED_LIBRARY)?;
    if let (Some(token), Some((_, _, _, Some(revocation)))) = (
        crate::secrets::get_mcp_oauth(&host_id, &server_id, "token"),
        cached_metadata(&host_id, &server_id),
    ) {
        if valid_endpoint(&revocation) {
            if let Ok(client) = reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .build()
            {
                let _ = client
                    .post(&revocation)
                    .timeout(Duration::from_secs(10))
                    .form(&[
                        ("token", token.as_str()),
                        ("token_type_hint", "access_token"),
                    ])
                    .send()
                    .await;
            }
        }
    }
    clear_tokens(&host_id, &server_id)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_matches_rfc7636_vector() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(
            code_challenge(verifier),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        let (verifier, challenge) = pkce_pair();
        assert!(verifier.len() >= 43);
        assert_eq!(code_challenge(&verifier), challenge);
        assert_ne!(random_state(), random_state());
    }

    #[test]
    fn callback_parsing_enforces_state_and_supports_paste() {
        let code =
            parse_callback("http://127.0.0.1:4000/callback?code=abc123&state=s1", "s1").unwrap();
        assert_eq!(code, "abc123");
        // Pasted query fragment works too.
        assert_eq!(parse_callback("code=xyz&state=s1", "s1").unwrap(), "xyz");
        assert!(parse_callback("code=abc&state=wrong", "s1")
            .unwrap_err()
            .contains("state"));
        assert!(
            parse_callback("http://127.0.0.1/cb?error=access_denied&state=s1", "s1")
                .unwrap_err()
                .contains("access_denied")
        );
        assert!(parse_callback("code=&state=s1", "s1").is_err());
    }

    #[test]
    fn expiry_prefers_refresh_and_reports_reauth_when_refresh_is_missing() {
        assert_eq!(token_action(None, false, 100), TokenAction::Usable);
        assert_eq!(token_action(Some(1000), false, 100), TokenAction::Usable);
        assert_eq!(
            token_action(Some(130), true, 100),
            TokenAction::NeedsRefresh
        );
        assert_eq!(
            token_action(Some(130), false, 100),
            TokenAction::NeedsReauth
        );
        let tokens = parse_token_response(
            r#"{"access_token":"a","refresh_token":"r","expires_in":3600}"#,
            100,
        )
        .unwrap();
        assert_eq!(tokens.expires_at, Some(3700));
        assert_eq!(tokens.refresh_token.as_deref(), Some("r"));
        assert!(parse_token_response(r#"{"access_token":""}"#, 100).is_err());
    }

    #[test]
    fn authorize_url_has_pkce_state_and_rejects_insecure_endpoints() {
        let metadata = Metadata {
            authorization_endpoint: "https://auth.example.test/authorize".to_string(),
            token_endpoint: "https://auth.example.test/token".to_string(),
            registration_endpoint: None,
            revocation_endpoint: None,
        };
        let url = build_authorize_url(
            &metadata,
            "client-1",
            "http://127.0.0.1:5555/callback",
            "state-1",
            "challenge-1",
        )
        .unwrap();
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("state=state-1"));
        assert!(url.contains("code_challenge=challenge-1"));
        let insecure = Metadata {
            authorization_endpoint: "http://auth.example.test/authorize".to_string(),
            ..metadata
        };
        assert!(
            build_authorize_url(&insecure, "c", "http://127.0.0.1:5555/callback", "s", "ch")
                .is_err()
        );
        assert!(valid_endpoint("http://127.0.0.1:8080/token"));
        assert!(!valid_endpoint("javascript:alert(1)"));
    }

    fn chunked_server(body: Vec<u8>) -> String {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request);
            let head =
                b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(head);
            let _ = write!(stream, "{:x}\r\n", body.len());
            let _ = stream.write_all(&body);
            let _ = stream.write_all(b"\r\n0\r\n\r\n");
            let _ = stream.flush();
        });
        format!("http://127.0.0.1:{port}/")
    }

    #[test]
    fn response_readers_accept_bodies_within_the_limit() {
        let body = vec![b'y'; 8];
        let url = chunked_server(body.clone());
        let client = reqwest::blocking::Client::builder()
            .no_proxy()
            .build()
            .unwrap();
        let response = client.get(url).send().unwrap();
        assert_eq!(read_limited_blocking(response, 16).unwrap(), body);

        let url = chunked_server(vec![b'y'; 8]);
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let result = tauri::async_runtime::block_on(async move {
            let response = client.get(url).send().await.unwrap();
            read_limited_response(response, 16).await
        });
        assert_eq!(result.unwrap(), vec![b'y'; 8]);
    }

    #[test]
    fn response_readers_stop_at_the_byte_limit() {
        let body = vec![b'x'; 64];
        let url = chunked_server(body.clone());
        let client = reqwest::blocking::Client::builder()
            .no_proxy()
            .build()
            .unwrap();
        let response = client.get(url).send().unwrap();
        assert_eq!(
            read_limited_blocking(response, 16),
            Err(BoundedReadError::TooLarge)
        );

        let url = chunked_server(body);
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let result = tauri::async_runtime::block_on(async move {
            let response = client.get(url).send().await.unwrap();
            read_limited_response(response, 16).await
        });
        assert_eq!(result, Err(BoundedReadError::TooLarge));
    }

    // ---- Batch 6 / FR-034: token write order, single-flight, cleanup -----

    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

    fn unique_oauth_target(tag: &str) -> (String, String) {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::SeqCst);
        (format!("host-{tag}-{id}"), format!("server-{tag}-{id}"))
    }

    fn seed_oauth(host: &str, server: &str, token: &str, refresh: &str, expires_at: u64) {
        crate::secrets::set_mcp_oauth(host, server, "token", token).unwrap();
        crate::secrets::set_mcp_oauth(host, server, "refresh", refresh).unwrap();
        crate::secrets::set_mcp_oauth(host, server, "expires_at", &expires_at.to_string()).unwrap();
        crate::secrets::set_mcp_oauth(host, server, "client_id", "client-1").unwrap();
        crate::secrets::set_mcp_oauth(
            host,
            server,
            "token_endpoint",
            "https://auth.example.test/token",
        )
        .unwrap();
    }

    fn stored_oauth(host: &str, server: &str, kind: &str) -> Option<String> {
        crate::secrets::get_mcp_oauth(host, server, kind)
    }

    fn oauth_account_prefix(host: &str, server: &str) -> String {
        crate::secrets::mcp_oauth_account(host, server, "")
    }

    fn oauth_kinds(ops: &[(String, String)]) -> Vec<(String, String)> {
        ops.iter()
            .map(|(op, account)| {
                let kind = account.rsplit('.').next().unwrap_or(account).to_string();
                (op.clone(), kind)
            })
            .collect()
    }

    #[derive(Clone)]
    struct Gate {
        state: Arc<(Mutex<bool>, Condvar)>,
    }

    impl Gate {
        fn new() -> Self {
            Self {
                state: Arc::new((Mutex::new(false), Condvar::new())),
            }
        }

        fn wait(&self) {
            let (lock, ready) = &*self.state;
            let mut released = lock.lock().unwrap_or_else(|poison| poison.into_inner());
            while !*released {
                released = ready
                    .wait(released)
                    .unwrap_or_else(|poison| poison.into_inner());
            }
        }

        fn release(&self) {
            let (lock, ready) = &*self.state;
            *lock.lock().unwrap_or_else(|poison| poison.into_inner()) = true;
            ready.notify_all();
        }
    }

    fn token_set(access: &str, refresh: Option<&str>) -> TokenSet {
        TokenSet {
            access_token: access.to_string(),
            refresh_token: refresh.map(str::to_string),
            expires_at: Some(now_secs() + 3600),
        }
    }

    fn gated_fetcher(
        calls: Arc<AtomicUsize>,
        started: Arc<AtomicBool>,
        gate: Gate,
        response: Result<TokenSet, String>,
    ) -> Arc<RefreshFetch> {
        Arc::new(move |_request: &RefreshRequest| {
            calls.fetch_add(1, Ordering::SeqCst);
            started.store(true, Ordering::SeqCst);
            gate.wait();
            response.clone()
        })
    }

    fn wait_until(mut condition: impl FnMut() -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !condition() {
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for concurrent refresh state"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn follower_count(host: &str, server: &str) -> usize {
        let key = (host.to_string(), server.to_string());
        lock_flights()
            .get(&key)
            .map(|flight| flight.followers.load(Ordering::SeqCst))
            .unwrap_or(0)
    }

    #[test]
    fn store_tokens_writes_refresh_then_token_then_expiry() {
        let (host, server) = unique_oauth_target("order");
        seed_oauth(&host, &server, "old-access", "old-refresh", 100);
        let prefix = oauth_account_prefix(&host, &server);
        let before = crate::secrets::test_store::ops_for(&prefix).len();
        store_tokens(
            &host,
            &server,
            &TokenSet {
                access_token: "new-access".to_string(),
                refresh_token: Some("new-refresh".to_string()),
                expires_at: Some(777),
            },
        )
        .unwrap();
        let ops = crate::secrets::test_store::ops_for(&prefix);
        assert_eq!(
            oauth_kinds(&ops[before..]),
            vec![
                ("set".to_string(), "refresh".to_string()),
                ("set".to_string(), "token".to_string()),
                ("set".to_string(), "expires_at".to_string()),
            ]
        );
        assert_eq!(
            stored_oauth(&host, &server, "token").as_deref(),
            Some("new-access")
        );
        assert_eq!(
            stored_oauth(&host, &server, "refresh").as_deref(),
            Some("new-refresh")
        );
        assert_eq!(
            stored_oauth(&host, &server, "expires_at").as_deref(),
            Some("777")
        );
    }

    #[test]
    fn store_tokens_clears_missing_expiry_and_skips_unchanged_refresh() {
        let (host, server) = unique_oauth_target("order-none");
        seed_oauth(&host, &server, "old-access", "same-refresh", 100);
        let prefix = oauth_account_prefix(&host, &server);
        let before = crate::secrets::test_store::ops_for(&prefix).len();
        store_tokens(
            &host,
            &server,
            &TokenSet {
                access_token: "new-access".to_string(),
                refresh_token: Some("same-refresh".to_string()),
                expires_at: None,
            },
        )
        .unwrap();
        let ops = crate::secrets::test_store::ops_for(&prefix);
        assert_eq!(
            oauth_kinds(&ops[before..]),
            vec![
                ("set".to_string(), "token".to_string()),
                ("clear".to_string(), "expires_at".to_string()),
            ]
        );
        assert_eq!(
            stored_oauth(&host, &server, "token").as_deref(),
            Some("new-access")
        );
        assert_eq!(
            stored_oauth(&host, &server, "refresh").as_deref(),
            Some("same-refresh")
        );
        assert_eq!(stored_oauth(&host, &server, "expires_at"), None);
    }

    #[test]
    fn store_tokens_rolls_back_partial_writes_without_leaking_values() {
        // Failure while writing the access token: the rotated refresh is rolled
        // back and the old triple remains.
        let (host, server) = unique_oauth_target("rollback-token");
        seed_oauth(&host, &server, "old-access", "old-refresh", 100);
        let token_account = crate::secrets::mcp_oauth_account(&host, &server, "token");
        crate::secrets::test_store::fail_set(&token_account);
        let error = store_tokens(
            &host,
            &server,
            &TokenSet {
                access_token: "secret-new-access".to_string(),
                refresh_token: Some("secret-new-refresh".to_string()),
                expires_at: Some(777),
            },
        )
        .unwrap_err();
        assert!(error.contains("访问令牌"), "{error}");
        assert!(!error.contains("secret-new-access"), "{error}");
        assert!(!error.contains("secret-new-refresh"), "{error}");
        assert_eq!(
            stored_oauth(&host, &server, "token").as_deref(),
            Some("old-access")
        );
        assert_eq!(
            stored_oauth(&host, &server, "refresh").as_deref(),
            Some("old-refresh")
        );
        assert_eq!(
            stored_oauth(&host, &server, "expires_at").as_deref(),
            Some("100")
        );
        crate::secrets::test_store::unfail(&token_account);

        // Failure while writing expiry: new token/refresh are rolled back so a
        // fresh token is never left paired with the old (expired) expiry.
        let (host, server) = unique_oauth_target("rollback-expiry");
        seed_oauth(&host, &server, "old-access", "old-refresh", 100);
        let expiry_account = crate::secrets::mcp_oauth_account(&host, &server, "expires_at");
        crate::secrets::test_store::fail_set(&expiry_account);
        let error = store_tokens(
            &host,
            &server,
            &TokenSet {
                access_token: "secret-new-access".to_string(),
                refresh_token: Some("secret-new-refresh".to_string()),
                expires_at: Some(777),
            },
        )
        .unwrap_err();
        assert!(error.contains("过期时间"), "{error}");
        assert!(!error.contains("secret-new-access"), "{error}");
        assert!(!error.contains("secret-new-refresh"), "{error}");
        assert_eq!(
            stored_oauth(&host, &server, "token").as_deref(),
            Some("old-access")
        );
        assert_eq!(
            stored_oauth(&host, &server, "refresh").as_deref(),
            Some("old-refresh")
        );
        assert_eq!(
            stored_oauth(&host, &server, "expires_at").as_deref(),
            Some("100")
        );
        crate::secrets::test_store::unfail(&expiry_account);

        // Failure while clearing expiry (`expires_at = None`): roll back the
        // new token/refresh so the old expiry stays paired with the old token.
        let (host, server) = unique_oauth_target("rollback-clear-expiry");
        seed_oauth(&host, &server, "old-access", "old-refresh", 100);
        let expiry_account = crate::secrets::mcp_oauth_account(&host, &server, "expires_at");
        crate::secrets::test_store::fail_clear(&expiry_account);
        let error = store_tokens(
            &host,
            &server,
            &TokenSet {
                access_token: "secret-new-access".to_string(),
                refresh_token: Some("secret-new-refresh".to_string()),
                expires_at: None,
            },
        )
        .unwrap_err();
        assert!(error.contains("过期时间"), "{error}");
        assert!(!error.contains("secret-new-access"), "{error}");
        assert!(!error.contains("secret-new-refresh"), "{error}");
        assert_eq!(
            stored_oauth(&host, &server, "token").as_deref(),
            Some("old-access")
        );
        assert_eq!(
            stored_oauth(&host, &server, "refresh").as_deref(),
            Some("old-refresh")
        );
        assert_eq!(
            stored_oauth(&host, &server, "expires_at").as_deref(),
            Some("100")
        );
        crate::secrets::test_store::unfail(&expiry_account);
    }

    #[test]
    fn clear_tokens_reports_failed_kinds_without_secret_values() {
        let (host, server) = unique_oauth_target("clear");
        seed_oauth(
            &host,
            &server,
            "secret-token-value",
            "secret-refresh-value",
            100,
        );
        crate::secrets::set_mcp_oauth(&host, &server, "client_secret", "secret-client-value")
            .unwrap();
        crate::secrets::set_mcp_oauth(
            &host,
            &server,
            "revocation_endpoint",
            "https://auth.example.test/revoke",
        )
        .unwrap();
        let refresh_account = crate::secrets::mcp_oauth_account(&host, &server, "refresh");
        let client_secret_account =
            crate::secrets::mcp_oauth_account(&host, &server, "client_secret");
        crate::secrets::test_store::fail_clear(&refresh_account);
        crate::secrets::test_store::fail_clear(&client_secret_account);

        let error = clear_tokens(&host, &server).unwrap_err();
        assert!(error.contains("refresh"), "{error}");
        assert!(error.contains("client_secret"), "{error}");
        assert!(!error.contains("secret-token-value"), "{error}");
        assert!(!error.contains("secret-refresh-value"), "{error}");
        assert!(!error.contains("secret-client-value"), "{error}");

        // Failed kinds remain; every other kind was cleared by the same call.
        assert_eq!(
            stored_oauth(&host, &server, "refresh").as_deref(),
            Some("secret-refresh-value")
        );
        assert_eq!(
            stored_oauth(&host, &server, "client_secret").as_deref(),
            Some("secret-client-value")
        );
        assert_eq!(stored_oauth(&host, &server, "token"), None);
        assert_eq!(stored_oauth(&host, &server, "expires_at"), None);
        assert_eq!(stored_oauth(&host, &server, "client_id"), None);
        assert_eq!(stored_oauth(&host, &server, "token_endpoint"), None);
        assert_eq!(stored_oauth(&host, &server, "revocation_endpoint"), None);

        crate::secrets::test_store::unfail(&refresh_account);
        crate::secrets::test_store::unfail(&client_secret_account);
        clear_tokens(&host, &server).unwrap();
        assert_eq!(stored_oauth(&host, &server, "refresh"), None);
        assert_eq!(stored_oauth(&host, &server, "client_secret"), None);
    }

    #[test]
    fn concurrent_async_refreshes_make_one_fetch_and_share_result() {
        let (host, server) = unique_oauth_target("async-pair");
        seed_oauth(&host, &server, "old-access", "old-refresh", 100);
        let calls = Arc::new(AtomicUsize::new(0));
        let started = Arc::new(AtomicBool::new(false));
        let gate = Gate::new();
        let fetch = gated_fetcher(
            Arc::clone(&calls),
            Arc::clone(&started),
            gate.clone(),
            Ok(token_set("new-access", Some("new-refresh"))),
        );
        let first_handle = {
            let host = host.clone();
            let server = server.clone();
            let fetch = Arc::clone(&fetch);
            tauri::async_runtime::spawn(
                async move { refresh_for_with(&host, &server, fetch).await },
            )
        };
        let second_handle = {
            let host = host.clone();
            let server = server.clone();
            let fetch = Arc::clone(&fetch);
            tauri::async_runtime::spawn(
                async move { refresh_for_with(&host, &server, fetch).await },
            )
        };
        wait_until(|| started.load(Ordering::SeqCst) && follower_count(&host, &server) >= 1);
        gate.release();
        let first = tauri::async_runtime::block_on(first_handle)
            .unwrap()
            .unwrap();
        let second = tauri::async_runtime::block_on(second_handle)
            .unwrap()
            .unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(first, second);
        assert_eq!(first.access_token, "new-access");
        assert_eq!(
            stored_oauth(&host, &server, "token").as_deref(),
            Some("new-access")
        );
        assert_eq!(
            stored_oauth(&host, &server, "refresh").as_deref(),
            Some("new-refresh")
        );
    }

    #[test]
    fn concurrent_blocking_refreshes_make_one_fetch_and_share_result() {
        let (host, server) = unique_oauth_target("blocking-pair");
        seed_oauth(&host, &server, "old-access", "old-refresh", 100);
        let calls = Arc::new(AtomicUsize::new(0));
        let started = Arc::new(AtomicBool::new(false));
        let gate = Gate::new();
        let fetch = gated_fetcher(
            Arc::clone(&calls),
            Arc::clone(&started),
            gate.clone(),
            Ok(token_set("new-access", Some("new-refresh"))),
        );
        let handles: Vec<_> = (0..2)
            .map(|_| {
                let host = host.clone();
                let server = server.clone();
                let fetch = Arc::clone(&fetch);
                std::thread::spawn(move || refresh_single_flight_with(&host, &server, fetch))
            })
            .collect();
        wait_until(|| started.load(Ordering::SeqCst) && follower_count(&host, &server) >= 1);
        gate.release();
        let results: Vec<Result<TokenSet, String>> = handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(results[0], results[1]);
        assert_eq!(results[0].as_ref().unwrap().access_token, "new-access");
    }

    #[test]
    fn concurrent_refresh_failure_is_shared_without_a_second_request() {
        let (host, server) = unique_oauth_target("fail-pair");
        seed_oauth(&host, &server, "old-access", "old-refresh", 100);
        let calls = Arc::new(AtomicUsize::new(0));
        let started = Arc::new(AtomicBool::new(false));
        let gate = Gate::new();
        let fetch = gated_fetcher(
            Arc::clone(&calls),
            Arc::clone(&started),
            gate.clone(),
            Err("模拟刷新失败".to_string()),
        );
        let handles: Vec<_> = (0..2)
            .map(|_| {
                let host = host.clone();
                let server = server.clone();
                let fetch = Arc::clone(&fetch);
                std::thread::spawn(move || refresh_single_flight_with(&host, &server, fetch))
            })
            .collect();
        wait_until(|| started.load(Ordering::SeqCst) && follower_count(&host, &server) >= 1);
        gate.release();
        let results: Vec<Result<TokenSet, String>> = handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(results[0], Err("模拟刷新失败".to_string()));
        assert_eq!(results[1], Err("模拟刷新失败".to_string()));
        // Failed refresh leaves the stored tokens untouched.
        assert_eq!(
            stored_oauth(&host, &server, "token").as_deref(),
            Some("old-access")
        );
    }

    #[test]
    fn async_and_blocking_refresh_share_one_flight() {
        let (host, server) = unique_oauth_target("cross");
        seed_oauth(&host, &server, "old-access", "old-refresh", 100);
        let calls = Arc::new(AtomicUsize::new(0));
        let started = Arc::new(AtomicBool::new(false));
        let gate = Gate::new();
        let fetch = gated_fetcher(
            Arc::clone(&calls),
            Arc::clone(&started),
            gate.clone(),
            Ok(token_set("new-access", Some("new-refresh"))),
        );
        let async_handle = {
            let host = host.clone();
            let server = server.clone();
            let fetch = Arc::clone(&fetch);
            tauri::async_runtime::spawn(
                async move { refresh_for_with(&host, &server, fetch).await },
            )
        };
        let blocking_handle = {
            let host = host.clone();
            let server = server.clone();
            let fetch = Arc::clone(&fetch);
            std::thread::spawn(move || refresh_single_flight_with(&host, &server, fetch))
        };
        wait_until(|| started.load(Ordering::SeqCst) && follower_count(&host, &server) >= 1);
        gate.release();
        let from_async = tauri::async_runtime::block_on(async_handle)
            .unwrap()
            .unwrap();
        let from_blocking = blocking_handle.join().unwrap().unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(from_async, from_blocking);
    }

    #[test]
    fn bridge_token_refresh_joins_the_same_flight() {
        let (host, server) = unique_oauth_target("bridge");
        seed_oauth(&host, &server, "old-access", "old-refresh", 100);
        let calls = Arc::new(AtomicUsize::new(0));
        let started = Arc::new(AtomicBool::new(false));
        let gate = Gate::new();
        let fetch = gated_fetcher(
            Arc::clone(&calls),
            Arc::clone(&started),
            gate.clone(),
            Ok(token_set("new-access", Some("new-refresh"))),
        );
        let async_handle = {
            let host = host.clone();
            let server = server.clone();
            let fetch = Arc::clone(&fetch);
            tauri::async_runtime::spawn(
                async move { refresh_for_with(&host, &server, fetch).await },
            )
        };
        wait_until(|| started.load(Ordering::SeqCst));
        let bridge_handle = {
            let host = host.clone();
            let server = server.clone();
            let fetch = Arc::clone(&fetch);
            std::thread::spawn(move || token_for_bridge_with(&host, &server, fetch))
        };
        wait_until(|| follower_count(&host, &server) >= 1);
        gate.release();
        let from_bridge = bridge_handle.join().unwrap();
        let from_async = tauri::async_runtime::block_on(async_handle)
            .unwrap()
            .unwrap();
        assert_eq!(from_bridge.as_deref(), Some("new-access"));
        assert_eq!(from_async.access_token, "new-access");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn different_servers_refresh_without_blocking_each_other() {
        let (slow_host, slow_server) = unique_oauth_target("slow");
        let (fast_host, fast_server) = unique_oauth_target("fast");
        seed_oauth(&slow_host, &slow_server, "old-a", "old-refresh-a", 100);
        seed_oauth(&fast_host, &fast_server, "old-b", "old-refresh-b", 100);
        let slow_calls = Arc::new(AtomicUsize::new(0));
        let slow_started = Arc::new(AtomicBool::new(false));
        let gate = Gate::new();
        let slow_fetch = gated_fetcher(
            Arc::clone(&slow_calls),
            Arc::clone(&slow_started),
            gate.clone(),
            Ok(token_set("new-a", Some("new-refresh-a"))),
        );
        let slow_handle = {
            let host = slow_host.clone();
            let server = slow_server.clone();
            std::thread::spawn(move || refresh_single_flight_with(&host, &server, slow_fetch))
        };
        wait_until(|| slow_started.load(Ordering::SeqCst));
        let fast_calls = Arc::new(AtomicUsize::new(0));
        let fast_fetch: Arc<RefreshFetch> = {
            let calls = Arc::clone(&fast_calls);
            Arc::new(move |_request: &RefreshRequest| {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(token_set("new-b", Some("new-refresh-b")))
            })
        };
        let fast = refresh_single_flight_with(&fast_host, &fast_server, fast_fetch).unwrap();
        assert_eq!(fast.access_token, "new-b");
        assert_eq!(fast_calls.load(Ordering::SeqCst), 1);
        gate.release();
        let slow = slow_handle.join().unwrap().unwrap();
        assert_eq!(slow.access_token, "new-a");
        assert_eq!(slow_calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn stale_refresh_does_not_overwrite_newer_stored_tokens() {
        let (host, server) = unique_oauth_target("cas");
        seed_oauth(&host, &server, "old-access", "old-refresh", 100);
        let prefix = oauth_account_prefix(&host, &server);
        let before = crate::secrets::test_store::ops_for(&prefix).len();
        let fetch: Arc<RefreshFetch> = {
            let host = host.clone();
            let server = server.clone();
            Arc::new(move |_request: &RefreshRequest| {
                // Simulate another refresh completing while this request is in
                // flight: the stored triple is replaced with newer values.
                crate::secrets::set_mcp_oauth(&host, &server, "token", "newer-access").unwrap();
                crate::secrets::set_mcp_oauth(&host, &server, "refresh", "newer-refresh").unwrap();
                crate::secrets::set_mcp_oauth(&host, &server, "expires_at", "9999999999").unwrap();
                Ok(TokenSet {
                    access_token: "stale-access".to_string(),
                    refresh_token: Some("stale-refresh".to_string()),
                    expires_at: Some(42),
                })
            })
        };
        let tokens = refresh_single_flight_with(&host, &server, fetch).unwrap();
        // The stale result is discarded and the caller receives the newer
        // stored tokens instead.
        assert_eq!(tokens.access_token, "newer-access");
        assert_eq!(tokens.refresh_token.as_deref(), Some("newer-refresh"));
        assert_eq!(tokens.expires_at, Some(9999999999));
        assert_eq!(
            stored_oauth(&host, &server, "token").as_deref(),
            Some("newer-access")
        );
        assert_eq!(
            stored_oauth(&host, &server, "refresh").as_deref(),
            Some("newer-refresh")
        );
        assert_eq!(
            stored_oauth(&host, &server, "expires_at").as_deref(),
            Some("9999999999")
        );
        // Only the three simulated concurrent writes happened; the stale
        // refresh performed no writes after detecting the replacement.
        let ops = crate::secrets::test_store::ops_for(&prefix);
        assert_eq!(ops.len(), before + 3);
    }

    #[test]
    fn stale_refresh_without_usable_token_returns_error() {
        let (host, server) = unique_oauth_target("cas-empty");
        seed_oauth(&host, &server, "old-access", "old-refresh", 100);
        let fetch: Arc<RefreshFetch> = {
            let host = host.clone();
            let server = server.clone();
            Arc::new(move |_request: &RefreshRequest| {
                crate::secrets::clear_mcp_oauth(&host, &server, "token").unwrap();
                crate::secrets::set_mcp_oauth(&host, &server, "refresh", "newer-refresh").unwrap();
                Ok(TokenSet {
                    access_token: "stale-access".to_string(),
                    refresh_token: Some("stale-refresh".to_string()),
                    expires_at: Some(42),
                })
            })
        };
        let error = refresh_single_flight_with(&host, &server, fetch).unwrap_err();
        assert!(error.contains("并发刷新"), "{error}");
        assert_eq!(stored_oauth(&host, &server, "token"), None);
        assert_eq!(
            stored_oauth(&host, &server, "refresh").as_deref(),
            Some("newer-refresh")
        );
    }
}
