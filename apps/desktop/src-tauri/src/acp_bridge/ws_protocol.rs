//! WebSocket framing, handshake and NDJSON codec helpers for the ACP bridge.

pub(crate) use super::payload_policy::{
    lift_subagent_task, note_server_permission_request, transform_server_payload, ServerPayloadMode,
};
use super::*;
use rand::RngCore;
use sha1::{Digest, Sha1 as Sha1Hasher};
use std::collections::HashSet;

/// Where one remote frame ends, for a relay that forwards raw bytes rather than
/// whole frames. A WebSocket control frame may be injected between frames, but
/// never inside one, so the heartbeat ping consults this before writing; the
/// relay updates it while it holds the client writer's lock.
#[derive(Default)]
pub(crate) struct FrameBoundary {
    /// Payload bytes of the current frame that have not been relayed yet.
    remaining: u64,
    /// Accumulates a frame header: two bytes, plus two or eight for a long
    /// length. Remote frames are unmasked, so there is no mask here.
    header: [u8; 10],
    header_len: usize,
}

impl FrameBoundary {
    pub(crate) fn between_frames(&self) -> bool {
        self.remaining == 0 && self.header_len == 0
    }

    /// Accounts for `data` as it was written to the client.
    pub(crate) fn feed(&mut self, data: &[u8]) {
        let mut index = 0;
        while index < data.len() {
            if self.remaining > 0 {
                let available = (data.len() - index) as u64;
                let take = self.remaining.min(available);
                self.remaining -= take;
                index += take as usize;
                continue;
            }
            self.header[self.header_len] = data[index];
            self.header_len += 1;
            index += 1;
            let length_code = if self.header_len >= 2 {
                self.header[1] & 0x7f
            } else {
                continue;
            };
            let complete = match self.header_len {
                2 => length_code < 126,
                4 => length_code == 126,
                10 => length_code == 127,
                _ => false,
            };
            if complete {
                self.remaining = match length_code {
                    126 => u16::from_be_bytes([self.header[2], self.header[3]]) as u64,
                    // A set top bit is a protocol error the client will report;
                    // until then the stream is simply never between frames.
                    127 => u64::from_be_bytes(
                        self.header[2..10].try_into().expect("eight length bytes"),
                    ),
                    short => short as u64,
                };
                self.header_len = 0;
            }
        }
    }
}

/// Bounded client → remote buffer for the TLS tunnel. Only the client pump
/// pushes and only the downstream pump takes, so the check-and-add is exact
/// without holding the lock across both steps — the same reasoning the stdio
/// queue uses.
#[derive(Default)]
pub(crate) struct ByteQueue {
    bytes: Mutex<Vec<u8>>,
    queued: AtomicUsize,
}

impl ByteQueue {
    pub(crate) fn push(&self, data: &[u8]) -> io::Result<()> {
        let previous = self.queued.load(Ordering::SeqCst);
        if previous.saturating_add(data.len()) > MAX_REMOTE_QUEUE {
            return Err(invalid_data("remote upstream write queue exceeded 4 MiB"));
        }
        self.queued.fetch_add(data.len(), Ordering::SeqCst);
        match self.bytes.lock() {
            Ok(mut bytes) => {
                bytes.extend_from_slice(data);
                Ok(())
            }
            Err(_) => {
                self.queued.fetch_sub(data.len(), Ordering::SeqCst);
                Err(io::Error::other("remote upstream write queue poisoned"))
            }
        }
    }

    pub(crate) fn take(&self) -> Vec<u8> {
        match self.bytes.lock() {
            Ok(mut bytes) => std::mem::take(&mut *bytes),
            Err(_) => Vec::new(),
        }
    }

    /// Returns the room of bytes that actually reached the remote.
    pub(crate) fn written(&self, len: usize) {
        self.queued.fetch_sub(len, Ordering::SeqCst);
    }
}

/// Cap on one server message reassembled from WebSocket fragments. A
/// connection that grows a fragmented message past this is torn down, so a
/// remote peer cannot make the bridge buffer without bound (FR-013).
pub(crate) const MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;

/// The kind of data message whose frames currently span fragments. Text is
/// accumulated for display redaction; binary is only tracked so its
/// continuation frames are never mistaken for text.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FragmentedKind {
    Text,
    Binary,
}

fn check_message_size(current: usize, add: usize) -> io::Result<()> {
    current
        .checked_add(add)
        .filter(|total| *total <= MAX_MESSAGE_BYTES)
        .map(|_| ())
        .ok_or_else(|| invalid_data("websocket fragmented message exceeds 16 MiB"))
}

/// Reassembles unmasked server→client WebSocket frames from arbitrary read
/// chunks, applying display redaction to complete text messages (ADR 0008).
/// Fragmented text accumulates until its FIN frame; control frames pass
/// through unchanged and in order in between; binary fragments keep their raw
/// frames. The caller writes the returned frames under the client-writer lock
/// and feeds each written frame to [`FrameBoundary`], so the heartbeat never
/// lands inside a frame and incomplete frames are not forwarded early.
#[derive(Default)]
pub(crate) struct ServerFrameRedactor {
    pending: Vec<u8>,
    /// Data message whose frames are being reassembled, if any.
    fragmented: Option<FragmentedKind>,
    /// Payload accumulated for a fragmented text message in progress.
    text: Vec<u8>,
    /// Adjudication scope for `session/request_permission`. Only a tunnel that
    /// passed an upstream answer channel gets `Screening::Answer`; every other
    /// remote/stdio tunnel is annotated instead.
    governance: Option<crate::governance::bridge::GovernanceContext>,
    /// Answers the bridge produced while reassembling frames. The pump drains
    /// them after each `feed` and writes them upstream, because only it holds the
    /// remote writer.
    answers: Vec<String>,
}

/// What a complete server text message becomes after adjudication.
enum TextAction {
    /// Forward the bytes as received.
    Keep,
    /// Forward this replacement (redacted or annotated) payload.
    Replace(Vec<u8>),
    /// The bridge answered upstream itself; nothing goes to the client.
    Swallow,
}

impl ServerFrameRedactor {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Attaches the governance scope; complete permission requests are then
    /// screened (annotated or answered) before they reach the client.
    pub(crate) fn with_governance(
        mut self,
        governance: crate::governance::bridge::GovernanceContext,
    ) -> Self {
        self.governance = Some(governance);
        self
    }

    /// Answers produced by the last `feed` calls, newest last. Writing them
    /// upstream is the pump's job.
    pub(crate) fn take_answers(&mut self) -> Vec<String> {
        std::mem::take(&mut self.answers)
    }

    /// Display redaction plus a governance rewrite/answer, when one applies.
    fn adjudicate(&mut self, payload: &[u8]) -> TextAction {
        let redacted = transform_server_payload(payload);
        let Some(governance) = self.governance.as_ref() else {
            return match redacted {
                Some(bytes) => TextAction::Replace(bytes),
                None => TextAction::Keep,
            };
        };
        let effective = redacted.as_deref().unwrap_or(payload);
        let Ok(text) = std::str::from_utf8(effective) else {
            return match redacted {
                Some(bytes) => TextAction::Replace(bytes),
                None => TextAction::Keep,
            };
        };
        match governance.screen(text) {
            crate::governance::bridge::Screening::Rewrite(rewritten) => {
                TextAction::Replace(rewritten.into_bytes())
            }
            crate::governance::bridge::Screening::Answer { answer, forward } => {
                self.answers.push(answer);
                match forward {
                    Some(line) => TextAction::Replace(line.into_bytes()),
                    None => TextAction::Swallow,
                }
            }
            crate::governance::bridge::Screening::None => match redacted {
                Some(bytes) => TextAction::Replace(bytes),
                None => TextAction::Keep,
            },
        }
    }

    /// Re-encodes one complete text message as a single FIN text frame after
    /// display redaction, whether or not the payload changed. `None` means the
    /// bridge answered the request itself.
    fn encode_text(&mut self, payload: &[u8]) -> io::Result<Option<Vec<u8>>> {
        let replacement = match self.adjudicate(payload) {
            TextAction::Keep => None,
            TextAction::Replace(bytes) => Some(bytes),
            TextAction::Swallow => return Ok(None),
        };
        let effective = replacement.as_deref().unwrap_or(payload);
        let mut encoded = Vec::with_capacity(effective.len() + 10);
        write_server_text_frame(&mut encoded, effective)?;
        Ok(Some(encoded))
    }

    /// Drops buffered bytes and reassembly state when a connection fails or a
    /// fragmented message exceeds [`MAX_MESSAGE_BYTES`].
    fn reset(&mut self) {
        self.pending = Vec::new();
        self.text = Vec::new();
        self.fragmented = None;
    }

    pub(crate) fn feed(&mut self, data: &[u8]) -> io::Result<Vec<Vec<u8>>> {
        match self.feed_inner(data) {
            Ok(frames) => Ok(frames),
            Err(error) => {
                self.reset();
                Err(error)
            }
        }
    }

