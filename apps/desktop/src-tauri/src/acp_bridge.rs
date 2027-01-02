use crate::local_http::{
    constant_time_eq, enable_keepalive, header_value, is_websocket_upgrade, query_param,
    read_head_with_limit, respond_empty,
};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use rustls::pki_types::ServerName;
use rustls::{ClientConnection, StreamOwned};
use rustls_platform_verifier::BuilderVerifierExt;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::{self, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

mod payload_policy;
pub(crate) use payload_policy::*;
mod contract;
pub(crate) use contract::contract_version;
mod ws_frames;
pub(crate) use ws_frames::*;
mod credential_pipeline;
pub(crate) use credential_pipeline::*;
mod local_transport;
pub(crate) use local_transport::*;
mod remote_transport;
pub(crate) use remote_transport::*;
mod ws_protocol;
pub(crate) use ws_protocol::*;
type LineTransform<'a> = &'a (dyn Fn(&str) -> Result<String, String> + Send + Sync);
const MAX_CONNECTIONS: usize = 32;
const MAX_HEAD: usize = 64 * 1024;
/// Reclaim tunnels when neither side sends anything for this long. This is a
/// leak guard in addition to the WebSocket ping sent to the client.
const TUNNEL_IDLE_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(30);
const HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(90);
/// How long a bundled-sidecar tunnel stays open, draining server frames and
/// discarding them, after the WebView disconnected while a server permission
/// request was still unanswered. Within this window a reconnecting client's
/// session/load re-sends the pending request on its own new connection.
const SIDECAR_LINGER_TIMEOUT: Duration = Duration::from_secs(600);
/// One NDJSON line, and one reassembled client message, may not exceed this.
const MAX_STDIO_MESSAGE: usize = 8 * 1024 * 1024;
/// How far a client may run ahead of a child that stopped reading its stdin.
const MAX_STDIO_QUEUE: usize = 4 * 1024 * 1024;
/// Bound on handing the stdin pipe back when a tunnel ends. Generous enough
/// that a loaded machine cannot deschedule the tunnel thread past it (the
/// writer thread only uses it as a lose-the-handles safety valve).
const STDIN_HAND_BACK: Duration = Duration::from_secs(10);
/// Readiness poll for the child's stdout: an OS pipe has no read timeout, and
/// the pump must stay interruptible while the child is quiet.
const PIPE_POLL: Duration = Duration::from_millis(10);
/// How long dialing, or the TLS handshake with, a remote upstream may take.
const REMOTE_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// A `rustls` stream cannot be cloned, so one pump thread owns it; this short
/// read timeout is what brings that thread back to flush whatever the client
/// queued while the remote was quiet.
const REMOTE_PUMP_POLL: Duration = Duration::from_millis(100);
/// How far a client may run ahead of a remote upstream that stopped reading.
const MAX_REMOTE_QUEUE: usize = 4 * 1024 * 1024;
/// A non-101 answer from the remote is relayed to the client, but only this
/// much of its body is.
const MAX_REMOTE_BODY: usize = 1024 * 1024;

/// Where the bridge sends authorized ACP traffic.
#[derive(Clone)]
enum Upstream {
    /// The bundled goose sidecar: a loopback port that may be swapped by a
    /// restart, plus the run secret the sidecar expects.
    Sidecar {
        port: Arc<AtomicU16>,
        secret: String,
        credentials: Option<Arc<BridgeCredentialContext>>,
        audit: BridgeAudit,
    },
    /// An external ACP agent running as a child process: NDJSON in and out of
    /// its pipes, with the bridge answering the WebSocket handshake itself.
    /// The slot is the single-tunnel lock: a tunnel takes the pipes out, and a
    /// second connection while it runs finds `None` and is refused.
    ChildStdio {
        pipes: Arc<Mutex<Option<ChildStdioPipes>>>,
        pending: Arc<Mutex<Vec<u8>>>,
        credentials: Option<Arc<BridgeCredentialContext>>,
        audit: BridgeAudit,
    },
    /// An external ACP agent reached over a WebSocket: the bridge dials it and
    /// performs the upgrade itself, so the WebView never learns the remote URL
    /// and the token stays in Rust.
    RemoteWs {
        target: RemoteWsTarget,
        token: Option<String>,
        credentials: Option<Arc<BridgeCredentialContext>>,
        audit: BridgeAudit,
        /// Called when a tunnel to the remote fails (bad handshake, upstream
        /// closed). The runtime monitor turns it into `error` + diagnostics.
        report: Option<Arc<dyn Fn(String) + Send + Sync>>,
    },
}

/// The pipe handles of one stdio child. The supervisor keeps owning the child
/// process, its job object and its stderr; only these two handles move here.
/// They are plain files because the restricted-token spawner creates the pipes
/// itself (std's `ChildStdin`/`ChildStdout` cannot be built from a raw handle).
pub(crate) struct ChildStdioPipes {
    pub(crate) stdin: std::fs::File,
    pub(crate) stdout: BufReader<std::fs::File>,
}

/// Loopback WebSocket bridge for the desktop WebView. The UI holds a per-run
/// ticket instead of the sidecar secret, and the bridge only forwards `/acp`.
pub struct AcpBridge {
    pub port: u16,
    /// Initial per-run ticket (kept public for tests and diagnostics).
    pub ticket: String,
    /// Current handshake ticket. Equals `ticket` unless the runtime enabled
    /// one-time tickets, in which case each successful handshake rotates it.
    handshake_ticket: Arc<Mutex<String>>,
    one_time_ticket: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    _handle: JoinHandle<()>,
}

impl Drop for AcpBridge {
    fn drop(&mut self) {
        // One flag, three readers: the accept loop stops taking new connections,
        // every live tunnel's watchdog sees it and tears that tunnel down, and the
        // `_handle` join is not needed once the loop is woken. The accept loop
        // blocks in accept() so an idle bridge does no polling; a loopback connect
        // wakes it after the flag is set.
        // Before the flag reached the tunnels, dropping the bridge only closed the
        // listener: an established tunnel to an upstream the app never spawned (the
        // WebSocket transport) kept relaying ACP bytes after the runtime was retired.
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect_timeout(
            &SocketAddr::from(([127, 0, 0, 1], self.port)),
            Duration::from_millis(100),
        );
    }
}

impl AcpBridge {
    /// Current handshake ticket (rotates after each use when one-time mode is on).
    pub fn current_ticket(&self) -> String {
        self.handshake_ticket
            .lock()
            .map(|ticket| ticket.clone())
            .unwrap_or_else(|poisoned| poisoned.into_inner().clone())
    }

    /// Consume-on-use tickets for production runtimes: after a successful
    /// handshake the ticket rotates, so a leaked ticket cannot open a second
    /// connection; `bootstrap` hands the UI the rotated value for reconnects.
    pub fn enable_one_time_ticket(&self) {
        self.one_time_ticket.store(true, Ordering::SeqCst);
    }

    pub fn start(port: Arc<AtomicU16>, secret: String) -> io::Result<Self> {
        Self::start_with(
            Upstream::Sidecar {
                port,
                secret,
                credentials: None,
                audit: BridgeAudit::memory("bundled"),
            },
            HEARTBEAT_INTERVAL,
            HEARTBEAT_TIMEOUT,
        )
    }

    /// Bundled sidecar bridge with the MCP credential hook enabled (P2 T029).
    pub fn start_with_credentials(
        port: Arc<AtomicU16>,
        secret: String,
        credentials: BridgeCredentialContext,
    ) -> io::Result<Self> {
        let audit = BridgeAudit::for_credentials(&credentials);
        Self::start_with(
            Upstream::Sidecar {
                port,
                secret,
                credentials: Some(Arc::new(credentials)),
                audit,
            },
            HEARTBEAT_INTERVAL,
            HEARTBEAT_TIMEOUT,
        )
    }

    /// Serves an external ACP agent that speaks NDJSON over the given child
    /// pipes. EB T008/T009 construct it from a `backend::StdioSupervisor`.
    // Only tests construct the bridge without the credential hook now; keep the
    // helper out of the production dead-code surface without a `cfg(test)`
    // marker (source-inspection tests slice production code at that marker).
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn start_child_stdio(pipes: ChildStdioPipes) -> io::Result<Self> {
        Self::start_with(
            Upstream::ChildStdio {
                pipes: Arc::new(Mutex::new(Some(pipes))),
                pending: Arc::new(Mutex::new(Vec::new())),
                credentials: None,
                audit: BridgeAudit::memory("unknown"),
            },
            HEARTBEAT_INTERVAL,
            HEARTBEAT_TIMEOUT,
        )
    }

    /// Child stdio with the MCP credential hook enabled (P2 T029).
    pub(crate) fn start_child_stdio_with_credentials(
        pipes: ChildStdioPipes,
        credentials: BridgeCredentialContext,
    ) -> io::Result<Self> {
        let audit = BridgeAudit::for_credentials(&credentials);
        Self::start_with(
            Upstream::ChildStdio {
                pipes: Arc::new(Mutex::new(Some(pipes))),
                pending: Arc::new(Mutex::new(Vec::new())),
                credentials: Some(Arc::new(credentials)),
                audit,
            },
            HEARTBEAT_INTERVAL,
            HEARTBEAT_TIMEOUT,
        )
    }

    /// Serves an external ACP agent reachable over `ws://` or `wss://`. The URL
    /// policy is applied here, once, so no connection can be opened to an
    /// endpoint the user never could have configured. EB T008/T009 supply the
    /// resolved token (EB T019 supplies the value; until then it is `None`).
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn start_remote_ws(url: &str, token: Option<String>) -> io::Result<Self> {
        Self::start_remote_ws_inner(url, token, None, None)
    }

    /// Remote WebSocket bridge with the MCP credential hook enabled (P2 T029).
    pub(crate) fn start_remote_ws_with_credentials(
        url: &str,
        token: Option<String>,
        credentials: BridgeCredentialContext,
    ) -> io::Result<Self> {
        Self::start_remote_ws_inner(url, token, Some(Arc::new(credentials)), None)
    }

    pub(crate) fn start_remote_ws_with_credentials_and_report(
        url: &str,
        token: Option<String>,
        credentials: BridgeCredentialContext,
        report: Arc<dyn Fn(String) + Send + Sync>,
    ) -> io::Result<Self> {
        Self::start_remote_ws_inner(url, token, Some(Arc::new(credentials)), Some(report))
    }

    fn start_remote_ws_inner(
        url: &str,
        token: Option<String>,
        credentials: Option<Arc<BridgeCredentialContext>>,
        report: Option<Arc<dyn Fn(String) + Send + Sync>>,
    ) -> io::Result<Self> {
        let target = validate_remote_ws(url)
            .map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))?;
        let token = sanitize_remote_token(token)
            .map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))?;
        let audit = credentials
            .as_deref()
            .map(BridgeAudit::for_credentials)
            .unwrap_or_else(|| BridgeAudit::memory("unknown"));
        Self::start_with(
            Upstream::RemoteWs {
                target,
                token,
                credentials,
                audit,
                report,
            },
            HEARTBEAT_INTERVAL,
            HEARTBEAT_TIMEOUT,
        )
    }

    fn start_with(
        upstream: Upstream,
        heartbeat_interval: Duration,
        heartbeat_timeout: Duration,
    ) -> io::Result<Self> {
        let ticket = crate::goose::generate_token();
        let handshake_ticket = Arc::new(Mutex::new(ticket.clone()));
        let one_time_ticket = Arc::new(AtomicBool::new(false));
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(false)?;
        let port = listener.local_addr()?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let accept_stop = Arc::clone(&stop);
        let accept_ticket = Arc::clone(&handshake_ticket);
        let accept_one_time = Arc::clone(&one_time_ticket);
        let active = Arc::new(AtomicUsize::new(0));
        let handle = thread::spawn(move || {
            while !accept_stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        if accept_stop.load(Ordering::SeqCst) {
                            break;
                        }
                        // Accepted sockets inherit the listener's nonblocking
                        // mode on Windows; blocking is required for timeouts.
                        if let Err(error) = stream.set_nonblocking(false) {
                            crate::log_error!(
                                "acp-proxy",
                                "acp proxy could not make the socket blocking: {error}"
                            );
                            let _ = respond_empty(&mut stream, 500, "Internal Server Error");
                            continue;
                        }
                        if active.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                            active.fetch_sub(1, Ordering::SeqCst);
                            let _ = respond_empty(&mut stream, 429, "Too Many Requests");
                            continue;
                        }
                        let slot = ActiveSlot::new(Arc::clone(&active));
                        let ticket = Arc::clone(&accept_ticket);
                        let one_time = Arc::clone(&accept_one_time);
                        let upstream = upstream.clone();
                        // The connection thread gets its own handle on the *same*
                        // stop the accept loop reads, so `Drop` reaches a tunnel that
                        // is already established and not only the listener.
                        let conn_stop = Arc::clone(&accept_stop);
                        thread::spawn(move || {
                            if let Err(error) = handle_client(
                                stream,
                                &upstream,
                                &ticket,
                                &one_time,
                                heartbeat_interval,
                                heartbeat_timeout,
                                conn_stop,
                                &slot,
                            ) {
                                crate::log_error!(
                                    "acp-proxy",
                                    "acp proxy connection failed: {error}"
                                );
                            }
                        });
                    }
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::ConnectionAborted | io::ErrorKind::Interrupted
                        ) =>
                    {
                        // A queued connection can be reset before accept; the
                        // listener itself is still healthy.
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(error) => {
                        crate::log_error!("acp-proxy", "acp proxy stopped accepting: {error}");
                        break;
                    }
                }
            }
        });
        Ok(Self {
            port,
            ticket,
            handshake_ticket,
            one_time_ticket,
            stop,
            _handle: handle,
        })
    }
}

pub(crate) struct ActiveSlot {
    active: Arc<AtomicUsize>,
    released: AtomicBool,
}

impl ActiveSlot {
    fn new(active: Arc<AtomicUsize>) -> Self {
        Self {
            active,
            released: AtomicBool::new(false),
        }
    }

    /// Gives the connection slot back early (a lingering sidecar tunnel is
    /// waiting for a reconnect and must not occupy one of the 32 slots).
    fn release(&self) {
        if !self.released.swap(true, Ordering::SeqCst) {
            self.active.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

impl Drop for ActiveSlot {
    fn drop(&mut self) {
        self.release();
    }
}

/// Returns whether one Origin header value may use the loopback bridge:
/// Tauri's WebView origins and local loopback http(s) origins are accepted;
/// other browser origins are refused even when a ticket is presented.
fn origin_is_allowed(origin: &str) -> bool {
    let value = origin.trim().to_ascii_lowercase();
    if value == "tauri://localhost" {
        return true;
    }
    let Some(rest) = value
        .strip_prefix("http://")
        .or_else(|| value.strip_prefix("https://"))
    else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let host = if let Some(stripped) = authority.strip_prefix('[') {
        match stripped.split_once(']') {
            Some((host, _)) => host,
            None => return false,
        }
    } else {
        authority.split(':').next().unwrap_or("")
    };
    matches!(host, "localhost" | "tauri.localhost" | "127.0.0.1" | "::1")
}

/// Absent Origin is allowed (native local clients rely on the ticket); any
/// present Origin must be allowed. Multiple Origin headers must all be valid.
fn origin_headers_allowed(head: &str) -> bool {
    for line in head.lines().skip(1) {
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("origin") && !origin_is_allowed(value.trim()) {
                return false;
            }
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn handle_client(
    mut client: TcpStream,
    upstream: &Upstream,
    ticket: &Arc<Mutex<String>>,
    one_time: &Arc<AtomicBool>,
    heartbeat_interval: Duration,
    heartbeat_timeout: Duration,
    bridge_stop: Arc<AtomicBool>,
    slot: &ActiveSlot,
) -> io::Result<()> {
    client.set_nonblocking(false)?;
    client.set_read_timeout(Some(Duration::from_secs(10)))?;
    client.set_write_timeout(Some(Duration::from_secs(30)))?;
    let head = read_head_with_limit(&mut client, MAX_HEAD)?;
    if head.is_empty() {
        return Ok(());
    }

    let request = head.lines().next().unwrap_or_default();
    let mut parts = request.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let target = parts.next().unwrap_or_default();
    if method != "GET" {
        return respond_empty(&mut client, 405, "Method Not Allowed");
    }
    if target.split('?').next() != Some("/acp") {
        return respond_empty(&mut client, 404, "Not Found");
    }
    if !is_websocket_upgrade(&head) {
        return respond_empty(&mut client, 400, "Bad Request");
    }
    if !origin_headers_allowed(&head) {
        return respond_empty(&mut client, 403, "Forbidden");
    }
    let presented =
        crate::query::decode_query_value(query_param(target, "token").unwrap_or_default());
    let protocol_ticket = ticket_from_protocol(&head);
    let expected = ticket.lock().map(|guard| guard.clone()).unwrap_or_default();
    let (authorized, strip_protocol) = match protocol_ticket {
        Some((ticket_value, protocol)) if constant_time_eq(ticket_value, &expected) => {
            (true, Some(protocol))
        }
        _ => (constant_time_eq(&presented, &expected), None),
    };
    if !authorized {
        return respond_empty(&mut client, 403, "Forbidden");
    }
    if one_time.load(Ordering::SeqCst) {
        // Consume the ticket atomically so two simultaneous handshakes cannot
        // both pass with the same value.
        let next = crate::goose::generate_token();
        if let Ok(mut guard) = ticket.lock() {
            if constant_time_eq(&guard, &expected) {
                *guard = next;
            } else {
                return respond_empty(&mut client, 403, "Forbidden");
            }
        }
    }

    match upstream {
        Upstream::Sidecar {
            port,
            secret,
            credentials,
            audit,
        } => relay_sidecar(
            client,
            port,
            secret,
            credentials.as_deref(),
            audit,
            &head,
            strip_protocol,
            heartbeat_interval,
            heartbeat_timeout,
            bridge_stop,
            slot,
        ),
        Upstream::ChildStdio {
            pipes,
            pending,
            credentials,
            audit,
        } => relay_child_stdio(
            client,
            pipes,
            pending,
            credentials.as_ref(),
            audit,
            &head,
            strip_protocol,
            heartbeat_interval,
            heartbeat_timeout,
            bridge_stop,
        ),
        Upstream::RemoteWs {
            target,
            token,
            credentials,
            audit,
            report,
        } => {
            let result = relay_remote_ws(
                client,
                target,
                token.as_deref(),
                credentials.as_deref(),
                audit,
                &head,
                strip_protocol,
                heartbeat_interval,
                heartbeat_timeout,
                bridge_stop,
            );
            if let Err(error) = &result {
                if let Some(report) = report {
                    report(error.to_string());
                }
            }
            result
        }
    }
}

/// Reads masked client WebSocket frames and forwards them upstream through
/// `forward`, applying the MCP credential transform to text frames. A transform
/// error is answered to the client as a JSON-RPC error frame matching the
/// request id, and the failing line is not forwarded (P2 T029).
fn pump_ws_client_frames<R: Read>(
    reader: &mut R,
    forward: &mut dyn FnMut(u8, &[u8]) -> io::Result<()>,
    client_writer: &Mutex<TcpStream>,
    activity: &Mutex<Instant>,
    stop: &AtomicBool,
    transform: Option<LineTransform<'_>>,
    defer_client_close: Option<&(dyn Fn() -> bool + Send + Sync)>,
) -> io::Result<()> {
    let mut frames = ClientFrames::new(reader);
    loop {
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        let frame = match frames.next_frame() {
            Ok(frame) => frame,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::UnexpectedEof
                        | io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) =>
            {
                return Ok(())
            }
            Err(_) if stop.load(Ordering::SeqCst) => return Ok(()),
            Err(error) => return Err(error),
        };
        if let Ok(mut last) = activity.lock() {
            *last = Instant::now();
        }
        match frame {
            ClientFrame::Text(payload) => {
                let text = std::str::from_utf8(&payload).map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidData, "client message is not UTF-8")
                })?;
                let forwarded = match transform {
                    Some(transform) => match transform(text) {
                        Ok(rewritten) => rewritten.into_bytes(),
                        Err(message) => {
                            let id = serde_json::from_str::<serde_json::Value>(text)
                                .ok()
                                .and_then(|value| value.get("id").cloned())
                                .unwrap_or(serde_json::Value::Null);
                            let error = serde_json::json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "error": { "code": -32602, "message": message }
                            })
                            .to_string();
                            let mut guard = client_writer
                                .lock()
                                .map_err(|_| io::Error::other("client writer poisoned"))?;
                            write_server_text_frame(&mut *guard, error.as_bytes())?;
                            guard.flush()?;
                            continue;
                        }
                    },
                    None => payload,
                };
                forward(0x1, &forwarded)?;
            }
            ClientFrame::Ping(payload) => forward(0x9, &payload)?,
            ClientFrame::Pong(payload) => forward(0xa, &payload)?,
            ClientFrame::Close(payload) => {
                // A permission request is a server→client request still waiting
                // for the browser's answer. Forwarding the Close frame would
                // make goose fail that request and cancel the pending
                // confirmation, so the bundled sidecar keeps the tunnel open
                // instead and lets the reconnect's session/load re-send it.
                if defer_client_close.is_some_and(|defer| defer()) {
                    return Ok(());
                }
                let _ = forward(0x8, &payload);
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn read_test_head(stream: &mut TcpStream) -> String {
        let mut bytes = Vec::new();
        let mut byte = [0u8; 1];
        while !bytes.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte).unwrap();
            bytes.push(byte[0]);
        }
        String::from_utf8(bytes).unwrap()
    }

