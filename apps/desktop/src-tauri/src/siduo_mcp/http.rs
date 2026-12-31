//! Loopback HTTP transport for the built-in Siduo MCP server.

use super::*;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.iter()
        .zip(right)
        .fold(0u8, |acc, (a, b)| acc | (a ^ b))
        == 0
}

/// One parsed HTTP request. `ticket` is the caller/MCP ticket, `hook_ticket`
/// the governance `PreToolUse` ticket; they are read from different headers
/// because they authorize different routes.
pub(super) struct HttpRequest {
    pub(super) line: String,
    pub(super) ticket: String,
    pub(super) hook_ticket: String,
    pub(super) body: String,
}

pub(super) fn read_request(stream: &mut TcpStream) -> Option<HttpRequest> {
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    let mut header_end = None;
    let mut content_length = 0usize;
    loop {
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);
        if buffer.len() > 64 * 1024 {
            return None;
        }
        if header_end.is_none() {
            if let Some(pos) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                header_end = Some(pos + 4);
                let head = String::from_utf8_lossy(&buffer[..pos]).into_owned();
                for line in head.lines().skip(1) {
                    if let Some((name, value)) = line.split_once(':') {
                        if name.eq_ignore_ascii_case("content-length") {
                            content_length = value.trim().parse().unwrap_or(0);
                        }
                    }
                }
            }
        }
        if let Some(end) = header_end {
            if content_length > 64 * 1024 {
                return None;
            }
            let body_end = end.checked_add(content_length)?;
            if buffer.len() >= body_end {
                break;
            }
        }
    }
    let end = header_end?;
    let head = String::from_utf8_lossy(&buffer[..end - 4]).into_owned();
    let mut lines = head.lines();
    let request_line = lines.next()?.to_string();
    let mut ticket = String::new();
    let mut hook_ticket = String::new();
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if name.eq_ignore_ascii_case("x-siduo-ticket") {
            ticket = value.trim().to_string();
        } else if name.eq_ignore_ascii_case(crate::governance::hooks::TICKET_HEADER) {
            hook_ticket = value.trim().to_string();
        }
    }
    let body = String::from_utf8_lossy(&buffer[end..end + content_length.min(buffer.len() - end)])
        .into_owned();
    Some(HttpRequest {
        line: request_line,
        ticket,
        hook_ticket,
        body,
    })
}

fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    respond_with_headers(stream, status, body, &[]);
}

fn respond_with_headers(
    stream: &mut TcpStream,
    status: &str,
    body: &str,
    headers: &[(&str, &str)],
) {
    let mut response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (name, value) in headers {
        response.push_str(&format!("{name}: {value}\r\n"));
    }
    response.push_str("Connection: close\r\n\r\n");
    response.push_str(body);
    let _ = stream.write_all(response.as_bytes());
}

/// Loopback HTTP server bound to a random port; dropping it stops the loop.
pub struct SiduoMcpServer {
    pub port: u16,
    pub ticket: String,
    tokens: Arc<std::sync::Mutex<CallerTokens>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

pub(super) struct ConnectionSlot(Arc<AtomicUsize>);

impl Drop for ConnectionSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn serve_connection(
    mut stream: TcpStream,
    accept_tokens: Arc<std::sync::Mutex<CallerTokens>>,
    accept_ticket: String,
    fixed_root: Option<PathBuf>,
    accept_stop: Arc<AtomicBool>,
) {
    if accept_stop.load(Ordering::SeqCst) {
        return;
    }
    let Some(request) = read_request(&mut stream) else {
        respond(&mut stream, "400 Bad Request", "{}");
        return;
    };
    let HttpRequest {
        line: request_line,
        ticket: presented,
        hook_ticket,
        body,
    } = request;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let target = parts.next().unwrap_or_default();
    // The governance hook callback is authorized by its own turn-scoped ticket
    // and must be answered even when the caller ticket is absent or stale —
    // otherwise an expired ticket would fall through to a generic 401 and the
    // backend would treat a malformed answer as "no opinion" (FR-009, AC-009).
    if target == crate::governance::hooks::HOOK_PATH {
        if method != "POST" {
            respond_with_headers(
                &mut stream,
                "405 Method Not Allowed",
                "{}",
                &[("Allow", "POST")],
            );
            return;
        }
        let decision = crate::governance::hooks::decide(fixed_root.as_deref(), &hook_ticket, &body);
        respond(&mut stream, "200 OK", &decision.to_string());
        return;
    }
    let is_master = constant_time_eq(presented.as_bytes(), accept_ticket.as_bytes());
    let (caller, caller_root) = if is_master {
        (
            CallerScope::Master {
                backend_id: "master".to_string(),
                incarnation: 1,
            },
            None,
        )
    } else {
        let Some((scope, root)) = accept_tokens
            .lock()
            .ok()
            .and_then(|mut tokens| tokens.validate_request(&presented, now_secs()))
        else {
            respond(&mut stream, "401 Unauthorized", "{}");
            return;
        };
        (scope, root)
    };
    if target != "/mcp" {
        respond(&mut stream, "404 Not Found", "{}");
        return;
    }
    if method != "POST" {
        respond_with_headers(
            &mut stream,
            "405 Method Not Allowed",
            "{}",
            &[("Allow", "POST")],
        );
        return;
    }
    // Bound tokens carry the data root they were injected from; the master
    // ticket falls back to the server root. Targets are always re-read from the
    // policy file so edits take effect without restarting the server.
    let root = caller_root
        .or(fixed_root)
        .unwrap_or_else(|| crate::data_root().unwrap_or_default());
    let context = ServiceContext::for_root(root.clone(), &now_secs().to_string());
    match handle_rpc_with_service(&body, &caller, &context) {
        Some(response) => respond(&mut stream, "200 OK", &response.to_string()),
        None => respond(&mut stream, "202 Accepted", ""),
    }
}

impl SiduoMcpServer {
    pub fn start() -> std::io::Result<Self> {
        Self::start_inner(None)
    }