    fn feed_inner(&mut self, data: &[u8]) -> io::Result<Vec<Vec<u8>>> {
        const MAX_FRAME: u64 = 64 * 1024 * 1024;
        self.pending.extend_from_slice(data);
        let mut out = Vec::new();
        loop {
            if self.pending.len() < 2 {
                break;
            }
            let first = self.pending[0];
            let second = self.pending[1];
            if first & 0x70 != 0 {
                return Err(invalid_data("server frame sets reserved bits"));
            }
            let opcode = first & 0x0f;
            let fin = first & 0x80 != 0;
            let length_code = second & 0x7f;
            if second & 0x80 != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "masked server frame",
                ));
            }
            let header_len = match length_code {
                126 => 4,
                127 => 10,
                _ => 2,
            };
            if self.pending.len() < header_len {
                break;
            }
            let payload_len: u64 = match length_code {
                126 => u16::from_be_bytes([self.pending[2], self.pending[3]]) as u64,
                127 => {
                    u64::from_be_bytes(self.pending[2..10].try_into().expect("eight length bytes"))
                }
                short => short as u64,
            };
            // RFC 6455 §5.5: control frames are never fragmented and carry at
            // most 125 bytes. Enforcing it here keeps a remote from making the
            // bridge buffer a 64 MiB "control" frame.
            if opcode >= 0x8 && (!fin || payload_len > 125) {
                return Err(invalid_data(
                    "server control frame is fragmented or oversized",
                ));
            }
            // Data frames share the 16 MiB message budget with fragmented
            // messages; a single frame cannot exceed it either, so 32
            // connections cannot each buffer a 64 MiB frame at once.
            let data_frame = matches!(opcode, 0x0..=0x2);
            if payload_len > MAX_FRAME || data_frame && payload_len > MAX_MESSAGE_BYTES as u64 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "websocket frame too large",
                ));
            }
            let total = header_len + payload_len as usize;
            if self.pending.len() < total {
                break;
            }
            let frame: Vec<u8> = self.pending.drain(..total).collect();
            let payload = &frame[header_len..];
            match opcode {
                0x0 => match self.fragmented {
                    Some(FragmentedKind::Text) => {
                        check_message_size(self.text.len(), payload.len())?;
                        self.text.extend_from_slice(payload);
                        if fin {
                            self.fragmented = None;
                            let complete = std::mem::take(&mut self.text);
                            if let Some(encoded) = self.encode_text(&complete)? {
                                out.push(encoded);
                            }
                        }
                    }
                    Some(FragmentedKind::Binary) => {
                        out.push(frame);
                        if fin {
                            self.fragmented = None;
                        }
                    }
                    None => {
                        return Err(invalid_data(
                            "websocket continuation frame without a fragmented message",
                        ));
                    }
                },
                0x1 => {
                    if self.fragmented.is_some() {
                        return Err(invalid_data(
                            "websocket data frame started while a fragmented message is open",
                        ));
                    }
                    if fin {
                        // External upstreams (remote/stdio) never get the
                        // bundled-sidecar deep-contract injection.
                        match self.adjudicate(payload) {
                            TextAction::Keep => out.push(frame),
                            TextAction::Replace(bytes) => {
                                let mut encoded = Vec::with_capacity(bytes.len() + 10);
                                write_server_text_frame(&mut encoded, &bytes)?;
                                out.push(encoded);
                            }
                            TextAction::Swallow => {}
                        }
                    } else {
                        check_message_size(0, payload.len())?;
                        self.text.clear();
                        self.text.extend_from_slice(payload);
                        self.fragmented = Some(FragmentedKind::Text);
                    }
                }
                0x2 => {
                    if self.fragmented.is_some() {
                        return Err(invalid_data(
                            "websocket data frame started while a fragmented message is open",
                        ));
                    }
                    out.push(frame);
                    if !fin {
                        self.fragmented = Some(FragmentedKind::Binary);
                    }
                }
                // Control frames (close/ping/pong) go out at once, in order,
                // without touching the message being reassembled; reserved
                // opcodes keep the old raw pass-through.
                _ => out.push(frame),
            }
        }
        Ok(out)
    }
}

/// Server→client relay for the plaintext remote upstream, redacting text
/// frames while preserving control frames, under the client writer's lock
/// because the heartbeat pings share it.
pub(crate) fn pump_server_frames_redacted<R: Read, W: Write>(
    reader: &mut R,
    writer: &Mutex<W>,
    boundary: &Mutex<FrameBoundary>,
    activity: &Mutex<Instant>,
    stop: &AtomicBool,
    governance: &crate::governance::bridge::GovernanceContext,
    answer: Option<UpstreamAnswer<'_>>,
) -> io::Result<()> {
    let mut buffer = [0u8; 8192];
    let mut redactor = ServerFrameRedactor::new().with_governance(governance.clone());
    loop {
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        let read = match reader.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(read) => read,
            // A quiet remote is not an error: the read timeout is the poll.
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) =>
            {
                continue
            }
            Err(_) if stop.load(Ordering::SeqCst) => return Ok(()),
            Err(error) => return Err(error),
        };
        let frames = redactor.feed(&buffer[..read])?;
        // The bridge answers a `forbidden` decision itself when the tunnel owns a
        // writer to the remote; the request never reaches the client.
        if let Err(error) = write_governance_answers(&mut redactor, answer) {
            crate::log_warn!(
                "acp-proxy",
                "governance answer could not be written upstream: {error}"
            );
        }
        // Any bytes from the remote count as activity, even before a frame is
        // complete; otherwise a slow large frame could trip the idle watchdog.
        if let Ok(mut last) = activity.lock() {
            *last = Instant::now();
        }
        if frames.is_empty() {
            continue;
        }
        let mut guard = writer
            .lock()
            .map_err(|_| io::Error::other("client writer poisoned"))?;
        for frame in &frames {
            guard.write_all(frame)?;
            // Tracked under the writer's lock, which the ping thread also holds
            // before it writes: a heartbeat never lands inside this frame.
            if let Ok(mut boundary) = boundary.lock() {
                boundary.feed(frame);
            }
        }
        guard.flush()?;
        drop(guard);
    }
}

/// Whether the client's header lines can be forwarded as written. `lines()`
/// already removes the CRLF that ends each line, so a control byte still left in
/// a line is a bare one: written upstream it would begin a line the client never
/// sent, which is response splitting. Every control is refused, tab included —
/// the bridge cannot tell RFC-valid whitespace from a smuggle, and no client of
/// this loopback bridge needs a raw tab in a head.
pub(crate) fn forwarded_head_is_control_free(head: &str) -> bool {
    head.lines()
        .skip(1)
        .all(|line| !line.chars().any(char::is_control))
}

/// Builds the downstream upgrade from the client's own head. The client's
/// `Sec-WebSocket-Key` has to survive, because the remote's accept is computed
/// for it; the bridge's authority replaces the loopback one; and the token is
/// the only thing added. The ticket never leaves the loopback bridge, so every
/// `siduo-ticket.*` protocol item is dropped, and a client-supplied
/// `Authorization` is replaced rather than duplicated.
///
/// Lines are copied verbatim here, so the caller has already refused a head that
/// is not control free: no copy can add a line, and the single `Authorization`
/// written below stays the first and only one.
pub(crate) fn build_remote_head(
    head: &str,
    target: &RemoteWsTarget,
    token: Option<&str>,
) -> String {
    const TICKET_PREFIX: &str = "siduo-ticket.";
    let mut request = String::with_capacity(head.len() + 64);
    request.push_str("GET ");
    request.push_str(&target.path_and_query);
    request.push_str(" HTTP/1.1\r\n");
    for line in head.lines().skip(1) {
        if line.is_empty() {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("host:") {
            request.push_str(&format!("Host: {}\r\n", target.host_header()));
        } else if lower.starts_with("authorization:") {
            continue;
        } else if lower.starts_with("sec-websocket-extensions:")
            || lower.starts_with("origin:")
            || lower.starts_with("cookie:")
            || lower.starts_with("proxy-authorization:")
        {
            // Browser-only or local-session headers must not cross the bridge:
            // forwarding the WebView's extension offer would let the remote
            // negotiate permessage-deflate (compressed frames would bypass text
            // redaction), and its Origin/Cookie belong to the loopback hop.
            continue;
        } else if lower.starts_with("sec-websocket-protocol:") {
            let (_, value) = line.split_once(':').unwrap_or_default();
            let kept: Vec<&str> = value
                .split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty() && !item.starts_with(TICKET_PREFIX))
                .collect();
            if !kept.is_empty() {
                request.push_str(&format!("Sec-WebSocket-Protocol: {}\r\n", kept.join(", ")));
            }
        } else {
            request.push_str(line);
            request.push_str("\r\n");
        }
    }
    if let Some(token) = token {
        request.push_str("Authorization: Bearer ");
        request.push_str(token);
        request.push_str("\r\n");
    }
    request.push_str("\r\n");
    request
}

