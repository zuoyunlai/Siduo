//! Remote ACP WebSocket transport: target validation, TLS dialing and the
//! remote client/server relay loops. Split out of `acp_bridge.rs` (batch F);
//! the shared tunnel/core code stays in the parent module.

use super::*;
/// A remote ACP endpoint, validated once where the bridge is created so the
/// per-connection path never re-parses a user-supplied URL. It deliberately has
/// no `Debug`: it carries nothing secret, but the URL it came from sits next to
/// a token and must not be printable either.
#[derive(Clone)]
pub(crate) struct RemoteWsTarget {
    /// `wss://` when TLS is required.
    pub(crate) tls: bool,
    /// Host as dialing and the TLS server name want it: no IPv6 brackets.
    pub(crate) connect_host: String,
    /// Host as the `Host:` header spells it: an IPv6 address keeps its brackets.
    pub(crate) header_host: String,
    pub(crate) port: u16,
    /// Path and query, always starting with `/`.
    pub(crate) path_and_query: String,
}

impl RemoteWsTarget {
    fn default_port(&self) -> u16 {
        if self.tls {
            443
        } else {
            80
        }
    }

    pub(crate) fn host_header(&self) -> String {
        if self.port == self.default_port() {
            self.header_host.clone()
        } else {
            format!("{}:{}", self.header_host, self.port)
        }
    }

    /// Scheme and authority only. A query string is never logged, and the token
    /// never appears in either.
    fn describe(&self) -> String {
        format!(
            "{}://{}:{}",
            if self.tls { "wss" } else { "ws" },
            self.header_host,
            self.port
        )
    }

    fn server_name(&self) -> io::Result<ServerName<'static>> {
        ServerName::try_from(self.connect_host.clone()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "remote upstream host is not a valid TLS server name",
            )
        })
    }
}

/// The URL policy for a remote backend: `wss://` anywhere, `ws://` on loopback
/// only. There is no confirmation or override: a plaintext connection to a
/// remote host would put the token on the wire, so it is refused outright.
///
/// The verdict comes from [`crate::ws_url_policy`], the same module the profile
/// editor consults, so a URL that can be saved is a URL that can be dialed.
pub(crate) fn validate_remote_ws(url: &str) -> Result<RemoteWsTarget, String> {
    let parts = crate::ws_url_policy::check_ws_url(url).map_err(|violations| {
        match violations
            .into_iter()
            .next()
            .expect("a refused URL always has at least one violation")
        {
            crate::ws_url_policy::WsUrlViolation::Unparseable(reason) => {
                format!("invalid WebSocket URL: {reason}")
            }
            crate::ws_url_policy::WsUrlViolation::UnsupportedScheme(scheme) => {
                format!("unsupported backend URL scheme '{scheme}'; use ws:// or wss://")
            }
            crate::ws_url_policy::WsUrlViolation::UserInfo => {
                "backend URL must not contain a username or password".to_string()
            }
            crate::ws_url_policy::WsUrlViolation::Fragment => {
                "backend URL must not contain a fragment".to_string()
            }
            crate::ws_url_policy::WsUrlViolation::MissingHost => {
                "backend URL has no host".to_string()
            }
            crate::ws_url_policy::WsUrlViolation::TokenInQuery => {
                "backend URL must not carry the token in a query parameter; the token is stored as a credential"
                    .to_string()
            }
            crate::ws_url_policy::WsUrlViolation::PlaintextRemote => {
                "plaintext WebSocket is only allowed on loopback; use wss:// for remote hosts"
                    .to_string()
            }
        }
    })?;
    Ok(RemoteWsTarget {
        tls: parts.tls,
        connect_host: parts.connect_host,
        header_host: parts.header_host,
        port: parts.port,
        path_and_query: parts.path_and_query,
    })
}

