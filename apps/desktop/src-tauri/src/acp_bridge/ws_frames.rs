//! WebSocket client-frame decoding and NDJSON/stdio write-queue codec.
//! Transport-independent pieces split out of `ws_protocol.rs` (batch F).

use super::*;
/// A frame decoded from the WebView. Text frames are reassembled inside
/// [`ClientFrames`], so a caller only ever sees a whole message.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ClientFrame {
    Text(Vec<u8>),
    Ping(Vec<u8>),
    Pong(Vec<u8>),
    Close(Vec<u8>),
}

/// Decodes masked client frames. The WebView is the only client, so everything a
/// browser could not send anyway (an unmasked frame, a binary payload, reserved
/// bits) is a protocol error instead of something to tolerate.
pub(crate) struct ClientFrames<R> {
    reader: R,
    /// Accumulates a text message that arrives in several fragments.
    message: Vec<u8>,
    fragmented: bool,
}

impl<R: Read> ClientFrames<R> {
    pub(crate) fn new(reader: R) -> Self {
        Self {
            reader,
            message: Vec::new(),
            fragmented: false,
        }
    }

    /// The next complete message, or the next control frame. Fragments are
    /// consumed here; control frames may arrive in the middle of a message.
    pub(crate) fn next_frame(&mut self) -> io::Result<ClientFrame> {
        loop {
            let mut header = [0u8; 2];
            self.reader.read_exact(&mut header)?;
            if header[0] & 0x70 != 0 {
                return Err(invalid_data("client frame sets reserved bits"));
            }
            let fin = header[0] & 0x80 != 0;
            let opcode = header[0] & 0x0f;
            if header[1] & 0x80 == 0 {
                return Err(invalid_data("client frame is not masked"));
            }
            let length = match (header[1] & 0x7f) as u64 {
                126 => {
                    let mut extended = [0u8; 2];
                    self.reader.read_exact(&mut extended)?;
                    u16::from_be_bytes(extended) as u64
                }
                127 => {
                    let mut extended = [0u8; 8];
                    self.reader.read_exact(&mut extended)?;
                    let length = u64::from_be_bytes(extended);
                    // RFC 6455 §5.2: the 64-bit form must leave the most
                    // significant bit clear.
                    if length & (1 << 63) != 0 {
                        return Err(invalid_data(
                            "client frame sets the most significant length bit",
                        ));
                    }
                    length
                }
                short => short,
            };
            let mut mask = [0u8; 4];
            self.reader.read_exact(&mut mask)?;

            if opcode >= 0x8 {
                if !fin || length > 125 {
                    return Err(invalid_data(
                        "client control frame is fragmented or oversized",
                    ));
                }
                let mut payload = Vec::new();
                read_masked(&mut self.reader, length, &mask, &mut payload)?;
                return match opcode {
                    0x8 => Ok(ClientFrame::Close(payload)),
                    0x9 => Ok(ClientFrame::Ping(payload)),
                    0xa => Ok(ClientFrame::Pong(payload)),
                    _ => Err(invalid_data("client sent an unknown control frame")),
                };
            }

            match opcode {
                0x1 if !self.fragmented => self.message.clear(),
                0x1 => {
                    return Err(invalid_data(
                        "client started a message before finishing the previous one",
                    ))
                }
                0x0 if self.fragmented => {}
                0x0 => return Err(invalid_data("client sent a continuation without a message")),
                0x2 => return Err(invalid_data("client sent a binary frame")),
                _ => return Err(invalid_data("client sent an unknown frame")),
            }
            // The cap is on the whole message and applies before the payload is
            // read, so an oversized frame is never allocated. The frame length is
            // attacker controlled, so the single-frame rejection comes first and
            // the running total is added with checked arithmetic.
            if length > MAX_STDIO_MESSAGE as u64 {
                return Err(invalid_data("client message exceeds 8 MiB"));
            }
            let total = usize::try_from(length)
                .ok()
                .and_then(|length| self.message.len().checked_add(length));
            if !matches!(total, Some(total) if total <= MAX_STDIO_MESSAGE) {
                return Err(invalid_data("client message exceeds 8 MiB"));
            }
            read_masked(&mut self.reader, length, &mask, &mut self.message)?;
            if fin {
                self.fragmented = false;
                return Ok(ClientFrame::Text(std::mem::take(&mut self.message)));
            }
            self.fragmented = true;
        }
    }
}