/// Outcome of one downstream WebSocket upgrade attempt.
pub(crate) enum RemoteUpgrade {
    /// The remote switched protocols and the caller owns the tunnel.
    Switched,
    /// A non-101 answer was relayed to the client; carries its HTTP status
    /// when the answer was an HTTP response.
    Rejected(Option<u16>),
}

/// Sends the downstream upgrade and reads the answer.
pub(crate) fn remote_upgrade<S: Read + Write>(
    client: &mut TcpStream,
    stream: &mut S,
    target: &RemoteWsTarget,
    token: Option<&str>,
    head: &str,
    strip_protocol: Option<&str>,
) -> io::Result<RemoteUpgrade> {
    let request = build_remote_head(head, target, token);
    stream.write_all(request.as_bytes())?;
    stream.flush()?;
    let response = read_head_stream(stream)?;
    let status = head_status(&response);
    if status == Some(101) {
        // The WebView requested `siduo-ticket.<...>` as its only subprotocol.
        // That item is stripped from the request the remote sees, so the remote
        // cannot echo it back; without a matching protocol in the 101 the
        // browser rejects the handshake. Re-insert it (and drop any protocol the
        // remote picked) before forwarding the head.
        let response_text = String::from_utf8_lossy(&response);
        let rewritten = match strip_protocol {
            Some(protocol) => with_subprotocol(&response_text, protocol),
            None => response_text.into_owned(),
        };
        client.write_all(rewritten.as_bytes())?;
        client.flush()?;
        return Ok(RemoteUpgrade::Switched);
    }
    client.write_all(&response)?;
    let mut body = (&mut *stream).take(MAX_REMOTE_BODY as u64);
    let _ = io::copy(&mut body, client);
    let _ = client.flush();
    Ok(RemoteUpgrade::Rejected(status))
}

/// Reads one HTTP head from a stream that cannot be peeked — a `rustls` stream
/// in particular — one byte at a time, so the tunnel that follows loses nothing
/// to a buffered over-read. Heads are small and this runs once per connection.
pub(crate) fn read_head_stream<R: Read>(stream: &mut R) -> io::Result<Vec<u8>> {
    let mut head = Vec::with_capacity(512);
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte)? == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "remote upstream closed during the handshake",
            ));
        }
        head.push(byte[0]);
        if head.len() > MAX_HEAD {
            return Err(invalid_data("remote upstream response head too large"));
        }
    }
    Ok(head)
}

/// The status code of a response head, or `None` when it is not an HTTP one.
pub(crate) fn head_status(head: &[u8]) -> Option<u16> {
    let text = String::from_utf8_lossy(head);
    text.lines().next()?.split_whitespace().nth(1)?.parse().ok()
}

/// Encodes one masked client-to-server frame (single FIN frame) so the bridge
/// can forward client WebSocket frames upstream after re-framing transformed
/// payloads (P2 T029 sidecar/RemoteWs paths).
pub(crate) fn encode_client_masked_frame(opcode: u8, payload: &[u8]) -> io::Result<Vec<u8>> {
    let length = payload.len();
    if length > MAX_STDIO_MESSAGE {
        return Err(invalid_data("client message exceeds 8 MiB"));
    }
    let mut out = Vec::with_capacity(length + 14);
    out.push(0x80 | (opcode & 0x0f));
    if length < 126 {
        out.push(0x80 | length as u8);
    } else if length <= u16::MAX as usize {
        out.push(0x80 | 126);
        out.extend_from_slice(&(length as u16).to_be_bytes());
    } else {
        out.push(0x80 | 127);
        out.extend_from_slice(&(length as u64).to_be_bytes());
    }
    let mut mask = [0u8; 4];
    rand::rng().fill_bytes(&mut mask);
    out.extend_from_slice(&mask);
    for (index, byte) in payload.iter().enumerate() {
        out.push(byte ^ mask[index % 4]);
    }
    Ok(out)
}

pub(crate) fn write_server_text_frame(writer: &mut impl Write, payload: &[u8]) -> io::Result<()> {
    let length = payload.len();
    if length < 126 {
        writer.write_all(&[0x81, length as u8])?;
    } else if length <= u16::MAX as usize {
        writer.write_all(&[0x81, 126, (length >> 8) as u8, length as u8])?;
    } else {
        writer.write_all(&[0x81, 127])?;
        writer.write_all(&(length as u64).to_be_bytes())?;
    }
    writer.write_all(payload)
}

pub(crate) fn write_server_control_frame(
    writer: &mut impl Write,
    opcode: u8,
    payload: &[u8],
) -> io::Result<()> {
    if payload.len() > 125 {
        return Err(invalid_data("control frame payload exceeds 125 bytes"));
    }
    writer.write_all(&[0x80 | opcode, payload.len() as u8])?;
    writer.write_all(payload)
}

pub(crate) type UpstreamAnswer<'a> = &'a (dyn Fn(&str) -> io::Result<()> + Send + Sync);

/// Writes every answer the redactor produced while reassembling frames. A
/// tunnel without an upstream channel is a programming error: the bridge only
/// answers for transports whose writer it owns.
fn write_governance_answers(
    redactor: &mut ServerFrameRedactor,
    answer: Option<UpstreamAnswer<'_>>,
) -> io::Result<()> {
    let pending = redactor.take_answers();
    if pending.is_empty() {
        return Ok(());
    }
    let Some(write) = answer else {
        return Err(io::Error::other(
            "governance answer produced without an upstream channel",
        ));
    };
    for line in pending {
        write(&line)?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)] // the tunnel's whole vocabulary; see relay_* callers
pub(crate) fn relay_server_frames(
    mut reader: BufReader<TcpStream>,
    writer: Arc<Mutex<TcpStream>>,
    activity: Arc<Mutex<Instant>>,
    pending_permissions: Option<Arc<Mutex<HashSet<String>>>>,
    linger: Option<Arc<AtomicBool>>,
    mode: ServerPayloadMode,
    governance: &crate::governance::bridge::GovernanceContext,
    answer: Option<UpstreamAnswer<'_>>,
) -> io::Result<()> {
    relay_server_frames_io(
        &mut reader,
        writer.as_ref(),
        activity.as_ref(),
        pending_permissions.as_deref(),
        linger.as_deref(),
        mode,
        governance,
        answer,
    )
}

/// The frame loop behind [`relay_server_frames`], generic over its reader and
/// writer so the fragment contract can be exercised in memory. Complete text
/// messages — single-frame or reassembled — share the same permission, linger
/// and task-lift handling; control frames are forwarded untouched and never
/// interrupt reassembly.
#[allow(clippy::too_many_arguments)] // mirrors the public wrapper above
fn relay_server_frames_io<R: Read, W: Write>(
    reader: &mut R,
    writer: &Mutex<W>,
    activity: &Mutex<Instant>,
    pending_permissions: Option<&Mutex<HashSet<String>>>,
    linger: Option<&AtomicBool>,
    mode: ServerPayloadMode,
    governance: &crate::governance::bridge::GovernanceContext,
    answer: Option<UpstreamAnswer<'_>>,
) -> io::Result<()> {
    const MAX_FRAME: u64 = 64 * 1024 * 1024;
    let mut fragmented = None;
    let mut text: Vec<u8> = Vec::new();
    loop {
        let mut first = [0u8; 2];
        reader.read_exact(&mut first)?;
        if first[0] & 0x70 != 0 {
            return Err(invalid_data("server frame sets reserved bits"));
        }
        let length_code = first[1] & 0x7f;
        let mut header = first.to_vec();
        let payload_len = match length_code {
            126 => {
                let mut extended = [0u8; 2];
                reader.read_exact(&mut extended)?;
                header.extend_from_slice(&extended);
                u16::from_be_bytes(extended) as u64
            }
            127 => {
                let mut extended = [0u8; 8];
                reader.read_exact(&mut extended)?;
                header.extend_from_slice(&extended);
                u64::from_be_bytes(extended)
            }
            value => value as u64,
        };
        let opcode = first[0] & 0x0f;
        let fin = first[0] & 0x80 != 0;
        if opcode >= 0x8 && (!fin || payload_len > 125) {
            return Err(invalid_data(
                "server control frame is fragmented or oversized",
            ));
        }
        let data_frame = matches!(opcode, 0x0..=0x2);
        if payload_len > MAX_FRAME || (data_frame && payload_len > MAX_MESSAGE_BYTES as u64) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "websocket frame too large",
            ));
        }

        match opcode {
            0x1 => {
                if fragmented.is_some() {
                    return Err(invalid_data(
                        "websocket data frame started while a fragmented message is open",
                    ));
                }
                if fin {
                    let mut payload = vec![0u8; payload_len as usize];
                    reader.read_exact(&mut payload)?;
                    let redacted = mode.transform(&payload);
                    relay_complete_text(
                        &payload,
                        redacted,
                        Some(&header),
                        writer,
                        pending_permissions,
                        linger,
                        activity,
                        governance,
                        answer,
                    )?;
                } else {
                    check_message_size(0, payload_len as usize)?;
                    text.resize(payload_len as usize, 0);
                    reader.read_exact(&mut text)?;
                    fragmented = Some(FragmentedKind::Text);
                }
            }
            0x0 => match fragmented {
                Some(FragmentedKind::Text) => {
                    check_message_size(text.len(), payload_len as usize)?;
                    let start = text.len();
                    text.resize(start + payload_len as usize, 0);
                    reader.read_exact(&mut text[start..])?;
                    if fin {
                        fragmented = None;
                        let complete = std::mem::take(&mut text);
                        let redacted = mode.transform(&complete);
                        relay_complete_text(
                            &complete,
                            redacted,
                            None,
                            writer,
                            pending_permissions,
                            linger,
                            activity,
                            governance,
                            answer,
                        )?;
                    }
                }
                Some(FragmentedKind::Binary) => {
                    relay_raw_frame(reader, writer, &header, payload_len, linger)?;
                    if fin {
                        fragmented = None;
                    }
                }
                None => {
                    return Err(invalid_data(
                        "websocket continuation frame without a fragmented message",
                    ));
                }
            },
            0x2 => {
                if fragmented.is_some() {
                    return Err(invalid_data(
                        "websocket data frame started while a fragmented message is open",
                    ));
                }
                relay_raw_frame(reader, writer, &header, payload_len, linger)?;
                if !fin {
                    fragmented = Some(FragmentedKind::Binary);
                }
            }
            // Control frames (close/ping/pong) and reserved opcodes keep the
            // original raw pass-through, in order, even mid-message.
            _ => relay_raw_frame(reader, writer, &header, payload_len, linger)?,
        }
        if let Ok(mut last) = activity.lock() {
            *last = Instant::now();
        }
    }
}