/// Resolves and dials the remote, trying every address the name yields so a
/// host with an unreachable AAAA record still connects over IPv4.
fn dial_remote(target: &RemoteWsTarget) -> io::Result<TcpStream> {
    let address = (target.connect_host.as_str(), target.port).to_socket_addrs()?;
    let mut last = io::Error::new(
        io::ErrorKind::NotFound,
        "remote upstream host did not resolve to an address",
    );
    for candidate in address {
        match TcpStream::connect_timeout(&candidate, REMOTE_CONNECT_TIMEOUT) {
            Ok(stream) => {
                stream.set_nodelay(true)?;
                stream.set_read_timeout(Some(Duration::from_secs(10)))?;
                stream.set_write_timeout(Some(Duration::from_secs(30)))?;
                enable_keepalive(&stream, 60, 10);
                return Ok(stream);
            }
            Err(error) => last = error,
        }
    }
    Err(last)
}

/// TLS for a remote upstream trusts the OS store, so an enterprise TLS
/// interception proxy the machine already trusts works without a second bundle.
///
/// The crypto provider is explicit: this tree compiles both `aws-lc-rs` (what
/// `reqwest`'s rustls path uses) and `ring` (kept by the updater plugin), and
/// `rustls`'s implicit default would then be ambiguous. `aws-lc-rs` is chosen as
/// the provider that path already exercises; no feature flag removes the other.
pub(crate) fn remote_tls_config() -> io::Result<Arc<rustls::ClientConfig>> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let builder = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|error| io::Error::other(format!("TLS configuration failed: {error}")))?
        .with_platform_verifier()
        .map_err(|error| io::Error::other(format!("OS trust store unavailable: {error}")))?;
    Ok(Arc::new(builder.with_no_client_auth()))
}

/// Rejects a backend token that would inject a header line.
///
/// The token is written into a request header; a line break in it would be an
/// injection, and a credential never needs one. Empty tokens are dropped: the
/// caller treats "no token" as "no credential", not as an empty one.
pub(crate) fn sanitize_remote_token(token: Option<String>) -> Result<Option<String>, String> {
    let token = token.filter(|token| !token.is_empty());
    if let Some(token) = token.as_deref() {
        if token.contains(['\r', '\n']) {
            return Err("backend token contains a control character".to_string());
        }
    }
    Ok(token)
}

/// Performs one WebSocket upgrade against the remote target and closes it.
/// Used at backend start (`apply_external`) so an unreachable endpoint or a
/// rejected handshake surfaces as `error` with a reason instead of a permanent
/// `ready` whose first WebView connection silently gets a 502.
pub(crate) fn probe_remote_ws(url: &str, token: Option<&str>) -> Result<(), String> {
    let target = validate_remote_ws(url)?;
    let token = sanitize_remote_token(token.map(str::to_string))?;
    let token = token.as_deref();
    let socket = dial_remote(&target).map_err(|error| format!("{error}"))?;
    if target.tls {
        let config = remote_tls_config().map_err(|error| format!("{error}"))?;
        let server_name = target.server_name().map_err(|error| format!("{error}"))?;
        let conn = ClientConnection::new(config, server_name)
            .map_err(|error| format!("TLS setup failed: {error}"))?;
        let mut stream = StreamOwned::new(conn, socket);
        handshake_probe(&mut stream, &target, token)
    } else {
        let mut stream = socket;
        handshake_probe(&mut stream, &target, token)
    }
}

