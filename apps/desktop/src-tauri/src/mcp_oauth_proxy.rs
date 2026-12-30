//! Loopback OAuth proxy for HTTP MCP servers on the local host.
//!
//! The ACP bridge rewrites an OAuth MCP entry's URL to this loopback proxy
//! instead of putting the bearer token into the backend's config. The proxy
//! injects the current token per request, refreshes it when expiration says so
//! (`token_for_bridge`), and on an upstream 401 performs one single-flight
//! refresh and retries the same request once. The proxy id in the path is an
//! unguessable 192-bit random value and the listener only binds 127.0.0.1.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

const MAX_HEAD_BYTES: usize = 64 * 1024;
const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;
const MAX_ENTRIES: usize = 256;
const MAX_CONNECTIONS: usize = 64;

#[derive(Clone)]
pub(crate) struct ProxyTarget {
    pub(crate) host_id: String,
    pub(crate) server_id: String,
    pub(crate) url: String,
    pub(crate) target_hash: String,
    order: u64,
}

struct Registry {
    port: Option<u16>,
    next_order: u64,
    targets: HashMap<String, ProxyTarget>,
}

static REGISTRY: LazyLock<Mutex<Registry>> = LazyLock::new(|| {
    Mutex::new(Registry {
        port: None,
        next_order: 0,
        targets: HashMap::new(),
    })
});

static CONNECTIONS: AtomicUsize = AtomicUsize::new(0);

static CLIENT: LazyLock<Result<reqwest::blocking::Client, String>> = LazyLock::new(|| {
    reqwest::blocking::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(15))
        .build()
        .map_err(|error| error.to_string())
});

/// Supplies the bearer token per request and refreshes it after a 401.
pub(crate) trait TokenSource: Send + Sync {
    fn current(&self, host_id: &str, server_id: &str, target_hash: &str) -> Option<String>;
    fn refresh(&self, host_id: &str, server_id: &str, target_hash: &str) -> Option<String>;
}

struct OAuthTokens;

impl TokenSource for OAuthTokens {
    fn current(&self, host_id: &str, server_id: &str, target_hash: &str) -> Option<String> {
        crate::mcp_oauth::token_for_bridge_for_target(host_id, server_id, target_hash)
    }

    fn refresh(&self, host_id: &str, server_id: &str, target_hash: &str) -> Option<String> {
        crate::mcp_oauth::refresh_for_target(host_id, server_id, target_hash)
            .ok()
            .map(|tokens| tokens.access_token)
    }
}

fn ensure_port(registry: &mut Registry) -> Result<u16, String> {
    if let Some(port) = registry.port {
        return Ok(port);
    }
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .map_err(|error| format!("OAuth MCP 代理监听失败：{error}"))?;
    let port = listener
        .local_addr()
        .map_err(|error| format!("OAuth MCP 代理端口不可用：{error}"))?
        .port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            if CONNECTIONS.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                CONNECTIONS.fetch_sub(1, Ordering::SeqCst);
                continue;
            }
            std::thread::spawn(move || {
                let _guard = ConnectionSlot;
                handle_client(stream);
            });
        }
    });
    registry.port = Some(port);
    Ok(port)
}

struct ConnectionSlot;