/// Applies the bundled-sidecar relay's post-reassembly handling to one
/// complete server text message: governance adjudication, permission tracking
/// on the effective payload, linger discard, task lift, then the write under
/// the client-writer lock. A fragmented message always leaves as a whole FIN
/// text frame; an unchanged single frame keeps the raw header + payload fast
/// path.
#[allow(clippy::too_many_arguments)] // mirrors the relay loop above
fn relay_complete_text<W: Write>(
    payload: &[u8],
    redacted: Option<Vec<u8>>,
    raw_header: Option<&[u8]>,
    writer: &Mutex<W>,
    pending_permissions: Option<&Mutex<HashSet<String>>>,
    linger: Option<&AtomicBool>,
    activity: &Mutex<Instant>,
    governance: &crate::governance::bridge::GovernanceContext,
    answer: Option<UpstreamAnswer<'_>>,
) -> io::Result<()> {
    let mut transformed = redacted;
    let mut raw_header = raw_header;
    // Adjudicate before tracking: a request the bridge answers itself must not
    // be remembered as a pending client permission.
    if let Ok(text) = std::str::from_utf8(transformed.as_deref().unwrap_or(payload)) {
        match governance.screen(text) {
            crate::governance::bridge::Screening::None => {}
            crate::governance::bridge::Screening::Rewrite(rewritten) => {
                transformed = Some(rewritten.into_bytes());
                raw_header = None;
            }
            crate::governance::bridge::Screening::Answer {
                answer: response,
                forward,
            } => match answer {
                Some(write_answer) => {
                    if let Err(error) = write_answer(&response) {
                        // A full or closed upstream is reported by the next
                        // write anyway; keep the tunnel and tell the UI why the
                        // request was not shown.
                        crate::log_warn!(
                            "acp-proxy",
                            "governance answer could not be written upstream: {error}"
                        );
                    }
                    if let Some(line) = forward {
                        let mut guard = writer
                            .lock()
                            .map_err(|_| io::Error::other("client writer poisoned"))?;
                        write_server_text_frame(&mut *guard, line.as_bytes())?;
                        guard.flush()?;
                    }
                    return Ok(());
                }
                None => {
                    // No answer channel (remote tunnel): forward the annotated
                    // request so the user still sees the decision.
                }
            },
        }
    }
    let effective = transformed.as_deref().unwrap_or(payload);
    if let Some(pending) = pending_permissions {
        note_server_permission_request(effective, pending);
    }
    if linger.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
        // No client is attached; keep draining the sidecar so goose never
        // blocks on a full socket while waiting for a reconnect.
        if let Ok(mut last) = activity.lock() {
            *last = Instant::now();
        }
        return Ok(());
    }
    let lifted = std::str::from_utf8(effective)
        .ok()
        .and_then(lift_subagent_task);
    let mut guard = writer
        .lock()
        .map_err(|_| io::Error::other("client writer poisoned"))?;
    match lifted {
        Some((message, native)) => {
            write_server_text_frame(&mut *guard, message.as_bytes())?;
            if let Some(native) = native {
                write_server_text_frame(&mut *guard, native.as_bytes())?;
            }
        }
        None => match &transformed {
            Some(bytes) => write_server_text_frame(&mut *guard, bytes)?,
            None => match raw_header {
                Some(header) => {
                    guard.write_all(header)?;
                    guard.write_all(payload)?;
                }
                None => write_server_text_frame(&mut *guard, payload)?,
            },
        },
    }
    guard.flush()
}

/// Forwards one non-text frame as received (binary, control, reserved), or
/// drains it while lingering. Header and payload are copied verbatim.
fn relay_raw_frame<R: Read, W: Write>(
    reader: &mut R,
    writer: &Mutex<W>,
    header: &[u8],
    payload_len: u64,
    linger: Option<&AtomicBool>,
) -> io::Result<()> {
    let mut remaining = payload_len;
    let mut buffer = [0u8; 8192];
    if linger.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
        while remaining > 0 {
            let take = remaining.min(buffer.len() as u64) as usize;
            let read = reader.read(&mut buffer[..take])?;
            if read == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "websocket frame truncated",
                ));
            }
            remaining -= read as u64;
        }
        return Ok(());
    }
    let mut guard = writer
        .lock()
        .map_err(|_| io::Error::other("client writer poisoned"))?;
    guard.write_all(header)?;
    while remaining > 0 {
        let take = remaining.min(buffer.len() as u64) as usize;
        let read = reader.read(&mut buffer[..take])?;
        if read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "websocket frame truncated",
            ));
        }
        guard.write_all(&buffer[..read])?;
        remaining -= read as u64;
    }
    guard.flush()
}

/// One client heartbeat plus idle watchdog, shared by every upstream kind: the
/// ping thread keeps the connection warm, and the watchdog closes it when
/// neither side has moved anything for `heartbeat_timeout`. Both threads are
/// detached, exactly as the sidecar tunnel always ran them.
///
/// `ping_gate` is for the upstreams that forward raw bytes: a ping may not cut
/// into a frame the remote is still streaming, so the ping is only written
/// between frames. The sidecar and stdio paths write whole frames while holding
/// the writer's lock and pass `None`.
#[allow(clippy::too_many_arguments)] // every tunnel passes the same set
pub(crate) fn spawn_keepalive(
    writer: Arc<Mutex<TcpStream>>,
    activity: Arc<Mutex<Instant>>,
    done: Arc<AtomicBool>,
    idle_sockets: Vec<TcpStream>,
    ping_gate: Option<Arc<Mutex<FrameBoundary>>>,
    heartbeat_interval: Duration,
    heartbeat_timeout: Duration,
    bridge_stop: Arc<AtomicBool>,
) {
    let ping_done = Arc::clone(&done);
    thread::spawn(move || loop {
        // Wait in short slices so a closed tunnel releases the thread promptly
        // instead of lingering for a full heartbeat interval.
        let ping_deadline = Instant::now() + heartbeat_interval;
        while Instant::now() < ping_deadline {
            if ping_done.load(Ordering::SeqCst) {
                return;
            }
            thread::sleep(Duration::from_millis(50).min(ping_deadline - Instant::now()));
        }
        if ping_done.load(Ordering::SeqCst) {
            return;
        }
        let Ok(mut writer) = writer.lock() else {
            return;
        };
        // Read under the writer's lock, so the state matches the bytes already
        // on the wire: the relay updates it inside the same critical section.
        if let Some(gate) = &ping_gate {
            let between = gate
                .lock()
                .map(|gate| gate.between_frames())
                .unwrap_or(false);
            if !between {
                continue;
            }
        }
        if writer.write_all(&[0x89, 0x00]).is_err() || writer.flush().is_err() {
            return;
        }
    });

    thread::spawn(move || {
        let check = (heartbeat_timeout / 3).max(Duration::from_millis(20));
        loop {
            let deadline = Instant::now() + check;
            while Instant::now() < deadline {
                if done.load(Ordering::SeqCst) || bridge_stop.load(Ordering::SeqCst) {
                    break;
                }
                thread::sleep(Duration::from_millis(50).min(deadline - Instant::now()));
            }
            if done.load(Ordering::SeqCst) {
                return;
            }
            let idle = activity
                .lock()
                .map(|last| last.elapsed())
                .unwrap_or_default();
            // Two reasons to reap a live tunnel: it went silent, or the bridge it
            // belongs to was dropped. The second is what makes `Drop` reach an
            // established connection instead of only the listener. It matters most
            // for the WebSocket transport, whose upstream is an agent this app never
            // spawned: no `supervisor.stop()` and no `child.kill()` can reach it, so
            // before the stop flag was wired in here a retired runtime left its
            // tunnel relaying ACP traffic indefinitely. The bound is one `check`
            // tick -- `heartbeat_timeout / 3`, 30s in production -- where the
            // previous bound was "until the peer or the WebView gave up".
            if idle >= heartbeat_timeout || bridge_stop.load(Ordering::SeqCst) {
                // Flag the teardown before the sockets go: a pump that then sees
                // the socket fail reads a `done` tunnel and ends neutrally,
                // instead of blaming the child or the connection.
                done.store(true, Ordering::SeqCst);
                for socket in &idle_sockets {
                    let _ = socket.shutdown(Shutdown::Both);
                }
                return;
            }
        }
    });
}