fn handshake_probe<S: Read + Write>(
    stream: &mut S,
    target: &RemoteWsTarget,
    token: Option<&str>,
) -> Result<(), String> {
    use base64::Engine as _;
    let mut key_bytes = [0u8; 16];
    rand::RngCore::fill_bytes(&mut rand::rng(), &mut key_bytes);
    let key = base64::engine::general_purpose::STANDARD.encode(key_bytes);
    let head = format!(
        "GET /acp HTTP/1.1\r\nHost: {}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {}\r\nSec-WebSocket-Version: 13\r\n\r\n",
        target.host_header(),
        key
    );
    let request = build_remote_head(&head, target, token);
    let stage = if target.tls {
        "TLS handshake"
    } else {
        "upstream handshake"
    };
    stream
        .write_all(request.as_bytes())
        .and_then(|()| stream.flush())
        .map_err(|error| format!("{stage} write failed: {error}"))?;
    let response =
        read_head_stream(stream).map_err(|error| format!("{stage} read failed: {error}"))?;
    match head_status(&response) {
        Some(101) => Ok(()),
        Some(status) => Err(remote_handshake_message(Some(status))),
        None => Err(remote_handshake_message(None)),
    }
}

fn remote_handshake_message(status: Option<u16>) -> String {
    match status {
        Some(status) => format!("remote upstream rejected the WebSocket handshake (HTTP {status})"),
        None => {
            "remote upstream answered the WebSocket handshake with a non-HTTP response".to_string()
        }
    }
}

pub(crate) fn remote_handshake_rejected(status: Option<u16>) -> io::Error {
    let kind = if matches!(status, Some(401 | 403)) {
        io::ErrorKind::PermissionDenied
    } else {
        io::ErrorKind::ConnectionAborted
    };
    io::Error::new(kind, remote_handshake_message(status))
}

/// Relay for an external ACP server reached over a WebSocket. The WebView only
/// ever speaks to the loopback bridge, so the bridge dials the remote itself and
/// builds the upgrade from the client's own head: same key, remote authority,
/// resolved token. Nothing here logs a header or a payload.
#[allow(clippy::too_many_arguments)]
pub(crate) fn relay_remote_ws(
    mut client: TcpStream,
    target: &RemoteWsTarget,
    token: Option<&str>,
    credentials: Option<&BridgeCredentialContext>,
    audit: &BridgeAudit,
    head: &str,
    strip_protocol: Option<&str>,
    heartbeat_interval: Duration,
    heartbeat_timeout: Duration,
    bridge_stop: Arc<AtomicBool>,
) -> io::Result<()> {
    // Response splitting: a bare CR inside a client line would reach the remote
    // as a line of its own — a forged `Authorization` ahead of the injected one
    // — so the request is refused before the dial and before any byte is written.
    if !forwarded_head_is_control_free(head) {
        return respond_empty(&mut client, 400, "Bad Request");
    }
    // Without a usable key the remote cannot compute the client's accept, and a
    // dial would only produce a confusing answer.
    if header_value(head, "sec-websocket-key")
        .filter(|key| is_valid_ws_key(key))
        .is_none()
    {
        return respond_empty(&mut client, 400, "Bad Request");
    }
    let socket = match dial_remote(target) {
        Ok(socket) => socket,
        Err(error) => return remote_failure(client, target, "connect", &error),
    };
    if target.tls {
        relay_remote_tls(
            client,
            socket,
            target,
            token,
            credentials,
            audit,
            head,
            strip_protocol,
            heartbeat_interval,
            heartbeat_timeout,
            bridge_stop,
        )
    } else {
        relay_remote_plain(
            client,
            socket,
            target,
            token,
            credentials,
            audit,
            head,
            strip_protocol,
            heartbeat_interval,
            heartbeat_timeout,
            bridge_stop,
        )
    }
}

/// A remote that never completed its upgrade produces one sanitized diagnostic
/// and a 502. The target is described by scheme and authority only, and no
/// header — least of all the token — is part of the message.
fn remote_failure(
    mut client: TcpStream,
    target: &RemoteWsTarget,
    stage: &str,
    error: &io::Error,
) -> io::Result<()> {
    crate::log_error!(
        "acp-proxy",
        "remote acp upstream {stage} failed at {}: {error}",
        target.describe()
    );
    respond_empty(&mut client, 502, "Bad Gateway")?;
    // Surface the failure to the caller so the bridge can report it to the
    // runtime monitor instead of leaving the backend silently `ready`.
    Err(io::Error::new(
        error.kind(),
        format!("remote upstream {stage} failed: {error}"),
    ))
}

