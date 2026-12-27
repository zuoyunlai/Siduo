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
pub(crate) fn validate_remote_ws(url: &str) -> Result<RemoteWsTarget, String> {
    let parsed = Url::parse(url).map_err(|error| format!("invalid WebSocket URL: {error}"))?;
    let tls = match parsed.scheme() {
        "ws" => false,
        "wss" => true,
        scheme => {
            return Err(format!(
                "unsupported backend URL scheme '{scheme}'; use ws:// or wss://"
            ))
        }
    };
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("backend URL must not contain a username or password".to_string());
    }
    if parsed.fragment().is_some() {
        return Err("backend URL must not contain a fragment".to_string());
    }
    let host = parsed
        .host_str()
        .filter(|host| !host.is_empty())
        .ok_or_else(|| "backend URL has no host".to_string())?;
    // Parsed hosts are lowercase already; the bracket trimming is what turns an
    // IPv6 literal back into the `::1` the loopback policy and dialing expect.
    let connect_host = host.trim_start_matches('[').trim_end_matches(']');
    if parsed.query_pairs().any(|(key, _)| {
        matches!(
            key.to_ascii_lowercase().as_str(),
            "token" | "access_token" | "secret"
        )
    }) {
        return Err(
            "backend URL must not carry the token in a query parameter; the token is stored as a credential"
                .to_string(),
        );
    }
    if !tls && !matches!(connect_host, "127.0.0.1" | "localhost" | "::1") {
        return Err(
            "plaintext WebSocket is only allowed on loopback; use wss:// for remote hosts"
                .to_string(),
        );
    }
    let port = parsed
        .port_or_known_default()
        .ok_or_else(|| "backend URL has no port".to_string())?;
    let path = match parsed.path() {
        "" | "/" => "/acp",
        path => path,
    };
    let path_and_query = match parsed.query() {
        Some(query) => format!("{path}?{query}"),
        None => path.to_string(),
    };
    Ok(RemoteWsTarget {
        tls,
        connect_host: connect_host.to_string(),
        header_host: host.to_string(),
        port,
        path_and_query,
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
    respond_empty(&mut client, 502, "Bad Gateway")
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
    heartbeat_interval: Duration,
    heartbeat_timeout: Duration,
    bridge_stop: Arc<AtomicBool>,
) -> io::Result<()> {
    match remote_upgrade(&mut client, &mut remote, target, token, head) {
        Ok(true) => {}
        Ok(false) => return Ok(()),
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
    let mut remote_writer = remote.try_clone()?;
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
                remote_writer.write_all(&frame)
            },
            &upstream_client_writer,
            &upstream_activity,
            &upstream_done_flag,
            Some(&transform),
            None,
        );
        let _ = remote_writer.shutdown(Shutdown::Write);
        upstream_done_flag.store(true, Ordering::SeqCst);
        let _ = upstream_done.send(());
    });

    let mut remote_reader = remote.try_clone()?;
    let client_done = done_tx.clone();
    let client_done_flag = Arc::clone(&done);
    let relay_writer = Arc::clone(&client_writer);
    let relay_activity = Arc::clone(&activity);
    let relay_boundary = Arc::clone(&boundary);
    let to_client = thread::spawn(move || {
        // A broken remote ends the tunnel; there is no second side to report it
        // to, so the result only decides nothing here, as in the sidecar path.
        let _ = ws_protocol::pump_server_frames_redacted(
            &mut remote_reader,
            &relay_writer,
            &relay_boundary,
            &relay_activity,
            &client_done_flag,
        );
        client_done_flag.store(true, Ordering::SeqCst);
        let _ = client_done.send(());
    });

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
    let _ = done_rx.recv();
    done.store(true, Ordering::SeqCst);
    let _ = client.shutdown(Shutdown::Both);
    let _ = remote.shutdown(Shutdown::Both);
    let _ = to_remote.join();
    let _ = to_client.join();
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

    match remote_upgrade(&mut client, &mut stream, target, token, head) {
        Ok(true) => {}
        Ok(false) => return Ok(()),
        Err(error) => return remote_failure(client, target, "handshake", &error),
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

    let outcome = pump_tls_downstream(
        &mut stream,
        &client_writer,
        &queue,
        &boundary,
        &activity,
        &done,
        &stop_rx,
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

/// The single thread that owns the TLS stream: it flushes what the client
/// queued, forwards what the remote sent, and reports the first real failure.
fn pump_tls_downstream(
    stream: &mut (impl Read + Write),
    client_writer: &Mutex<TcpStream>,
    queue: &ByteQueue,
    boundary: &Mutex<FrameBoundary>,
    activity: &Mutex<Instant>,
    stop: &AtomicBool,
    client_stop: &mpsc::Receiver<io::Result<()>>,
) -> io::Result<()> {
    let mut buffer = [0u8; 8192];
    let mut redactor = ws_protocol::ServerFrameRedactor::new();
    loop {
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        // Whatever the client queued goes out before the read that may block:
        // the short read timeout is what keeps this loop turning.
        let pending = queue.take();
        if !pending.is_empty() {
            stream.write_all(&pending).and_then(|()| stream.flush())?;
            queue.written(pending.len());
            if let Ok(mut last) = activity.lock() {
                *last = Instant::now();
            }
        }
        match client_stop.try_recv() {
            // The client is gone, or its queue overflowed: nothing more to send.
            Ok(result) => return result,
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
        }
        match stream.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(read) => {
                let frames = redactor.feed(&buffer[..read])?;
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
