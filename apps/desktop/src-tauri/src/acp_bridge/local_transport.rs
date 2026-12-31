//! Bundled-sidecar and child-stdio relay loops. Split out of `acp_bridge.rs`
//! (batch F); shared tunnel types and the AcpBridge handle stay in the parent.

use super::*;
/// Relay for the bundled sidecar, which is itself a WebSocket server: the bridge
/// forwards the (rewritten) handshake and then tunnels bytes in both directions.
#[allow(clippy::too_many_arguments)] // the tunnel's whole vocabulary; see relay_* callers
pub(crate) fn relay_sidecar(
    mut client: TcpStream,
    upstream_port: &Arc<AtomicU16>,
    secret: &str,
    credentials: Option<&BridgeCredentialContext>,
    audit: &BridgeAudit,
    head: &str,
    strip_protocol: Option<&str>,
    heartbeat_interval: Duration,
    heartbeat_timeout: Duration,
    bridge_stop: Arc<AtomicBool>,
    slot: &ActiveSlot,
) -> io::Result<()> {
    let port = upstream_port.load(Ordering::SeqCst);
    if port == 0 {
        return respond_empty(&mut client, 503, "Service Unavailable");
    }
    let mut sidecar = match TcpStream::connect_timeout(
        &SocketAddr::from(([127, 0, 0, 1], port)),
        Duration::from_secs(5),
    ) {
        Ok(stream) => stream,
        Err(_) => return respond_empty(&mut client, 503, "Service Unavailable"),
    };
    // A restart may have swapped the sidecar while we were connecting; never
    // hand the secret to a port that is no longer the current backend.
    if upstream_port.load(Ordering::SeqCst) != port {
        let _ = sidecar.shutdown(Shutdown::Both);
        return respond_empty(&mut client, 503, "Service Unavailable");
    }
    sidecar.set_write_timeout(Some(Duration::from_secs(30)))?;
    sidecar.set_read_timeout(Some(Duration::from_secs(10)))?;
    enable_keepalive(&sidecar, 60, 10);

    let rewritten = rewrite_head(head, port, secret, strip_protocol);
    sidecar.write_all(rewritten.as_bytes())?;
    sidecar.flush()?;

    let response = read_head_with_limit(&mut sidecar, MAX_HEAD)?;
    if response.is_empty() {
        return Ok(());
    }
    let response = match strip_protocol {
        Some(protocol) if response.starts_with("HTTP/1.1 101") => {
            with_subprotocol(&response, protocol)
        }
        _ => response,
    };
    client.write_all(response.as_bytes())?;
    client.flush()?;
    if !response.starts_with("HTTP/1.1 101") {
        let _ = io::copy(&mut sidecar, &mut client);
        return Ok(());
    }
    client.set_read_timeout(Some(REMOTE_PUMP_POLL))?;
    sidecar.set_read_timeout(None)?;

    let done = Arc::new(AtomicBool::new(false));
    let activity = Arc::new(Mutex::new(Instant::now()));
    let client_writer = Arc::new(Mutex::new(client.try_clone()?));
    let (done_tx, done_rx) = mpsc::channel();
    // Server `session/request_permission` requests still waiting for the
    // browser's answer (JSON-RPC ids). While non-empty, a client disconnect
    // keeps the sidecar tunnel open so goose does not resolve the pending
    // confirmation as cancelled; the reconnect's session/load re-sends it on
    // its own connection (upstream `resend_pending_tool_permissions`).
    let pending_permissions: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));
    let linger = Arc::new(AtomicBool::new(false));

    let client_reader = client.try_clone()?;
    // One lock guards every client→sidecar frame: the pump forwards browser
    // messages and the server relay writes governance answers (reject /
    // blocked) on the same WebSocket.
    let sidecar_writer = Arc::new(Mutex::new(sidecar.try_clone()?));
    let upstream_done = done_tx.clone();
    let upstream_activity = Arc::clone(&activity);
    let upstream_done_flag = Arc::clone(&done);
    let upstream_client_writer = Arc::clone(&client_writer);
    let upstream_pending = Arc::clone(&pending_permissions);
    let upstream_bridge_stop = Arc::clone(&bridge_stop);
    let transform = audited_transform(credentials, audit);
    let upstream_linger = Arc::clone(&linger);
    let upstream_sidecar_writer = Arc::clone(&sidecar_writer);
    let to_upstream = thread::spawn(move || {
        let mut client_reader = InterruptibleStream {
            inner: client_reader,
            stop: Arc::clone(&upstream_done_flag),
        };
        let track_transform = |line: &str| {
            note_client_permission_answer(line, &upstream_pending);
            transform(line)
        };
        let defer_close = || {
            upstream_pending
                .lock()
                .map(|pending| !pending.is_empty())
                .unwrap_or(false)
                && !upstream_bridge_stop.load(Ordering::SeqCst)
        };
        let _ = pump_ws_client_frames(
            &mut client_reader,
            &mut |opcode, payload| {
                let frame = encode_client_masked_frame(opcode, payload)?;
                let mut guard = upstream_sidecar_writer
                    .lock()
                    .map_err(|_| io::Error::other("sidecar writer poisoned"))?;
                guard.write_all(&frame)
            },
            &upstream_client_writer,
            &upstream_activity,
            &upstream_done_flag,
            Some(&track_transform),
            Some(&defer_close),
        );
        let keep_open_for_replay = !upstream_done_flag.load(Ordering::SeqCst)
            && !upstream_bridge_stop.load(Ordering::SeqCst)
            && upstream_pending
                .lock()
                .map(|pending| !pending.is_empty())
                .unwrap_or(false);
        if keep_open_for_replay {
            // Do not send FIN or a Close frame upstream: leave the WebSocket
            // open while the drain side keeps reading (and discarding) frames.
            upstream_linger.store(true, Ordering::SeqCst);
            let _ = upstream_done.send(());
            return;
        }
        if let Ok(guard) = upstream_sidecar_writer.lock() {
            let _ = guard.shutdown(Shutdown::Write);
        }
        upstream_done_flag.store(true, Ordering::SeqCst);
        let _ = upstream_done.send(());
    });

    let upstream_reader = BufReader::new(sidecar.try_clone()?);
    let client_done = done_tx.clone();
    let client_done_flag = Arc::clone(&done);
    let relay_writer = Arc::clone(&client_writer);
    let relay_activity = Arc::clone(&activity);
    let server_pending = Arc::clone(&pending_permissions);
    let server_linger = Arc::clone(&linger);
    let governance = crate::governance::bridge::GovernanceContext::new(
        crate::governance::bridge::Transport::Sidecar,
        &audit.backend_id,
        audit.root.as_deref(),
    );
    let answer_writer = Arc::clone(&sidecar_writer);
    let answer = move |line: &str| -> io::Result<()> {
        let frame = encode_client_masked_frame(0x1, line.as_bytes())?;
        let mut guard = answer_writer
            .lock()
            .map_err(|_| io::Error::other("sidecar writer poisoned"))?;
        guard.write_all(&frame)?;
        guard.flush()
    };
    let to_client = thread::spawn(move || {
        let _ = relay_server_frames(
            upstream_reader,
            relay_writer,
            relay_activity,
            Some(server_pending),
            Some(server_linger),
            ServerPayloadMode::BundledSidecar,
            &governance,
            Some(&answer),
        );
        client_done_flag.store(true, Ordering::SeqCst);
        let _ = client_done.send(());
    });

    spawn_keepalive(
        Arc::clone(&client_writer),
        Arc::clone(&activity),
        Arc::clone(&done),
        vec![client.try_clone()?, sidecar.try_clone()?],
        None,
        heartbeat_interval,
        heartbeat_timeout,
        Arc::clone(&bridge_stop),
    );

    drop(done_tx);
    let _ = done_rx.recv();
    if linger.load(Ordering::SeqCst)
        && !done.load(Ordering::SeqCst)
        && !bridge_stop.load(Ordering::SeqCst)
    {
        // The WebView went away while a permission request was unanswered.
        // Stop talking to the client, stop the idle watchdog from reaping the
        // silent tunnel, and keep draining the sidecar socket. A reconnecting
        // client loads the session on a fresh connection; goose re-sends the
        // pending request there. Once the grace window ends (or the backend
        // stops) the sidecar connection closes and goose cancels the request.
        // The connection slot is returned now so lingering tunnels cannot
        // exhaust MAX_CONNECTIONS for up to ten minutes.
        slot.release();
        let _ = client.shutdown(Shutdown::Both);
        done.store(true, Ordering::SeqCst);
        let deadline = Instant::now() + SIDECAR_LINGER_TIMEOUT;
        while Instant::now() < deadline
            && !bridge_stop.load(Ordering::SeqCst)
            && !to_client.is_finished()
        {
            thread::sleep(Duration::from_millis(50));
        }
        let _ = sidecar.shutdown(Shutdown::Both);
        let _ = to_upstream.join();
        let _ = to_client.join();
        return Ok(());
    }
    // Whichever side stops first, tear down both directions so the other
    // copy cannot block forever on a half-closed socket.
    done.store(true, Ordering::SeqCst);
    let _ = client.shutdown(Shutdown::Both);
    let _ = sidecar.shutdown(Shutdown::Both);
    let _ = to_upstream.join();
    let _ = to_client.join();
    Ok(())
}