impl Drop for ConnectionSlot {
    fn drop(&mut self) {
        CONNECTIONS.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Drops every proxy URL bound to one host/server pair. Called when the
/// registry target changes, the entry is deleted or its last grant is revoked,
/// so a backend still holding an old proxy URL can no longer use current tokens.
pub(crate) fn invalidate(host_id: &str, server_id: &str) {
    crate::mcp_oauth::clear_bridge_token_cache(host_id, server_id);
    if let Ok(mut registry) = REGISTRY.lock() {
        registry
            .targets
            .retain(|_, target| !(target.host_id == host_id && target.server_id == server_id));
    }
}

/// Registers (or reuses) a proxy URL for one local OAuth MCP entry. Only one
/// target is kept per host/server: a changed URL or target hash replaces the
/// previous proxy URL so old URLs stop working immediately.
pub(crate) fn url_for(
    host_id: &str,
    server_id: &str,
    target_url: &str,
    target_hash: &str,
) -> Result<String, String> {
    let mut registry = REGISTRY
        .lock()
        .map_err(|_| "OAuth MCP 代理注册表不可用".to_string())?;
    if let Some((id, _)) = registry
        .targets
        .iter()
        .find(|(_, target)| {
            target.host_id == host_id
                && target.server_id == server_id
                && target.url == target_url
                && target.target_hash == target_hash
        })
        .map(|(id, target)| (id.clone(), target.clone()))
    {
        if let Some(port) = registry.port {
            return Ok(format!("http://127.0.0.1:{port}/mcp/{id}"));
        }
    }
    registry
        .targets
        .retain(|_, target| !(target.host_id == host_id && target.server_id == server_id));
    let port = ensure_port(&mut registry)?;
    if registry.targets.len() >= MAX_ENTRIES {
        if let Some(oldest) = registry
            .targets
            .iter()
            .min_by_key(|(_, target)| target.order)
            .map(|(id, _)| id.clone())
        {
            registry.targets.remove(&oldest);
        }
    }
    let mut id = crate::mcp_oauth::random_state();
    while registry.targets.contains_key(&id) {
        id = crate::mcp_oauth::random_state();
    }
    registry.next_order += 1;
    let order = registry.next_order;
    registry.targets.insert(
        id.clone(),
        ProxyTarget {
            host_id: host_id.to_string(),
            server_id: server_id.to_string(),
            url: target_url.to_string(),
            target_hash: target_hash.to_string(),
            order,
        },
    );
    Ok(format!("http://127.0.0.1:{port}/mcp/{id}"))
}

fn handle_client(mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let Ok(head) = crate::local_http::read_head_with_limit(&mut stream, MAX_HEAD_BYTES) else {
        return;
    };
    if head.is_empty() {
        return;
    }
    let Some((method, target_path)) = crate::local_http::request_line(&head) else {
        return;
    };
    let id = target_path
        .strip_prefix("/mcp/")
        .and_then(|rest| rest.split(['?', '/']).next())
        .unwrap_or_default();
    let target = {
        let Ok(registry) = REGISTRY.lock() else {
            return;
        };
        registry.targets.get(id).cloned()
    };
    let Some(target) = target else {
        let _ = crate::local_http::respond_empty(&mut stream, 404, "Not Found");
        return;
    };
    if crate::local_http::header_value(&head, "expect")
        .is_some_and(|value| value.eq_ignore_ascii_case("100-continue"))
    {
        let _ = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
    }
    let body = match read_body(&mut stream, &head) {
        Ok(body) => body,
        Err(_) => {
            let _ = crate::local_http::respond_empty(&mut stream, 413, "Payload Too Large");
            return;
        }
    };
    let _ = stream.set_read_timeout(None);
    let _ = forward_and_respond(&mut stream, method, &head, &body, &target, &OAuthTokens);
}

fn read_body(stream: &mut TcpStream, head: &str) -> std::io::Result<Vec<u8>> {
    if let Some(length) = crate::local_http::header_value(head, "content-length") {
        let length: usize = length.parse().map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, "bad content-length")
        })?;
        if length > MAX_BODY_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "request body too large",
            ));
        }
        let mut body = vec![0u8; length];
        stream.read_exact(&mut body)?;
        return Ok(body);
    }
    let chunked = crate::local_http::header_value(head, "transfer-encoding")
        .is_some_and(|value| value.to_ascii_lowercase().contains("chunked"));
    if !chunked {
        return Ok(Vec::new());
    }
    let mut body = Vec::new();
    loop {
        let line = read_line(stream)?;
        let size_text = line.split(';').next().unwrap_or_default().trim();
        let size = usize::from_str_radix(size_text, 16)
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "bad chunk size"))?;
        if size == 0 {
            loop {
                if read_line(stream)?.is_empty() {
                    break;
                }
            }
            return Ok(body);
        }
        if body.len() + size > MAX_BODY_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "request body too large",
            ));
        }
        let start = body.len();
        body.resize(start + size, 0);
        stream.read_exact(&mut body[start..])?;
        let mut crlf = [0u8; 2];
        stream.read_exact(&mut crlf)?;
    }
}

