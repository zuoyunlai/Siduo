use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use sha1::{Digest, Sha1 as Sha1Hasher};
use std::io::{self, Read, Write};

#[derive(Debug, PartialEq, Eq)]
pub struct WsFrame {
    pub fin: bool,
    pub opcode: u8,
    pub payload: Vec<u8>,
}

/// RFC 6455 §4.2.2 handshake answer.
pub fn accept_key(key: &str) -> String {
    const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
    let mut input = String::with_capacity(key.len() + GUID.len());
    input.push_str(key);
    input.push_str(GUID);
    BASE64.encode(Sha1Hasher::digest(input.as_bytes()))
}

/// RFC 6455 §4.1: the key is base64 for exactly 16 random bytes.
pub fn is_valid_client_key(key: &str) -> bool {
    BASE64
        .decode(key.trim())
        .is_ok_and(|bytes| bytes.len() == 16)
}

fn read_exact_or_eof(reader: &mut impl Read, buf: &mut [u8]) -> io::Result<bool> {
    let mut offset = 0;
    while offset < buf.len() {
        match reader.read(&mut buf[offset..]) {
            Ok(0) => {
                if offset == 0 {
                    return Ok(false);
                }
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "连接在帧中途关闭",
                ));
            }
            Ok(count) => offset += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    Ok(true)
}

/// Reads one frame. `require_mask` is true for client→server frames and false
/// for server→client frames (the upstream leg of the WebSocket backend bridge).
fn read_frame_with(
    reader: &mut impl Read,
    max_payload: usize,
    require_mask: bool,
) -> io::Result<Option<WsFrame>> {
    let mut head = [0u8; 2];
    if !read_exact_or_eof(reader, &mut head)? {
        return Ok(None);
    }
    let fin = head[0] & 0x80 != 0;
    if head[0] & 0x70 != 0 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "RSV 位非零"));
    }
    let opcode = head[0] & 0x0f;
    let masked = head[1] & 0x80 != 0;
    let len7 = head[1] & 0x7f;
    let length: u64 = match len7 {
        126 => {
            let mut bytes = [0u8; 2];
            if !read_exact_or_eof(reader, &mut bytes)? {
                return Ok(None);
            }
            u16::from_be_bytes(bytes) as u64
        }
        127 => {
            let mut bytes = [0u8; 8];
            if !read_exact_or_eof(reader, &mut bytes)? {
                return Ok(None);
            }
            u64::from_be_bytes(bytes)
        }
        other => other as u64,
    };
    let is_control = opcode >= 0x8;
    if is_control && (!fin || length > 125) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "控制帧不规范"));
    }
    if length > max_payload as u64 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "帧过大"));
    }
    if require_mask && !masked {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "客户端帧必须带掩码",
        ));
    }
    let mut payload = vec![0u8; length as usize];
    let mut mask = [0u8; 4];
    if masked && !read_exact_or_eof(reader, &mut mask)? {
        return Ok(None);
    }
    if length > 0 && !read_exact_or_eof(reader, &mut payload)? {
        return Ok(None);
    }
    if masked {
        for (index, byte) in payload.iter_mut().enumerate() {
            *byte ^= mask[index % 4];
        }
    }
    Ok(Some(WsFrame {
        fin,
        opcode,
        payload,
    }))
}

/// Reads one client frame. Client frames must be masked; control frames must be
/// final and small. `Ok(None)` means the peer closed cleanly before a frame.
pub fn read_frame(reader: &mut impl Read, max_payload: usize) -> io::Result<Option<WsFrame>> {
    read_frame_with(reader, max_payload, true)
}

/// Reads one upstream (server) frame; masked frames are tolerated too.
pub fn read_server_frame(
    reader: &mut impl Read,
    max_payload: usize,
) -> io::Result<Option<WsFrame>> {
    read_frame_with(reader, max_payload, false)
}

/// Writes one unmasked (server-to-client) frame.
pub fn write_frame(writer: &mut impl Write, opcode: u8, payload: &[u8]) -> io::Result<()> {
    let mut header = Vec::with_capacity(10);
    header.push(0x80 | opcode);
    let length = payload.len();
    if length <= 125 {
        header.push(length as u8);
    } else if length <= u16::MAX as usize {
        header.push(126);
        header.extend_from_slice(&(length as u16).to_be_bytes());
    } else {
        header.push(127);
        header.extend_from_slice(&(length as u64).to_be_bytes());
    }
    writer.write_all(&header)?;
    writer.write_all(payload)?;
    writer.flush()
}