/// A plaintext (`ws://` loopback) upstream is an ordinary socket, so both
/// directions keep their own thread, exactly like the sidecar tunnel. The bytes
/// are forwarded verbatim: client frames are already masked for a server and
/// remote frames already unmasked for a client.
#[allow(clippy::too_many_arguments)] // the tunnel's whole vocabulary; see relay_* callers
fn relay_remote_plain(
    mut client: TcpStream,
    mut remote: TcpStream,
    target: &RemoteWsTarget,
    token: Option<&str>,
    credentials: Option<&BridgeCredentialContext>,
    audit: &BridgeAudit,
    head: &str,
    strip_protocol: Option<&str>,
    heartbeat_interval: Duration,
    heartbeat_timeout: Duration,
    bridge_stop: Arc<AtomicBool>,
) -> io::Result<()> {
    match remote_upgrade(
        &mut client,
        &mut remote,
        target,
        token,
        head,
        strip_protocol,
    ) {
        Ok(RemoteUpgrade::Switched) => {}
        Ok(RemoteUpgrade::Rejected(status)) => return Err(remote_handshake_rejected(status)),
        Err(error) => return remote_failure(client, target, "handshake", &error),
    }
    // Both plain sockets poll on a short timeout so a broker stop or idle
    // reap can retire the tunnel even when the peer never hangs up. The idle
    // decision itself belongs to the watchdog, not to this read timeout.
    // The client side goes through `pump_ws_client_frames`, which needs whole
    // frames; the short timeout wakes the interruptible reader for stop checks.
    client.set_read_timeout(Some(REMOTE_PUMP_POLL))?;
    remote.set_read_timeout(Some(REMOTE_PUMP_POLL))?;

    let done = Arc::new(AtomicBool::new(false));
    let activity = Arc::new(Mutex::new(Instant::now()));
    let client_writer = Arc::new(Mutex::new(client.try_clone()?));
    let boundary = Arc::new(Mutex::new(FrameBoundary::default()));
    let (done_tx, done_rx) = mpsc::channel();

    let client_reader = client.try_clone()?;
    // One shared remote writer: the client pump forwards frames through it and a
    // governance `forbidden` answer is written on the same socket. Whole frames go
    // out under one lock, so an answer never lands inside a forwarded frame.
    let remote_writer = Arc::new(Mutex::new(remote.try_clone()?));
    let upstream_writer = Arc::clone(&remote_writer);
    let upstream_done = done_tx.clone();
    let upstream_activity = Arc::clone(&activity);
    let upstream_done_flag = Arc::clone(&done);
    let upstream_client_writer = Arc::clone(&client_writer);
    let transform = audited_transform(credentials, audit);
    let to_remote = thread::spawn(move || {
        let mut client_reader = InterruptibleStream {
            inner: client_reader,
            stop: Arc::clone(&upstream_done_flag),
        };
        let _ = pump_ws_client_frames(
            &mut client_reader,
            &mut |opcode, payload| {
                let frame = encode_client_masked_frame(opcode, payload)?;
                upstream_writer
                    .lock()
                    .map_err(|_| io::Error::other("remote writer poisoned"))?
                    .write_all(&frame)
            },
            &upstream_client_writer,
            &upstream_activity,
            &upstream_done_flag,
            Some(&transform),
            None,
        );
        if let Ok(writer) = upstream_writer.lock() {
            let _ = writer.shutdown(Shutdown::Write);
        }
        upstream_done_flag.store(true, Ordering::SeqCst);
        let _ = upstream_done.send(false);
    });

    let mut remote_reader = remote.try_clone()?;
    let client_done = done_tx.clone();
    let client_done_flag = Arc::clone(&done);
    let relay_writer = Arc::clone(&client_writer);
    let relay_activity = Arc::clone(&activity);
    let relay_boundary = Arc::clone(&boundary);
    let governance = crate::governance::bridge::GovernanceContext::new(
        crate::governance::bridge::Transport::RemoteWs,
        &audit.backend_id,
        audit.root.as_deref(),
    );
    let answer_writer = Arc::clone(&remote_writer);
    let answer = move |line: &str| -> io::Result<()> {
        let frame = encode_client_masked_frame(0x1, line.as_bytes())?;
        let mut guard = answer_writer
            .lock()
            .map_err(|_| io::Error::other("remote writer poisoned"))?;
        guard.write_all(&frame)?;
        guard.flush()
    };
    let to_client = thread::spawn(move || {
        // A broken remote ends the tunnel. Record whether the remote side
        // ended first (not already torn down by a stop/watchdog/client close).
        let _ = ws_protocol::pump_server_frames_redacted(
            &mut remote_reader,
            &relay_writer,
            &relay_boundary,
            &relay_activity,
            &client_done_flag,
            &governance,
            Some(&answer),
        );
        let upstream_ended = !client_done_flag.swap(true, Ordering::SeqCst);
        let _ = client_done.send(upstream_ended);
    });

    let keepalive_stop = Arc::clone(&bridge_stop);
    spawn_keepalive(
        Arc::clone(&client_writer),
        Arc::clone(&activity),
        Arc::clone(&done),
        vec![client.try_clone()?, remote.try_clone()?],
        Some(Arc::clone(&boundary)),
        heartbeat_interval,
        heartbeat_timeout,
        bridge_stop,
    );

    drop(done_tx);
    let upstream_ended = done_rx.recv().unwrap_or(false);
    done.store(true, Ordering::SeqCst);
    let _ = client.shutdown(Shutdown::Both);
    let _ = remote.shutdown(Shutdown::Both);
    let _ = to_remote.join();
    let _ = to_client.join();
    if upstream_ended && !keepalive_stop.load(Ordering::SeqCst) {
        return Err(io::Error::new(
            io::ErrorKind::ConnectionAborted,
            "remote upstream closed the connection",
        ));
    }
    Ok(())
}