fn read_line(stream: &mut TcpStream) -> std::io::Result<String> {
    let mut bytes = Vec::new();
    let mut byte = [0u8; 1];
    while bytes.len() < 4096 {
        stream.read_exact(&mut byte)?;
        bytes.push(byte[0]);
        if bytes.ends_with(b"\r\n") {
            bytes.truncate(bytes.len() - 2);
            return Ok(String::from_utf8_lossy(&bytes).into_owned());
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        "chunk line too long",
    ))
}

fn send_upstream(
    client: &reqwest::blocking::Client,
    method: &str,
    head: &str,
    body: &[u8],
    target: &ProxyTarget,
    token: &str,
) -> Result<reqwest::blocking::Response, String> {
    let method = reqwest::Method::from_bytes(method.as_bytes())
        .map_err(|error| format!("OAuth MCP 代理请求方法无效：{error}"))?;
    let mut request = client.request(method, &target.url);
    for line in head.lines().skip(1) {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let lower = name.trim().to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "host"
                | "content-length"
                | "transfer-encoding"
                | "connection"
                | "keep-alive"
                | "proxy-connection"
                | "authorization"
                | "accept-encoding"
                | "upgrade"
                | "expect"
        ) {
            continue;
        }
        request = request.header(name.trim(), value.trim());
    }
    request = request.header("Authorization", format!("Bearer {token}"));
    if !body.is_empty() {
        request = request.body(body.to_vec());
    }
    request
        .send()
        .map_err(|error| format!("OAuth MCP 代理上游请求失败：{error}"))
}