/// Decodes client frames until the client closes, the tunnel is torn down, or a
/// frame violates the protocol.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn pump_client_frames<R: Read, W: Write>(
    frames: &mut ClientFrames<R>,
    writer: &Mutex<W>,
    queue: &WriteQueue,
    activity: &Mutex<Instant>,
    stop: &AtomicBool,
) -> io::Result<()> {
    pump_client_frames_with_transform(frames, writer, queue, activity, stop, &|line| {
        Ok(line.to_string())
    })
}

/// Same pump, but each client text line passes through `transform` before it
/// reaches the upstream queue. A transform error is answered with a JSON-RPC
/// error frame (matching the request id when present) and the line is not
/// forwarded. This is the bridge hook for MCP credential resolution (P2 T029).
pub(crate) fn pump_client_frames_with_transform<R: Read, W: Write>(
    frames: &mut ClientFrames<R>,
    writer: &Mutex<W>,
    queue: &WriteQueue,
    activity: &Mutex<Instant>,
    stop: &AtomicBool,
    transform: &(dyn Fn(&str) -> Result<String, String> + Send + Sync),
) -> io::Result<()> {
    loop {
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        let frame = match frames.next_frame() {
            Ok(frame) => frame,
            // A client that vanished without a close frame is still gone, and so
            // is a socket the watchdog closed or a read that hit the idle
            // timeout: neither is a connection failure.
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
            // The read can also fail outright once the watchdog shut the socket
            // down; the stop flag is what tells the two apart.
            Err(_) if stop.load(Ordering::SeqCst) => return Ok(()),
            Err(error) => return Err(error),
        };
        // Any frame from the client counts as activity, the same way every byte
        // of the sidecar tunnel does.
        if let Ok(mut last) = activity.lock() {
            *last = Instant::now();
        }
        match frame {
            ClientFrame::Text(payload) => {
                let line = ndjson_line(payload)?;
                let text = std::str::from_utf8(&line)
                    .map_err(|_| invalid_data("client message is not UTF-8"))?;
                match transform(text) {
                    Ok(rewritten) => queue.push(rewritten.into_bytes())?,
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
                        let mut guard = writer
                            .lock()
                            .map_err(|_| io::Error::other("client writer poisoned"))?;
                        write_server_text_frame(&mut *guard, error.as_bytes())?;
                        guard.flush()?;
                    }
                }
            }
            ClientFrame::Ping(payload) => {
                let mut guard = writer
                    .lock()
                    .map_err(|_| io::Error::other("client writer poisoned"))?;
                write_server_control_frame(&mut *guard, 0xa, &payload)?;
                guard.flush()?;
            }
            ClientFrame::Pong(_) => {}
            ClientFrame::Close(payload) => {
                if let Ok(mut guard) = writer.lock() {
                    // Echo the peer's close so both sides agree on the reason.
                    let _ = write_server_control_frame(&mut *guard, 0x8, &payload);
                    let _ = guard.flush();
                }
                return Ok(());
            }
        }
    }
}

/// Turns the child's NDJSON lines into unmasked text frames. `goose`'s
/// `lift_subagent_task` rewrite is deliberately not applied: it munges goose
/// metadata, and an external child agent is not goose.
///
/// `wait_for_data` is what makes the blocking pipe read interruptible while the
/// child is quiet; tests pass a closure that is always ready.
#[allow(clippy::too_many_arguments)] // the tunnel's whole vocabulary; see relay_* callers
pub(crate) fn pump_child_lines<R: Read, W: Write>(
    reader: &mut R,
    writer: &Mutex<W>,
    stop: &AtomicBool,
    activity: &Mutex<Instant>,
    wait_for_data: impl Fn(&R) -> io::Result<bool>,
    pending: &Mutex<Vec<u8>>,
    governance: &crate::governance::bridge::GovernanceContext,
    answer: Option<UpstreamAnswer<'_>>,
) -> io::Result<()> {
    let mut pending_guard = pending
        .lock()
        .map_err(|_| io::Error::other("stdio line buffer poisoned"))?;
    let pending = &mut *pending_guard;
    let mut chunk = [0u8; 8192];
    loop {
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        if !wait_for_data(reader)? {
            thread::sleep(PIPE_POLL);
            continue;
        }
        let read = reader.read(&mut chunk)?;
        if read == 0 {
            // A last line without its terminator is a half line: dropped, the
            // same rule a truncated JSON-RPC message gets.
            return Ok(());
        }
        if pending.len().saturating_add(read) > MAX_STDIO_MESSAGE {
            return Err(invalid_data("stdio upstream line exceeds 8 MiB"));
        }
        pending.extend_from_slice(&chunk[..read]);
        let mut start = 0;
        let mut lines: Vec<Vec<u8>> = Vec::new();
        while let Some(offset) = pending[start..].iter().position(|byte| *byte == b'\n') {
            let end = start + offset;
            let mut line = pending[start..end].to_vec();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            start = end + 1;
            if line.len() > MAX_STDIO_MESSAGE {
                return Err(invalid_data("stdio upstream line exceeds 8 MiB"));
            }
            if !line.is_empty() {
                lines.push(line);
            }
        }
        pending.drain(..start);
        for line in lines {
            // A child that writes non-UTF-8 bytes to stdout (Windows code pages,
            // accidental binary output) must not become an invalid WebSocket
            // text frame: the browser would close with 1007. Lossy-decode to
            // valid UTF-8 first, then run the normal redaction path.
            let lossy = std::str::from_utf8(&line)
                .is_err()
                .then(|| String::from_utf8_lossy(&line).into_owned().into_bytes());
            let line_bytes: &[u8] = lossy.as_deref().unwrap_or(&line);
            let mut effective: Vec<u8> = ServerPayloadMode::External
                .transform(line_bytes)
                .unwrap_or_else(|| line_bytes.to_vec());
            // Governance adjudication: a forbidden call is answered on the
            // child's stdin and replaced by a blocked notification for the UI.
            if let Ok(text) = std::str::from_utf8(&effective) {
                match governance.screen(text) {
                    crate::governance::bridge::Screening::None => {}
                    crate::governance::bridge::Screening::Rewrite(rewritten) => {
                        effective = rewritten.into_bytes();
                    }
                    crate::governance::bridge::Screening::Answer {
                        answer: response,
                        forward,
                    } => {
                        if let Some(write_answer) = answer {
                            if let Err(error) = write_answer(&response) {
                                crate::log_warn!(
                                    "acp-proxy",
                                    "governance answer could not be written upstream: {error}"
                                );
                            }
                            if let Some(line) = forward {
                                let mut guard = writer
                                    .lock()
                                    .map_err(|_| io::Error::other("client writer poisoned"))?;
                                write_server_text_frame(&mut *guard, line.as_bytes())?;
                                guard.flush()?;
                            }
                            continue;
                        }
                    }
                }
            }
            let mut guard = writer
                .lock()
                .map_err(|_| io::Error::other("client writer poisoned"))?;
            write_server_text_frame(&mut *guard, &effective)?;
            guard.flush()?;
            drop(guard);
            if let Ok(mut last) = activity.lock() {
                *last = Instant::now();
            }
        }
    }
}

/// Whether the child's stdout has bytes waiting. A pipe has no read timeout, so
/// the child → client pump polls readiness instead of blocking inside a read:
/// that is what lets a client disconnect end the pump while the child is quiet.
#[cfg(windows)]
pub(crate) fn pipe_has_data(
    stdout: &BufReader<impl std::os::windows::io::AsRawHandle>,
) -> io::Result<bool> {
    use windows_sys::Win32::Foundation::{ERROR_BROKEN_PIPE, ERROR_PIPE_NOT_CONNECTED};

    match crate::process_util::pipe_available(stdout.get_ref()) {
        Ok(available) => Ok(available > 0),
        Err(error) => match error.raw_os_error().map(|code| code as u32) {
            // The child closed its stdout: report ready so the read sees the end.
            Some(ERROR_BROKEN_PIPE) | Some(ERROR_PIPE_NOT_CONNECTED) => Ok(true),
            _ => Err(error),
        },
    }
}

#[cfg(not(windows))]
pub(crate) fn pipe_has_data<R>(_stdout: &BufReader<R>) -> io::Result<bool> {
    Ok(true)
}