/// A `rustls` stream cannot be cloned, so one downstream pump thread owns it and
/// every write to the remote. The client's bytes wait in a bounded queue, and
/// the pump's short read timeout is what brings it back to flush them while the
/// remote is quiet.
#[allow(clippy::too_many_arguments)] // the tunnel's whole vocabulary; see relay_* callers
fn relay_remote_tls(
    mut client: TcpStream,
    socket: TcpStream,
    target: &RemoteWsTarget,
    token: Option<&str>,
    credentials: Option<&BridgeCredentialContext>,
    audit: &BridgeAudit,
    head: &str,
    strip_protocol: Option<&str>,
    heartbeat_interval: Duration,
    heartbeat_timeout: Duration,
    bridge_stop: Arc<AtomicBool>,
) -> io::Result<()> {
    // A second handle on the same socket, so the watchdog can close it even
    // though the socket itself now belongs to the pump thread.
    let watchdog_socket = match socket.try_clone() {
        Ok(socket) => socket,
        Err(error) => return remote_failure(client, target, "setup", &error),
    };
    let config = match remote_tls_config() {
        Ok(config) => config,
        Err(error) => return remote_failure(client, target, "setup", &error),
    };
    let server_name = match target.server_name() {
        Ok(server_name) => server_name,
        Err(error) => return remote_failure(client, target, "setup", &error),
    };
    let conn = match ClientConnection::new(config, server_name) {
        Ok(conn) => conn,
        Err(error) => {
            let error = io::Error::other(format!("TLS setup failed: {error}"));
            return remote_failure(client, target, "setup", &error);
        }
    };
    let mut stream = StreamOwned::new(conn, socket);

    match remote_upgrade(
        &mut client,
        &mut stream,
        target,
        token,
        head,
        strip_protocol,
    ) {
        Ok(RemoteUpgrade::Switched) => {}
        Ok(RemoteUpgrade::Rejected(status)) => return Err(remote_handshake_rejected(status)),
        Err(error) => return remote_failure(client, target, "TLS handshake", &error),
    }
    client.set_read_timeout(Some(TUNNEL_IDLE_TIMEOUT))?;
    stream.sock.set_read_timeout(Some(REMOTE_PUMP_POLL))?;

    let done = Arc::new(AtomicBool::new(false));
    let activity = Arc::new(Mutex::new(Instant::now()));
    let client_writer = Arc::new(Mutex::new(client.try_clone()?));
    let queue = Arc::new(ByteQueue::default());
    let boundary = Arc::new(Mutex::new(FrameBoundary::default()));
    let (stop_tx, stop_rx) = mpsc::channel::<io::Result<()>>();

    let mut client_reader = client.try_clone()?;
    let reader_queue = Arc::clone(&queue);
    let reader_activity = Arc::clone(&activity);
    let reader_done = Arc::clone(&done);
    let reader_writer = Arc::clone(&client_writer);
    let transform = audited_transform(credentials, audit);
    let client_pump = thread::spawn(move || {
        let transform_ref: LineTransform<'_> = &transform;
        let result = pump_remote_client(
            &mut client_reader,
            &reader_queue,
            &reader_writer,
            &reader_activity,
            &reader_done,
            Some(transform_ref),
        );
        let _ = stop_tx.send(result);
    });

    spawn_keepalive(
        Arc::clone(&client_writer),
        Arc::clone(&activity),
        Arc::clone(&done),
        vec![client.try_clone()?, watchdog_socket],
        Some(Arc::clone(&boundary)),
        heartbeat_interval,
        heartbeat_timeout,
        bridge_stop,
    );

    let governance = crate::governance::bridge::GovernanceContext::new(
        crate::governance::bridge::Transport::RemoteWs,
        &audit.backend_id,
        audit.root.as_deref(),
    );
    // The TLS stream belongs to the downstream pump, so the answer joins the
    // client queue and leaves through the same single writer.
    let answer_queue = Arc::clone(&queue);
    let answer = move |line: &str| -> io::Result<()> {
        answer_queue.push(&encode_client_masked_frame(0x1, line.as_bytes())?)
    };
    let outcome = pump_tls_downstream(
        &mut stream,
        &client_writer,
        &queue,
        &boundary,
        &activity,
        &done,
        &stop_rx,
        &governance,
        Some(&answer),
    );
    // However the tunnel ends, the client pump's read has to come back: closing
    // the client socket is what wakes it.
    done.store(true, Ordering::SeqCst);
    let _ = client.shutdown(Shutdown::Both);
    let _ = client_pump.join();
    outcome
}