/// Which side ended a stdio tunnel first, so only a real upstream exit is
/// reported as one.
pub(crate) enum TunnelStop {
    Client,
    Upstream,
}

/// Classifies a child-side pump stop (stdout pump, stdin writer). A stop with
/// the shared `done` flag already set is this tunnel being torn down — the
/// watchdog reaped it, or another pump reported first — not the child dying, so
/// it has to stay neutral instead of logging an upstream exit.
pub(crate) fn classify_child_stop(
    done: bool,
    result: io::Result<()>,
) -> (TunnelStop, io::Result<()>) {
    if done {
        (TunnelStop::Client, Ok(()))
    } else {
        (TunnelStop::Upstream, result)
    }
}

/// Classifies a client-side pump stop. A queue overflow or a closed stdin is the
/// child's failure and has to be reported as an upstream exit; anything after
/// the tunnel was already asked to stop is neutral, which is what the sidecar
/// path does when the watchdog closes its sockets.
pub(crate) fn classify_client_stop(
    done: bool,
    result: io::Result<()>,
) -> (TunnelStop, io::Result<()>) {
    if done {
        return (TunnelStop::Client, Ok(()));
    }
    match &result {
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::BrokenPipe
            ) =>
        {
            (TunnelStop::Upstream, result)
        }
        _ => (TunnelStop::Client, result),
    }
}