/// Reads `length` masked payload bytes of one frame into `sink`, unmasking them
/// in place. The mask index restarts at every frame, as RFC 6455 requires.
pub(crate) fn read_masked(
    reader: &mut impl Read,
    length: u64,
    mask: &[u8; 4],
    sink: &mut Vec<u8>,
) -> io::Result<()> {
    // Belt and braces: a frame length must never reach `resize` without having
    // been bounded first, so the arithmetic here is exact and capped too.
    let end = usize::try_from(length)
        .ok()
        .and_then(|length| sink.len().checked_add(length))
        .filter(|end| *end <= MAX_STDIO_MESSAGE)
        .ok_or_else(|| invalid_data("client frame length exceeds 8 MiB"))?;
    let start = sink.len();
    sink.resize(end, 0);
    let length = end - start;
    let mut position = 0usize;
    while position < length {
        let read = reader.read(&mut sink[start + position..end])?;
        if read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "client frame is truncated",
            ));
        }
        for (offset, byte) in sink[start + position..start + position + read]
            .iter_mut()
            .enumerate()
        {
            *byte ^= mask[(position + offset) % 4];
        }
        position += read;
    }
    Ok(())
}

/// One WebSocket text message must be exactly one NDJSON line: a single trailing
/// newline is tolerated, an embedded line break is a framing error because the
/// child would read it as a second JSON-RPC message.
pub(crate) fn ndjson_line(mut payload: Vec<u8>) -> io::Result<Vec<u8>> {
    if payload.last() == Some(&b'\n') {
        payload.pop();
        if payload.last() == Some(&b'\r') {
            payload.pop();
        }
    }
    if payload.iter().any(|byte| *byte == b'\n' || *byte == b'\r') {
        return Err(invalid_data("client message is not a single NDJSON line"));
    }
    Ok(payload)
}

/// Bounded hand-off between the client reader and the child-stdin writer. The
/// cap is what a child that stopped reading can make the tunnel buffer; beyond
/// it the tunnel ends instead of growing.
#[derive(Clone)]
pub(crate) struct WriteQueue {
    pub(crate) sender: mpsc::Sender<Vec<u8>>,
    pub(crate) queued: Arc<AtomicUsize>,
}

impl WriteQueue {
    /// Only the client reader thread pushes, so the read-modify-write is exact
    /// without a lock.
    pub(crate) fn push(&self, mut line: Vec<u8>) -> io::Result<()> {
        line.push(b'\n');
        let length = line.len();
        let previous = self.queued.fetch_add(length, Ordering::SeqCst);
        // The cap is on the backlog, not on one line: a single message may use
        // the whole per-message budget while the queue is empty, and a child
        // that stopped reading still cannot make the tunnel buffer past 4 MiB.
        if previous > 0 && previous.saturating_add(length) > MAX_STDIO_QUEUE {
            self.queued.fetch_sub(length, Ordering::SeqCst);
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "stdio upstream write queue exceeded 4 MiB",
            ));
        }
        if self.sender.send(line).is_err() {
            self.queued.fetch_sub(length, Ordering::SeqCst);
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "stdio upstream stdin writer stopped",
            ));
        }
        Ok(())
    }
}

/// Drains queued NDJSON lines into the child's stdin. Returns the pipe so the
/// tunnel can put it back; the error is only set when the child stopped reading,
/// because a closed queue just means the tunnel is ending.
pub(crate) fn write_child_stdin<W: Write>(
    mut stdin: W,
    queue: mpsc::Receiver<Vec<u8>>,
    queued: Arc<AtomicUsize>,
) -> (W, io::Result<()>) {
    while let Ok(line) = queue.recv() {
        let written = stdin.write_all(&line).and_then(|()| stdin.flush());
        queued.fetch_sub(line.len(), Ordering::SeqCst);
        if let Err(error) = written {
            return (stdin, Err(error));
        }
    }
    (stdin, Ok(()))
}
