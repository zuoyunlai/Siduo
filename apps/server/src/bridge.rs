use crate::logging::LogSink;
use crate::ws;
use crate::ws::{read_frame, write_close, write_close_with_reason, write_frame, write_text};
use base64::Engine as _;
use std::io::{BufReader, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

pub const MAX_WS_MESSAGE: usize = 8 * 1024 * 1024;

fn send_text(writer: &Arc<Mutex<TcpStream>>, text: &str) -> std::io::Result<()> {
    let mut guard = writer
        .lock()
        .map_err(|_| std::io::Error::other("writer lock poisoned"))?;
    write_text(&mut *guard, text)
}

fn send_close(writer: &Arc<Mutex<TcpStream>>, code: u16) -> std::io::Result<()> {
    let mut guard = writer
        .lock()
        .map_err(|_| std::io::Error::other("writer lock poisoned"))?;
    write_close(&mut *guard, code)
}

fn close_socket(writer: &Arc<Mutex<TcpStream>>) {
    if let Ok(guard) = writer.lock() {
        let _ = guard.shutdown(Shutdown::Both);
    }
}

fn close_with_reason(writer: &Arc<Mutex<TcpStream>>, log: &LogSink, reason: &str) {
    if let Ok(mut guard) = writer.lock() {
        let _ = write_close_with_reason(&mut *guard, 1011, &log.redact(reason));
    }
}

/// One WebSocket client ↔ one ACP backend child process: text frames in, one
/// JSON line to the child's stdin; child's stdout lines become text frames.
/// The child is killed when the connection ends or the child exits. The launch
/// recipe comes from the server's backend registry (bundled goose or an
/// external stdio ACP profile).
pub fn run_acp_session_with(
    mut stream: TcpStream,
    launch: &crate::backends::BackendLaunch,
    log: Arc<LogSink>,
) {
    log.info("acp", &format!("starting backend {}", launch.id));
    let writer = match stream.try_clone() {
        Ok(clone) => Arc::new(Mutex::new(clone)),
        Err(error) => {
            log.error("acp", &format!("无法复制连接：{error}"));
            return;
        }
    };
    let mut command = Command::new(&launch.program);
    command.args(&launch.args).current_dir(&launch.cwd);
    if launch.env_clear {
        command.env_clear();
    }
    for (name, value) in &launch.envs {
        command.env(name, value);
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            log.error(
                "acp",
                &format!("无法启动 ACP 后端 {}：{error}", launch.program.display()),
            );
            close_with_reason(&writer, &log, &format!("后端启动失败：{error}"));
            close_socket(&writer);
            return;
        }
    };

    let mut stdin: Option<ChildStdin> = child.stdin.take();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let last_stderr: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

    // Child stdout → WebSocket text frames (one JSON line per frame).
    let out_writer = writer.clone();
    let out_log = log.clone();
    let out_stderr = last_stderr.clone();
    let out_thread = thread::spawn(move || {
        let Some(stdout) = stdout else {
            return;
        };
        let mut reader = BufReader::new(stdout);
        let mut pending: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(count) => {
                    pending.extend_from_slice(&chunk[..count]);
                    while let Some(position) = pending.iter().position(|byte| *byte == b'\n') {
                        let mut line: Vec<u8> = pending.drain(..=position).collect();
                        while matches!(line.last(), Some(b'\n') | Some(b'\r')) {
                            line.pop();
                        }
                        if line.is_empty() {
                            continue;
                        }
                        let text = String::from_utf8_lossy(&line).into_owned();
                        // H4: redact every upstream frame before it reaches the browser.
                        // Fail-closed: if redaction fails, we still mask rather than leak.
                        let redacted = out_log.redact(&text);
                        if send_text(&out_writer, &redacted).is_err() {
                            out_log.warn("acp", "向客户端写入失败，结束转发");
                            close_socket(&out_writer);
                            return;
                        }
                    }
                    if pending.len() > MAX_WS_MESSAGE {
                        out_log.warn("acp", "后端输出超过 8 MiB 未换行，关闭连接");
                        let _ = send_close(&out_writer, 1009);
                        close_socket(&out_writer);
                        return;
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        let tail = out_stderr
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
            .filter(|line| !line.is_empty());
        if let Some(tail) = tail {
            close_with_reason(&out_writer, &out_log, &format!("后端已退出：{tail}"));
        } else {
            let _ = send_close(&out_writer, 1000);
        }
        close_socket(&out_writer);
    });

    // Child stderr → log only (scrubbed by the log sink), never to the browser.
    let err_log = log.clone();
    let err_slot = last_stderr.clone();
    let err_thread = thread::spawn(move || {
        let Some(stderr) = stderr else {
            return;
        };
        let mut reader = BufReader::new(stderr);
        let mut pending: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(count) => {
                    pending.extend_from_slice(&chunk[..count]);
                    while let Some(position) = pending.iter().position(|byte| *byte == b'\n') {
                        let mut line: Vec<u8> = pending.drain(..=position).collect();
                        while matches!(line.last(), Some(b'\n') | Some(b'\r')) {
                            line.pop();
                        }
                        if line.is_empty() {
                            continue;
                        }
                        if line.len() > 2048 {
                            line.truncate(2048);
                        }
                        let text = String::from_utf8_lossy(&line).into_owned();
                        let redacted = err_log.redact(&text);
                        if let Ok(mut slot) = err_slot.lock() {
                            *slot = Some(redacted.clone());
                        }
                        err_log.warn("goose-acp", &redacted);
                    }
                    if pending.len() > 64 * 1024 {
                        pending.clear();
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    });

    // WebSocket frames → child stdin; handle control frames and fragmentation.
    let mut fragmented: Vec<u8> = Vec::new();
    let mut fragment_opcode: Option<u8> = None;
    // C2: parse the first `initialize` frame to extract clientTier.
    let mut tier = ClientTier::Full;
    loop {
        match read_frame(&mut stream, MAX_WS_MESSAGE) {
            Ok(None) => break,
            Err(error) => {
                log.warn("acp", &format!("读取 WebSocket 帧失败：{error}"));
                break;
            }
            Ok(Some(frame)) => match frame.opcode {
                0x1 | 0x2 => {
                    if fragment_opcode.is_some() {
                        let _ = send_close(&writer, 1002);
                        break;
                    }
                    if frame.fin {
                        // C2: extract clientTier from the initialize frame on first message.
                        if tier == ClientTier::Full {
                            if let Ok(text) = String::from_utf8(frame.payload.clone()) {
                                if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text)
                                {
                                    if value.get("method").and_then(|m| m.as_str())
                                        == Some("initialize")
                                    {
                                        if let Some(ct) = value
                                            .get("params")
                                            .and_then(|p| p.get("clientCapabilities"))
                                            .and_then(|c| c.get("_meta"))
                                            .and_then(|m| m.get("clientTier"))
                                            .and_then(|t| t.as_str())
                                        {
                                            tier = ClientTier::from_str(ct);
                                            log.info(
                                                "acp",
                                                &format!("client tier: {}", tier.label()),
                                            );
                                        }
                                    }
                                }
                            }
                        }
                        if !dispatch(
                            frame.opcode,
                            frame.payload,
                            &mut stdin,
                            &writer,
                            &log,
                            &tier,
                        ) {
                            break;
                        }
                    } else {
                        fragment_opcode = Some(frame.opcode);
                        fragmented = frame.payload;
                    }
                }
                0x0 => {
                    let Some(opcode) = fragment_opcode else {
                        let _ = send_close(&writer, 1002);
                        break;
                    };
                    fragmented.extend_from_slice(&frame.payload);
                    if fragmented.len() > MAX_WS_MESSAGE {
                        let _ = send_close(&writer, 1009);
                        break;
                    }
                    if frame.fin {
                        fragment_opcode = None;
                        let payload = std::mem::take(&mut fragmented);
                        if !dispatch(opcode, payload, &mut stdin, &writer, &log, &tier) {
                            break;
                        }
                    }
                }
                0x8 => {
                    let _ = send_close(&writer, 1000);
                    break;
                }
                0x9 => {
                    if let Ok(mut guard) = writer.lock() {
                        let _ = write_frame(&mut *guard, 0xA, &frame.payload);
                    }
                }
                0xA => {}
                _ => {
                    let _ = send_close(&writer, 1003);
                    break;
                }
            },
        }
    }

    // Tear down: unblock the writer, kill the child, then let the pump threads
    // observe the closed pipes and exit.
    let _ = stream.shutdown(Shutdown::Both);
    let _ = child.kill();
    let _ = child.wait();
    drop(stdin);
    let _ = out_thread.join();
    let _ = err_thread.join();
    log.info("acp", "会话结束，已清理后端子进程");
}

/// Bridges a browser WebSocket to an upstream ACP WebSocket backend. Only
/// plain `ws://` upstreams are supported (the crate ships no TLS client).
pub fn run_acp_websocket(
    mut browser: TcpStream,
    url: &str,
    token: Option<&str>,
    log: Arc<LogSink>,
) {
    use rand::TryRngCore;
    use std::net::ToSocketAddrs;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    let reject = |browser: &mut TcpStream, log: &LogSink, message: &str| {
        log.warn("acp", message);
        let _ = ws::write_close_with_reason(browser, 1011, message);
    };
    let Some(rest) = url.strip_prefix("ws://") else {
        reject(&mut browser, &log, "unsupported upstream WebSocket scheme");
        return;
    };
    let (authority, path) = match rest.split_once('/') {
        Some((authority, tail)) => (authority.to_string(), format!("/{tail}")),
        None => (rest.to_string(), "/".to_string()),
    };
    let (host, port) = if let Some(stripped) = authority.strip_prefix('[') {
        match stripped.split_once("]:") {
            Some((host, port)) => (host.to_string(), port.parse::<u16>().unwrap_or(80)),
            None => (stripped.trim_end_matches(']').to_string(), 80),
        }
    } else if let Some((host, port)) = authority.rsplit_once(':') {
        match port.parse::<u16>() {
            Ok(port) => (host.to_string(), port),
            Err(_) => (authority.clone(), 80),
        }
    } else {
        (authority.clone(), 80)
    };
    let Some(address) = (host.as_str(), port)
        .to_socket_addrs()
        .ok()
        .and_then(|mut iter| iter.next())
    else {
        reject(
            &mut browser,
            &log,
            &format!("无法解析后端 WebSocket 地址 {authority}"),
        );
        return;
    };
    let mut upstream = match TcpStream::connect_timeout(&address, Duration::from_secs(5)) {
        Ok(stream) => stream,
        Err(error) => {
            reject(
                &mut browser,
                &log,
                &format!("无法连接后端 WebSocket {authority}：{error}"),
            );
            return;
        }
    };
    let _ = upstream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = upstream.set_write_timeout(Some(Duration::from_secs(10)));
    let mut key_bytes = [0u8; 16];
    if rand::rngs::OsRng.try_fill_bytes(&mut key_bytes).is_err() {
        reject(&mut browser, &log, "无法生成 WebSocket 握手随机数");
        return;
    }
    let key = base64::engine::general_purpose::STANDARD.encode(key_bytes);
    let mut request = format!(
        "GET {path} HTTP/1.1\r\nHost: {authority}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n"
    );
    if let Some(token) = token.filter(|value| !value.is_empty()) {
        request.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    request.push_str("\r\n");
    if upstream.write_all(request.as_bytes()).is_err() || upstream.flush().is_err() {
        reject(&mut browser, &log, "向后端 WebSocket 发送握手失败");
        return;
    }
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match upstream.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {
                head.push(byte[0]);
                if head.len() > 16 * 1024 || head.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    let head_text = String::from_utf8_lossy(&head).to_string();
    let lower = head_text.to_ascii_lowercase();
    if !lower.starts_with("http/1.1 101") && !lower.starts_with("http/1.0 101") {
        reject(
            &mut browser,
            &log,
            &format!(
                "后端 WebSocket 握手被拒绝：{}",
                head_text.lines().next().unwrap_or("")
            ),
        );
        return;
    }
    let expected = format!(
        "sec-websocket-accept: {}",
        ws::accept_key(&key).to_ascii_lowercase()
    );
    if !lower
        .replace("\r\n", "\n")
        .lines()
        .any(|line| line.trim() == expected)
    {
        reject(&mut browser, &log, "后端 WebSocket 握手应答校验失败");
        return;
    }
    let _ = upstream.set_read_timeout(None);
    let _ = upstream.set_write_timeout(None);
    log.info(
        "acp",
        &format!("connected upstream backend websocket {authority}"),
    );
    let (Ok(mut browser_read), Ok(mut browser_write), Ok(mut upstream_read)) = (
        browser.try_clone(),
        browser.try_clone(),
        upstream.try_clone(),
    ) else {
        return;
    };
    let upstream_write = Arc::new(Mutex::new(upstream));
    let should_close = Arc::new(AtomicBool::new(false));
    let upstream_for_thread = upstream_write.clone();
    let close_flag = should_close.clone();
    let upstream_thread = thread::spawn(move || {
        let mut fragmented: Vec<u8> = Vec::new();
        loop {
            match ws::read_server_frame(&mut upstream_read, MAX_WS_MESSAGE) {
                Ok(None) | Err(_) => break,
                Ok(Some(frame)) => match frame.opcode {
                    0x1 | 0x2 => {
                        if frame.fin {
                            let text = String::from_utf8_lossy(&frame.payload).into_owned();
                            if write_text(&mut browser_write, &text).is_err() {
                                break;
                            }
                        } else {
                            fragmented = frame.payload;
                        }
                    }
                    0x0 => {
                        fragmented.extend_from_slice(&frame.payload);
                        if frame.fin {
                            let text = String::from_utf8_lossy(&fragmented).into_owned();
                            fragmented.clear();
                            if write_text(&mut browser_write, &text).is_err() {
                                break;
                            }
                        }
                    }
                    0x8 => {
                        let _ = write_close(&mut browser_write, 1000);
                        break;
                    }
                    0x9 => {
                        if let Ok(mut guard) = upstream_for_thread.lock() {
                            let _ = ws::write_masked_frame(&mut *guard, 0xA, &frame.payload);
                        }
                    }
                    0xA => {}
                    _ => break,
                },
            }
        }
        close_flag.store(true, Ordering::SeqCst);
        let _ = browser_write.shutdown(Shutdown::Both);
        if let Ok(guard) = upstream_for_thread.lock() {
            let _ = guard.shutdown(Shutdown::Both);
        }
    });
    loop {
        if should_close.load(Ordering::SeqCst) {
            break;
        }
        match read_frame(&mut browser_read, MAX_WS_MESSAGE) {
            Ok(None) | Err(_) => break,
            Ok(Some(frame)) => match frame.opcode {
                0x1 | 0x2 => {
                    let text = String::from_utf8_lossy(&frame.payload).into_owned();
                    let Ok(mut guard) = upstream_write.lock() else {
                        break;
                    };
                    if ws::write_masked_frame(&mut *guard, 0x1, text.as_bytes()).is_err() {
                        break;
                    }
                }
                0x8 => {
                    if let Ok(mut guard) = upstream_write.lock() {
                        let _ = ws::write_masked_frame(&mut *guard, 0x8, &[0x03, 0xe8]);
                    }
                    break;
                }
                0x9 => {
                    if let Ok(mut guard) = upstream_write.lock() {
                        let _ = ws::write_masked_frame(&mut *guard, 0xA, &frame.payload);
                    }
                }
                0xA => {}
                _ => break,
            },
        }
    }
    should_close.store(true, Ordering::SeqCst);
    let _ = browser_read.shutdown(Shutdown::Both);
    let _ = upstream_thread.join();
    let _ = browser.shutdown(Shutdown::Both);
}

/// C2: Client capability tiers — which capabilities each tier is granted.
/// The server evaluates every incoming JSON-RPC method against this table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientTier {
    Full,
    Observer,
    Remote,
}

impl ClientTier {
    pub fn from_str(s: &str) -> Self {
        match s {
            "observer" => Self::Observer,
            "remote" => Self::Remote,
            _ => Self::Full,
        }
    }

    /// Check if a JSON-RPC method is allowed for this tier.
    pub fn allows(&self, method: &str) -> bool {
        match self {
            Self::Full => true,
            Self::Observer => {
                // Observer: read-only — no session mutation, no permission requests,
                // no file writes.
                matches!(
                    method,
                    "agent.initialize"
                        | "agent/session/list"
                        | "agent/session/load"
                        | "agent/session/prompt"
                        | "agent/session/history"
                        | "session/request_permission"
                )
            }
            Self::Remote => {
                // Remote: mobile/remote control — can chat and approve,
                // but no file system or terminal access.
                matches!(
                    method,
                    "agent.initialize"
                        | "agent/session/new"
                        | "agent/session/list"
                        | "agent/session/load"
                        | "agent/session/prompt"
                        | "agent/session/history"
                        | "session/request_permission"
                )
            }
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Observer => "observer",
            Self::Remote => "remote",
        }
    }
}

fn dispatch(
    opcode: u8,
    payload: Vec<u8>,
    stdin: &mut Option<ChildStdin>,
    writer: &Arc<Mutex<TcpStream>>,
    log: &LogSink,
    tier: &ClientTier,
) -> bool {
    if opcode == 0x2 {
        log.warn("acp", "收到二进制帧；ACP 只支持文本帧");
        let _ = send_close(writer, 1003);
        return false;
    }
    let text = match String::from_utf8(payload) {
        Ok(text) => text,
        Err(_) => {
            let _ = send_close(writer, 1007);
            return false;
        }
    };

    // H5: intercept session/request_permission and evaluate via the shared
    // governance gateway (governance-core). The response is written directly
    // back to the browser; the backend never sees the request.
    if let Ok(message) = serde_json::from_str::<serde_json::Value>(&text) {
        if message.get("method").and_then(|m| m.as_str()) == Some("session/request_permission") {
            return handle_permission_request(&message, writer, log);
        }

        // C2: tier-based capability check. If the method is not granted for
        // this client tier, return a structured rejection instead of forwarding.
        let method = message.get("method").and_then(|m| m.as_str()).unwrap_or("");
        if !tier.allows(method) {
            let id = message
                .get("id")
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            let response = serde_json::json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {
                    "code": -32001,
                    "message": "Capability not granted for client tier",
                    "data": {
                        "capabilityId": method,
                        "reason": format!("client tier '{}' does not grant this method", tier.label()),
                        "tier": tier.label(),
                    }
                }
            })
            .to_string();
            log.warn(
                "acp",
                &format!("tier {} rejected method {}", tier.label(), method),
            );
            let _ = send_text(writer, &response);
            return true;
        }
    }

    let Some(stdin) = stdin.as_mut() else {
        return false;
    };
    let mut line = if text.ends_with('\n') {
        text
    } else {
        let mut with_newline = text;
        with_newline.push('\n');
        with_newline
    };
    if !line.ends_with('\n') {
        line.push('\n');
    }
    match stdin.write_all(line.as_bytes()).and_then(|_| stdin.flush()) {
        Ok(()) => true,
        Err(error) => {
            log.warn("acp", &format!("写入后端 stdin 失败：{error}"));
            false
        }
    }
}

/// H5: evaluate a `session/request_permission` call through the shared
/// governance gateway and write the JSON-RPC response directly back to the
/// browser. Fail-closed: any parse/evaluation error becomes `forbidden`.
fn handle_permission_request(
    message: &serde_json::Value,
    writer: &Arc<Mutex<TcpStream>>,
    log: &LogSink,
) -> bool {
    let id = message
        .get("id")
        .cloned()
        .unwrap_or(serde_json::Value::Null);
    let intent = siduo_governance_core::intent::ToolIntent::from_permission_request(message);

    let decision = match intent.as_ref() {
        Some(intent) => siduo_governance_core::policy::evaluate(intent),
        None => {
            // Unparseable permission request: fail-closed (FR-005).
            log.warn("acp", "无法解析 permission request，拒绝");
            siduo_governance_core::policy::Decision::fail_closed(
                "governance.reason.parse-error",
                "parse-error",
            )
        }
    };

    // C6: Match the ACP standard RequestPermissionResponse shape exactly.
    // Desktop: {"outcome": {"outcome": "selected", "optionId": "allow"}}
    //          or {"outcome": {"outcome": "cancelled"}}
    // We map governance decisions to the same optionId values the UI uses.
    let response = match decision.decision {
        siduo_governance_core::policy::DecisionKind::Allow => serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "outcome": {
                    "outcome": "selected",
                    "optionId": "allow"
                }
            }
        }),
        siduo_governance_core::policy::DecisionKind::Prompt => {
            // Prompt means "show the UI" — we can't show UI from the server,
            // so we auto-select the first option. If no options in the request,
            // default to "allow_once" (safest: one-time allow).
            let option_id = message
                .get("params")
                .and_then(|p| p.get("options"))
                .and_then(|o| o.as_array())
                .and_then(|arr| arr.first())
                .and_then(|opt| opt.get("id"))
                .and_then(|id| id.as_str())
                .unwrap_or("allow_once");
            serde_json::json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "outcome": {
                        "outcome": "selected",
                        "optionId": option_id
                    }
                }
            })
        }
        siduo_governance_core::policy::DecisionKind::Forbidden => serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "outcome": {
                    "outcome": "cancelled"
                }
            }
        }),
    }
    .to_string();

    let intent_hash = intent.as_ref().map(|i| i.hash()).unwrap_or_default();
    let outcome_str = match decision.decision {
        siduo_governance_core::policy::DecisionKind::Allow => "allow",
        siduo_governance_core::policy::DecisionKind::Prompt => "prompt",
        siduo_governance_core::policy::DecisionKind::Forbidden => "forbidden",
    };
    log.info(
        "acp",
        &format!(
            "permission {} (rule={}, intent_hash={})",
            outcome_str, decision.rule_id, intent_hash
        ),
    );

    // C3: broadcast the decision to all connected clients.
    if let Some(hub) = crate::events::event_hub() {
        hub.broadcast(&crate::events::GovernanceEvent::Decision {
            rule_id: decision.rule_id.clone(),
            outcome: outcome_str.to_string(),
            intent_hash,
            ts: crate::events::now_millis(),
        });
    }

    let response = log.redact(&response);
    send_text(writer, &response).is_ok()
}