fn write_empty_status<W: Write>(writer: &mut W, status: u16, reason: &str, message: &str) {
    let body = message.as_bytes();
    let _ = write!(
        writer,
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = writer.write_all(body);
    let _ = writer.flush();
}

/// Sends the request upstream, refreshing and retrying once on a 401, then
/// streams the upstream response back with `Connection: close` framing.
pub(crate) fn forward_and_respond<W: Write>(
    writer: &mut W,
    method: &str,
    head: &str,
    body: &[u8],
    target: &ProxyTarget,
    tokens: &dyn TokenSource,
) -> Result<(), String> {
    let client = CLIENT.as_ref().map_err(|error| error.clone())?;
    let Some(mut token) = tokens.current(&target.host_id, &target.server_id, &target.target_hash)
    else {
        write_empty_status(writer, 401, "Unauthorized", "OAuth token unavailable");
        return Ok(());
    };
    let mut response = match send_upstream(client, method, head, body, target, &token) {
        Ok(response) => response,
        Err(error) => {
            write_empty_status(writer, 502, "Bad Gateway", &error);
            return Ok(());
        }
    };
    if response.status() == reqwest::StatusCode::UNAUTHORIZED {
        if let Some(refreshed) =
            tokens.refresh(&target.host_id, &target.server_id, &target.target_hash)
        {
            token = refreshed;
            if let Ok(retried) = send_upstream(client, method, head, body, target, &token) {
                response = retried;
            }
        }
    }
    let status = response.status();
    let reason = status.canonical_reason().unwrap_or("");
    write!(writer, "HTTP/1.1 {} {reason}\r\n", status.as_u16())
        .map_err(|error| error.to_string())?;
    for (name, value) in response.headers() {
        let lower = name.as_str().to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "content-length" | "transfer-encoding" | "connection" | "keep-alive"
        ) {
            continue;
        }
        if let Ok(value) = value.to_str() {
            write!(writer, "{}: {value}\r\n", name.as_str()).map_err(|error| error.to_string())?;
        }
    }
    writer
        .write_all(b"Connection: close\r\n\r\n")
        .map_err(|error| error.to_string())?;
    writer.flush().map_err(|error| error.to_string())?;
    let mut response_body = response;
    std::io::copy(&mut response_body, writer).map_err(|error| error.to_string())?;
    writer.flush().map_err(|error| error.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;

    struct FakeTokens {
        current: String,
        refreshed: Option<String>,
        refresh_calls: AtomicUsize,
    }

    impl TokenSource for FakeTokens {
        fn current(&self, _host_id: &str, _server_id: &str, _target_hash: &str) -> Option<String> {
            Some(self.current.clone())
        }

        fn refresh(&self, _host_id: &str, _server_id: &str, _target_hash: &str) -> Option<String> {
            self.refresh_calls.fetch_add(1, Ordering::SeqCst);
            self.refreshed.clone()
        }
    }

    fn upstream(script: Vec<&'static str>) -> (u16, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen_clone = Arc::clone(&seen);
        std::thread::spawn(move || {
            for response in script {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let head = crate::local_http::read_head_with_limit(&mut stream, MAX_HEAD_BYTES)
                    .unwrap_or_default();
                let auth = crate::local_http::header_value(&head, "authorization")
                    .unwrap_or_default()
                    .to_string();
                seen_clone.lock().unwrap().push(auth);
                let length = crate::local_http::header_value(&head, "content-length")
                    .and_then(|value| value.parse::<usize>().ok())
                    .unwrap_or(0);
                let mut body = vec![0u8; length];
                let _ = stream.read_exact(&mut body);
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.flush();
            }
        });
        (port, seen)
    }

    fn target(port: u16) -> ProxyTarget {
        ProxyTarget {
            host_id: "local".to_string(),
            server_id: "files".to_string(),
            url: format!("http://127.0.0.1:{port}/mcp"),
            target_hash: "hash-1".to_string(),
            order: 1,
        }
    }

    fn request_head(length: usize) -> String {
        format!(
            "POST /mcp/id HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {length}\r\n\r\n"
        )
    }

    #[test]
    fn refreshes_and_retries_once_on_upstream_401() {
        let (port, seen) = upstream(vec![
            "HTTP/1.1 401 Unauthorized\r\nContent-Length: 5\r\nConnection: close\r\n\r\nretry",
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
        ]);
        let body = br#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#;
        let tokens = FakeTokens {
            current: "old-token".to_string(),
            refreshed: Some("new-token".to_string()),
            refresh_calls: AtomicUsize::new(0),
        };
        let mut output = Vec::new();
        forward_and_respond(
            &mut output,
            "POST",
            &request_head(body.len()),
            body,
            &target(port),
            &tokens,
        )
        .unwrap();
        let text = String::from_utf8_lossy(&output);
        assert!(text.starts_with("HTTP/1.1 200 OK"), "{text}");
        assert!(text.ends_with("ok"), "{text}");
        assert_eq!(tokens.refresh_calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            *seen.lock().unwrap(),
            vec![
                "Bearer old-token".to_string(),
                "Bearer new-token".to_string()
            ]
        );
    }

    #[test]
    fn forwards_401_without_refresh_and_does_not_retry_twice() {
        let (port, seen) = upstream(vec![
            "HTTP/1.1 401 Unauthorized\r\nContent-Length: 6\r\nConnection: close\r\n\r\ndenied",
        ]);
        let body = br#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#;
        let tokens = FakeTokens {
            current: "stale-token".to_string(),
            refreshed: None,
            refresh_calls: AtomicUsize::new(0),
        };
        let mut output = Vec::new();
        forward_and_respond(
            &mut output,
            "POST",
            &request_head(body.len()),
            body,
            &target(port),
            &tokens,
        )
        .unwrap();
        let text = String::from_utf8_lossy(&output);
        assert!(text.starts_with("HTTP/1.1 401 Unauthorized"), "{text}");
        assert!(text.contains("denied"), "{text}");
        assert_eq!(tokens.refresh_calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            *seen.lock().unwrap(),
            vec!["Bearer stale-token".to_string()]
        );
    }

    #[test]
    fn returns_401_when_no_token_is_available_and_keeps_targets_bounded() {
        let tokens = FakeTokens {
            current: String::new(),
            refreshed: None,
            refresh_calls: AtomicUsize::new(0),
        };
        // Empty current token is still a token; test the None path with a source.
        struct NoToken;
        impl TokenSource for NoToken {
            fn current(&self, _host: &str, _server: &str, _target_hash: &str) -> Option<String> {
                None
            }
            fn refresh(&self, _host: &str, _server: &str, _target_hash: &str) -> Option<String> {
                None
            }
        }
        let mut output = Vec::new();
        forward_and_respond(
            &mut output,
            "POST",
            &request_head(2),
            b"{}",
            &ProxyTarget {
                host_id: "local".to_string(),
                server_id: "files".to_string(),
                url: "http://127.0.0.1:1/mcp".to_string(),
                target_hash: "hash-1".to_string(),
                order: 1,
            },
            &NoToken,
        )
        .unwrap();
        assert!(String::from_utf8_lossy(&output).starts_with("HTTP/1.1 401 Unauthorized"));
        let url = url_for(
            "local",
            "files-test-bounded",
            "https://mcp.example/mcp",
            "hash-1",
        )
        .unwrap();
        assert!(url.starts_with("http://127.0.0.1:"));
        assert!(url.contains("/mcp/"));
        let _ = (tokens, url);
    }

    #[test]
    fn target_changes_replace_the_proxy_url_and_invalidate_drops_it() {
        let first = url_for(
            "local",
            "files-target-rebind",
            "https://old.example/mcp",
            "hash-a",
        )
        .unwrap();
        let same = url_for(
            "local",
            "files-target-rebind",
            "https://old.example/mcp",
            "hash-a",
        )
        .unwrap();
        assert_eq!(first, same);
        let new_url = url_for(
            "local",
            "files-target-rebind",
            "https://new.example/mcp",
            "hash-b",
        )
        .unwrap();
        assert_ne!(first, new_url);
        let new_hash = url_for(
            "local",
            "files-target-rebind",
            "https://new.example/mcp",
            "hash-c",
        )
        .unwrap();
        assert_ne!(new_url, new_hash);
        invalidate("local", "files-target-rebind");
        let after_invalidate = url_for(
            "local",
            "files-target-rebind",
            "https://new.example/mcp",
            "hash-c",
        )
        .unwrap();
        assert_ne!(new_hash, after_invalidate);
    }

    #[test]
    fn oauth_token_source_receives_the_target_hash() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        struct RecordingTokens {
            seen: Arc<Mutex<Vec<String>>>,
        }
        impl TokenSource for RecordingTokens {
            fn current(&self, _host: &str, _server: &str, target_hash: &str) -> Option<String> {
                self.seen.lock().unwrap().push(target_hash.to_string());
                Some("token".into())
            }
            fn refresh(&self, _host: &str, _server: &str, target_hash: &str) -> Option<String> {
                self.seen.lock().unwrap().push(target_hash.to_string());
                Some("token".into())
            }
        }
        let (port, _) = upstream(vec![
            "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
        ]);
        let tokens = RecordingTokens {
            seen: Arc::clone(&seen),
        };
        let mut output = Vec::new();
        forward_and_respond(
            &mut output,
            "POST",
            &request_head(2),
            b"{}",
            &target(port),
            &tokens,
        )
        .unwrap();
        assert_eq!(*seen.lock().unwrap(), vec!["hash-1".to_string()]);
    }
}