pub fn write_text(writer: &mut impl Write, text: &str) -> io::Result<()> {
    write_frame(writer, 0x1, text.as_bytes())
}

/// Writes one masked (client-to-server) frame, used when talking to an
/// upstream WebSocket ACP backend.
pub fn write_masked_frame(writer: &mut impl Write, opcode: u8, payload: &[u8]) -> io::Result<()> {
    use rand::TryRngCore;
    let mut mask = [0u8; 4];
    rand::rngs::OsRng
        .try_fill_bytes(&mut mask)
        .map_err(|error| io::Error::other(format!("随机数不可用：{error}")))?;
    let mut header = Vec::with_capacity(10 + 4);
    header.push(0x80 | opcode);
    let length = payload.len();
    if length <= 125 {
        header.push(0x80 | length as u8);
    } else if length <= u16::MAX as usize {
        header.push(0x80 | 126);
        header.extend_from_slice(&(length as u16).to_be_bytes());
    } else {
        header.push(0x80 | 127);
        header.extend_from_slice(&(length as u64).to_be_bytes());
    }
    header.extend_from_slice(&mask);
    let masked: Vec<u8> = payload
        .iter()
        .enumerate()
        .map(|(index, byte)| byte ^ mask[index % 4])
        .collect();
    writer.write_all(&header)?;
    writer.write_all(&masked)?;
    writer.flush()
}

pub fn write_close(writer: &mut impl Write, code: u16) -> io::Result<()> {
    write_frame(writer, 0x8, &code.to_be_bytes())
}

/// Close frame carrying a UTF-8 reason (RFC 6455 caps the payload at 125
/// bytes, so the reason is truncated to at most 120 bytes on a char boundary).
pub fn write_close_with_reason(writer: &mut impl Write, code: u16, reason: &str) -> io::Result<()> {
    let mut payload = Vec::with_capacity(2 + reason.len().min(120));
    payload.extend_from_slice(&code.to_be_bytes());
    let mut end = reason.len().min(120);
    while end > 0 && !reason.is_char_boundary(end) {
        end -= 1;
    }
    payload.extend_from_slice(&reason.as_bytes()[..end]);
    write_frame(writer, 0x8, &payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a masked client frame for tests.
    fn client_frame(fin: bool, opcode: u8, payload: &[u8]) -> Vec<u8> {
        let mask = [0x12u8, 0x34, 0x56, 0x78];
        let mut out = Vec::new();
        out.push(if fin { 0x80 | opcode } else { opcode });
        let len = payload.len();
        if len <= 125 {
            out.push(0x80 | len as u8);
        } else if len <= u16::MAX as usize {
            out.push(0x80 | 126);
            out.extend_from_slice(&(len as u16).to_be_bytes());
        } else {
            out.push(0x80 | 127);
            out.extend_from_slice(&(len as u64).to_be_bytes());
        }
        out.extend_from_slice(&mask);
        for (index, byte) in payload.iter().enumerate() {
            out.push(byte ^ mask[index % 4]);
        }
        out
    }

    #[test]
    fn accept_key_matches_rfc_example() {
        assert_eq!(
            accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
        assert!(is_valid_client_key("dGhlIHNhbXBsZSBub25jZQ=="));
        assert!(!is_valid_client_key(""));
    }

    #[test]
    fn reads_masked_client_frame_and_unmasks() {
        let frame = client_frame(true, 0x1, b"hello");
        let mut cursor = std::io::Cursor::new(frame);
        let parsed = read_frame(&mut cursor, 1024).unwrap().unwrap();
        assert!(parsed.fin);
        assert_eq!(parsed.opcode, 0x1);
        assert_eq!(parsed.payload, b"hello");
    }

    #[test]
    fn rejects_unmasked_client_frame() {
        let frame = {
            let mut out = vec![0x81u8, 0x02];
            out.extend_from_slice(b"hi");
            out
        };
        let mut cursor = std::io::Cursor::new(frame);
        assert!(read_frame(&mut cursor, 1024).is_err());
    }

    #[test]
    fn writes_server_text_frame_without_mask() {
        let mut out = Vec::new();
        write_text(&mut out, "ok").unwrap();
        assert_eq!(out, vec![0x81, 0x02, b'o', b'k']);
    }

    #[test]
    fn long_payload_roundtrips() {
        let payload = vec![b'x'; 200];
        let frame = client_frame(true, 0x1, &payload);
        let mut cursor = std::io::Cursor::new(frame);
        let parsed = read_frame(&mut cursor, 1024).unwrap().unwrap();
        assert_eq!(parsed.payload, payload);
    }
}