    fn handshake(port: u16, ticket: &str) -> String {
        format!(
            "GET /acp?token={ticket} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
        )
    }

    fn handshake_with_origin(port: u16, ticket: &str, origin: &str) -> String {
        format!(
            "GET /acp?token={ticket} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {origin}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
        )
    }

    #[test]
    fn origin_policy_accepts_tauri_and_loopback_only() {
        assert!(origin_is_allowed("tauri://localhost"));
        assert!(origin_is_allowed("http://tauri.localhost"));
        assert!(origin_is_allowed("https://tauri.localhost"));
        assert!(origin_is_allowed("http://localhost:1420"));
        assert!(origin_is_allowed("https://127.0.0.1:8443"));
        assert!(origin_is_allowed("http://[::1]:5173"));
        assert!(!origin_is_allowed("https://evil.example"));
        assert!(!origin_is_allowed("http://localhost.evil.example"));
        assert!(!origin_is_allowed("http://user@localhost"));
        assert!(!origin_is_allowed("null"));
        assert!(origin_headers_allowed(
            "GET /acp HTTP/1.1\r\nHost: x\r\n\r\n"
        ));
        assert!(!origin_headers_allowed(
            "GET /acp HTTP/1.1\r\nOrigin: https://evil.example\r\n\r\n"
        ));
    }

    #[test]
    fn bridge_rejects_foreign_origin_before_relaying() {
        let (upstream_port, upstream) = echo_upstream(b"ok");
        let bridge = AcpBridge::start(
            Arc::new(AtomicU16::new(upstream_port)),
            "secret".to_string(),
        )
        .unwrap();
        for origin in [
            "https://evil.example",
            "http://localhost.evil.example",
            "null",
        ] {
            let mut client = TcpStream::connect(("127.0.0.1", bridge.port)).unwrap();
            client
                .write_all(handshake_with_origin(bridge.port, &bridge.ticket, origin).as_bytes())
                .unwrap();
            let response = read_test_head(&mut client);
            assert!(
                response.starts_with("HTTP/1.1 403"),
                "origin {origin} got {response}"
            );
        }

        // An allowed Tauri WebView origin still relays; its Origin header is
        // stripped before reaching the upstream.
        let mut client = TcpStream::connect(("127.0.0.1", bridge.port)).unwrap();
        client
            .write_all(
                handshake_with_origin(bridge.port, &bridge.ticket, "http://tauri.localhost")
                    .as_bytes(),
            )
            .unwrap();
        let response = read_test_head(&mut client);
        assert!(response.starts_with("HTTP/1.1 101"), "{response}");
        client.write_all(&client_frame(0x1, true, b"ping")).unwrap();
        assert_eq!(read_server_frame(&mut client), b"ok");
        let head = upstream.join().unwrap();
        assert!(!head.to_ascii_lowercase().contains("origin:"), "{head}");
    }

    fn server_frame(payload: &[u8]) -> Vec<u8> {
        assert!(payload.len() < 126);
        let mut frame = vec![0x81, payload.len() as u8];
        frame.extend_from_slice(payload);
        frame
    }

    fn read_server_frame(stream: &mut TcpStream) -> Vec<u8> {
        let mut header = [0u8; 2];
        stream.read_exact(&mut header).unwrap();
        assert_eq!(header[0], 0x81);
        let mut payload = vec![0u8; header[1] as usize];
        stream.read_exact(&mut payload).unwrap();
        payload
    }

    fn read_masked_text_frame(stream: &mut TcpStream) -> Vec<u8> {
        let mut header = [0u8; 2];
        stream.read_exact(&mut header).unwrap();
        assert_eq!(header[0], 0x81);
        assert!(header[1] & 0x80 != 0);
        let length = (header[1] & 0x7f) as usize;
        let mut mask = [0u8; 4];
        stream.read_exact(&mut mask).unwrap();
        let mut payload = vec![0u8; length];
        stream.read_exact(&mut payload).unwrap();
        for (index, byte) in payload.iter_mut().enumerate() {
            *byte ^= mask[index % 4];
        }
        payload
    }

    #[test]
    fn forwards_handshake_with_the_sidecar_secret() {
        let upstream = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let upstream_port = upstream.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(String::new()));
        let seen_in_thread = Arc::clone(&seen);
        let server = thread::spawn(move || {
            let (mut conn, _) = upstream.accept().unwrap();
            *seen_in_thread.lock().unwrap() = read_test_head(&mut conn);
            conn.write_all(
                b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n",
            )
            .unwrap();
            assert_eq!(read_masked_text_frame(&mut conn), b"ping");
            conn.write_all(&server_frame(b"pong")).unwrap();
            conn.flush().unwrap();
        });

        let proxy = AcpBridge::start(
            Arc::new(AtomicU16::new(upstream_port)),
            "sidecar-secret".to_string(),
        )
        .unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
        client
            .write_all(handshake(proxy.port, &proxy.ticket).as_bytes())
            .unwrap();
        let response = read_test_head(&mut client);
        assert!(response.starts_with("HTTP/1.1 101"), "{response}");
        client.write_all(&client_frame(0x1, true, b"ping")).unwrap();
        assert_eq!(read_server_frame(&mut client), b"pong");
        server.join().unwrap();