/// Client → queue pump for the TLS tunnel. Pushing is bounded, so a remote that
/// stopped reading ends the tunnel instead of making this buffer grow.
fn pump_remote_client(
    reader: &mut TcpStream,
    queue: &ByteQueue,
    client_writer: &Mutex<TcpStream>,
    activity: &Mutex<Instant>,
    stop: &AtomicBool,
    transform: Option<LineTransform<'_>>,
) -> io::Result<()> {
    let Some(transform) = transform else {
        let mut buffer = [0u8; 8192];
        loop {
            if stop.load(Ordering::SeqCst) {
                return Ok(());
            }
            let read = match reader.read(&mut buffer) {
                Ok(read) => read,
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::UnexpectedEof
                            | io::ErrorKind::WouldBlock
                            | io::ErrorKind::TimedOut
                    ) =>
                {
                    return Ok(())
                }
                Err(_) if stop.load(Ordering::SeqCst) => return Ok(()),
                Err(error) => return Err(error),
            };
            if read == 0 {
                return Ok(());
            }
            queue.push(&buffer[..read])?;
            if let Ok(mut last) = activity.lock() {
                *last = Instant::now();
            }
        }
    };
    pump_ws_client_frames(
        reader,
        &mut |opcode, payload| {
            let frame = encode_client_masked_frame(opcode, payload)?;
            queue.push(&frame)
        },
        client_writer,
        activity,
        stop,
        Some(transform),
        None,
    )
}

