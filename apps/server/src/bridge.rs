use crate::logging::LogSink;
use crate::ws::{read_frame, write_close, write_frame, write_text};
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
            let _ = send_close(&writer, 1011);
            close_socket(&writer);
            return;
        }
    };

    let mut stdin: Option<ChildStdin> = child.stdin.take();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    // Child stdout → WebSocket text frames (one JSON line per frame).
    let out_writer = writer.clone();
    let out_log = log.clone();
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
                        if send_text(&out_writer, &text).is_err() {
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
        let _ = send_close(&out_writer, 1000);
        close_socket(&out_writer);
    });

    // Child stderr → log only (scrubbed by the log sink), never to the browser.
    let err_log = log.clone();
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
                        err_log.warn("goose-acp", &text);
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
                        if !dispatch(frame.opcode, frame.payload, &mut stdin, &writer, &log) {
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
                        if !dispatch(opcode, payload, &mut stdin, &writer, &log) {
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

fn dispatch(
    opcode: u8,
    payload: Vec<u8>,
    stdin: &mut Option<ChildStdin>,
    writer: &Arc<Mutex<TcpStream>>,
    log: &LogSink,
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