/// Keeps the child's pipes recoverable: however this tunnel ends, the handles it
/// still owns go back into the slot, so the next connection can re-attach to a
/// child that is still running. Killing the child is the supervisor's job.
pub(crate) struct PipeReservation {
    slot: Arc<Mutex<Option<ChildStdioPipes>>>,
    pipes: Option<ChildStdioPipes>,
}

impl PipeReservation {
    fn take(&mut self) -> Option<ChildStdioPipes> {
        self.pipes.take()
    }
}

impl Drop for PipeReservation {
    fn drop(&mut self) {
        let Some(pipes) = self.pipes.take() else {
            return;
        };
        match self.slot.lock() {
            Ok(mut slot) if slot.is_none() => *slot = Some(pipes),
            Ok(_) => crate::log_warn!("acp-proxy", "stdio upstream pipes were already restored"),
            Err(_) => crate::log_warn!("acp-proxy", "stdio upstream pipe slot was poisoned"),
        }
    }
}

/// Relay for an external stdio agent. A pipe has no HTTP server, so the bridge
/// terminates the WebSocket handshake itself and then pumps one NDJSON line per
/// WebSocket text message in both directions. Nothing here logs payloads: an
/// NDJSON line carries session and prompt content, so diagnostics stay counts
/// and reasons.
#[allow(clippy::too_many_arguments)]
pub(crate) fn relay_child_stdio(
    mut client: TcpStream,
    pipes: &Arc<Mutex<Option<ChildStdioPipes>>>,
    pending: &Arc<Mutex<Vec<u8>>>,
    credentials: Option<&Arc<BridgeCredentialContext>>,
    audit: &BridgeAudit,
    head: &str,
    strip_protocol: Option<&str>,
    heartbeat_interval: Duration,
    heartbeat_timeout: Duration,
    bridge_stop: Arc<AtomicBool>,
) -> io::Result<()> {
    let Some(key) = header_value(head, "sec-websocket-key").filter(|key| is_valid_ws_key(key))
    else {
        return respond_empty(&mut client, 400, "Bad Request");
    };
    // Single tunnel: a second client would steal half of the child's lines.
    let Some(taken) = pipes.lock().ok().and_then(|mut slot| slot.take()) else {
        return respond_empty(&mut client, 503, "Service Unavailable");
    };
    let mut reservation = PipeReservation {
        slot: Arc::clone(pipes),
        pipes: Some(taken),
    };

    let mut response = String::with_capacity(192);
    response.push_str("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ");
    response.push_str(&accept_key(key));
    response.push_str("\r\n");
    // Mirrors `with_subprotocol`: a ticket that arrived as a protocol item is
    // echoed back so the WebView knows it was understood.
    if let Some(protocol) = strip_protocol {
        response.push_str("Sec-WebSocket-Protocol: ");
        response.push_str(protocol);
        response.push_str("\r\n");
    }
    response.push_str("\r\n");
    client.write_all(response.as_bytes())?;
    client.flush()?;
    client.set_read_timeout(Some(TUNNEL_IDLE_TIMEOUT))?;

    // Fallible setup happens while the reservation still holds the pipes.
    let client_writer = Arc::new(Mutex::new(client.try_clone()?));
    let client_reader = client.try_clone()?;
    let watchdog_client = client.try_clone()?;
    let ChildStdioPipes { stdin, stdout } = reservation.take().expect("pipes were reserved above");

    let done = Arc::new(AtomicBool::new(false));
    let activity = Arc::new(Mutex::new(Instant::now()));
    let (stop_tx, stop_rx) = mpsc::channel::<(TunnelStop, io::Result<()>)>();

    // Child stdin writer: one NDJSON line per queued message, and the pipe goes
    // back to the tunnel when the queue closes so a later client can reuse it.
    let (queue_tx, queue_rx) = mpsc::channel::<Vec<u8>>();
    let queued = Arc::new(AtomicUsize::new(0));
    // The writer owns the stdin pipe until it has drained the queue; the main
    // thread hands the stdout pipe over once its pump returns, so recovery does
    // not depend on a slow child finishing inside a fixed timeout on this thread.
    let (stdout_tx, stdout_rx) = mpsc::channel::<Option<std::io::BufReader<std::fs::File>>>();
    let writer_slot = Arc::clone(pipes);
    let writer_queued = Arc::clone(&queued);
    let writer_finish = stop_tx.clone();
    let writer_done = Arc::clone(&done);
    let _stdin_writer = thread::spawn(move || {
        let (stdin, result) = write_child_stdin(stdin, queue_rx, writer_queued);
        if let Err(error) = result {
            let stop = classify_child_stop(writer_done.load(Ordering::SeqCst), Err(error));
            let _ = writer_finish.send(stop);
        }
        // Wait (bounded) for the stdout half. A slow child may still be reading
        // queued lines, so this thread is where recovery happens; the tunnel
        // thread never discards a pipe just because the write took >2s.
        let stdout = stdout_rx.recv_timeout(STDIN_HAND_BACK).ok().flatten();
        match stdout {
            Some(stdout) => {
                // Dropping the reservation restores both pipes into the slot.
                let _recovered = PipeReservation {
                    slot: writer_slot,
                    pipes: Some(ChildStdioPipes { stdin, stdout }),
                };
            }
            None => crate::log_warn!(
                "acp-proxy",
                "stdio upstream stdout was not returned; the child cannot be re-attached"
            ),
        }
    });

    // Child stdout pump: `pipe_has_data` keeps the read interruptible, and the
    // pump hands the pipe back as its join value.
    let queue = WriteQueue {
        sender: queue_tx.clone(),
        queued: Arc::clone(&queued),
    };
    let governance = crate::governance::bridge::GovernanceContext::new(
        crate::governance::bridge::Transport::ChildStdio,
        &audit.backend_id,
        audit.root.as_deref(),
    );
    let answer_queue = queue.clone();
    let answer =
        move |line: &str| -> io::Result<()> { answer_queue.push(line.as_bytes().to_vec()) };
    let stdout_writer = Arc::clone(&client_writer);
    let stdout_activity = Arc::clone(&activity);
    let stdout_done = Arc::clone(&done);
    let stdout_finish = stop_tx.clone();
    let stdout_pending = Arc::clone(pending);
    let stdout_pump = thread::spawn(move || {
        let mut stdout = stdout;
        let result = pump_child_lines(
            &mut stdout,
            &stdout_writer,
            &stdout_done,
            &stdout_activity,
            pipe_has_data,
            &stdout_pending,
            &governance,
            Some(&answer),
        );
        let stop = classify_child_stop(stdout_done.load(Ordering::SeqCst), result);
        let _ = stdout_finish.send(stop);
        stdout
    });

    let reader_writer = Arc::clone(&client_writer);
    let reader_activity = Arc::clone(&activity);
    let reader_done = Arc::clone(&done);
    let reader_finish = stop_tx.clone();
    let credentials = credentials.cloned();
    let audit = audit.clone();
    let client_reader_thread = thread::spawn(move || {
        let mut frames = ClientFrames::new(client_reader);
        let transform = move |line: &str| {
            audit.record_line(line);
            match credentials.as_deref() {
                Some(context) => apply_bridge_credentials(line, context),
                None => Ok(line.to_string()),
            }
        };
        let result = pump_client_frames_with_transform(
            &mut frames,
            &reader_writer,
            &queue,
            &reader_activity,
            &reader_done,
            &transform,
        );
        // A queue overflow or a closed stdin is the child's failure, not the
        // client's: it has to be reported as an upstream exit. A teardown that
        // already happened is neutral.
        let stop = classify_client_stop(reader_done.load(Ordering::SeqCst), result);
        let _ = reader_finish.send(stop);
    });

    spawn_keepalive(
        Arc::clone(&client_writer),
        Arc::clone(&activity),
        Arc::clone(&done),
        vec![watchdog_client],
        None,
        heartbeat_interval,
        heartbeat_timeout,
        bridge_stop,
    );

    drop(stop_tx);
    let (stop, outcome) = stop_rx.recv().unwrap_or((TunnelStop::Client, Ok(())));
    done.store(true, Ordering::SeqCst);
    if matches!(stop, TunnelStop::Upstream) {
        // Say goodbye before the socket closes, so the WebView sees a clean
        // close instead of a reset.
        if let Ok(mut guard) = client_writer.lock() {
            let _ = guard.write_all(&[0x88, 0x00]).and_then(|()| guard.flush());
        }
    }
    let _ = client.shutdown(Shutdown::Both);
    drop(queue_tx);
    let _ = client_reader_thread.join();
    let stdout = stdout_pump.join().ok();
    // Hand the stdout half to the writer thread, which restores both pipes into
    // the slot once the stdin queue has drained (possibly after this tunnel
    // returns). Sending `None` tells it to give up instead of waiting.
    if stdout_tx.send(stdout).is_err() {
        crate::log_warn!(
            "acp-proxy",
            "stdio upstream pipe recovery thread ended early; the child cannot be re-attached"
        );
    }

    match stop {
        TunnelStop::Upstream => Err(match outcome {
            Ok(()) => io::Error::new(io::ErrorKind::BrokenPipe, "stdio upstream exited"),
            Err(error) => io::Error::new(error.kind(), format!("stdio upstream exited: {error}")),
        }),
        TunnelStop::Client => outcome,
    }
}