/// Writes everything the client pump has queued so far and returns the byte
/// count flushed. Shared by the steady-state loop and the client-exit path so
/// frames pushed just before EOF/completion are never dropped.
pub(crate) fn flush_client_queue(stream: &mut impl Write, queue: &ByteQueue) -> io::Result<usize> {
    let pending = queue.take();
    if pending.is_empty() {
        return Ok(0);
    }
    stream.write_all(&pending)?;
    stream.flush()?;
    queue.written(pending.len());
    Ok(pending.len())
}

/// The single thread that owns the TLS stream: it flushes what the client
/// queued, forwards what the remote sent, and reports the first real failure.
#[allow(clippy::too_many_arguments)] // the TLS tunnel's whole vocabulary
fn pump_tls_downstream(
    stream: &mut (impl Read + Write),
    client_writer: &Mutex<TcpStream>,
    queue: &ByteQueue,
    boundary: &Mutex<FrameBoundary>,
    activity: &Mutex<Instant>,
    stop: &AtomicBool,
    client_stop: &mpsc::Receiver<io::Result<()>>,
    governance: &crate::governance::bridge::GovernanceContext,
    answer: Option<ws_protocol::UpstreamAnswer<'_>>,
) -> io::Result<()> {
    let mut buffer = [0u8; 8192];
    let mut redactor = ws_protocol::ServerFrameRedactor::new().with_governance(governance.clone());
    loop {
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        // Whatever the client queued goes out before the read that may block:
        // the short read timeout is what keeps this loop turning.
        if flush_client_queue(stream, queue)? > 0 {
            if let Ok(mut last) = activity.lock() {
                *last = Instant::now();
            }
        }
        match client_stop.try_recv() {
            // The client is gone, or its queue overflowed: flush anything it
            // managed to push right before finishing, then return its result.
            Ok(result) => {
                if let Err(error) = flush_client_queue(stream, queue) {
                    if result.is_ok() {
                        return Err(error);
                    }
                }
                return result;
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
        }
        match stream.read(&mut buffer) {
            Ok(0) => {
                if stop.load(Ordering::SeqCst) {
                    return Ok(());
                }
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionAborted,
                    "remote upstream closed the connection",
                ));
            }
            Ok(read) => {
                let frames = redactor.feed(&buffer[..read])?;
                // A `forbidden` decision is answered upstream through the same
                // queue the client frames use, so the remote never waits for a
                // permission the host already rejected.
                for line in redactor.take_answers() {
                    if let Some(write) = answer {
                        if let Err(error) = write(&line) {
                            crate::log_warn!(
                                "acp-proxy",
                                "governance answer could not be queued upstream: {error}"
                            );
                        }
                    }
                }
                if !frames.is_empty() {
                    let mut guard = client_writer
                        .lock()
                        .map_err(|_| io::Error::other("client writer poisoned"))?;
                    for frame in &frames {
                        guard.write_all(frame)?;
                        // Tracked under the writer's lock, which the ping thread
                        // also holds before it writes: a heartbeat never lands
                        // inside this frame, however the remote split it across
                        // reads.
                        if let Ok(mut boundary) = boundary.lock() {
                            boundary.feed(frame);
                        }
                    }
                    guard.flush()?;
                    drop(guard);
                }
                if let Ok(mut last) = activity.lock() {
                    *last = Instant::now();
                }
            }
            // A quiet remote is not an error: the read timeout is the poll.
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) => {}
            Err(_) if stop.load(Ordering::SeqCst) => return Ok(()),
            Err(error) => return Err(error),
        }
    }
}