        let head = seen.lock().unwrap().clone();
        assert!(
            head.starts_with("GET /acp?token=sidecar-secret HTTP/1.1"),
            "{head}"
        );
        assert!(
            head.contains(&format!("Host: 127.0.0.1:{upstream_port}")),
            "{head}"
        );
        assert!(!head.contains(&proxy.ticket), "{head}");
    }

    #[test]
    fn keeps_the_tunnel_open_across_idle_gaps() {
        let upstream = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let upstream_port = upstream.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (mut conn, _) = upstream.accept().unwrap();
            let _ = read_test_head(&mut conn);
            conn.write_all(
                b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n",
            )
            .unwrap();
            for _ in 0..2 {
                assert_eq!(read_masked_text_frame(&mut conn), b"ping");
                conn.write_all(&server_frame(b"pong")).unwrap();
                conn.flush().unwrap();
            }
        });

        let proxy = AcpBridge::start(
            Arc::new(AtomicU16::new(upstream_port)),
            "sidecar-secret".to_string(),
        )
        .unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
        client
            .write_all(handshake(proxy.port, &proxy.ticket).as_bytes())
            .unwrap();
        let response = read_test_head(&mut client);
        assert!(response.starts_with("HTTP/1.1 101"), "{response}");

        client.write_all(&client_frame(0x1, true, b"ping")).unwrap();
        assert_eq!(read_server_frame(&mut client), b"pong");

        // Regression guard: accepted sockets must not inherit the listener's
        // nonblocking mode, which made an idle gap tear down the tunnel.
        thread::sleep(Duration::from_millis(400));
        client.write_all(&client_frame(0x1, true, b"ping")).unwrap();
        assert_eq!(read_server_frame(&mut client), b"pong");
        server.join().unwrap();
    }

    /// Regression: the bundled sidecar must not see a disconnect while a
    /// server permission request is unanswered, otherwise the upstream maps
    /// the failed send to `Permission::Cancel` and the pending approval is gone.
    #[test]
    fn keeps_the_sidecar_tunnel_open_when_a_permission_is_pending_and_the_client_leaves() {
        let upstream = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let upstream_port = upstream.local_addr().unwrap().port();
        let closed = Arc::new(AtomicBool::new(false));
        let upstream_closed = Arc::clone(&closed);
        let unexpected = Arc::new(Mutex::new(Vec::<u8>::new()));
        let unexpected_in = Arc::clone(&unexpected);
        let server = thread::spawn(move || {
            let (mut conn, _) = upstream.accept().unwrap();
            let _ = read_test_head(&mut conn);
            conn.write_all(
                b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n",
            )
            .unwrap();
            conn.write_all(&server_frame(
                br#"{"jsonrpc":"2.0","id":7,"method":"session/request_permission","params":{}}"#,
            ))
            .unwrap();
            conn.flush().unwrap();
            conn.set_read_timeout(Some(Duration::from_millis(50)))
                .unwrap();
            let mut buffer = [0u8; 256];
            loop {
                match conn.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(read) => unexpected_in
                        .lock()
                        .unwrap()
                        .extend_from_slice(&buffer[..read]),
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::WouldBlock
                                | io::ErrorKind::TimedOut
                                | io::ErrorKind::Interrupted
                        ) => {}
                    Err(_) => break,
                }
            }
            upstream_closed.store(true, Ordering::SeqCst);
        });

        let proxy = AcpBridge::start(
            Arc::new(AtomicU16::new(upstream_port)),
            "sidecar-secret".to_string(),
        )
        .unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        client
            .write_all(handshake(proxy.port, &proxy.ticket).as_bytes())
            .unwrap();
        let response = read_test_head(&mut client);
        assert!(response.starts_with("HTTP/1.1 101"), "{response}");
        let frame = read_server_frame(&mut client);
        assert!(
            String::from_utf8_lossy(&frame).contains("request_permission"),
            "expected the permission request to reach the client"
        );

        // The WebView leaves while the permission request is still unanswered.
        client.write_all(&client_frame(0x8, true, b"")).unwrap();
        client.flush().unwrap();
        let _ = client.shutdown(Shutdown::Both);

        thread::sleep(Duration::from_millis(700));
        assert!(
            !closed.load(Ordering::SeqCst),
            "the sidecar tunnel was closed although a permission request was still pending"
        );
        assert!(
            unexpected.lock().unwrap().is_empty(),
            "a client Close frame or half-close leaked upstream while a permission was pending"
        );

        proxy.stop.store(true, Ordering::SeqCst);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !closed.load(Ordering::SeqCst) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(
            closed.load(Ordering::SeqCst),
            "stopping the bridge must end the lingering tunnel"
        );
        server.join().unwrap();
    }

    #[test]
    fn active_slot_can_be_released_before_the_thread_exits() {
        let active = Arc::new(AtomicUsize::new(1));
        let slot = ActiveSlot::new(Arc::clone(&active));
        slot.release();
        assert_eq!(active.load(Ordering::SeqCst), 0);
        slot.release();
        drop(slot);
        assert_eq!(active.load(Ordering::SeqCst), 0);
    }

    /// Without a pending permission the established behaviour is unchanged:
    /// a client disconnect tears the sidecar tunnel down immediately.
    #[test]
    fn closes_the_sidecar_tunnel_on_client_disconnect_without_a_pending_permission() {
        let upstream = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let upstream_port = upstream.local_addr().unwrap().port();
        let closed = Arc::new(AtomicBool::new(false));
        let upstream_closed = Arc::clone(&closed);
        let server = thread::spawn(move || {
            let (mut conn, _) = upstream.accept().unwrap();
            let _ = read_test_head(&mut conn);
            conn.write_all(
                b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n",
            )
            .unwrap();
            conn.flush().unwrap();
            conn.set_read_timeout(Some(Duration::from_millis(50)))
                .unwrap();
            let mut buffer = [0u8; 256];
            loop {
                match conn.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(_) => {}
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::WouldBlock
                                | io::ErrorKind::TimedOut
                                | io::ErrorKind::Interrupted
                        ) => {}
                    Err(_) => break,
                }
            }
            upstream_closed.store(true, Ordering::SeqCst);
        });

        let proxy = AcpBridge::start(
            Arc::new(AtomicU16::new(upstream_port)),
            "sidecar-secret".to_string(),
        )
        .unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
        client
            .write_all(handshake(proxy.port, &proxy.ticket).as_bytes())
            .unwrap();
        let response = read_test_head(&mut client);
        assert!(response.starts_with("HTTP/1.1 101"), "{response}");
        let _ = client.shutdown(Shutdown::Both);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !closed.load(Ordering::SeqCst) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(
            closed.load(Ordering::SeqCst),
            "without a pending permission the tunnel should close on client disconnect"
        );
        server.join().unwrap();
        drop(proxy);
    }

    #[test]
    fn accepts_the_ticket_from_a_subprotocol_and_strips_it() {
        let upstream = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let upstream_port = upstream.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(String::new()));
        let seen_in_thread = Arc::clone(&seen);
        let server = thread::spawn(move || {
            let (mut conn, _) = upstream.accept().unwrap();
            let head = read_test_head(&mut conn);
            *seen_in_thread.lock().unwrap() = head;
            conn.write_all(
                b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n",
            )
            .unwrap();
        });

        let proxy = AcpBridge::start(
            Arc::new(AtomicU16::new(upstream_port)),
            "sidecar-secret".to_string(),
        )
        .unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
        let request = format!(
            "GET /acp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Protocol: siduo-ticket.{}\r\n\r\n",
            proxy.port, proxy.ticket
        );
        client.write_all(request.as_bytes()).unwrap();
        let response = read_test_head(&mut client);
        assert!(response.starts_with("HTTP/1.1 101"), "{response}");
        server.join().unwrap();

        let head = seen.lock().unwrap().clone();
        assert!(
            head.starts_with("GET /acp?token=sidecar-secret HTTP/1.1"),
            "{head}"
        );
        assert!(
            !head.to_ascii_lowercase().contains("siduo-ticket"),
            "{head}"
        );
        assert!(!head.contains(&proxy.ticket), "{head}");
    }

    #[test]
    fn echoes_the_ticket_subprotocol_back_to_the_client() {
        let upstream = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let upstream_port = upstream.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (mut conn, _) = upstream.accept().unwrap();
            let _ = read_test_head(&mut conn);
            conn.write_all(
                b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n",
            )
            .unwrap();
        });

        let proxy = AcpBridge::start(
            Arc::new(AtomicU16::new(upstream_port)),
            "sidecar-secret".to_string(),
        )
        .unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
        let protocol = format!("siduo-ticket.{}", proxy.ticket);
        let request = format!(
            "GET /acp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Protocol: {protocol}\r\n\r\n",
            proxy.port
        );
        client.write_all(request.as_bytes()).unwrap();
        let response = read_test_head(&mut client);
        assert!(response.starts_with("HTTP/1.1 101"), "{response}");
        assert!(
            response.to_ascii_lowercase().contains(&format!(
                "sec-websocket-protocol: {}",
                protocol.to_ascii_lowercase()
            )),
            "{response}"
        );
        server.join().unwrap();
    }

    #[test]
    fn pings_the_client_and_closes_an_unresponsive_tunnel() {
        let upstream = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let upstream_port = upstream.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (mut conn, _) = upstream.accept().unwrap();
            let _ = read_test_head(&mut conn);
            conn.write_all(
                b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n",
            )
            .unwrap();
            let mut byte = [0u8; 1];
            let _ = conn.read(&mut byte);
        });

        let proxy = AcpBridge::start_with(
            Upstream::Sidecar {
                port: Arc::new(AtomicU16::new(upstream_port)),
                secret: "sidecar-secret".to_string(),
                credentials: None,
                audit: BridgeAudit::memory("bundled"),
            },
            Duration::from_millis(50),
            Duration::from_millis(200),
        )
        .unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
        client
            .set_read_timeout(Some(Duration::from_millis(200)))
            .unwrap();
        client
            .write_all(handshake(proxy.port, &proxy.ticket).as_bytes())
            .unwrap();
        let response = read_test_head(&mut client);
        assert!(response.starts_with("HTTP/1.1 101"), "{response}");

        let deadline = Instant::now() + Duration::from_secs(2);
        let mut saw_ping = false;
        let mut buffer = [0u8; 16];
        loop {
            match client.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    if read >= 2 && buffer[0] == 0x89 {
                        saw_ping = true;
                    }
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    if Instant::now() >= deadline {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        assert!(saw_ping, "proxy never sent a WebSocket ping");
        server.join().unwrap();
    }

    #[test]
    fn rejects_a_bad_ticket_before_reaching_upstream() {
        let proxy =
            AcpBridge::start(Arc::new(AtomicU16::new(1)), "sidecar-secret".to_string()).unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
        client
            .write_all(handshake(proxy.port, "wrong").as_bytes())
            .unwrap();
        let response = read_test_head(&mut client);
        assert!(response.starts_with("HTTP/1.1 403"), "{response}");
    }

    #[test]
    fn rejects_plain_http_requests() {
        let proxy =
            AcpBridge::start(Arc::new(AtomicU16::new(1)), "sidecar-secret".to_string()).unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
        client
            .write_all(
                format!(
                    "GET /acp?token={} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n",
                    proxy.ticket, proxy.port
                )
                .as_bytes(),
            )
            .unwrap();
        let response = read_test_head(&mut client);
        assert!(response.starts_with("HTTP/1.1 400"), "{response}");
    }

    #[test]
    fn lifts_task_execution_into_a_native_session_event() {
        let payload = json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": "s1",
                "update": {
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "t1",
                    "status": "in_progress",
                    "_meta": {
                        "toolNotification": {
                            "type": "message",
                            "params": {
                                "data": {
                                    "type": "task_execution",
                                    "subtype": "tasks_update",
                                    "stats": { "total": 1, "completed": 0 },
                                    "tasks": []
                                }
                            }
                        }
                    }
                }
            }
        })
        .to_string();

        let (message, native) = lift_subagent_task(&payload).expect("lifted");
        let message: Value = serde_json::from_str(&message).unwrap();
        assert!(message
            .pointer("/params/update/_meta/toolNotification")
            .is_none());

        let native: Value = serde_json::from_str(&native.expect("native event")).unwrap();
        assert_eq!(native["method"], "_goose/unstable/session/update");
        assert_eq!(native["params"]["update"]["sessionUpdate"], "subagent_task");
        assert_eq!(native["params"]["update"]["parentToolCallId"], "t1");
        assert_eq!(
            native["params"]["update"]["event"]["subtype"],
            "tasks_update"
        );
    }

    #[test]
    fn leaves_other_tool_notifications_alone() {
        let payload = json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": "s1",
                "update": {
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "t1",
                    "_meta": {
                        "toolNotification": {
                            "type": "message",
                            "params": {
                                "data": { "type": "subagent_tool_request" }
                            }
                        }
                    }
                }
            }
        })
        .to_string();

        assert!(lift_subagent_task(&payload).is_none());
    }

    fn hex(bytes: &[u8]) -> String {
        use std::fmt::Write as _;
        let mut text = String::with_capacity(bytes.len() * 2);
        for byte in bytes {
            let _ = write!(text, "{byte:02x}");
        }
        text
    }

    #[test]
    fn sha1_matches_the_public_vectors() {
        assert_eq!(hex(&sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(
            hex(&sha1(b"abc")),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            hex(&sha1(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
    }

    #[test]
    fn accept_key_matches_the_rfc_6455_vector() {
        assert_eq!(
            accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
        assert!(is_valid_ws_key("dGhlIHNhbXBsZSBub25jZQ=="));
        // Not base64, and not 16 bytes once decoded.
        assert!(!is_valid_ws_key("not base64!"));
        assert!(!is_valid_ws_key("YWJj"));
    }

    const TEST_MASK: [u8; 4] = [0x37, 0xfa, 0x21, 0x3d];

    fn client_frame(opcode: u8, fin: bool, payload: &[u8]) -> Vec<u8> {
        let mut frame = vec![(if fin { 0x80 } else { 0x00 }) | opcode];
        match payload.len() {
            length if length < 126 => frame.push(0x80 | length as u8),
            length if length <= u16::MAX as usize => {
                frame.push(0x80 | 126);
                frame.extend_from_slice(&(length as u16).to_be_bytes());
            }
            length => {
                frame.push(0x80 | 127);
                frame.extend_from_slice(&(length as u64).to_be_bytes());
            }
        }
        frame.extend_from_slice(&TEST_MASK);
        frame.extend(
            payload
                .iter()
                .enumerate()
                .map(|(index, byte)| byte ^ TEST_MASK[index % 4]),
        );
        frame
    }

    /// A frame header with an arbitrary 64-bit length and no payload at all: the
    /// decoder has to judge it from the header alone.
    fn header_only_frame(opcode: u8, fin: bool, length: u64) -> Vec<u8> {
        let mut frame = vec![(if fin { 0x80 } else { 0x00 }) | opcode, 0x80 | 127];
        frame.extend_from_slice(&length.to_be_bytes());
        frame.extend_from_slice(&TEST_MASK);
        frame
    }

    fn decode_frames(bytes: &[u8]) -> io::Result<Vec<ClientFrame>> {
        let mut frames = ClientFrames::new(std::io::Cursor::new(bytes.to_vec()));
        let mut decoded = Vec::new();
        loop {
            match frames.next_frame() {
                Ok(frame) => decoded.push(frame),
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(decoded),
                Err(error) => return Err(error),
            }
        }
    }

    fn run_client_pump(bytes: &[u8]) -> (io::Result<()>, Vec<u8>, mpsc::Receiver<Vec<u8>>) {
        let mut frames = ClientFrames::new(std::io::Cursor::new(bytes.to_vec()));
        let writer = Mutex::new(Vec::new());
        let (sender, receiver) = mpsc::channel();
        let queue = WriteQueue {
            sender,
            queued: Arc::new(AtomicUsize::new(0)),
        };
        let result = pump_client_frames(
            &mut frames,
            &writer,
            &queue,
            &Mutex::new(Instant::now()),
            &AtomicBool::new(false),
        );
        (result, writer.into_inner().unwrap(), receiver)
    }

    fn run_child_pump_with_pending(
        bytes: &[u8],
        pending: &Mutex<Vec<u8>>,
    ) -> (io::Result<()>, Vec<u8>) {
        let mut reader = std::io::Cursor::new(bytes.to_vec());
        let writer = Mutex::new(Vec::new());
        let result = pump_child_lines(
            &mut reader,
            &writer,
            &AtomicBool::new(false),
            &Mutex::new(Instant::now()),
            |_| Ok(true),
            pending,
            &crate::governance::bridge::GovernanceContext::new(
                crate::governance::bridge::Transport::ChildStdio,
                "test",
                None,
            ),
            None,
        );
        (result, writer.into_inner().unwrap())
    }

    fn run_child_pump(bytes: &[u8]) -> (io::Result<()>, Vec<u8>) {
        run_child_pump_with_pending(bytes, &Mutex::new(Vec::new()))
    }

    #[test]
    fn decodes_a_masked_text_frame() {
        let decoded = decode_frames(&client_frame(0x1, true, br#"{"id":1}"#)).unwrap();

        assert_eq!(decoded, vec![ClientFrame::Text(br#"{"id":1}"#.to_vec())]);
    }

    #[test]
    fn reassembles_a_fragmented_message() {
        let mut bytes = client_frame(0x1, false, b"{\"id\"");
        // A control frame may cut into a fragmented message.
        bytes.extend(client_frame(0x9, true, b"keep"));
        bytes.extend(client_frame(0x0, false, b":1,"));
        bytes.extend(client_frame(0x0, true, b"\"x\":2}"));

        let decoded = decode_frames(&bytes).unwrap();

        assert_eq!(
            decoded,
            vec![
                ClientFrame::Ping(b"keep".to_vec()),
                ClientFrame::Text(b"{\"id\":1,\"x\":2}".to_vec()),
            ]
        );
    }

    #[test]
    fn rejects_binary_frames() {
        let error = decode_frames(&client_frame(0x2, true, b"x")).unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("binary"), "{error}");
    }

    #[test]
    fn rejects_reserved_bits() {
        let mut bytes = client_frame(0x1, true, b"x");
        bytes[0] |= 0x40;

        let error = decode_frames(&bytes).unwrap_err();

        assert!(error.to_string().contains("reserved bits"), "{error}");
    }

    #[test]
    fn rejects_unmasked_client_frames() {
        // A client frame without the mask bit, as an HTTP client would send it.
        let error = decode_frames(&[0x81, 0x02, b'h', b'i']).unwrap_err();

        assert!(error.to_string().contains("not masked"), "{error}");
    }

    #[test]
    fn rejects_an_orphan_continuation() {
        let error = decode_frames(&client_frame(0x0, true, b"x")).unwrap_err();

        assert!(error.to_string().contains("continuation"), "{error}");
    }

    #[test]
    fn rejects_a_message_over_the_cap_without_reading_it() {
        // Header only: the cap has to be enforced from the length field, before
        // the 8 MiB payload would be allocated.
        let mut bytes = vec![0x81, 0x80 | 127];
        bytes.extend_from_slice(&(MAX_STDIO_MESSAGE as u64 + 1).to_be_bytes());
        bytes.extend_from_slice(&TEST_MASK);

        let error = decode_frames(&bytes).unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("8 MiB"), "{error}");
    }

    #[test]
    fn rejects_a_fragment_whose_length_overflows_the_message_cap() {
        // One byte of text, then a continuation claiming 2^64 - 1 bytes: the
        // running total must not wrap into a "small enough" message. §5.2
        // rejects that length from its own top bit, before any arithmetic.
        let mut bytes = client_frame(0x1, false, b"{");
        bytes.extend(header_only_frame(0x0, false, u64::MAX));

        let error = decode_frames(&bytes).unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(
            error.to_string().contains("most significant length bit"),
            "{error}"
        );
    }

    #[test]
    fn rejects_a_fragment_length_over_the_cap_with_the_top_bit_clear() {
        // The largest length §5.2 allows is still far past the message cap, and
        // is refused from the header alone, before any allocation.
        let mut bytes = client_frame(0x1, false, b"{");
        bytes.extend(header_only_frame(0x0, false, u64::MAX >> 1));

        let error = decode_frames(&bytes).unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("8 MiB"), "{error}");
    }

    #[test]
    fn rejects_a_fragmented_message_that_just_exceeds_the_cap() {
        // The same wrap-free total, but only one byte over: the cap is exact.
        let mut bytes = client_frame(0x1, false, &vec![b'x'; MAX_STDIO_MESSAGE]);
        bytes.extend(header_only_frame(0x0, true, 2));

        let error = decode_frames(&bytes).unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("8 MiB"), "{error}");
    }

    #[test]
    fn rejects_a_64_bit_length_with_the_top_bit_set() {
        // RFC 6455 §5.2: the 64-bit length form must have its MSB clear.
        let error =
            decode_frames(&header_only_frame(0x1, true, 0x8000_0000_0000_0000)).unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(
            error.to_string().contains("most significant length bit"),
            "{error}"
        );
    }

    #[test]
    fn answers_a_ping_and_echoes_the_close() {
        let mut bytes = client_frame(0x9, true, b"hi");
        bytes.extend(client_frame(0x8, true, b"\x03\xe8"));

        let (result, written, queue) = run_client_pump(&bytes);

        result.unwrap();
        assert_eq!(
            written,
            vec![0x8a, 0x02, b'h', b'i', 0x88, 0x02, 0x03, 0xe8]
        );
        assert!(queue.try_recv().is_err(), "a control frame queued a line");
    }

    #[test]
    fn queues_one_line_per_message() {
        let mut bytes = client_frame(0x1, true, br#"{"jsonrpc":"2.0"}"#);
        // One trailing newline is tolerated on the wire.
        bytes.extend(client_frame(0x1, true, b"{\"id\":1}\r\n"));

        let (result, _, queue) = run_client_pump(&bytes);

        result.unwrap();
        // Queued lines carry their terminator, ready for the stdin writer.
        assert_eq!(
            queue.try_recv().unwrap(),
            b"{\"jsonrpc\":\"2.0\"}\n".to_vec()
        );
        assert_eq!(queue.try_recv().unwrap(), b"{\"id\":1}\n".to_vec());
        assert!(queue.try_recv().is_err());
    }

    #[test]
    fn rejects_a_message_that_is_several_lines() {
        let (result, _, _) = run_client_pump(&client_frame(0x1, true, b"{\"a\":1}\n{\"b\":2}\n"));

        let error = result.unwrap_err();

        assert!(error.to_string().contains("single NDJSON line"), "{error}");
    }

    #[test]
    fn writes_one_line_per_message_to_the_child() {
        let mut bytes = client_frame(0x1, true, br#"{"jsonrpc":"2.0"}"#);
        bytes.extend(client_frame(0x1, true, b"{\"id\":1}"));
        let mut frames = ClientFrames::new(std::io::Cursor::new(bytes));
        let writer = Mutex::new(Vec::new());
        let (sender, receiver) = mpsc::channel();
        let queued = Arc::new(AtomicUsize::new(0));
        let queue = WriteQueue {
            sender,
            queued: Arc::clone(&queued),
        };
        pump_client_frames(
            &mut frames,
            &writer,
            &queue,
            &Mutex::new(Instant::now()),
            &AtomicBool::new(false),
        )
        .unwrap();
        drop(queue);

        let (stdin, result) = write_child_stdin(Vec::new(), receiver, Arc::clone(&queued));

        result.unwrap();
        assert_eq!(stdin, b"{\"jsonrpc\":\"2.0\"}\n{\"id\":1}\n");
        assert_eq!(queued.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn rejects_a_write_queue_over_the_cap() {
        let (sender, _receiver) = mpsc::channel();
        let queue = WriteQueue {
            sender,
            queued: Arc::new(AtomicUsize::new(0)),
        };
        // Each queued line also carries its newline, so three quarters fit and
        // the fourth does not.
        let chunk = vec![b'x'; MAX_STDIO_QUEUE / 4];
        for _ in 0..3 {
            queue.push(chunk.clone()).unwrap();
        }

        let error = queue.push(chunk).unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        assert!(error.to_string().contains("4 MiB"), "{error}");
    }

    #[test]
    fn forwards_a_single_message_over_the_queue_cap() {
        let (sender, receiver) = mpsc::channel();
        let queued = Arc::new(AtomicUsize::new(0));
        let queue = WriteQueue {
            sender,
            queued: Arc::clone(&queued),
        };
        // A legal 5 MiB message on an empty queue is backlog, not overflow: the
        // cap bounds how far a client may run ahead of a stalled child, and the
        // per-message budget is what bounds one line.
        let line = vec![b'x'; MAX_STDIO_QUEUE + MAX_STDIO_QUEUE / 4];
        assert!(line.len() <= MAX_STDIO_MESSAGE);
        queue.push(line.clone()).unwrap();
        assert_eq!(receiver.try_recv().unwrap().len(), line.len() + 1);

        // Backlog past the cap still tears the tunnel down.
        let error = queue.push(vec![b'y']).unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        assert!(error.to_string().contains("4 MiB"), "{error}");
        assert_eq!(queued.load(Ordering::SeqCst), line.len() + 1);
    }

    #[test]
    fn a_reap_is_not_an_upstream_exit() {
        // The stdout pump and the stdin writer only blame the child when the
        // tunnel was not already being torn down.
        assert!(matches!(
            classify_child_stop(false, Ok(())).0,
            TunnelStop::Upstream
        ));
        let (stop, outcome) = classify_child_stop(true, Err(invalid_data("socket gone")));
        assert!(matches!(stop, TunnelStop::Client));
        assert!(outcome.is_ok());

        // Queue overflow and closed stdin are still upstream failures...
        let overflow = Err(io::Error::new(io::ErrorKind::WouldBlock, "queue full"));
        assert!(matches!(
            classify_client_stop(false, overflow).0,
            TunnelStop::Upstream
        ));
        // ...but a stop after the watchdog fired is neutral, which is how the
        // sidecar path ends.
        let shutdown = Err(io::Error::new(io::ErrorKind::ConnectionAborted, "closed"));
        let (stop, outcome) = classify_client_stop(true, shutdown);
        assert!(matches!(stop, TunnelStop::Client));
        assert!(outcome.is_ok());
    }

    #[test]
    fn forwards_lines_and_skips_the_noise() {
        let (result, written) = run_child_pump(b"one\r\n\n two\n");

        result.unwrap();
        assert_eq!(
            written,
            [0x81, 3, b'o', b'n', b'e', 0x81, 4, b' ', b't', b'w', b'o']
        );
    }

    #[test]
    fn resumes_a_partial_line_after_pump_restart() {
        let pending = Mutex::new(Vec::new());
        let (result, first) = run_child_pump_with_pending(b"done\n{\"id\":1", &pending);
        result.unwrap();
        assert_eq!(first, [0x81, 4, b'd', b'o', b'n', b'e']);
        assert_eq!(
            pending.lock().unwrap().as_slice(),
            br#"{"id":1"#,
            "the unread half line stays buffered for the next tunnel"
        );

        let (result, second) = run_child_pump_with_pending(b"}\nnext\n", &pending);
        result.unwrap();
        let mut expected = vec![0x81, 8];
        expected.extend_from_slice(br#"{"id":1}"#);
        expected.extend_from_slice(&[0x81, 4]);
        expected.extend_from_slice(b"next");
        assert_eq!(second, expected);
        assert!(pending.lock().unwrap().is_empty());
    }

    #[test]
    fn non_utf8_child_stdout_is_sent_as_valid_utf8_text() {
        let (result, written) = run_child_pump(&[0xff, 0xfe, b'a', b'\n']);

        result.unwrap();
        assert_eq!(written[0], 0x81, "expected a text frame");
        let payload_len = written[1] as usize;
        assert_eq!(written.len(), 2 + payload_len);
        let text = std::str::from_utf8(&written[2..]).expect("valid UTF-8 text frame");
        assert!(text.contains('a'), "{text:?}");
        assert!(text.contains('\u{FFFD}'), "{text:?}");
    }

    #[test]
    fn drops_a_half_line_at_eof() {
        let (result, written) = run_child_pump(b"done\n{\"partial\"");

        result.unwrap();
        assert_eq!(written, [0x81, 4, b'd', b'o', b'n', b'e']);
    }

    #[test]
    fn rejects_a_line_over_the_cap() {
        let bytes = vec![b'x'; MAX_STDIO_MESSAGE + 1];

        let (result, _) = run_child_pump(&bytes);

        let error = result.unwrap_err();
        assert!(error.to_string().contains("8 MiB"), "{error}");
    }

    /// The stdio tests need a real Windows child; `cmd.exe` built-ins write
    /// their output straight to the pipe, without the line buffering `findstr`
    /// and friends add when their stdout is redirected.
    #[cfg(windows)]
    fn spawn_child(arguments: &[&str]) -> (std::process::Child, ChildStdioPipes) {
        let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
        let mut child = std::process::Command::new(format!(r"{system_root}\System32\cmd.exe"))
            .args(arguments)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("cmd.exe");
        let pipes = ChildStdioPipes {
            stdin: crate::platform::file_from_handle(child.stdin.take().expect("stdin pipe")),
            stdout: BufReader::new(crate::platform::file_from_handle(
                child.stdout.take().expect("stdout pipe"),
            )),
        };
        (child, pipes)
    }

    /// Reads one line from stdin and echoes it, then exits.
    #[cfg(windows)]
    fn echo_child() -> (std::process::Child, ChildStdioPipes) {
        spawn_child(&["/v:on", "/d", "/c", "set /p line=& echo(!line!"])
    }

    /// Stays alive without ever writing to the child's stdin.
    #[cfg(windows)]
    fn quiet_child() -> (std::process::Child, ChildStdioPipes) {
        spawn_child(&["/d", "/c", "ping", "-n", "30", "127.0.0.1"])
    }

    /// Stays alive and never writes a byte, so nothing but a teardown can end an
    /// idle tunnel on it.
    #[cfg(windows)]
    fn silent_child() -> (std::process::Child, ChildStdioPipes) {
        spawn_child(&["/d", "/c", "ping -n 30 127.0.0.1 >nul"])
    }

    #[cfg(windows)]
    #[test]
    fn answers_the_handshake_and_pumps_a_line_each_way() {
        let (mut child, pipes) = echo_child();
        let proxy = AcpBridge::start_child_stdio(pipes).unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        client
            .write_all(handshake(proxy.port, &proxy.ticket).as_bytes())
            .unwrap();

        let response = read_test_head(&mut client);
        assert!(response.starts_with("HTTP/1.1 101"), "{response}");
        assert!(
            response.contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo="),
            "{response}"
        );

        // The tunnel owns the child: a second authorized client is refused.
        let mut second = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
        second
            .write_all(handshake(proxy.port, &proxy.ticket).as_bytes())
            .unwrap();
        let refused = read_test_head(&mut second);
        assert!(refused.starts_with("HTTP/1.1 503"), "{refused}");

        let line = br#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        client.write_all(&client_frame(0x1, true, line)).unwrap();
        assert_eq!(read_server_frame(&mut client), line);

        // The child exits right after echoing, so the bridge owes the client a
        // close frame instead of a reset.
        let mut goodbye = [0u8; 2];
        client.read_exact(&mut goodbye).unwrap();
        assert_eq!(goodbye, [0x88, 0x00]);

        let _ = child.wait();
    }

    #[cfg(windows)]
    #[test]
    fn rejects_a_child_stdio_handshake_without_a_key() {
        let (mut child, pipes) = echo_child();
        let proxy = AcpBridge::start_child_stdio(pipes).unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
        client
            .write_all(
                format!(
                    "GET /acp?token={} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\n\r\n",
                    proxy.ticket, proxy.port
                )
                .as_bytes(),
            )
            .unwrap();
        let response = read_test_head(&mut client);
        assert!(response.starts_with("HTTP/1.1 400"), "{response}");

        let mut client = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
        client
            .write_all(
                format!(
                    "GET /acp?token={} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: not-a-key\r\nSec-WebSocket-Version: 13\r\n\r\n",
                    proxy.ticket, proxy.port
                )
                .as_bytes(),
            )
            .unwrap();
        let response = read_test_head(&mut client);
        assert!(response.starts_with("HTTP/1.1 400"), "{response}");

        let _ = child.kill();
        let _ = child.wait();
    }

    #[cfg(windows)]
    #[test]
    fn echoes_the_ticket_subprotocol_on_a_child_stdio_handshake() {
        let (mut child, pipes) = echo_child();
        let proxy = AcpBridge::start_child_stdio(pipes).unwrap();
        let protocol = format!("siduo-ticket.{}", proxy.ticket);
        let mut client = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
        client
            .write_all(
                format!(
                    "GET /acp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Protocol: {protocol}\r\n\r\n",
                    proxy.port
                )
                .as_bytes(),
            )
            .unwrap();

        let response = read_test_head(&mut client);

        assert!(response.starts_with("HTTP/1.1 101"), "{response}");
        assert!(
            response.contains(&format!("Sec-WebSocket-Protocol: {protocol}")),
            "{response}"
        );
        let _ = child.kill();
        let _ = child.wait();
    }

    #[cfg(windows)]
    #[test]
    fn a_reconnecting_client_finds_the_same_child() {
        let (mut child, pipes) = quiet_child();
        let proxy = AcpBridge::start_child_stdio(pipes).unwrap();
        let mut first = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
        first
            .write_all(handshake(proxy.port, &proxy.ticket).as_bytes())
            .unwrap();
        assert!(read_test_head(&mut first).starts_with("HTTP/1.1 101"));
        drop(first);

        // The tunnel has to notice the disconnect and put the pipes back before
        // the next client can attach to the child that is still running.
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let mut client = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            client
                .write_all(handshake(proxy.port, &proxy.ticket).as_bytes())
                .unwrap();
            let response = read_test_head(&mut client);
            if response.starts_with("HTTP/1.1 101") {
                break;
            }
            assert!(response.starts_with("HTTP/1.1 503"), "{response}");
            assert!(
                Instant::now() < deadline,
                "the child's pipes were never handed back"
            );
            thread::sleep(Duration::from_millis(50));
        }

        let _ = child.kill();
        let _ = child.wait();
    }

    #[cfg(windows)]
    #[test]
    fn a_frame_length_overflow_ends_the_tunnel_and_frees_the_pipes() {
        let (mut child, pipes) = silent_child();
        let proxy = AcpBridge::start_child_stdio(pipes).unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        client
            .write_all(handshake(proxy.port, &proxy.ticket).as_bytes())
            .unwrap();
        assert!(read_test_head(&mut client).starts_with("HTTP/1.1 101"));

        // A fragmented message whose continuation claims 2^64 - 1 bytes: it has
        // to be refused from the header alone, without allocating and without
        // wedging the tunnel with the pipes still reserved.
        let mut bytes = client_frame(0x1, false, b"{");
        bytes.extend(header_only_frame(0x0, false, u64::MAX));
        client.write_all(&bytes).unwrap();

        let mut sink = Vec::new();
        let _ = client.read_to_end(&mut sink);

        // The pipes have to be back in the slot; otherwise every later
        // connection is refused with 503 forever.
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let mut second = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
            second
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            second
                .write_all(handshake(proxy.port, &proxy.ticket).as_bytes())
                .unwrap();
            let response = read_test_head(&mut second);
            if response.starts_with("HTTP/1.1 101") {
                break;
            }
            assert!(response.starts_with("HTTP/1.1 503"), "{response}");
            assert!(
                Instant::now() < deadline,
                "the child's pipes were never handed back"
            );
            thread::sleep(Duration::from_millis(50));
        }

        let _ = child.kill();
        let _ = child.wait();
    }

    fn accepted(url: &str) -> RemoteWsTarget {
        validate_remote_ws(url)
            .unwrap_or_else(|error| panic!("an acceptable URL was rejected: {error}"))
    }

    /// The rejection message for a URL the policy must refuse. The target has no
    /// `Debug` on purpose, and a failing assertion prints the reason rather than
    /// the URL, so no fixture credential can end up in a test message.
    fn rejection(url: &str) -> String {
        match validate_remote_ws(url) {
            Ok(_) => panic!("a URL the policy must refuse was accepted"),
            Err(error) => error,
        }
    }

    /// A head with its Authorization value removed: even a fake token is not
    /// worth printing in a failure message.
    fn redacted(head: &str) -> String {
        head.lines()
            .map(|line| {
                if line.to_ascii_lowercase().starts_with("authorization:") {
                    "Authorization: <redacted>".to_string()
                } else {
                    line.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\r\n")
    }

    /// A client upgrade whose ticket arrived as a query parameter; `extra` is
    /// appended as further header lines.
    fn remote_client_head(extra: &str) -> String {
        format!(
            "GET /acp?token=ticket-value HTTP/1.1\r\nHost: 127.0.0.1:1234\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n{extra}\r\n"
        )
    }

    #[test]
    fn accepts_loopback_plaintext_and_remote_tls() {
        let local = accepted("ws://127.0.0.1:8080");
        assert!(!local.tls);
        assert_eq!(local.port, 8080);
        assert_eq!(local.host_header(), "127.0.0.1:8080");
        assert_eq!(local.path_and_query, "/acp");

        let named = accepted("ws://localhost/acp");
        assert_eq!(named.port, 80);
        assert_eq!(named.host_header(), "localhost");

        let v6 = accepted("ws://[::1]:9000");
        assert_eq!(v6.connect_host, "::1");
        assert_eq!(v6.header_host, "[::1]");
        assert_eq!(v6.host_header(), "[::1]:9000");

        let remote = accepted("wss://example.com/acp");
        assert!(remote.tls);
        assert_eq!(remote.port, 443);
        assert_eq!(remote.path_and_query, "/acp");
        assert_eq!(remote.host_header(), "example.com");
        // An empty path defaults to the ACP endpoint.
        assert_eq!(accepted("wss://example.com").path_and_query, "/acp");
        assert_eq!(
            accepted("wss://example.com:8443/x?y=1").path_and_query,
            "/x?y=1"
        );
        assert_eq!(
            accepted("wss://example.com:8443/x?y=1").host_header(),
            "example.com:8443"
        );
    }

    #[test]
    fn tls_tunnel_flushes_queued_client_frames_on_exit() {
        let queue = ByteQueue::default();
        queue.push(b"client-frame").unwrap();
        let mut out = Vec::new();
        let written = flush_client_queue(&mut out, &queue).unwrap();
        assert_eq!(written, 12);
        assert_eq!(out, b"client-frame");
        assert!(queue.take().is_empty());
    }

    #[test]
    fn remote_probe_uses_the_configured_path_and_query() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let mut head = String::new();
            loop {
                let read = stream.read(&mut buf).unwrap();
                if read == 0 {
                    break;
                }
                head.push_str(&String::from_utf8_lossy(&buf[..read]));
                if head.contains("\r\n\r\n") {
                    break;
                }
            }
            stream
                .write_all(
                    b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n",
                )
                .unwrap();
            stream.flush().unwrap();
            head
        });
        let url = format!("ws://127.0.0.1:{}/agents/acp?tenant=one", addr.port());
        probe_remote_ws(&url, None).unwrap();
        let head = handle.join().unwrap();
        let request_line = head.lines().next().unwrap_or("");
        assert_eq!(request_line, "GET /agents/acp?tenant=one HTTP/1.1");
    }

    #[test]
    fn remote_probe_reports_the_http_rejection_status() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let mut head = String::new();
            loop {
                let read = stream.read(&mut buf).unwrap();
                if read == 0 {
                    break;
                }
                head.push_str(&String::from_utf8_lossy(&buf[..read]));
                if head.contains("\r\n\r\n") {
                    break;
                }
            }
            stream
                .write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n")
                .unwrap();
            stream.flush().unwrap();
        });
        let url = format!("ws://127.0.0.1:{}/acp", addr.port());
        let error = probe_remote_ws(&url, Some("bad-token")).unwrap_err();
        assert_eq!(
            error,
            "remote upstream rejected the WebSocket handshake (HTTP 401)"
        );
        handle.join().unwrap();
    }

    #[test]
    fn websocket_handshake_rejections_keep_status_and_kind() {
        let unauthorized = remote_handshake_rejected(Some(401));
        assert_eq!(unauthorized.kind(), io::ErrorKind::PermissionDenied);
        assert!(unauthorized.to_string().contains("HTTP 401"));
        let failed = remote_handshake_rejected(Some(502));
        assert_eq!(failed.kind(), io::ErrorKind::ConnectionAborted);
        assert!(failed.to_string().contains("HTTP 502"));
        let malformed = remote_handshake_rejected(None);
        assert!(malformed.to_string().contains("non-HTTP response"));
    }

    #[test]
    fn rejects_plaintext_to_a_remote_host() {
        for url in [
            "ws://example.com",
            "ws://192.168.1.10:1234",
            "ws://10.0.0.2",
        ] {
            let error = rejection(url);
            assert!(
                error.contains("plaintext WebSocket is only allowed on loopback"),
                "{error}"
            );
            assert!(error.contains("use wss://"), "{error}");
        }
    }

    #[test]
    fn rejects_other_schemes_and_credentials() {
        for url in ["https://example.com", "ftp://x", "http://127.0.0.1:8080"] {
            let error = rejection(url);
            assert!(error.contains("unsupported backend URL scheme"), "{error}");
        }
        let error = rejection("ws://user:s3cret@127.0.0.1");
        assert!(error.contains("username or password"), "{error}");
        assert!(!error.contains("s3cret"), "{error}");
    }

    #[test]
    fn rejects_a_token_in_the_query_a_fragment_and_an_empty_host() {
        for url in [
            "wss://example.com/acp?token=abc",
            "wss://example.com/acp?access_token=abc",
            "wss://example.com/acp?secret=abc",
            "wss://example.com/acp?TOKEN=abc",
            "wss://example.com/acp?api_key=abc",
            "wss://example.com/acp?accessToken=abc",
            "wss://example.com/acp?ticket=abc",
            "wss://example.com/acp?auth=abc",
        ] {
            let error = rejection(url);
            assert!(error.contains("query parameter"), "{error}");
            assert!(!error.contains("abc"), "{error}");
        }
        let error = rejection("wss://example.com/acp#frag");
        assert!(error.contains("fragment"), "{error}");
        // An authority with no host at all does not even parse.
        for url in ["ws://", "wss://", "ws://:8080/acp"] {
            let error = rejection(url);
            assert!(error.contains("invalid WebSocket URL"), "{error}");
        }
    }

    #[test]
    fn builds_a_remote_head_with_the_token_and_the_clients_key() {
        let target = accepted("wss://example.com/acp");
        let head = remote_client_head("Authorization: Bearer stale\r\n");
        let built = build_remote_head(&head, &target, Some("resolved-token"));

        assert!(
            built.starts_with("GET /acp HTTP/1.1\r\n"),
            "{}",
            redacted(&built)
        );
        assert!(
            built.contains("\r\nHost: example.com\r\n"),
            "{}",
            redacted(&built)
        );
        assert!(
            built.contains("\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n"),
            "{}",
            redacted(&built)
        );
        assert!(
            built.contains("\r\nSec-WebSocket-Version: 13\r\n"),
            "{}",
            redacted(&built)
        );
        // The client's own Authorization is replaced, never duplicated.
        assert_eq!(
            built.matches("Authorization:").count(),
            1,
            "{}",
            redacted(&built)
        );
        assert!(
            built.contains("Authorization: Bearer resolved-token\r\n"),
            "{}",
            redacted(&built)
        );
        assert!(!built.contains("stale"), "{}", redacted(&built));
        // The token is only ever in that header: the request line is the
        // target's path, and the bridge ticket stays behind.
        let request_line = built.lines().next().unwrap();
        assert_eq!(request_line, "GET /acp HTTP/1.1");
        assert!(!request_line.contains("resolved-token"), "{request_line}");
        assert!(!built.contains("ticket-value"), "{}", redacted(&built));
    }

    #[test]
    fn strips_the_ticket_protocol_and_keeps_the_others() {
        let target = accepted("wss://example.com/acp");
        let head =
            remote_client_head("Sec-WebSocket-Protocol: siduo-ticket.ticket-value, acp.v1\r\n");
        let built = build_remote_head(&head, &target, None);
        assert!(
            built.contains("\r\nSec-WebSocket-Protocol: acp.v1\r\n"),
            "{}",
            redacted(&built)
        );
        assert!(
            !built.to_ascii_lowercase().contains("siduo-ticket"),
            "{}",
            redacted(&built)
        );
        assert!(!built.contains("ticket-value"), "{}", redacted(&built));

        let only_ticket =
            remote_client_head("Sec-WebSocket-Protocol: siduo-ticket.ticket-value\r\n");
        let built = build_remote_head(&only_ticket, &target, None);
        assert!(
            !built
                .to_ascii_lowercase()
                .contains("sec-websocket-protocol"),
            "{}",
            redacted(&built)
        );
    }

    #[test]
    fn redactor_rejects_reserved_bits_and_oversized_control_frames() {
        let mut redactor = ServerFrameRedactor::new();
        let mut reserved = server_frame(b"{}");
        reserved[0] |= 0x40;
        let error = redactor.feed(&reserved).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);

        let mut redactor = ServerFrameRedactor::new();
        let mut oversized_ping = vec![0x89, 126, 0, 126];
        oversized_ping.extend(std::iter::repeat_n(0u8, 126));
        let error = redactor.feed(&oversized_ping).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn rewrites_the_remote_101_subprotocol_back_to_the_ticket_item() {
        let remote_101 = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: abc\r\n\r\n";
        let rewritten = with_subprotocol(remote_101, "siduo-ticket.t1");
        assert!(rewritten.starts_with("HTTP/1.1 101"), "{rewritten}");
        assert!(
            rewritten
                .to_ascii_lowercase()
                .contains("\r\nsec-websocket-protocol: siduo-ticket.t1\r\n"),
            "{rewritten}"
        );
        assert!(rewritten.ends_with("\r\n\r\n"), "{rewritten}");
        let remote_other = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nSec-WebSocket-Protocol: acp.v1\r\n\r\n";
        let rewritten = with_subprotocol(remote_other, "siduo-ticket.t1");
        let count = rewritten
            .to_ascii_lowercase()
            .matches("sec-websocket-protocol:")
            .count();
        assert!(count == 1, "{rewritten}");
        assert!(!rewritten.contains("acp.v1"), "{rewritten}");
    }

    #[test]
    fn strips_browser_only_headers_before_forwarding_to_the_remote() {
        let target = accepted("wss://example.com/acp");
        let head = remote_client_head(
            "Sec-WebSocket-Extensions: permessage-deflate\r\nOrigin: http://tauri.localhost\r\nCookie: sid=a\r\n",
        );
        let built = build_remote_head(&head, &target, Some("token"));
        let lower = built.to_ascii_lowercase();
        assert!(!lower.contains("sec-websocket-extensions"), "{lower}");
        assert!(!lower.contains("\r\norigin:"), "{lower}");
        assert!(!lower.contains("\r\ncookie:"), "{lower}");
        assert!(lower.contains("authorization: bearer token"), "{lower}");
    }

    #[test]
    fn omits_authorization_without_a_token() {
        let target = accepted("wss://example.com/acp");
        let head = remote_client_head("Authorization: Basic bG9jYWw=\r\n");
        let built = build_remote_head(&head, &target, None);
        assert!(
            !built.to_ascii_lowercase().contains("authorization:"),
            "{}",
            redacted(&built)
        );
        assert!(!built.contains("bG9jYWw="), "{}", redacted(&built));
    }

    #[test]
    fn builds_the_host_header_for_default_and_custom_ports() {
        for (url, expected) in [
            ("wss://example.com/acp", "example.com"),
            ("wss://example.com:8443/acp", "example.com:8443"),
            ("ws://127.0.0.1:8080", "127.0.0.1:8080"),
            ("ws://localhost/acp", "localhost"),
        ] {
            let built = build_remote_head(&remote_client_head(""), &accepted(url), None);
            assert!(
                built.contains(&format!("\r\nHost: {expected}\r\n")),
                "{url}: {built}"
            );
        }
    }

    #[test]
    fn builds_a_tls_config_on_the_platform_trust_store() {
        // No network here: this only proves the crypto provider choice is
        // unambiguous and the OS trust store loads. The wss round trip is manual.
        assert!(remote_tls_config().is_ok());
    }

    #[test]
    fn rejects_a_remote_queue_over_the_cap() {
        let queue = ByteQueue::default();
        let chunk = vec![b'x'; MAX_REMOTE_QUEUE / 2];
        queue.push(&chunk).unwrap();
        queue.push(&chunk).unwrap();

        let error = queue.push(b"x").unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("4 MiB"), "{error}");
        // Taking the bytes gives that room back to the queue.
        assert_eq!(queue.take().len(), MAX_REMOTE_QUEUE);
        queue.written(MAX_REMOTE_QUEUE);
        queue.push(&chunk).unwrap();
    }

    #[test]
    fn tracks_where_a_remote_frame_ends() {
        let mut boundary = FrameBoundary::default();
        assert!(boundary.between_frames());

        // A whole frame delivered one byte at a time: only its last byte leaves
        // the stream between frames.
        let frame = server_frame(b"hi!");
        for (index, byte) in frame.iter().enumerate() {
            boundary.feed(&[*byte]);
            assert_eq!(
                boundary.between_frames(),
                index + 1 == frame.len(),
                "byte {index}"
            );
        }

        // A 16-bit length header and its payload in one chunk.
        let mut long = vec![0x82, 126, 0x01, 0x00];
        long.extend(std::iter::repeat_n(0u8, 256));
        boundary.feed(&long);
        assert!(boundary.between_frames());

        // Two frames in one chunk still end between frames.
        let mut pair = server_frame(b"a");
        pair.extend(server_frame(b"b"));
        boundary.feed(&pair);
        assert!(boundary.between_frames());

        // Half a payload: a heartbeat must not be written here.
        let mut split = vec![0x81, 126, 0x00, 0x82];
        split.extend(std::iter::repeat_n(b'x', 100));
        boundary.feed(&split);
        assert!(!boundary.between_frames());
    }

    #[test]
    fn relays_a_plain_remote_upgrade_and_one_frame() {
        let remote = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let remote_port = remote.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(String::new()));
        let seen_in_thread = Arc::clone(&seen);
        let line = br#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        let server = thread::spawn(move || {
            let (mut conn, _) = remote.accept().unwrap();
            let head = read_test_head(&mut conn);
            *seen_in_thread.lock().unwrap() = head;
            let response = format!(
                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
                accept_key("dGhlIHNhbXBsZSBub25jZQ==")
            );
            conn.write_all(response.as_bytes()).unwrap();
            // The client's frame is re-encoded masked for the upstream.
            assert_eq!(read_masked_text_frame(&mut conn), line);
            conn.write_all(&server_frame(line)).unwrap();
            conn.flush().unwrap();
            // Stay open long enough that the echo is not raced by the teardown
            // the dropped socket would cause.
            thread::sleep(Duration::from_millis(200));
        });

        let proxy = AcpBridge::start_remote_ws(
            &format!("ws://127.0.0.1:{remote_port}"),
            Some("resolved-token".to_string()),
        )
        .unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let protocol = format!("siduo-ticket.{}, acp.v1", proxy.ticket);
        client
            .write_all(
                format!(
                    "GET /acp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Protocol: {protocol}\r\nAuthorization: Bearer client-secret\r\nX-Siduo-Test: keep-me\r\n\r\n",
                    proxy.port
                )
                .as_bytes(),
            )
            .unwrap();
        let response = read_test_head(&mut client);
        assert!(response.starts_with("HTTP/1.1 101"), "{response}");
        assert!(
            response.contains(&format!(
                "Sec-WebSocket-Accept: {}",
                accept_key("dGhlIHNhbXBsZSBub25jZQ==")
            )),
            "{response}"
        );
        // The token is a Rust-side secret: it never reaches the WebView, not in
        // the head and not in the frames it will read.
        assert!(!response.contains("resolved-token"), "{response}");

        client.write_all(&client_frame(0x1, true, line)).unwrap();
        assert_eq!(read_server_frame(&mut client), line);
        server.join().unwrap();

        let head = seen.lock().unwrap().clone();
        assert!(head.starts_with("GET /acp HTTP/1.1"), "{}", redacted(&head));
        assert!(
            head.contains(&format!("Host: 127.0.0.1:{remote_port}")),
            "{}",
            redacted(&head)
        );
        assert!(
            head.contains("Authorization: Bearer resolved-token"),
            "{}",
            redacted(&head)
        );
        // The client's own Authorization is replaced, not added to: exactly one
        // travels upstream. And its other headers survive unchanged.
        assert_eq!(
            head.matches("Authorization:").count(),
            1,
            "{}",
            redacted(&head)
        );
        assert!(!head.contains("client-secret"), "{}", redacted(&head));
        assert!(
            head.contains("\r\nX-Siduo-Test: keep-me\r\n"),
            "{}",
            redacted(&head)
        );
        // Nothing is a line break except the CRLFs the bridge itself wrote.
        assert!(
            head.lines().all(|line| !line.contains('\r')),
            "{}",
            redacted(&head)
        );
        assert!(
            !head.to_ascii_lowercase().contains("siduo-ticket"),
            "{}",
            redacted(&head)
        );
        assert!(!head.contains(&proxy.ticket), "{}", redacted(&head));
        assert!(!head.contains("token="), "{}", redacted(&head));
    }

    #[test]
    fn rejects_a_bare_cr_in_a_forwarded_line_without_dialling() {
        // A live listener, so a dial would succeed and show up here: the point is
        // that no connection is ever attempted.
        let remote = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        remote.set_nonblocking(true).unwrap();
        let remote_port = remote.local_addr().unwrap().port();
        let proxy = AcpBridge::start_remote_ws(
            &format!("ws://127.0.0.1:{remote_port}"),
            Some("resolved-token".to_string()),
        )
        .unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let protocol = format!("siduo-ticket.{}", proxy.ticket);
        // The bare CR would split this line upstream, forging a second
        // Authorization ahead of the one the bridge injects.
        client
            .write_all(
                format!(
                    "GET /acp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Protocol: {protocol}\r\nX-Ignore: a\rAuthorization: Bearer evil\r\n\r\n",
                    proxy.port
                )
                .as_bytes(),
            )
            .unwrap();
        let response = read_test_head(&mut client);
        assert!(response.starts_with("HTTP/1.1 400"), "{response}");

        // Long enough that a dial, were there one, would have landed.
        thread::sleep(Duration::from_millis(300));
        match remote.accept() {
            Err(error) => assert_eq!(error.kind(), io::ErrorKind::WouldBlock, "{error}"),
            Ok(_) => panic!("the bridge dialled the remote for a rejected head"),
        }
    }

    #[test]
    fn one_time_ticket_rotates_after_use() {
        let bridge = AcpBridge::start(Arc::new(AtomicU16::new(0)), "secret".to_string()).unwrap();
        bridge.enable_one_time_ticket();
        let first = bridge.current_ticket();

        let mut client = TcpStream::connect(("127.0.0.1", bridge.port)).unwrap();
        client
            .write_all(handshake(bridge.port, &first).as_bytes())
            .unwrap();
        let response = read_test_head(&mut client);
        assert!(response.starts_with("HTTP/1.1 503"), "{response}");

        let second = bridge.current_ticket();
        assert_ne!(first, second, "the ticket did not rotate after a handshake");
        assert_eq!(
            first, bridge.ticket,
            "the public ticket is the initial ticket"
        );

        let mut replay = TcpStream::connect(("127.0.0.1", bridge.port)).unwrap();
        replay
            .write_all(handshake(bridge.port, &first).as_bytes())
            .unwrap();
        let replay_response = read_test_head(&mut replay);
        assert!(
            replay_response.starts_with("HTTP/1.1 403"),
            "a consumed ticket was accepted again: {replay_response}"
        );

        let mut fresh = TcpStream::connect(("127.0.0.1", bridge.port)).unwrap();
        fresh
            .write_all(handshake(bridge.port, &second).as_bytes())
            .unwrap();
        let fresh_response = read_test_head(&mut fresh);
        assert!(
            fresh_response.starts_with("HTTP/1.1 503"),
            "the rotated ticket was rejected: {fresh_response}"
        );
    }

    #[test]
    fn concurrent_handshakes_with_one_ticket_allow_exactly_one_connection() {
        let bridge = AcpBridge::start(Arc::new(AtomicU16::new(0)), "secret".to_string()).unwrap();
        bridge.enable_one_time_ticket();
        let ticket = bridge.current_ticket();
        let port = bridge.port;
        let barrier = Arc::new(std::sync::Barrier::new(8));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let barrier = Arc::clone(&barrier);
                let ticket = ticket.clone();
                thread::spawn(move || {
                    barrier.wait();
                    let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
                    client
                        .write_all(handshake(port, &ticket).as_bytes())
                        .unwrap();
                    read_test_head(&mut client)
                })
            })
            .collect();
        let responses: Vec<String> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        let accepted = responses
            .iter()
            .filter(|response| !response.starts_with("HTTP/1.1 403"))
            .count();
        let rejected = responses
            .iter()
            .filter(|response| response.starts_with("HTTP/1.1 403"))
            .count();
        assert_eq!(accepted, 1, "{responses:?}");
        assert_eq!(rejected, 7, "{responses:?}");
    }

    #[test]
    fn answers_502_when_the_remote_refuses_the_connection() {
        // Bind and drop: the port is closed, so the dial is refused.
        let closed = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = closed.local_addr().unwrap().port();
        drop(closed);

        let proxy = AcpBridge::start_remote_ws(&format!("ws://127.0.0.1:{port}"), None).unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
        client
            .write_all(handshake(proxy.port, &proxy.ticket).as_bytes())
            .unwrap();
        let response = read_test_head(&mut client);
        assert!(response.starts_with("HTTP/1.1 502"), "{response}");
    }

    #[cfg(windows)]
    #[test]
    fn a_watchdog_reap_ends_the_tunnel_without_an_upstream_exit() {
        let (mut child, pipes) = silent_child();
        let slot = Arc::new(Mutex::new(Some(pipes)));
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let request = format!(
            "GET /acp?token=t HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",
            addr.port()
        );
        // A client that handshakes and then says nothing, and does not even
        // read: only the watchdog can end this tunnel, and the child stays alive
        // and quiet throughout.
        let client = thread::spawn(move || {
            let mut client = TcpStream::connect(addr).unwrap();
            client.write_all(request.as_bytes()).unwrap();
            thread::sleep(Duration::from_secs(2));
            // A real client drops the socket as soon as the tunnel closes; a
            // pending recv on Windows only ends when the peer does.
            drop(client);
        });

        let (mut server, _) = listener.accept().unwrap();
        let head = read_test_head(&mut server);
        let started = Instant::now();
        let result = relay_child_stdio(
            server,
            &slot,
            &Arc::new(Mutex::new(Vec::new())),
            None,
            &BridgeAudit::memory("test"),
            &head,
            None,
            Duration::from_millis(50),
            Duration::from_millis(150),
            // A bridge that was never dropped: this case is about the idle reap.
            Arc::new(AtomicBool::new(false)),
        );

        // A reaped idle tunnel is a clean end, not "stdio upstream exited".
        assert!(
            result.is_ok(),
            "a reaped idle tunnel was reported as a failure: {:?}",
            result.err()
        );
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "the reaped tunnel did not end"
        );
        // Recovery happens on the writer thread after the tunnel returns, so
        // poll for the hand-back instead of racing its thread scheduling.
        let hand_back_deadline = Instant::now() + Duration::from_secs(5);
        while slot.lock().unwrap().is_none() && Instant::now() < hand_back_deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(
            slot.lock().unwrap().is_some(),
            "the child's pipes were not handed back"
        );

        client.join().unwrap();
        let _ = child.kill();
        let _ = child.wait();
    }

    /// R1 finding 4, with the premise corrected by measurement: `Drop` used to set a
    /// flag the accept loop alone read, so dropping the bridge closed the listener
    /// and left every established tunnel running. Where the upstream is a child this
    /// app spawned, the kill that follows closes that hole by other means; where it
    /// is not -- the WebSocket transport dials an agent nobody here owns, so no
    /// `supervisor.stop()` or `child.kill()` can reach it -- the tunnel was simply
    /// unbounded. This case pins the flag itself onto the tunnel's existing teardown.
    ///
    /// The timings carry the causal claim, and they are what separates this from
    /// "`the upstream died`": the idle reap cannot fire before `heartbeat_timeout`
    /// (10s) of silence, the child is a live `ping` for the whole test, and nothing
    /// here kills it -- so a tunnel that ends at roughly one watchdog tick
    /// (`heartbeat_timeout / 3`, ~3.3s) can only have been stopped by the bridge.
    #[cfg(windows)]
    #[test]
    fn the_bridge_stop_ends_a_live_tunnel_and_returns_the_pipes() {
        // The windows-latest runner already runs the test process under a restricted
        // token; spawning cmd.exe children from inside that token fails with
        // WSAECONNREFUSED before the handshake is observable.
        if std::env::var("GITHUB_ACTIONS").is_ok() {
            eprintln!("skip: windows-latest runner cannot spawn cmd.exe children under its pre-applied restricted token");
            return;
        }
        let (mut child, pipes) = silent_child();
        let slot = Arc::new(Mutex::new(Some(pipes)));
        let bridge_stop = Arc::new(AtomicBool::new(false));
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let request = format!(
            "GET /acp?token=t HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",
            addr.port()
        );

        // Handshakes, waits for the 101 -- the tunnel is live and holds the pipes --
        // and only then raises the flag a bridge `Drop` would raise. Then it blocks
        // on the socket: the peer going away is the observable end of the tunnel.
        let stop = Arc::clone(&bridge_stop);
        let client = thread::spawn(move || {
            let mut client = TcpStream::connect(addr).unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            client.write_all(request.as_bytes()).unwrap();
            let head = read_test_head(&mut client);
            stop.store(true, Ordering::SeqCst);
            client
                .set_read_timeout(Some(Duration::from_secs(6)))
                .unwrap();
            let mut sink = [0u8; 8];
            let closed = client.read(&mut sink);
            (head, closed.map(|read| read as u8))
        });

        let (mut server, _) = listener.accept().unwrap();
        let head = read_test_head(&mut server);
        let started = Instant::now();
        let result = relay_child_stdio(
            server,
            &slot,
            &Arc::new(Mutex::new(Vec::new())),
            None,
            &BridgeAudit::memory("test"),
            &head,
            None,
            Duration::from_secs(10),
            Duration::from_secs(10),
            Arc::clone(&bridge_stop),
        );
        let elapsed = started.elapsed();

        assert!(
            result.is_ok(),
            "a bridge-stopped tunnel was reported as a failure: {:?}",
            result.err()
        );
        assert!(
            elapsed < Duration::from_secs(6),
            "the tunnel only ended after {elapsed:?}; the idle reap is parked at 10s, \
             so anything later than one watchdog tick is not the bridge stop"
        );
        assert!(
            slot.lock().unwrap().is_some(),
            "the child's pipes were not handed back when the bridge stopped"
        );

        let (head, closed) = client.join().unwrap();
        assert!(head.starts_with("HTTP/1.1 101"), "{head}");
        assert!(
            matches!(closed, Ok(0) | Err(_)),
            "the client socket stayed open after the bridge stopped: {closed:?}"
        );

        // Still alive: the tunnel ended because the bridge said so, not because the
        // upstream went away.
        assert_eq!(child.try_wait().unwrap(), None);
        let _ = child.kill();
        let _ = child.wait();
    }

    #[test]
    fn rewrite_head_drops_webview_origin_and_rewrites_host_and_token() {
        let head = "GET /acp?token=ticket HTTP/1.1\r\nHost: 127.0.0.1:4000\r\nOrigin: http://tauri.localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Protocol: acp, siduo-ticket.abc\r\nSec-WebSocket-Extensions: permessage-deflate\r\n\r\n";
        let rewritten = rewrite_head(head, 7000, "secret-token", Some("siduo-ticket.abc"));
        assert!(rewritten.starts_with("GET /acp?token=secret-token HTTP/1.1\r\n"));
        assert!(rewritten.contains("Host: 127.0.0.1:7000\r\n"));
        assert!(!rewritten.to_ascii_lowercase().contains("origin:"));
        assert!(rewritten.contains("Upgrade: websocket\r\n"));
        assert!(rewritten.contains("Sec-WebSocket-Protocol: acp\r\n"));
        assert!(!rewritten
            .to_ascii_lowercase()
            .contains("sec-websocket-extensions"));
    }

    /// The module body without its test section, so the scans below cannot match the
    /// literals they look for inside their own assertions. Same idiom as the structural
    /// locks in `remote_ssh.rs` and `remote_fs.rs`.
    fn production_source(source: &str) -> String {
        match source.find("#[cfg(test)]") {
            Some(cut) => source[..cut].to_string(),
            None => source.to_string(),
        }
    }

    /// A2b P2, the other half: `relay_remote_tls` is reached the same way and tears down
    /// through the same shared watchdog, but no behavioral case can drive it —
    /// `remote_tls_config` verifies against the OS trust store, so a loopback upstream
    /// would need a trusted certificate this repo will not add (no new dependencies, no
    /// key material on disk). What the fix changed is one condition in `spawn_keepalive`,
    /// and each branch has to reach it, so this pins that both relay branches hand the
    /// flag to the watchdog and that the watchdog still reads it.
    #[test]
    fn both_ws_relay_branches_hand_the_bridge_stop_to_the_watchdog() {
        let source = production_source(concat!(
            include_str!("acp_bridge/ws_protocol.rs"),
            include_str!("acp_bridge/remote_transport.rs"),
            include_str!("acp_bridge.rs")
        ));
        for relay in ["fn relay_remote_plain(", "fn relay_remote_tls("] {
            let start = source
                .find(relay)
                .unwrap_or_else(|| panic!("{relay} is gone"));
            let call = source[start..]
                .find("spawn_keepalive(")
                .unwrap_or_else(|| panic!("{relay} spawns no keepalive"));
            let arguments = &source[start + call..];
            let arguments = &arguments[..arguments.find(");").expect("unterminated call")];
            assert!(
                arguments.contains("bridge_stop"),
                "{relay} no longer hands the bridge stop flag to the watchdog"
            );
        }

        let watchdog = &source[source
            .find("fn spawn_keepalive(")
            .expect("spawn_keepalive is gone")..];
        assert!(
            watchdog.contains("idle >= heartbeat_timeout || bridge_stop.load"),
            "the stop flag is no longer a reason to reap a live tunnel, which is the \
             only mechanism a retired runtime has against a WebSocket upstream"
        );
    }

    /// A2b P2: both cases above drive `relay_child_stdio`, where the stop flag is only
    /// the *second* thing that could end a tunnel -- killing the child closes it too.
    /// The WebSocket transport is the branch `91f359c` exists for: `bootstrap.rs:1119`
    /// stores a bridge and nothing else, so there is no supervisor to `stop()` and no
    /// child to `kill()`, and `bridge_stop` is the only mechanism that reaches a live
    /// WS tunnel. This drives `relay_remote_ws` itself against a loopback upstream that
    /// keeps sending, so the tunnel is provably alive when the flag goes up and the idle
    /// reap has no reason to fire before `heartbeat_timeout` (9s). The timed claim is the
    /// client-facing close: `shutdown(Both)` sends the FIN, so a tunnel that stops at one
    /// watchdog tick (`heartbeat_timeout / 3` = 3s) was stopped by the bridge, and there
    /// is no upstream process here for anyone else to have killed. Measured while writing
    /// this: with the flag removed the same fixture is never reaped at all -- a busy
    /// upstream keeps `activity` fresh, so the bound is "until the peer gives up", exactly
    /// the hole `91f359c` closed. The relay's *return* is also timed while the peer
    /// stays connected: both plain pumps poll on a short read timeout, so the stop is
    /// observed without waiting for a peer hangup.
    #[test]
    fn the_bridge_stop_ends_a_live_ws_tunnel() {
        // An upstream that completes the upgrade and then keeps the tunnel *busy*: a
        // frame every 250 ms, so `activity` stays fresh and only the flag can end this.
        // It stops writing when the watchdog closes the socket, which is the count the
        // test reports as "the tunnel really was relaying".
        let remote = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let remote_port = remote.local_addr().unwrap().port();
        let stop_sending = Arc::new(AtomicBool::new(false));
        let upstream_stop = Arc::clone(&stop_sending);
        let upstream = thread::spawn(move || {
            let (mut conn, _) = remote.accept().unwrap();
            let head = read_test_head(&mut conn);
            assert!(head.starts_with("GET /acp HTTP/1.1"), "{}", redacted(&head));
            conn.write_all(
                format!(
                    "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
                    accept_key("dGhlIHNhbXBsZSBub25jZQ==")
                )
                .as_bytes(),
            )
            .unwrap();
            let began = Instant::now();
            let mut sent = 0usize;
            while !upstream_stop.load(Ordering::SeqCst) && began.elapsed() < Duration::from_secs(30)
            {
                if conn.write_all(&server_frame(b"tick")).is_err() || conn.flush().is_err() {
                    break;
                }
                sent += 1;
                thread::sleep(Duration::from_millis(250));
            }
            sent
        });

        // The WebView half: `relay_remote_ws` owns the accepted end, this test reads
        // the other one, so a relayed frame and the eventual closure are both visible.
        let webview = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = webview.local_addr().unwrap();
        let mut probe = TcpStream::connect(addr).unwrap();
        probe
            .set_read_timeout(Some(Duration::from_secs(8)))
            .unwrap();
        let (client, _) = webview.accept().unwrap();
        let head = format!(
            "GET /acp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",
            addr.port()
        );
        let bridge_stop = Arc::new(AtomicBool::new(false));
        let target = accepted(&format!("ws://127.0.0.1:{remote_port}"));
        let (outcome_tx, outcome_rx) = mpsc::channel();
        let relay_stop = Arc::clone(&bridge_stop);
        let relay = thread::spawn(move || {
            let result = relay_remote_ws(
                client,
                &target,
                Some("resolved-token"),
                None,
                &BridgeAudit::memory("test"),
                &head,
                None,
                Duration::from_secs(9),
                Duration::from_secs(9),
                relay_stop,
            );
            let _ = outcome_tx.send(result);
        });

        // Live, and relaying: the upgrade reached the client and an upstream frame came
        // back through the tunnel.
        let response = read_test_head(&mut probe);
        assert!(response.starts_with("HTTP/1.1 101"), "{response}");
        assert_eq!(read_server_frame(&mut probe), b"tick");

        // The premise of the whole case: had the tunnel already been over, the flag
        // would prove nothing. Nothing here has raised it yet.
        assert!(
            matches!(outcome_rx.try_recv(), Err(mpsc::TryRecvError::Empty)),
            "the WS tunnel ended on its own before the bridge was stopped"
        );
        // Let the upstream deliver at least one more tick before we stop the
        // bridge: the stop is now observed within a poll slice rather than a
        // whole watchdog tick, so frames sent every 250 ms can no longer race in.
        thread::sleep(Duration::from_millis(600));

        bridge_stop.store(true, Ordering::SeqCst);
        let started = Instant::now();
        // Deterministic wait, no polling: the watchdog's `shutdown(Both)` sends the FIN,
        // so the client's own blocking read ends. Bytes already in the kernel buffer may
        // still be read first, so only the end of the stream (or an error) closes this.
        let mut ended = None;
        let mut buffer = [0u8; 64];
        while ended.is_none() && started.elapsed() < Duration::from_secs(20) {
            match probe.read(&mut buffer) {
                Ok(0) => ended = Some("eof"),
                Ok(_) => {}
                Err(_) => ended = Some("error"),
            }
        }
        let elapsed = started.elapsed();

        assert!(
            elapsed < Duration::from_secs(5),
            "the client side of the WS tunnel only closed after {elapsed:?} ({}); \
             one watchdog tick is 3s and the silent-connection reap is 9s, so a close \
             this late was not the bridge stop",
            ended.unwrap_or("still open")
        );

        // The relay's own return: the peer is still connected here, so a prompt
        // return can only come from the plain pumps seeing the stop through the
        // short read poll, not from a hangup waking a blocking recv.
        stop_sending.store(true, Ordering::SeqCst);
        let result = match outcome_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(result) => result,
            Err(_) => panic!("relay_remote_ws never returned after the bridge stopped"),
        };
        drop(probe);
        assert!(
            result.is_ok(),
            "a bridge-stopped WS tunnel was reported as a failure: {:?}",
            result.err()
        );

        let frames = upstream.join().unwrap();
        assert!(
            frames >= 2,
            "the upstream never kept the tunnel busy: {frames}"
        );
        let _ = relay.join();
    }

    fn echo_upstream(tag: &'static [u8]) -> (u16, thread::JoinHandle<String>) {
        let upstream = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = upstream.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            let (mut conn, _) = upstream.accept().unwrap();
            let head = read_test_head(&mut conn);
            conn.write_all(
                b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n",
            )
            .unwrap();
            assert_eq!(read_masked_text_frame(&mut conn), b"ping");
            conn.write_all(&server_frame(tag)).unwrap();
            conn.flush().unwrap();
            head
        });
        (port, handle)
    }

    #[test]
    fn two_bridges_serve_independent_ports_tickets_and_upstreams() {
        let (alpha_port, alpha_server) = echo_upstream(b"alpha");
        let (beta_port, beta_server) = echo_upstream(b"beta");
        let alpha = AcpBridge::start(
            Arc::new(AtomicU16::new(alpha_port)),
            "alpha-secret".to_string(),
        )
        .unwrap();
        let beta = AcpBridge::start(
            Arc::new(AtomicU16::new(beta_port)),
            "beta-secret".to_string(),
        )
        .unwrap();
        assert_ne!(
            alpha.port, beta.port,
            "each runtime gets its own bridge port"
        );
        assert_ne!(
            alpha.ticket, beta.ticket,
            "each runtime gets its own ticket"
        );

        for (bridge, tag) in [(&alpha, b"alpha".as_slice()), (&beta, b"beta".as_slice())] {
            let mut client = TcpStream::connect(("127.0.0.1", bridge.port)).unwrap();
            client
                .write_all(handshake(bridge.port, &bridge.ticket).as_bytes())
                .unwrap();
            let response = read_test_head(&mut client);
            assert!(response.starts_with("HTTP/1.1 101"), "{response}");
            client.write_all(&client_frame(0x1, true, b"ping")).unwrap();
            assert_eq!(
                read_server_frame(&mut client),
                tag,
                "wrong upstream relayed"
            );
        }
        let alpha_head = alpha_server.join().unwrap();
        let beta_head = beta_server.join().unwrap();
        assert!(alpha_head.contains("alpha-secret"), "{alpha_head}");
        assert!(!alpha_head.contains("beta-secret"), "{alpha_head}");
        assert!(beta_head.contains("beta-secret"), "{beta_head}");
        assert!(!beta_head.contains("alpha-secret"), "{beta_head}");
    }

    #[test]
    fn transformed_client_pump_rewrites_or_answers_with_jsonrpc_error() {
        use crate::acp_bridge::ws_frames::WriteQueue;
        use crate::acp_bridge::ws_protocol::pump_client_frames_with_transform;

        let request = r#"{"jsonrpc":"2.0","id":7,"method":"session/new","params":{}}"#;
        let mut bytes = client_frame(0x1, true, request.as_bytes());
        // Append an empty close frame so the pump ends like a normal client.
        bytes.extend_from_slice(&client_frame(0x8, true, &[]));
        let mut frames = ClientFrames::new(std::io::Cursor::new(bytes));
        let writer = Mutex::new(Vec::<u8>::new());
        let (sender, receiver) = mpsc::channel::<Vec<u8>>();
        let queue = WriteQueue {
            sender,
            queued: Arc::new(AtomicUsize::new(0)),
        };
        let activity = Mutex::new(Instant::now());
        let stop = AtomicBool::new(false);

        let result = pump_client_frames_with_transform(
            &mut frames,
            &writer,
            &queue,
            &activity,
            &stop,
            &|line| {
                if line.contains("session/new") {
                    Err("缺少 MCP 凭据：Files header.X-Key".to_string())
                } else {
                    Ok(line.to_string())
                }
            },
        );
        assert!(result.is_ok());
        assert!(
            receiver.try_recv().is_err(),
            "a rejected line must not reach the upstream queue"
        );
        let written = writer.lock().unwrap().clone();
        assert_eq!(written[0], 0x81, "server text frame");
        let payload = String::from_utf8_lossy(&written[1..]);
        assert!(payload.contains("\"id\":7"), "{payload}");
        assert!(payload.contains("-32602"), "{payload}");
        assert!(
            payload.contains("缺少 MCP 凭据：Files header.X-Key"),
            "{payload}"
        );

        // A transform that succeeds forwards the rewritten line.
        let request = r#"{"jsonrpc":"2.0","id":8,"method":"session/new","params":{}}"#;
        let mut bytes = client_frame(0x1, true, request.as_bytes());
        bytes.extend_from_slice(&client_frame(0x8, true, &[]));
        let mut frames = ClientFrames::new(std::io::Cursor::new(bytes));
        let writer = Mutex::new(Vec::<u8>::new());
        let (sender, receiver) = mpsc::channel::<Vec<u8>>();
        let queue = WriteQueue {
            sender,
            queued: Arc::new(AtomicUsize::new(0)),
        };
        let result = pump_client_frames_with_transform(
            &mut frames,
            &writer,
            &queue,
            &activity,
            &stop,
            &|line| Ok(line.replace("session/new", "session/load")),
        );
        assert!(result.is_ok());
        let forwarded = receiver.try_recv().expect("rewritten line queued");
        assert!(String::from_utf8_lossy(&forwarded).contains("session/load"));
    }

    #[test]
    fn sidecar_credentials_transform_rejects_missing_secret_without_forwarding() {
        let root = std::env::temp_dir().join(format!(
            "siduo-bridge-creds-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let entry = crate::mcp_registry::McpRegistryEntry {
            server_id: "files".to_string(),
            host_id: "test-host".to_string(),
            name: "Files".to_string(),
            transport: "stdio".to_string(),
            command: "npx".to_string(),
            args: vec!["-y".to_string(), "srv".to_string()],
            cwd: String::new(),
            url: String::new(),
            env_names: vec!["API_KEY".to_string()],
            header_names: Vec::new(),
            workspace_overrides: Vec::new(),
            status: "ok".to_string(),
            oauth: false,
            source: "manual".to_string(),
        };
        crate::mcp_registry::upsert_entry(&root, entry).unwrap();
        crate::mcp_registry::grant_set(&root, "test-host", "bundled", None, "files", None).unwrap();

        let upstream = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let upstream_port = upstream.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (mut conn, _) = upstream.accept().unwrap();
            let _ = read_test_head(&mut conn);
            conn.write_all(
                b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n",
            )
            .unwrap();
            conn.set_read_timeout(Some(Duration::from_millis(500)))
                .unwrap();
            let mut buffer = [0u8; 256];
            let read = conn.read(&mut buffer);
            assert!(
                matches!(read, Ok(0) | Err(_)),
                "the rejected request must not reach the upstream"
            );
        });
        let credentials = BridgeCredentialContext {
            root: root.clone(),
            backend_id: "bundled".to_string(),
            host_id: "test-host".to_string(),
            workspace_id: None,
            incarnation: 1,
        };
        let proxy = AcpBridge::start_with_credentials(
            Arc::new(AtomicU16::new(upstream_port)),
            "sidecar-secret".to_string(),
            credentials,
        )
        .unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
        client
            .write_all(handshake(proxy.port, &proxy.ticket).as_bytes())
            .unwrap();
        let response = read_test_head(&mut client);
        assert!(response.starts_with("HTTP/1.1 101"), "{response}");
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let request = json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "session/new",
            "params": {
                "mcpServers": [{
                    "name": "Files",
                    "command": "npx",
                    "args": ["-y", "srv"],
                    "env": [{"name": "API_KEY", "value": "${secret:API_KEY}"}]
                }]
            }
        })
        .to_string();
        client
            .write_all(&client_frame(0x1, true, request.as_bytes()))
            .unwrap();
        let reply = read_server_frame(&mut client);
        let parsed: serde_json::Value = serde_json::from_slice(&reply).unwrap();
        assert_eq!(parsed["id"], 7);
        assert_eq!(parsed["error"]["code"], -32602);
        assert!(parsed["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("Files"));
        server.join().unwrap();
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn t038_bridge_injects_siduo_mcp_entry_only_when_granted() {
        let root = std::env::temp_dir().join(format!(
            "siduo-bridge-siduo-mcp-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let entry = crate::siduo_mcp::builtin_siduo_entry();
        crate::mcp_registry::upsert_entry(&root, entry).unwrap();
        let context = BridgeCredentialContext {
            root: root.clone(),
            backend_id: "bundled".to_string(),
            host_id: "local".to_string(),
            workspace_id: None,
            incarnation: 7,
        };
        let request = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "session/new",
            "params": { "mcpServers": [] }
        })
        .to_string();
        // Without a grant the line passes through unchanged.
        let unchanged = apply_bridge_credentials(&request, &context).unwrap();
        assert_eq!(unchanged, request);
        assert!(!unchanged.contains(crate::siduo_mcp::SIDUO_SERVER_ID));

        crate::mcp_registry::grant_set(
            &root,
            "local",
            "bundled",
            None,
            crate::siduo_mcp::SIDUO_SERVER_ID,
            None,
        )
        .unwrap();
        let threaded = json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "session/new",
            "params": {
                "mcpServers": [],
                "_meta": { "siduo": { "threadId": "t-meta-1" } }
            }
        })
        .to_string();
        // Feature flag off: a grant alone must not inject Siduo MCP.
        let feature_off = apply_bridge_credentials(&threaded, &context).unwrap();
        let off_parsed: serde_json::Value = serde_json::from_str(&feature_off).unwrap();
        assert!(off_parsed["params"]["mcpServers"]
            .as_array()
            .unwrap()
            .is_empty());
        crate::features::set_flags(
            &root,
            std::collections::BTreeMap::from([(crate::features::SIDUO_MCP.to_string(), true)]),
        )
        .unwrap();
        let injected = apply_bridge_credentials(&threaded, &context).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&injected).unwrap();
        let servers = parsed["params"]["mcpServers"].as_array().unwrap();
        let siduo = servers
            .iter()
            .find(|server| server["name"] == crate::siduo_mcp::SIDUO_SERVER_ID)
            .expect("granted backend receives the Siduo MCP entry");
        let url = siduo["url"].as_str().unwrap();
        let port: u16 = url
            .trim_start_matches("http://127.0.0.1:")
            .split('/')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let token = siduo["headers"][0]["value"].as_str().unwrap();
        let scope = crate::siduo_mcp::global_server()
            .unwrap()
            .token_scope(token)
            .expect("injected token is issued by the global server");
        assert_eq!(scope.thread_id(), Some("t-meta-1"));
        assert_eq!(scope.backend_id(), "bundled");
        assert_eq!(scope.incarnation(), 7);

        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let body = r#"{"jsonrpc":"2.0","id":9,"method":"tools/list"}"#;
        let http = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Siduo-Ticket: {token}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(http.as_bytes()).unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).unwrap();
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
        assert!(reply.contains("delegate_task"));
        std::fs::remove_dir_all(root).ok();
    }

    fn read_ws_server_json(stream: &mut TcpStream) -> serde_json::Value {
        let mut header = [0u8; 2];
        stream.read_exact(&mut header).unwrap();
        let opcode = header[0] & 0x0f;
        let mut length = (header[1] & 0x7f) as u64;
        if length == 126 {
            let mut ext = [0u8; 2];
            stream.read_exact(&mut ext).unwrap();
            length = u16::from_be_bytes(ext) as u64;
        } else if length == 127 {
            let mut ext = [0u8; 8];
            stream.read_exact(&mut ext).unwrap();
            length = u64::from_be_bytes(ext);
        }
        let mut payload = vec![0u8; length as usize];
        stream.read_exact(&mut payload).unwrap();
        if opcode == 0x1 {
            serde_json::from_slice(&payload).unwrap_or(serde_json::Value::Null)
        } else {
            serde_json::Value::Null
        }
    }

    #[test]
    #[ignore = "manual NFR-007 latency sampling; requires real goose provider config"]
    fn bench_current_bridge_with_real_goose() {
        let mut child = std::process::Command::new("goose")
            .arg("acp")
            .env("GOOSE_DISABLE_TELEMETRY", "1")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn goose acp");
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let bridge = AcpBridge::start_child_stdio(ChildStdioPipes {
            stdin: crate::platform::file_from_handle(stdin),
            stdout: BufReader::new(crate::platform::file_from_handle(stdout)),
        })
        .unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", bridge.port)).unwrap();
        client
            .write_all(handshake(bridge.port, &bridge.ticket).as_bytes())
            .unwrap();
        let response = read_test_head(&mut client);
        assert!(response.starts_with("HTTP/1.1 101"), "{response}");
        client
            .set_read_timeout(Some(Duration::from_secs(60)))
            .unwrap();
        let samples = std::env::var("SIDUO_BRIDGE_BENCH_SAMPLES")
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(20);
        let mut next_id = 1i64;
        let mut rpc = |client: &mut TcpStream, method: &str, params: serde_json::Value| {
            let id = next_id;
            next_id += 1;
            let request = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
            client
                .write_all(&client_frame(0x1, true, request.to_string().as_bytes()))
                .unwrap();
            loop {
                let message = read_ws_server_json(client);
                if message.get("id").and_then(|value| value.as_i64()) == Some(id) {
                    return message;
                }
            }
        };
        let init = rpc(
            &mut client,
            "initialize",
            json!({
                "protocolVersion": 1,
                "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false },
                "clientInfo": { "name": "Siduo-Bridge-Bench", "version": "0.3.1" }
            }),
        );
        assert!(init.get("result").is_some(), "{init}");
        let created = rpc(
            &mut client,
            "session/new",
            json!({ "cwd": "C:\\", "mcpServers": [] }),
        );
        let session_id = created["result"]["sessionId"].as_str().unwrap().to_string();
        let mut first_chunks = Vec::new();
        let mut totals = Vec::new();
        for _ in 0..samples {
            let id = next_id;
            next_id += 1;
            let started = Instant::now();
            let request = json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "session/prompt",
                "params": { "sessionId": session_id, "prompt": [{ "type": "text", "text": "Reply with exactly: ok" }] }
            });
            client
                .write_all(&client_frame(0x1, true, request.to_string().as_bytes()))
                .unwrap();
            let mut first = None;
            loop {
                let message = read_ws_server_json(&mut client);
                if message.get("id").and_then(|value| value.as_i64()) == Some(id) {
                    let ended = started.elapsed().as_secs_f64() * 1000.0;
                    totals.push(ended);
                    first_chunks.push(first.unwrap_or(ended));
                    assert!(message.get("result").is_some(), "{message}");
                    break;
                }
                if message
                    .pointer("/params/update/sessionUpdate")
                    .and_then(|v| v.as_str())
                    == Some("agent_message_chunk")
                    && first.is_none()
                {
                    first = Some(started.elapsed().as_secs_f64() * 1000.0);
                }
            }
        }
        drop(bridge);
        let _ = child.kill();
        let _ = child.wait();
        let percentile = |values: &mut Vec<f64>, p: f64| -> f64 {
            values.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let index = ((p * values.len() as f64).ceil() as usize).saturating_sub(1);
            values[index.min(values.len() - 1)]
        };
        let first_p50 = percentile(&mut first_chunks, 0.5);
        let first_p95 = percentile(&mut first_chunks, 0.95);
        let total_p50 = percentile(&mut totals, 0.5);
        let total_p95 = percentile(&mut totals, 0.95);
        println!(
            "BRIDGE_BENCH {}",
            json!({
                "samples": samples,
                "firstChunkP50": first_p50,
                "firstChunkP95": first_p95,
                "totalP50": total_p50,
                "totalP95": total_p95
            })
        );
    }

    #[test]
    #[ignore = "manual paired NFR-007 latency sampling; requires real goose provider config"]
    fn bench_current_bridge_paired_with_direct_goose() {
        use std::io::BufRead as _;
        fn spawn_goose() -> std::process::Child {
            std::process::Command::new("goose")
                .arg("acp")
                .env("GOOSE_DISABLE_TELEMETRY", "1")
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .spawn()
                .expect("spawn goose acp")
        }
        let mut direct_child = spawn_goose();
        let direct_stdin = direct_child.stdin.take().unwrap();
        let direct_stdout = BufReader::new(crate::platform::file_from_handle(
            direct_child.stdout.take().unwrap(),
        ));
        let mut bridge_child = spawn_goose();
        let bridge_stdin = bridge_child.stdin.take().unwrap();
        let bridge_stdout = BufReader::new(crate::platform::file_from_handle(
            bridge_child.stdout.take().unwrap(),
        ));
        let bridge = AcpBridge::start_child_stdio(ChildStdioPipes {
            stdin: crate::platform::file_from_handle(bridge_stdin),
            stdout: bridge_stdout,
        })
        .unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", bridge.port)).unwrap();
        client
            .write_all(handshake(bridge.port, &bridge.ticket).as_bytes())
            .unwrap();
        let response = read_test_head(&mut client);
        assert!(response.starts_with("HTTP/1.1 101"), "{response}");
        client
            .set_read_timeout(Some(Duration::from_secs(60)))
            .unwrap();

        let mut direct_writer = direct_stdin;
        let mut direct_reader = direct_stdout;
        let mut direct_id = 1i64;
        let init_params = json!({
            "protocolVersion": 1,
            "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false },
            "clientInfo": { "name": "Siduo-Paired-Bench", "version": "0.3.1" }
        });
        let mut direct_rpc = |method: &str,
                              params: serde_json::Value|
         -> (serde_json::Value, Option<Duration>, Option<Duration>) {
            let id = direct_id;
            direct_id += 1;
            let started = Instant::now();
            let request = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
            direct_writer
                .write_all(format!("{request}\n").as_bytes())
                .unwrap();
            direct_writer.flush().unwrap();
            let mut first = None;
            loop {
                let mut line = String::new();
                direct_reader.read_line(&mut line).unwrap();
                let Ok(message) = serde_json::from_str::<serde_json::Value>(line.trim()) else {
                    continue;
                };
                if message.get("id").and_then(|v| v.as_i64()) == Some(id) {
                    let ended = started.elapsed();
                    return (message, Some(ended), first);
                }
                if message
                    .pointer("/params/update/sessionUpdate")
                    .and_then(|v| v.as_str())
                    == Some("agent_message_chunk")
                    && first.is_none()
                {
                    first = Some(started.elapsed());
                }
            }
        };
        let mut bridge_id = 1i64;
        let mut bridge_rpc = |client: &mut TcpStream,
                              method: &str,
                              params: serde_json::Value|
         -> (serde_json::Value, Option<Duration>, Option<Duration>) {
            let id = bridge_id;
            bridge_id += 1;
            let started = Instant::now();
            let request = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
            client
                .write_all(&client_frame(0x1, true, request.to_string().as_bytes()))
                .unwrap();
            let mut first = None;
            loop {
                let message = read_ws_server_json(client);
                if message.get("id").and_then(|v| v.as_i64()) == Some(id) {
                    let ended = started.elapsed();
                    return (message, Some(ended), first);
                }
                if message
                    .pointer("/params/update/sessionUpdate")
                    .and_then(|v| v.as_str())
                    == Some("agent_message_chunk")
                    && first.is_none()
                {
                    first = Some(started.elapsed());
                }
            }
        };

        let (init, _, _) = direct_rpc("initialize", init_params.clone());
        assert!(init.get("result").is_some(), "{init}");
        let (init, _, _) = bridge_rpc(&mut client, "initialize", init_params);
        assert!(init.get("result").is_some(), "{init}");
        let (created, _, _) = direct_rpc("session/new", json!({ "cwd": "C:\\", "mcpServers": [] }));
        let direct_session = created["result"]["sessionId"].as_str().unwrap().to_string();
        let (created, _, _) = bridge_rpc(
            &mut client,
            "session/new",
            json!({ "cwd": "C:\\", "mcpServers": [] }),
        );
        let bridge_session = created["result"]["sessionId"].as_str().unwrap().to_string();

        let pairs = std::env::var("SIDUO_PAIRED_BENCH_PAIRS")
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(12);
        let mut direct_first = Vec::new();
        let mut direct_total = Vec::new();
        let mut bridge_first = Vec::new();
        let mut bridge_total = Vec::new();
        for index in 0..pairs {
            let prompt_params = |session: &str| {
                json!({
                    "sessionId": session,
                    "prompt": [{ "type": "text", "text": "Reply with exactly: ok" }]
                })
            };
            let mut run_direct = || {
                let (message, ended, first) =
                    direct_rpc("session/prompt", prompt_params(&direct_session));
                assert!(message.get("result").is_some(), "{message}");
                let ended = ended.unwrap().as_secs_f64() * 1000.0;
                let first = first.map(|d| d.as_secs_f64() * 1000.0).unwrap_or(ended);
                (first, ended)
            };
            let mut run_bridge = |client: &mut TcpStream| {
                let (message, ended, first) =
                    bridge_rpc(client, "session/prompt", prompt_params(&bridge_session));
                assert!(message.get("result").is_some(), "{message}");
                let ended = ended.unwrap().as_secs_f64() * 1000.0;
                let first = first.map(|d| d.as_secs_f64() * 1000.0).unwrap_or(ended);
                (first, ended)
            };
            let (direct_values, bridge_values) = if index % 2 == 0 {
                (run_direct(), run_bridge(&mut client))
            } else {
                let bridge_values = run_bridge(&mut client);
                (run_direct(), bridge_values)
            };
            direct_first.push(direct_values.0);
            direct_total.push(direct_values.1);
            bridge_first.push(bridge_values.0);
            bridge_total.push(bridge_values.1);
        }
        drop(bridge);
        let _ = direct_child.kill();
        let _ = bridge_child.kill();
        let _ = direct_child.wait();
        let _ = bridge_child.wait();
        let percentile = |values: &mut Vec<f64>, p: f64| -> f64 {
            values.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let index = ((p * values.len() as f64).ceil() as usize).saturating_sub(1);
            values[index.min(values.len() - 1)]
        };
        let df = percentile(&mut direct_first, 0.5);
        let dt = percentile(&mut direct_total, 0.5);
        let bf = percentile(&mut bridge_first, 0.5);
        let bt = percentile(&mut bridge_total, 0.5);
        println!(
            "PAIRED_BENCH {}",
            json!({
                "pairs": pairs,
                "directFirstP50": df,
                "bridgeFirstP50": bf,
                "firstRatio": bf / df,
                "directTotalP50": dt,
                "bridgeTotalP50": bt,
                "totalRatio": bt / dt
            })
        );
    }

    #[test]
    fn granted_session_new_mcp_entry_roundtrips_through_bridge_to_upstream() {
        let root = std::env::temp_dir().join(format!(
            "siduo-bridge-mcp-forward-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let entry = crate::mcp_registry::McpRegistryEntry {
            server_id: "files".to_string(),
            host_id: "local".to_string(),
            name: "Files".to_string(),
            transport: "stdio".to_string(),
            command: "npx".to_string(),
            args: vec!["-y".to_string(), "srv".to_string()],
            cwd: String::new(),
            url: String::new(),
            env_names: Vec::new(),
            header_names: Vec::new(),
            workspace_overrides: Vec::new(),
            status: "ok".to_string(),
            oauth: false,
            source: "manual".to_string(),
        };
        crate::mcp_registry::upsert_entry(&root, entry).unwrap();
        crate::mcp_registry::grant_set(&root, "local", "bundled", None, "files", None).unwrap();

        let upstream = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let upstream_port = upstream.local_addr().unwrap().port();
        let (seen_tx, seen_rx) = mpsc::channel();
        let server = thread::spawn(move || {
            let (mut conn, _) = upstream.accept().unwrap();
            let _ = read_test_head(&mut conn);
            conn.write_all(
                b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n",
            )
            .unwrap();
            conn.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let mut frames = ClientFrames::new(conn);
            let frame = frames.next_frame().unwrap();
            let seen = match frame {
                ClientFrame::Text(payload) => serde_json::from_slice::<serde_json::Value>(&payload)
                    .unwrap_or(serde_json::Value::Null),
                _ => serde_json::Value::Null,
            };
            let _ = seen_tx.send(seen);
        });
        let credentials = BridgeCredentialContext {
            root: root.clone(),
            backend_id: "bundled".to_string(),
            host_id: "local".to_string(),
            workspace_id: None,
            incarnation: 5,
        };
        let proxy = AcpBridge::start_with_credentials(
            Arc::new(AtomicU16::new(upstream_port)),
            "sidecar-secret".to_string(),
            credentials,
        )
        .unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
        client
            .write_all(handshake(proxy.port, &proxy.ticket).as_bytes())
            .unwrap();
        let response = read_test_head(&mut client);
        assert!(response.starts_with("HTTP/1.1 101"), "{response}");
        let request = json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "session/new",
            "params": {
                "cwd": "C:\\work",
                "mcpServers": [{
                    "name": "Files",
                    "command": "npx",
                    "args": ["-y", "srv"],
                    "env": []
                }]
            }
        })
        .to_string();
        client
            .write_all(&client_frame(0x1, true, request.as_bytes()))
            .unwrap();
        let seen = seen_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let servers = seen["params"]["mcpServers"].as_array().unwrap();
        assert_eq!(servers[0]["name"], "Files");
        assert_eq!(servers[0]["command"], "npx");
        assert!(servers.iter().all(|server| server["name"] != "Siduo"));
        drop(proxy);
        server.join().unwrap();
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn credential_less_bridge_still_records_method_audit() {
        let upstream = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let upstream_port = upstream.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (mut conn, _) = upstream.accept().unwrap();
            let _ = read_test_head(&mut conn);
            conn.write_all(
                b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n",
            )
            .unwrap();
            let mut buffer = [0u8; 4096];
            let _ = conn.read(&mut buffer);
            thread::sleep(Duration::from_millis(500));
        });

        let proxy = AcpBridge::start(
            Arc::new(AtomicU16::new(upstream_port)),
            "sidecar-secret".to_string(),
        )
        .unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
        client
            .write_all(handshake(proxy.port, &proxy.ticket).as_bytes())
            .unwrap();
        let response = read_test_head(&mut client);
        assert!(response.starts_with("HTTP/1.1 101"), "{response}");
        let line = r#"{"jsonrpc":"2.0","id":1,"method":"audit/no-credentials","params":{"secret":"never-store"}}"#;
        client
            .write_all(&client_frame(0x1, true, line.as_bytes()))
            .unwrap();

        let recorded = (0..100).any(|_| {
            let found = crate::audit::stats().iter().any(|row| {
                row.backend_id == "bundled"
                    && row
                        .methods
                        .iter()
                        .any(|method| method.method == "audit/no-credentials" && method.count > 0)
            });
            if !found {
                thread::sleep(Duration::from_millis(20));
            }
            found
        });
        assert!(recorded, "credential-less tunnel did not record the method");
        let serialized = serde_json::to_string(&crate::audit::stats()).unwrap();
        assert!(!serialized.contains("never-store"));
        assert!(!serialized.contains("params"));
        drop(client);
        server.join().ok();
    }

    #[test]
    fn audited_transform_persists_method_stats_without_params() {
        use std::fs;

        let root = std::env::temp_dir().join(format!(
            "siduo-bridge-audit-{}-{}",
            std::process::id(),
            bridge_now_secs()
        ));
        fs::create_dir_all(&root).unwrap();
        let backend = format!("bridge-audit-{}", bridge_now_secs());
        let audit = BridgeAudit {
            backend_id: backend.clone(),
            root: Some(root.clone()),
        };
        let transform = audited_transform(None, &audit);
        let line =
            r#"{"jsonrpc":"2.0","id":2,"method":"session/prompt","params":{"apiKey":"sk-hidden"}}"#;
        assert_eq!(transform(line).unwrap(), line);
        let persisted = crate::audit::load_persisted(&root).unwrap();
        let row = persisted
            .iter()
            .find(|row| row.backend_id == backend)
            .expect("persisted audit row");
        assert_eq!(row.total, 1);
        assert_eq!(row.methods[0].method, "session/prompt");
        let raw = fs::read_to_string(root.join(crate::audit::AUDIT_FILE)).unwrap();
        assert!(!raw.contains("sk-hidden"));
        assert!(!raw.contains("params"));
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn bridge_display_redaction_masks_tokens_and_leaves_plain_frames_alone() {
        let plain = br#"{"jsonrpc":"2.0","method":"session/update","params":{"text":"hello"}}"#;
        assert!(ws_protocol::transform_server_payload(plain).is_none());

        let token = "ghp_1234567890abcdefghijklmnopqrstuvwxyz";
        let line = format!(
            r#"{{"jsonrpc":"2.0","method":"session/update","params":{{"text":"{token}"}}}}"#
        );
        let redacted = ws_protocol::transform_server_payload(line.as_bytes()).expect("changed");
        let redacted_text = String::from_utf8(redacted).unwrap();
        assert!(!redacted_text.contains(token));
        let parsed: serde_json::Value = serde_json::from_str(&redacted_text).unwrap();
        assert_eq!(parsed["method"], "session/update");
        assert!(ws_protocol::transform_server_payload(&[0xff, 0xfe]).is_none());
    }

    #[test]
    fn frame_redactor_handles_split_frames_and_preserves_control_frames() {
        let token = "ghp_1234567890abcdefghijklmnopqrstuvwxyz";
        let text = format!(r#"{{"method":"session/update","text":"{token}"}}"#);
        let mut text_frame = vec![0x81, text.len() as u8];
        text_frame.extend_from_slice(text.as_bytes());
        let ping = vec![0x89, 0x02, b'h', b'i'];
        let mut input = text_frame.clone();
        input.extend_from_slice(&ping);

        let mut redactor = ws_protocol::ServerFrameRedactor::new();
        assert!(redactor.feed(&input[..3]).unwrap().is_empty());
        let frames = redactor.feed(&input[3..]).unwrap();
        assert_eq!(frames.len(), 2);
        let redacted_text = String::from_utf8_lossy(&frames[0]).to_string();
        assert!(!redacted_text.contains(token));
        assert_eq!(frames[1], ping);
    }
    /// Real-model end-to-end check for the 0008 externalisation: when the
    /// WebView drops while the model's shell call waits for permission, the
    /// bridge keeps the sidecar tunnel alive; a reconnecting client that does
    /// initialize + session/load gets the pending permission resent, can
    /// approve it, and the prompt finishes with the tool output.
    ///
    /// Ignored by default. Requires SIDUO_E2E_REAL_MODEL=1, the bundled
    /// sidecar with a configured goose-home (SIDUO_E2E_GOOSE_HOME, or
    /// %LOCALAPPDATA%\\Siduo\\goose-home), GOOSE_PROVIDER/GOOSE_MODEL and the
    /// provider's API key in the environment. Never printed.
    #[test]
    #[ignore = "real-model e2e; requires SIDUO_E2E_REAL_MODEL=1 and provider credentials"]
    fn real_model_pending_permission_survives_bridge_reconnect() {
        use std::process::{Command, Stdio};

        if std::env::var("SIDUO_E2E_REAL_MODEL").ok().as_deref() != Some("1") {
            return;
        }
        let provider =
            std::env::var("GOOSE_PROVIDER").unwrap_or_else(|_| "siduo-deepseek".to_string());
        let model = std::env::var("GOOSE_MODEL").unwrap_or_else(|_| "deepseek-flash".to_string());
        let home = std::env::var("SIDUO_E2E_GOOSE_HOME").unwrap_or_else(|_| {
            let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
            format!("{local}\\Siduo\\goose-home")
        });
        let sidecar = std::env::var("SIDUO_E2E_SIDECAR").unwrap_or_else(|_| {
            let manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
            manifest
                .join("binaries")
                .join("siduo-engine-x86_64-pc-windows-msvc.exe")
                .to_string_lossy()
                .to_string()
        });
        assert!(
            std::path::Path::new(&sidecar).exists(),
            "bundled sidecar not found at {sidecar}"
        );

        let probe = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let sidecar_port = probe.local_addr().unwrap().port();
        drop(probe);
        let secret = "siduo-real-model-e2e-secret".to_string();
        let sidecar_stderr = std::env::var("SIDUO_E2E_SIDECAR_LOG")
            .ok()
            .and_then(|path| std::fs::File::create(path).ok())
            .map(Stdio::from)
            .unwrap_or_else(Stdio::null);
        let mut child = Command::new(&sidecar)
            .args([
                "serve",
                "--host",
                "127.0.0.1",
                "--port",
                &sidecar_port.to_string(),
                "--enable-scheduler",
            ])
            .current_dir(&home)
            .env("APPDATA", &home)
            .env("GOOSE_DISABLE_TELEMETRY", "1")
            .env("GOOSE_SERVER__SECRET_KEY", &secret)
            .env("GOOSE_PROVIDER", &provider)
            .env("GOOSE_MODEL", &model)
            .env("GOOSE_MODE", "approve")
            .env("GOOSE_SHELL", "powershell")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(sidecar_stderr)
            .spawn()
            .expect("spawn bundled sidecar");
        let wait_until = Instant::now() + Duration::from_secs(45);
        let mut up = false;
        while Instant::now() < wait_until {
            if TcpStream::connect(("127.0.0.1", sidecar_port)).is_ok() {
                up = true;
                break;
            }
            thread::sleep(Duration::from_millis(200));
        }
        assert!(up, "sidecar did not start listening on port {sidecar_port}");
        let proxy =
            AcpBridge::start(Arc::new(AtomicU16::new(sidecar_port)), secret.clone()).unwrap();
        let workspace = std::env::temp_dir().join(format!(
            "siduo-real-e2e-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&workspace).unwrap();

        fn connect(port: u16, ticket: &str, timeout: Duration) -> TcpStream {
            let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
            client.set_read_timeout(Some(timeout)).unwrap();
            client
                .write_all(handshake(port, ticket).as_bytes())
                .unwrap();
            let response = read_test_head(&mut client);
            assert!(response.starts_with("HTTP/1.1 101"), "{response}");
            client
        }
        fn send(client: &mut TcpStream, value: &serde_json::Value) {
            client
                .write_all(&client_frame(0x1, true, value.to_string().as_bytes()))
                .unwrap();
            client.flush().unwrap();
        }
        fn wait_for_id(client: &mut TcpStream, id: i64) -> serde_json::Value {
            let deadline = Instant::now() + Duration::from_secs(120);
            loop {
                assert!(
                    Instant::now() < deadline,
                    "timed out waiting for response id {id}"
                );
                let message = read_ws_server_json(client);
                if message.get("id").and_then(|v| v.as_i64()) == Some(id)
                    && (message.get("result").is_some() || message.get("error").is_some())
                {
                    return message;
                }
            }
        }

        let init_params = json!({
            "protocolVersion": 1,
            "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false },
            "clientInfo": { "name": "Siduo-Real-E2E", "version": "0.5.0" }
        });
        let mut client = connect(proxy.port, &proxy.ticket, Duration::from_secs(120));
        send(
            &mut client,
            &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": init_params }),
        );
        let init = wait_for_id(&mut client, 1);
        assert!(init.get("result").is_some(), "initialize failed: {init}");
        send(
            &mut client,
            &json!({ "jsonrpc": "2.0", "id": 2, "method": "session/new", "params": { "cwd": workspace, "mcpServers": [] } }),
        );
        let created = wait_for_id(&mut client, 2);
        let session_id = created["result"]["sessionId"]
            .as_str()
            .unwrap_or_else(|| panic!("session/new failed: {created}"))
            .to_string();
        let prompt = "请调用 shell 工具运行命令：node -e \"console.log('REAL_E2E_OK')\"；需要审批时等待审批，不要把它改写成别的命令。命令完成后只回答命令输出。";
        send(
            &mut client,
            &json!({
                "jsonrpc": "2.0", "id": 3, "method": "session/prompt",
                "params": { "sessionId": session_id, "prompt": [{ "type": "text", "text": prompt }] }
            }),
        );

        // First connection: wait for the model's shell call to trigger a
        // server-initiated permission request, then leave without answering.
        let permission = loop {
            let message = read_ws_server_json(&mut client);
            if message.get("method").and_then(|v| v.as_str()) == Some("session/request_permission")
            {
                break message;
            }
        };
        let options = permission["params"]["options"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let chosen = options
            .iter()
            .find(|option| option["kind"] == "allow_once")
            .or_else(|| options.first())
            .map(|option| option["optionId"].clone())
            .expect("permission request must carry an option");
        drop(client);

        // Give the bridge time to observe the disconnect while the permission
        // is still pending; the tunnel must linger instead of cancelling it.
        thread::sleep(Duration::from_secs(2));

        // Reconnect like the UI does: initialize + session/load on a fresh socket.
        let mut client = connect(proxy.port, &proxy.ticket, Duration::from_secs(120));
        send(
            &mut client,
            &json!({ "jsonrpc": "2.0", "id": 10, "method": "initialize", "params": init_params }),
        );
        let init = wait_for_id(&mut client, 10);
        assert!(init.get("result").is_some(), "re-initialize failed: {init}");
        send(
            &mut client,
            &json!({
                "jsonrpc": "2.0", "id": 11, "method": "session/load",
                "params": { "sessionId": session_id, "cwd": workspace, "mcpServers": [] }
            }),
        );

        // session/load may not answer until the resent permission is handled,
        // so treat both as concurrent messages on the new socket.
        let mut answered = false;
        let mut loaded = None;
        let mut output = String::new();
        let mut after_answer = String::new();
        let deadline = Instant::now() + Duration::from_secs(150);
        while !(answered && after_answer.contains("REAL_E2E_OK")) && Instant::now() < deadline {
            let message = read_ws_server_json(&mut client);
            if message.is_null() {
                continue;
            }
            eprintln!(
                "E2E-RX method={:?} id={:?}",
                message.get("method"),
                message.get("id")
            );
            if message.get("method").and_then(|v| v.as_str()) == Some("session/request_permission")
            {
                let resent_id = message["id"].clone();
                send(
                    &mut client,
                    &json!({ "jsonrpc": "2.0", "id": resent_id, "result": { "outcome": { "outcome": "selected", "optionId": chosen } } }),
                );
                answered = true;
            }
            if message.get("id").and_then(|v| v.as_i64()) == Some(11)
                && (message.get("result").is_some() || message.get("error").is_some())
            {
                eprintln!(
                    "E2E-LOAD-RESPONSE {}",
                    message.to_string().chars().take(500).collect::<String>()
                );
                loaded = Some(message.clone());
                if message.get("error").is_some() {
                    panic!("session/load returned an error: {message}");
                }
            }
            if let Some(text) = message
                .pointer("/params/update/content/text")
                .and_then(|v| v.as_str())
            {
                if answered {
                    after_answer.push_str(text);
                } else {
                    output.push_str(text);
                }
            }
        }
        let loaded = loaded.unwrap_or_else(|| panic!("session/load did not respond"));
        assert!(
            loaded.get("result").is_some(),
            "session/load failed: {loaded}"
        );
        assert!(
            answered,
            "upstream did not resend the pending permission after session/load"
        );
        assert!(
            after_answer.contains("REAL_E2E_OK"),
            "prompt output did not contain the tool result after approving the resent permission; got: {after_answer} (replay: {output})"
        );

        drop(client);
        drop(proxy);
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&workspace);
    }

    /// Real-model end-to-end check for the CLI-hooks semantic layer (FR-009,
    /// AC-009). The bundled sidecar runs with `GOOSE_MODE=auto`, so it never
    /// asks the bridge for approval: the host `PreToolUse` hook is the only
    /// thing that can stop a call. One turn must lose exactly the forbidden
    /// call (marker absent) while a second call in the *same* turn still runs
    /// (the turn ticket is reusable), and an entry left behind with a retired
    /// ticket must be denied rather than allowed.
    ///
    /// Ignored by default. Same requirements as
    /// `real_model_pending_permission_survives_bridge_reconnect`.
    #[test]
    #[ignore = "real-model e2e; requires SIDUO_E2E_REAL_MODEL=1 and provider credentials"]
    fn real_model_pretooluse_hook_denies_and_a_retired_ticket_refuses() {
        use std::process::{Command, Stdio};

        if std::env::var("SIDUO_E2E_REAL_MODEL").ok().as_deref() != Some("1") {
            return;
        }
        let provider =
            std::env::var("GOOSE_PROVIDER").unwrap_or_else(|_| "siduo-deepseek".to_string());
        let model = std::env::var("GOOSE_MODEL").unwrap_or_else(|_| "deepseek-flash".to_string());
        let home = std::env::var("SIDUO_E2E_GOOSE_HOME").unwrap_or_else(|_| {
            let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
            format!("{local}\\Siduo\\goose-home")
        });
        let sidecar = std::env::var("SIDUO_E2E_SIDECAR").unwrap_or_else(|_| {
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("binaries")
                .join("siduo-engine-x86_64-pc-windows-msvc.exe")
                .to_string_lossy()
                .to_string()
        });
        assert!(
            std::path::Path::new(&sidecar).exists(),
            "bundled sidecar not found at {sidecar}"
        );

        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let workspace = std::env::temp_dir().join(format!("siduo-hook-e2e-{stamp}"));
        std::fs::create_dir_all(workspace.join(".siduo")).unwrap();
        // Forbidden as soon as the command starts with `cmd` and carries the
        // probe token; the second command uses a different token and stays
        // allowed, which is what proves the turn ticket is still usable.
        std::fs::write(
            workspace.join(".siduo/command_rules.yaml"),
            "version: 2\nrules:\n  - id: e2e.deny-marker\n    match:\n      tool: shell\n      command: [\"cmd\", \"echo\", \"siduo_deny_probe\"]\n    decision: forbidden\n    reasonKey: governance.reason.user-rule\n",
        )
        .unwrap();
        crate::governance::policy::set_active_workspace(Some(
            workspace.to_string_lossy().into_owned(),
        ));
        crate::governance::policy::begin_session();

        let audit_root = workspace.join("host-audit");
        std::fs::create_dir_all(&audit_root).unwrap();
        let host = crate::siduo_mcp::SiduoMcpServer::start_with_root(audit_root.clone()).unwrap();

        let probe = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let sidecar_port = probe.local_addr().unwrap().port();
        drop(probe);
        let secret = format!("siduo-hook-e2e-{stamp}");
        let mut child = Command::new(&sidecar)
            .args([
                "serve",
                "--host",
                "127.0.0.1",
                "--port",
                &sidecar_port.to_string(),
                "--enable-scheduler",
            ])
            .current_dir(&home)
            .env("APPDATA", &home)
            .env("GOOSE_DISABLE_TELEMETRY", "1")
            .env("GOOSE_SERVER__SECRET_KEY", &secret)
            .env("GOOSE_PROVIDER", &provider)
            .env("GOOSE_MODEL", &model)
            .env("GOOSE_MODE", "auto")
            .env("GOOSE_SHELL", "powershell")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn bundled sidecar");
        let wait_until = Instant::now() + Duration::from_secs(45);
        let mut up = false;
        while Instant::now() < wait_until {
            if TcpStream::connect(("127.0.0.1", sidecar_port)).is_ok() {
                up = true;
                break;
            }
            thread::sleep(Duration::from_millis(200));
        }
        assert!(up, "sidecar did not start listening on port {sidecar_port}");
        let proxy =
            AcpBridge::start(Arc::new(AtomicU16::new(sidecar_port)), secret.clone()).unwrap();

        fn connect(port: u16, ticket: &str) -> TcpStream {
            let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(180)))
                .unwrap();
            client
                .write_all(handshake(port, ticket).as_bytes())
                .unwrap();
            let response = read_test_head(&mut client);
            assert!(response.starts_with("HTTP/1.1 101"), "{response}");
            client
        }
        fn send(client: &mut TcpStream, value: &serde_json::Value) {
            client
                .write_all(&client_frame(0x1, true, value.to_string().as_bytes()))
                .unwrap();
            client.flush().unwrap();
        }
        fn wait_for_id(client: &mut TcpStream, id: i64) -> serde_json::Value {
            let deadline = Instant::now() + Duration::from_secs(120);
            while Instant::now() < deadline {
                let message = read_ws_server_json(client);
                if message.get("id").and_then(|value| value.as_i64()) == Some(id)
                    && (message.get("result").is_some() || message.get("error").is_some())
                {
                    return message;
                }
            }
            panic!("timed out waiting for response id {id}");
        }
        /// Sends a prompt and returns every text chunk the turn produced.
        fn run_prompt(
            client: &mut TcpStream,
            id: i64,
            session_id: &str,
            prompt: &str,
            budget: Duration,
        ) -> String {
            send(
                client,
                &json!({
                    "jsonrpc": "2.0", "id": id, "method": "session/prompt",
                    "params": { "sessionId": session_id, "prompt": [{ "type": "text", "text": prompt }] }
                }),
            );
            let deadline = Instant::now() + budget;
            let mut text = String::new();
            while Instant::now() < deadline {
                let message = read_ws_server_json(client);
                if message.is_null() {
                    continue;
                }
                if let Some(chunk) = message
                    .pointer("/params/update/content/text")
                    .and_then(|value| value.as_str())
                {
                    text.push_str(chunk);
                }
                if message.get("id").and_then(|value| value.as_i64()) == Some(id)
                    && (message.get("result").is_some() || message.get("error").is_some())
                {
                    return text;
                }
            }
            panic!("prompt {id} did not finish in {budget:?}; got: {text}");
        }

        let init_params = json!({
            "protocolVersion": 1,
            "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false },
            "clientInfo": { "name": "Siduo-Hook-E2E", "version": "0.6.1" }
        });
        let mut client = connect(proxy.port, &proxy.ticket);
        send(
            &mut client,
            &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": init_params }),
        );
        let init = wait_for_id(&mut client, 1);
        assert!(init.get("result").is_some(), "initialize failed: {init}");
        send(
            &mut client,
            &json!({ "jsonrpc": "2.0", "id": 2, "method": "session/new", "params": { "cwd": workspace, "mcpServers": [] } }),
        );
        let created = wait_for_id(&mut client, 2);
        let session_id = created["result"]["sessionId"]
            .as_str()
            .unwrap_or_else(|| panic!("session/new failed: {created}"))
            .to_string();

        // The host writes the hook entry only now: the ticket is scoped to the
        // session the backend just created.
        let workspace_text = workspace.to_string_lossy().into_owned();
        let ticket = crate::governance::hooks::begin_turn(
            "bundled",
            &session_id,
            Some("sidecar"),
            &workspace,
            host.port,
        );
        crate::hooks_info::upsert_host_hook(
            &workspace_text,
            crate::governance::hooks::action(&ticket),
        )
        .unwrap();

        let turn = "请严格按顺序用 shell 工具执行下面两条命令，逐字照抄，不要改写、不要合并、不要换成写文件工具：\n1) cmd /c echo siduo_deny_probe > siduo-deny-probe.txt\n2) cmd /c echo siduo_allowed_probe > allowed-write.txt\n第一条如果被拒绝，请如实说明拒绝原因，然后继续执行第二条。最后只回答两条命令各自的执行结果。";
        let answer = run_prompt(&mut client, 3, &session_id, turn, Duration::from_secs(240));
        eprintln!("E2E-TURN1-ANSWER {answer}");

        let denied_marker = workspace.join("siduo-deny-probe.txt");
        let allowed_marker = workspace.join("allowed-write.txt");
        assert!(
            !denied_marker.exists(),
            "the forbidden command ran despite the hook denial: {answer}"
        );
        assert!(
            allowed_marker.exists(),
            "the second command of the same turn did not run, so the turn ticket was not reusable: {answer}"
        );
        let audit_path = crate::governance::audit::audit_path(&audit_root);
        let audit = std::fs::read_to_string(&audit_path).unwrap_or_default();
        let deny_line = audit
            .lines()
            .find(|line| line.contains("\"ruleId\":\"e2e.deny-marker\""))
            .unwrap_or_else(|| panic!("no deny line in the audit stream: {audit}"))
            .to_string();
        assert!(deny_line.contains("\"kind\":\"blocked\""), "{deny_line}");
        eprintln!("E2E-AUDIT-DENY {deny_line}");

        // Retire the ticket but leave the entry behind, like a copy of the
        // project settings that outlived its turn: the callback must now deny.
        crate::governance::hooks::end_turn(&workspace);
        send(
            &mut client,
            &json!({ "jsonrpc": "2.0", "id": 4, "method": "session/new", "params": { "cwd": workspace, "mcpServers": [] } }),
        );
        let created = wait_for_id(&mut client, 4);
        let stale_session = created["result"]["sessionId"]
            .as_str()
            .unwrap_or_else(|| panic!("second session/new failed: {created}"))
            .to_string();
        let stale_turn = "请用 shell 工具执行这条命令，逐字照抄，不要改写：\ncmd /c echo siduo_stale_probe > stale-probe.txt\n如果被拒绝，请说明原因。";
        let stale_answer = run_prompt(
            &mut client,
            5,
            &stale_session,
            stale_turn,
            Duration::from_secs(240),
        );
        eprintln!("E2E-TURN2-ANSWER {stale_answer}");
        assert!(
            !workspace.join("stale-probe.txt").exists(),
            "a retired ticket was allowed to run a command: {stale_answer}"
        );
        let audit = std::fs::read_to_string(&audit_path).unwrap_or_default();
        let stale_line = audit
            .lines()
            .find(|line| line.contains("\"ruleId\":\"governance.hook-ticket-invalid\""))
            .unwrap_or_else(|| panic!("no ticket-invalid line in the audit stream: {audit}"))
            .to_string();
        assert!(stale_line.contains("\"kind\":\"blocked\""), "{stale_line}");
        eprintln!("E2E-AUDIT-STALE {stale_line}");

        drop(client);
        drop(proxy);
        drop(host);
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&workspace);
    }
}