pub(crate) fn invalid_data(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

/// The RFC 6455 §4.2.2 handshake answer for a client key.
pub(crate) fn accept_key(key: &str) -> String {
    const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
    let mut input = String::with_capacity(key.len() + GUID.len());
    input.push_str(key);
    input.push_str(GUID);
    BASE64.encode(sha1(input.as_bytes()))
}

/// RFC 6455 §4.1: the key is base64 for exactly 16 random bytes.
pub(crate) fn is_valid_ws_key(key: &str) -> bool {
    BASE64
        .decode(key.trim())
        .is_ok_and(|bytes| bytes.len() == 16)
}

pub(crate) fn sha1(data: &[u8]) -> [u8; 20] {
    Sha1Hasher::digest(data).into()
}

pub(crate) fn rewrite_head(
    head: &str,
    upstream_port: u16,
    secret: &str,
    strip_protocol: Option<&str>,
) -> String {
    let mut rewritten = String::new();
    for (index, line) in head.lines().enumerate() {
        if index == 0 {
            rewritten.push_str("GET /acp?token=");
            rewritten.push_str(secret);
            rewritten.push_str(" HTTP/1.1\r\n");
            continue;
        }
        if line.is_empty() {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("host:") {
            rewritten.push_str(&format!("Host: 127.0.0.1:{upstream_port}\r\n"));
        } else if lower.starts_with("origin:") {
            // The bridge is the real loopback client of the bundled sidecar.
            // A WebView origin (tauri.localhost, dev server) belongs to the
            // bridge hop only and must not reach goose's origin policy, so
            // neither hop needs goose's Tauri-origin allowlist patch.
        } else if lower.starts_with("sec-websocket-extensions:") {
            // Compressed frames would bypass the bridge text transforms; drop
            // the offer on the bundled path just like the remote path does.
        } else if lower.starts_with("sec-websocket-protocol:") {
            let (_, value) = line.split_once(':').unwrap_or_default();
            let kept: Vec<&str> = value
                .split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .filter(|item| Some(*item) != strip_protocol)
                .collect();
            if !kept.is_empty() {
                rewritten.push_str(&format!("Sec-WebSocket-Protocol: {}\r\n", kept.join(", ")));
            }
        } else {
            rewritten.push_str(line);
            rewritten.push_str("\r\n");
        }
    }
    rewritten.push_str("\r\n");
    rewritten
}

pub(crate) fn with_subprotocol(head: &str, protocol: &str) -> String {
    // Any `Sec-WebSocket-Protocol` the upstream chose is replaced: the WebView
    // only offered `siduo-ticket.<...>`, and a duplicate header would itself be
    // a protocol violation.
    let Some(index) = head.find("\r\n\r\n") else {
        return head.to_string();
    };
    let headers = &head[..index];
    let rest = &head[index..];
    let mut out = String::with_capacity(head.len() + protocol.len() + 32);
    for line in headers.split("\r\n") {
        if line
            .to_ascii_lowercase()
            .starts_with("sec-websocket-protocol:")
        {
            continue;
        }
        out.push_str(line);
        out.push_str("\r\n");
    }
    out.push_str("Sec-WebSocket-Protocol: ");
    out.push_str(protocol);
    out.push_str(rest);
    out
}

pub(crate) fn ticket_from_protocol(head: &str) -> Option<(&str, &str)> {
    const PREFIX: &str = "siduo-ticket.";
    let value = header_value(head, "sec-websocket-protocol")?;
    for item in value.split(',') {
        let item = item.trim();
        if let Some(ticket) = item.strip_prefix(PREFIX) {
            if !ticket.is_empty() {
                return Some((ticket, item));
            }
        }
    }
    None
}

// The test module is gated with two cfg predicates on purpose: the
// `both_ws_relay_branches_hand_the_bridge_stop_to_the_watchdog` test in
// `acp_bridge.rs` concatenates this file ahead of the relay sources and cuts at
// the first plain test-cfg marker, so a one-predicate marker here would hide
// the relay functions it scans. This form compiles identically under test.
#[cfg(all(test, not(target_os = "none")))]
mod tests {
    use super::*;
    use std::io::Cursor;

    const TOKEN: &str = "ghp_1234567890abcdefghijklmnopqrstuvwxyz";

    fn token_mask() -> String {
        "*".repeat(TOKEN.len())
    }

    fn server_frame(opcode: u8, fin: bool, payload: &[u8]) -> Vec<u8> {
        let first = (if fin { 0x80 } else { 0x00 }) | (opcode & 0x0f);
        let mut frame = vec![first];
        match payload.len() {
            length if length < 126 => frame.push(length as u8),
            length if length <= u16::MAX as usize => {
                frame.push(126);
                frame.extend_from_slice(&(length as u16).to_be_bytes());
            }
            length => {
                frame.push(127);
                frame.extend_from_slice(&(length as u64).to_be_bytes());
            }
        }
        frame.extend_from_slice(payload);
        frame
    }

    fn sensitive_message() -> String {
        format!(r#"{{"jsonrpc":"2.0","method":"session/update","params":{{"text":"{TOKEN}"}}}}"#)
    }

    #[test]
    fn the_remote_pump_answers_a_forbidden_request_instead_of_forwarding_it() {
        let request = r#"{"jsonrpc":"2.0","id":7,"method":"session/request_permission","params":{"sessionId":"s1","toolCall":{"toolCallId":"t1","kind":"execute","rawInput":{"command":"rm -rf ~/"}},"options":[{"optionId":"allow_once","name":"Allow","kind":"allow_once"},{"optionId":"reject_once","name":"Reject","kind":"reject_once"}]}}"#;
        let mut bytes = server_frame(0x1, true, request.as_bytes());
        bytes.extend_from_slice(&server_frame(0x1, true, b"{\"jsonrpc\":\"2.0\"}"));
        let mut reader = Cursor::new(bytes);
        let writer = Mutex::new(Vec::new());
        let boundary = Mutex::new(FrameBoundary::default());
        let activity = Mutex::new(Instant::now());
        let stop = AtomicBool::new(false);
        let answers: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let answer = |line: &str| -> io::Result<()> {
            answers
                .lock()
                .map_err(|_| io::Error::other("answers poisoned"))?
                .push(line.to_string());
            Ok(())
        };
        let governance = crate::governance::bridge::GovernanceContext::new(
            crate::governance::bridge::Transport::RemoteWs,
            "remote",
            None,
        );
        pump_server_frames_redacted(
            &mut reader,
            &writer,
            &boundary,
            &activity,
            &stop,
            &governance,
            Some(&answer),
        )
        .expect("pump");

        // The reject answer goes upstream, so the remote stops waiting.
        let answers = answers.lock().unwrap().clone();
        assert_eq!(answers.len(), 1, "one answer for one forbidden request");
        let answer: serde_json::Value = serde_json::from_str(&answers[0]).unwrap();
        assert_eq!(answer["id"], 7);
        assert_eq!(answer["result"]["outcome"]["optionId"], "reject_once");

        // The client sees a blocked notice, never the request itself.
        let written = String::from_utf8_lossy(&writer.lock().unwrap()).to_string();
        assert!(!written.contains("session/request_permission"));
        assert!(written.contains("_siduo/governance/blocked"));
        assert!(written.contains("{\"jsonrpc\":\"2.0\"}"));
    }

    fn decode_server_frames(bytes: &[u8]) -> Vec<(u8, bool, Vec<u8>)> {
        let mut frames = Vec::new();
        let mut index = 0usize;
        while index < bytes.len() {
            assert!(index + 2 <= bytes.len(), "truncated frame header");
            let first = bytes[index];
            let second = bytes[index + 1];
            assert_eq!(second & 0x80, 0, "server frame must not be masked");
            let (header_len, payload_len) = match second & 0x7f {
                126 => {
                    assert!(index + 4 <= bytes.len(), "truncated length");
                    (
                        4,
                        u16::from_be_bytes([bytes[index + 2], bytes[index + 3]]) as usize,
                    )
                }
                127 => {
                    assert!(index + 10 <= bytes.len(), "truncated length");
                    let length =
                        u64::from_be_bytes(bytes[index + 2..index + 10].try_into().unwrap());
                    (10, length as usize)
                }
                short => (2, short as usize),
            };
            let start = index + header_len;
            let end = start + payload_len;
            assert!(end <= bytes.len(), "truncated frame payload");
            frames.push((first & 0x0f, first & 0x80 != 0, bytes[start..end].to_vec()));
            index = end;
        }
        frames
    }

    fn run_relay(
        input: Vec<u8>,
        pending: Option<&Mutex<HashSet<String>>>,
        linger: Option<&AtomicBool>,
    ) -> (Vec<u8>, io::Result<()>) {
        run_relay_with_mode(input, pending, linger, ServerPayloadMode::External)
    }

    fn run_relay_with_mode(
        input: Vec<u8>,
        pending: Option<&Mutex<HashSet<String>>>,
        linger: Option<&AtomicBool>,
        mode: ServerPayloadMode,
    ) -> (Vec<u8>, io::Result<()>) {
        let mut reader = Cursor::new(input);
        let writer = Mutex::new(Vec::new());
        let activity = Mutex::new(Instant::now());
        let result = relay_server_frames_io(
            &mut reader,
            &writer,
            &activity,
            pending,
            linger,
            mode,
            &crate::governance::bridge::GovernanceContext::new(
                crate::governance::bridge::Transport::Sidecar,
                "test",
                None,
            ),
            None,
        );
        (writer.into_inner().expect("writer lock"), result)
    }

    fn initialize_response() -> String {
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": {
                "protocolVersion": 1,
                "agentCapabilities": {
                    "_meta": {
                        "goose": { "localInference": {} },
                        "other": "kept"
                    }
                }
            }
        })
        .to_string()
    }

    fn assert_injected(frame: &(u8, bool, Vec<u8>)) {
        assert_eq!(frame.0, 0x1);
        assert!(frame.1);
        let parsed: serde_json::Value = serde_json::from_slice(&frame.2).unwrap();
        let meta = &parsed["result"]["agentCapabilities"]["_meta"];
        assert_eq!(
            meta["siduo"]["deepContract"]["version"],
            crate::acp_bridge::contract_version()
        );
        assert_eq!(
            meta["siduo"]["deepContract"]["capabilities"],
            serde_json::json!([
                "workspace-trust",
                "command-policy",
                "secret-hygiene",
                "claude-hooks",
                "skill-agent-semantics",
                "acp-extensions",
                "model-reliability",
            ])
        );
        assert_eq!(meta["goose"]["localInference"], serde_json::json!({}));
        assert_eq!(meta["other"], "kept");
    }

    #[test]
    fn bundled_sidecar_relay_injects_initialize_handshake_on_single_frame() {
        let message = initialize_response();
        let input = server_frame(0x1, true, message.as_bytes());
        let (output, result) =
            run_relay_with_mode(input.clone(), None, None, ServerPayloadMode::BundledSidecar);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        let frames = decode_server_frames(&output);
        assert_eq!(frames.len(), 1);
        assert_injected(&frames[0]);

        // The same frame through the external mode is passed through untouched.
        let (output, result) = run_relay_with_mode(input, None, None, ServerPayloadMode::External);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        assert_eq!(output, server_frame(0x1, true, message.as_bytes()));
    }

    #[test]
    fn bundled_sidecar_relay_injects_initialize_handshake_after_reassembly() {
        let message = initialize_response();
        let bytes = message.as_bytes();
        let split = bytes.len() / 2;
        let mut input = server_frame(0x1, false, &bytes[..split]);
        input.extend_from_slice(&server_frame(0x0, true, &bytes[split..]));
        let (output, result) =
            run_relay_with_mode(input, None, None, ServerPayloadMode::BundledSidecar);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        let frames = decode_server_frames(&output);
        assert_eq!(frames.len(), 1);
        assert_injected(&frames[0]);
    }

    #[test]
    fn bundled_sidecar_relay_leaves_non_initialize_responses_unchanged() {
        let message = r#"{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s1"}}"#;
        let input = server_frame(0x1, true, message.as_bytes());
        let (output, result) =
            run_relay_with_mode(input.clone(), None, None, ServerPayloadMode::BundledSidecar);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        assert_eq!(output, input);
    }

    fn assert_no_token_in_payloads(frames: &[(u8, bool, Vec<u8>)]) {
        for (_, _, payload) in frames {
            assert!(
                !payload
                    .windows(TOKEN.len())
                    .any(|window| window == TOKEN.as_bytes()),
                "raw token leaked in a forwarded frame"
            );
        }
    }

    #[test]
    fn redactor_reassembles_fragmented_text_around_control_frames() {
        let message = sensitive_message();
        let bytes = message.as_bytes();
        let first_end = bytes.len() / 3;
        let second_end = bytes.len() * 2 / 3;
        let ping = vec![0x89, 0x02, b'h', b'i'];
        let pong = vec![0x8a, 0x03, b'o', b'k', b'!'];
        let mut input = server_frame(0x1, false, &bytes[..first_end]);
        input.extend_from_slice(&ping);
        input.extend_from_slice(&server_frame(0x0, false, &bytes[first_end..second_end]));
        input.extend_from_slice(&pong);
        input.extend_from_slice(&server_frame(0x0, true, &bytes[second_end..]));

        let mut redactor = ServerFrameRedactor::new();
        let mut frames = Vec::new();
        for chunk in input.chunks(7) {
            frames.extend(redactor.feed(chunk).unwrap());
        }
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[0], ping);
        assert_eq!(frames[1], pong);
        for frame in &frames {
            assert!(
                !frame
                    .windows(TOKEN.len())
                    .any(|window| window == TOKEN.as_bytes()),
                "raw token leaked in a redactor output frame"
            );
        }
        let decoded = decode_server_frames(&frames[2]);
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].0, 0x1);
        assert!(decoded[0].1);
        let text = String::from_utf8(decoded[0].2.clone()).unwrap();
        assert!(
            text.contains(&token_mask()),
            "expected masked token: {text}"
        );
        let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed["method"], "session/update");
        assert_eq!(parsed["params"]["text"], token_mask());
    }

    #[test]
    fn redactor_passes_binary_fragments_through_and_tracks_their_continuations() {
        let binary_first = server_frame(0x2, false, TOKEN.as_bytes());
        let ping = vec![0x89, 0x00];
        let binary_second = server_frame(0x0, false, b"still-binary");
        let binary_last = server_frame(0x0, true, b"end");
        let mut input = binary_first.clone();
        input.extend_from_slice(&ping);
        input.extend_from_slice(&binary_second);
        input.extend_from_slice(&binary_last);

        let mut redactor = ServerFrameRedactor::new();
        let frames = redactor.feed(&input).unwrap();
        let mut expected = binary_first;
        expected.extend_from_slice(&ping);
        expected.extend_from_slice(&binary_second);
        expected.extend_from_slice(&binary_last);
        assert_eq!(frames.concat(), expected);
        assert!(redactor.fragmented.is_none());

        // A following fragmented text message still reassembles and redacts.
        let message = sensitive_message();
        let bytes = message.as_bytes();
        let split = bytes.len() / 2;
        let mut text_input = server_frame(0x1, false, &bytes[..split]);
        text_input.extend_from_slice(&server_frame(0x0, true, &bytes[split..]));
        let frames = redactor.feed(&text_input).unwrap();
        assert_eq!(frames.len(), 1);
        let decoded = decode_server_frames(&frames[0]);
        assert_eq!(decoded.len(), 1);
        let text = String::from_utf8(decoded[0].2.clone()).unwrap();
        assert!(text.contains(&token_mask()));
        assert_no_token_in_payloads(&decoded);
    }

    #[test]
    fn redactor_rejects_new_data_frames_during_fragmentation() {
        let mut redactor = ServerFrameRedactor::new();
        assert!(redactor
            .feed(&server_frame(0x1, false, b"first"))
            .unwrap()
            .is_empty());
        for opcode in [0x1, 0x2] {
            let error = redactor
                .feed(&server_frame(opcode, true, b"new"))
                .unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            assert!(redactor.fragmented.is_none());
            assert!(redactor.pending.is_empty());
            assert!(redactor.text.is_empty());
            if opcode == 0x1 {
                assert!(redactor
                    .feed(&server_frame(0x1, false, b"first"))
                    .unwrap()
                    .is_empty());
            }
        }

        let mut redactor = ServerFrameRedactor::new();
        let binary_start = server_frame(0x2, false, b"bin");
        assert_eq!(redactor.feed(&binary_start).unwrap(), vec![binary_start]);
        let error = redactor
            .feed(&server_frame(0x1, false, b"new"))
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);

        let mut redactor = ServerFrameRedactor::new();
        let error = redactor
            .feed(&server_frame(0x0, true, b"orphan"))
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn redactor_rejects_oversized_fragmented_message_and_releases_buffers() {
        let mut part = vec![b'a'; MAX_MESSAGE_BYTES];
        part[..TOKEN.len()].copy_from_slice(TOKEN.as_bytes());
        let start = server_frame(0x1, false, &part);
        drop(part);
        let mut redactor = ServerFrameRedactor::new();
        assert!(redactor.feed(&start).unwrap().is_empty());
        drop(start);
        assert_eq!(redactor.text.len(), MAX_MESSAGE_BYTES);
        let error = redactor.feed(&server_frame(0x0, true, b"x")).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("exceeds 16 MiB"), "{error}");
        assert!(redactor.text.is_empty());
        assert!(redactor.pending.is_empty());
        assert!(redactor.fragmented.is_none());
    }

    #[test]
    fn redactor_rejects_single_data_frame_above_message_cap() {
        let oversized = (MAX_MESSAGE_BYTES as u64) + 1;
        let mut header = vec![0x81, 127];
        header.extend_from_slice(&oversized.to_be_bytes());
        let mut redactor = ServerFrameRedactor::new();
        let error = redactor.feed(&header).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("frame too large"), "{error}");
        assert!(redactor.pending.is_empty());
        assert!(redactor.text.is_empty());
        assert!(redactor.fragmented.is_none());

        // Small control frames are unaffected.
        let ping = server_frame(0x9, true, &[b'x'; 8]);
        assert_eq!(redactor.feed(&ping).unwrap(), vec![ping]);
    }

    #[test]
    fn relay_rejects_single_data_frame_above_message_cap() {
        let oversized = (MAX_MESSAGE_BYTES as u64) + 1;
        let mut header = vec![0x81, 127];
        header.extend_from_slice(&oversized.to_be_bytes());
        let (_, result) = run_relay(header, None, None);
        let error = result.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("frame too large"), "{error}");
    }

    #[test]
    fn relay_reassembles_fragmented_text_around_control_frames() {
        let message = sensitive_message();
        let bytes = message.as_bytes();
        let split = bytes.len() / 2;
        let ping = vec![0x89, 0x00];
        let pong = vec![0x8a, 0x02, b'o', b'k'];
        let mut input = server_frame(0x1, false, &bytes[..split]);
        input.extend_from_slice(&ping);
        input.extend_from_slice(&server_frame(0x0, false, b""));
        input.extend_from_slice(&pong);
        input.extend_from_slice(&server_frame(0x0, true, &bytes[split..]));

        let (output, result) = run_relay(input, None, None);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        let frames = decode_server_frames(&output);
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[0], (0x9, true, Vec::new()));
        assert_eq!(frames[1], (0xa, true, b"ok".to_vec()));
        assert_eq!(frames[2].0, 0x1);
        assert!(frames[2].1);
        let text = String::from_utf8(frames[2].2.clone()).unwrap();
        assert!(text.contains(&token_mask()));
        let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed["method"], "session/update");
        assert_eq!(parsed["params"]["text"], token_mask());
        assert_no_token_in_payloads(&frames);
    }

    #[test]
    fn relay_passes_binary_fragments_through_and_still_redacts_text() {
        let binary_first = server_frame(0x2, false, TOKEN.as_bytes());
        let ping = vec![0x89, 0x01, b'p'];
        let binary_second = server_frame(0x0, false, b"still-binary");
        let binary_last = server_frame(0x0, true, b"end");
        let mut expected_raw = binary_first.clone();
        expected_raw.extend_from_slice(&ping);
        expected_raw.extend_from_slice(&binary_second);
        expected_raw.extend_from_slice(&binary_last);

        let message = sensitive_message();
        let bytes = message.as_bytes();
        let split = bytes.len() / 2;
        let mut input = expected_raw.clone();
        input.extend_from_slice(&server_frame(0x1, false, &bytes[..split]));
        input.extend_from_slice(&server_frame(0x0, true, &bytes[split..]));

        let (output, result) = run_relay(input, None, None);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        assert!(
            output.starts_with(&expected_raw),
            "binary fragments and interleaved ping must pass through byte-for-byte"
        );
        let rest = decode_server_frames(&output[expected_raw.len()..]);
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].0, 0x1);
        assert!(rest[0].1);
        let text = String::from_utf8(rest[0].2.clone()).unwrap();
        assert!(text.contains(&token_mask()));
        assert_no_token_in_payloads(&rest);
    }

    #[test]
    fn relay_answers_a_forbidden_permission_upstream_and_notifies_the_client() {
        let permission = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 9,
            "method": "session/request_permission",
            "params": {
                "sessionId": "s1",
                "toolCall": {
                    "toolCallId": "t1",
                    "kind": "execute",
                    "rawInput": { "command": "rm -rf ~/" }
                },
                "options": [
                    { "optionId": "allow_once", "name": "Allow", "kind": "allow_once" },
                    { "optionId": "reject_once", "name": "Reject", "kind": "reject_once" }
                ]
            }
        })
        .to_string();
        let input = server_frame(0x1, true, permission.as_bytes());
        let answers = Mutex::new(Vec::new());
        let answer = |line: &str| -> io::Result<()> {
            answers.lock().unwrap().push(line.to_string());
            Ok(())
        };
        let mut reader = Cursor::new(input);
        let writer = Mutex::new(Vec::new());
        let activity = Mutex::new(Instant::now());
        let result = relay_server_frames_io(
            &mut reader,
            &writer,
            &activity,
            None,
            None,
            ServerPayloadMode::BundledSidecar,
            &crate::governance::bridge::GovernanceContext::new(
                crate::governance::bridge::Transport::Sidecar,
                "test",
                None,
            ),
            Some(&answer),
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::UnexpectedEof);

        let answers = answers.into_inner().unwrap();
        assert_eq!(answers.len(), 1, "the bridge answers the request itself");
        let answer: serde_json::Value = serde_json::from_str(&answers[0]).unwrap();
        assert_eq!(answer["id"], 9);
        assert_eq!(answer["result"]["outcome"]["optionId"], "reject_once");

        let output = writer.into_inner().unwrap();
        let frames = decode_server_frames(&output);
        assert_eq!(frames.len(), 1, "only the blocked notice reaches the UI");
        let notice = String::from_utf8(frames[0].2.clone()).unwrap();
        assert!(notice.contains("_siduo/governance/blocked"));
        assert!(
            !notice.contains("rm -rf"),
            "no command text leaves the bridge"
        );
    }

    #[test]
    fn relay_fragmented_permission_notes_id_and_discards_while_lingering() {
        let permission = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 42,
            "method": "session/request_permission",
            "params": { "token": TOKEN, "options": [] }
        })
        .to_string();
        let bytes = permission.as_bytes();
        let split = bytes.len() / 2;
        let mut input = server_frame(0x1, false, &bytes[..split]);
        input.extend_from_slice(&server_frame(0x0, true, &bytes[split..]));

        let pending = Mutex::new(HashSet::new());
        let linger = AtomicBool::new(true);
        let (output, result) = run_relay(input.clone(), Some(&pending), Some(&linger));
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        assert!(
            output.is_empty(),
            "linger must discard the complete message"
        );
        assert!(pending.lock().unwrap().contains("42"));

        let pending = Mutex::new(HashSet::new());
        let (output, result) = run_relay(input, Some(&pending), None);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        let frames = decode_server_frames(&output);
        assert_eq!(frames.len(), 1);
        let text = String::from_utf8(frames[0].2.clone()).unwrap();
        assert!(text.contains(&token_mask()));
        assert_no_token_in_payloads(&frames);
        assert!(pending.lock().unwrap().contains("42"));
    }

    #[test]
    fn relay_lifts_fragmented_subagent_task_into_message_and_native_frames() {
        let payload = serde_json::json!({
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
                                    "tasks": [],
                                    "token": TOKEN
                                }
                            }
                        }
                    }
                }
            }
        })
        .to_string();
        let bytes = payload.as_bytes();
        let split = bytes.len() / 2;
        let mut input = server_frame(0x1, false, &bytes[..split]);
        input.extend_from_slice(&server_frame(0x0, true, &bytes[split..]));

        let (output, result) = run_relay(input, None, None);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        let frames = decode_server_frames(&output);
        assert_eq!(
            frames.len(),
            2,
            "lifted task writes message and native frames"
        );
        for frame in &frames {
            assert_eq!(frame.0, 0x1);
            assert!(frame.1);
            serde_json::from_slice::<serde_json::Value>(&frame.2).unwrap();
        }
        assert_no_token_in_payloads(&frames);
        let message: serde_json::Value = serde_json::from_slice(&frames[0].2).unwrap();
        assert!(message
            .pointer("/params/update/_meta/toolNotification")
            .is_none());
        let native: serde_json::Value = serde_json::from_slice(&frames[1].2).unwrap();
        assert_eq!(native["method"], "_goose/unstable/session/update");
        assert_eq!(native["params"]["update"]["sessionUpdate"], "subagent_task");
    }

    #[test]
    fn relay_rejects_new_data_frame_during_fragmentation() {
        let mut input = server_frame(0x1, false, b"first");
        input.extend_from_slice(&server_frame(0x1, true, b"second"));
        let (output, result) = run_relay(input, None, None);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert!(output.is_empty());

        let first_binary = server_frame(0x2, false, b"bin");
        let mut input = first_binary.clone();
        input.extend_from_slice(&server_frame(0x2, true, b"next"));
        let (output, result) = run_relay(input, None, None);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert_eq!(output, first_binary);
    }

    #[test]
    fn relay_rejects_oversized_fragmented_message_without_output() {
        let mut part = vec![b'a'; MAX_MESSAGE_BYTES];
        part[..TOKEN.len()].copy_from_slice(TOKEN.as_bytes());
        let mut input = server_frame(0x1, false, &part);
        drop(part);
        input.extend_from_slice(&server_frame(0x0, true, b"overflow"));
        let (output, result) = run_relay(input, None, None);
        let error = result.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("exceeds 16 MiB"), "{error}");
        assert!(
            output.is_empty(),
            "oversized message must not leak raw text"
        );
    }
}