    /// Test/integration constructor with a fixed data root. Requests still load
    /// the delegation policy through the same per-request loader as production.
    #[cfg(test)]
    pub fn start_with_root(root: std::path::PathBuf) -> std::io::Result<Self> {
        Self::start_inner(Some(root))
    }

    fn start_inner(fixed_root: Option<PathBuf>) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let ticket = crate::goose::generate_token();
        let stop = Arc::new(AtomicBool::new(false));
        let accept_stop = Arc::clone(&stop);
        let accept_ticket = ticket.clone();
        let accept_tokens = Arc::new(std::sync::Mutex::new(CallerTokens::default()));
        let server_tokens = Arc::clone(&accept_tokens);
        let active_connections = Arc::new(AtomicUsize::new(0));
        let handle = thread::spawn(move || {
            while !accept_stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        if active_connections.load(Ordering::SeqCst) >= MAX_SERVER_CONNECTIONS {
                            drop(stream);
                            continue;
                        }
                        active_connections.fetch_add(1, Ordering::SeqCst);
                        let tokens = Arc::clone(&accept_tokens);
                        let ticket = accept_ticket.clone();
                        let fixed = fixed_root.clone();
                        let conn_stop = Arc::clone(&accept_stop);
                        let slot = ConnectionSlot(Arc::clone(&active_connections));
                        thread::spawn(move || {
                            let _slot = slot;
                            serve_connection(stream, tokens, ticket, fixed, conn_stop);
                        });
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(Self {
            port,
            ticket,
            tokens: server_tokens,
            stop,
            handle: Some(handle),
        })
    }
}

impl SiduoMcpServer {
    #[cfg(test)]
    pub(crate) fn token_scope(&self, token: &str) -> Option<CallerScope> {
        self.tokens
            .lock()
            .ok()
            .and_then(|tokens| tokens.tokens.get(token).map(|entry| entry.scope.clone()))
    }

    pub fn issue_caller(&self, scope: CallerScope, now: u64, ttl_secs: u64) -> String {
        self.tokens
            .lock()
            .map(|mut tokens| tokens.issue(scope, now, ttl_secs))
            .unwrap_or_default()
    }

    /// Issues a short-lived caller token and builds the ACP entry for this
    /// server when the backend holds a current Siduo MCP grant.
    #[allow(clippy::too_many_arguments)]
    pub fn injection_for(
        &self,
        root: &std::path::Path,
        registry: &crate::mcp_registry::McpRegistryFile,
        grants: &crate::mcp_registry::McpGrantsFile,
        host_id: &str,
        backend_id: &str,
        incarnation: u64,
        workspace_id: Option<&str>,
        thread_id: Option<String>,
        now: u64,
    ) -> Option<Value> {
        let mut tokens = self.tokens.lock().ok()?;
        injection_entry(
            root,
            registry,
            grants,
            &mut tokens,
            self.port,
            host_id,
            backend_id,
            incarnation,
            workspace_id,
            thread_id,
            now,
        )
    }
}

/// Process-wide Siduo MCP loopback server, started lazily on first injection.
pub fn global_server() -> Result<Arc<SiduoMcpServer>, String> {
    static SERVER: std::sync::OnceLock<std::sync::Mutex<Option<Arc<SiduoMcpServer>>>> =
        std::sync::OnceLock::new();
    let cell = SERVER.get_or_init(|| std::sync::Mutex::new(None));
    let mut guard = cell
        .lock()
        .map_err(|_| "司舵 MCP 服务锁不可用".to_string())?;
    if let Some(server) = guard.as_ref() {
        return Ok(Arc::clone(server));
    }
    let server = Arc::new(SiduoMcpServer::start().map_err(|error| error.to_string())?);
    *guard = Some(Arc::clone(&server));
    Ok(server)
}

impl Drop for SiduoMcpServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect_timeout(
            &std::net::SocketAddr::from(([127, 0, 0, 1], self.port)),
            Duration::from_millis(100),
        );
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}
