use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_siduo-serve")
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("siduo-serve-it-{tag}-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn write_index(dist: &Path, marker: &str) {
    std::fs::create_dir_all(dist.join("assets")).unwrap();
    std::fs::write(
        dist.join("index.html"),
        format!("<!doctype html><html><body>{marker}</body></html>"),
    )
    .unwrap();
    std::fs::write(dist.join("assets").join("app.js"), "console.log('siduo');").unwrap();
}

fn backend_script(dir: &Path, tag: &str) -> PathBuf {
    let path = dir.join(format!("fake-acp-{tag}.sh"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let reply = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{{\"protocolVersion\":1,\"fake\":true,\"tag\":\"{tag}\"}}}}"
        );
        std::fs::write(
            &path,
            format!("#!/bin/sh\nwhile IFS= read -r line; do\n  printf '%s\\n' '{reply}'\ndone\n"),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    #[cfg(not(unix))]
    {
        std::fs::write(&path, b"fake backend placeholder").unwrap();
    }
    path
}

struct Server {
    child: Child,
    stdout: BufReader<ChildStdout>,
    port: u16,
    launch_token: String,
    workspace: PathBuf,
    host_header: String,
}

impl Server {
    fn start(dir: &TempDir, tag: &str, extra: &[&str]) -> Self {
        let dist = dir.path.join("dist");
        let workspace = dir.path.join("workspace");
        let data_dir = dir.path.join("data");
        std::fs::create_dir_all(&workspace).unwrap();
        std::fs::create_dir_all(&data_dir).unwrap();
        let backend = backend_script(&dir.path, tag);
        let mut child = Command::new(bin())
            .args([
                "--host",
                "127.0.0.1",
                "--port",
                "0",
                "--workspace",
                workspace.to_str().unwrap(),
                "--backend",
                backend.to_str().unwrap(),
                "--dist",
                dist.to_str().unwrap(),
                "--data-dir",
                data_dir.to_str().unwrap(),
            ])
            .args(extra)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn siduo-serve");
        let stdout = child.stdout.take().unwrap();
        let mut reader = BufReader::new(stdout);
        let deadline = Instant::now() + Duration::from_secs(10);
        let open_url: String = loop {
            if Instant::now() > deadline {
                let _ = child.kill();
                panic!("server did not print an open URL in time");
            }
            let mut line = String::new();
            let read = reader.read_line(&mut line).expect("read startup line");
            if read == 0 {
                let _ = child.kill();
                panic!("server exited before printing an open URL");
            }
            if let Some(rest) = line.trim().strip_prefix("open: ") {
                break rest.to_string();
            }
        };
        let after_hash = open_url.split("token=").nth(1).unwrap_or("");
        let launch_token = after_hash.split('&').next().unwrap_or("").to_string();
        let authority = open_url
            .strip_prefix("http://")
            .and_then(|rest| rest.split('/').next())
            .unwrap_or("")
            .to_string();
        let port = authority
            .rsplit(':')
            .next()
            .unwrap()
            .parse::<u16>()
            .unwrap();
        Self {
            child,
            stdout: reader,
            port,
            launch_token,
            workspace: std::fs::canonicalize(&workspace).unwrap(),
            host_header: authority,
        }
    }

    fn raw_request(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Response {
        let has = |name: &str| {
            headers
                .iter()
                .any(|(key, _)| key.eq_ignore_ascii_case(name))
        };
        let mut raw = format!("{method} {path} HTTP/1.1\r\n");
        if !has("host") {
            raw.push_str(&format!("Host: {}\r\n", self.host_header));
        }
        if !has("connection") {
            raw.push_str("Connection: close\r\n");
        }
        for (name, value) in headers {
            raw.push_str(&format!("{name}: {value}\r\n"));
        }
        if !body.is_empty() {
            raw.push_str(&format!("Content-Length: {}\r\n", body.len()));
        }
        raw.push_str("\r\n");
        let mut bytes = raw.into_bytes();
        bytes.extend_from_slice(body);
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream.write_all(&bytes).unwrap();
        let mut response = Vec::new();
        stream.read_to_end(&mut response).unwrap();
        parse_response(&response)
    }

    fn pair(&self, token: &str) -> Response {
        let body = format!("{{\"token\":\"{token}\"}}");
        self.raw_request(
            "POST",
            "/pair",
            &[("Content-Type", "application/json")],
            body.as_bytes(),
        )
    }

    fn client_token(&self) -> String {
        let response = self.pair(&self.launch_token);
        assert_eq!(response.status, 200, "pair failed: {}", response.text());
        response.json()["token"].as_str().unwrap().to_string()
    }

    fn config(&self, bearer: Option<&str>) -> Response {
        match bearer {
            Some(token) => self.raw_request(
                "GET",
                "/config.json",
                &[("Authorization", &format!("Bearer {token}"))],
                &[],
            ),
            None => self.raw_request("GET", "/config.json", &[], &[]),
        }
    }

    fn settings(&self, bearer: Option<&str>, body: &str) -> Response {
        match bearer {
            Some(token) => self.raw_request(
                "POST",
                "/api/settings",
                &[
                    ("Content-Type", "application/json"),
                    ("Authorization", &format!("Bearer {token}")),
                ],
                body.as_bytes(),
            ),
            None => self.raw_request(
                "POST",
                "/api/settings",
                &[("Content-Type", "application/json")],
                body.as_bytes(),
            ),
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // Keep the stdout reader alive until here so the pipe never closes
        // while the server is still logging.
        let _ = &self.stdout;
    }
}

struct Response {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Response {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap_or(serde_json::Value::Null)
    }
}

fn parse_response(bytes: &[u8]) -> Response {
    let position = bytes
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("response headers");
    let head = String::from_utf8_lossy(&bytes[..position]).into_owned();
    let body = bytes[position + 4..].to_vec();
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or("");
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|value| value.parse::<u16>().ok())
        .unwrap_or(0);
    let mut headers = Vec::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
        }
    }
    Response {
        status,
        headers,
        body,
    }
}

#[test]
fn serves_index_and_completes_pair_and_config_flow() {
    let dir = TempDir::new("flow");
    write_index(&dir.path.join("dist"), "hello-from-test");
    let server = Server::start(&dir, "flow", &[]);

    let index = server.raw_request("GET", "/", &[], &[]);
    assert_eq!(index.status, 200);
    assert!(index.text().contains("hello-from-test"));
    assert_eq!(index.header("x-content-type-options"), Some("nosniff"));
    assert_eq!(index.header("cache-control"), Some("no-store"));

    let asset = server.raw_request("GET", "/assets/app.js", &[], &[]);
    assert_eq!(asset.status, 200);
    assert!(asset
        .header("content-type")
        .unwrap()
        .starts_with("text/javascript"));
    assert_eq!(
        server
            .raw_request("GET", "/assets/missing.js", &[], &[])
            .status,
        404
    );

    // Wrong launch token.
    assert_eq!(server.pair("wrong").status, 403);
    assert_eq!(server.pair("").status, 403);

    // Correct launch token → client token.
    let token = server.client_token();
    assert_eq!(token.len(), 64);

    // /config.json without bearer never exposes the workspace.
    let anonymous = server.config(None);
    assert_eq!(anonymous.status, 200);
    assert!(anonymous.json().get("workspace").is_none());
    assert!(anonymous.json().get("version").is_some());
    assert!(anonymous.json().get("readOnly").is_some());
    assert!(anonymous.json().get("branding").is_some());

    // With the client token the workspace is included.
    let authed = server.config(Some(&token));
    assert_eq!(authed.status, 200);
    assert_eq!(
        authed.json()["workspace"].as_str(),
        Some(server.workspace.to_string_lossy().as_ref())
    );

    // Wrong bearer is treated like anonymous.
    assert!(server
        .config(Some("bogus-token"))
        .json()
        .get("workspace")
        .is_none());

    // WebSocket upgrade attempts without a valid client token are refused.
    let bad_upgrade = server.raw_request(
        "GET",
        "/acp?token=wrong",
        &[
            ("Upgrade", "websocket"),
            ("Connection", "Upgrade"),
            ("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ=="),
            ("Sec-WebSocket-Version", "13"),
        ],
        &[],
    );
    assert_eq!(bad_upgrade.status, 403);
}

#[test]
fn config_declares_server_capabilities_and_settings_require_auth() {
    let dir = TempDir::new("settings-auth");
    write_index(&dir.path.join("dist"), "settings");
    let server = Server::start(&dir, "settings-auth", &[]);

    // Capabilities are public; provider/model/backend only with a valid client
    // token.
    let anonymous = server.config(None).json();
    let caps = anonymous["capabilities"].as_object().expect("capabilities");
    assert_eq!(caps["settings"], serde_json::json!(true));
    assert_eq!(caps["desktop"], serde_json::json!(false));
    assert_eq!(caps["workspaceFiles"], serde_json::json!(true));
    assert_eq!(caps["fileSearch"], serde_json::json!(true));
    assert_eq!(caps["voice"], serde_json::json!(true));
    assert!(anonymous.get("server").is_none());

    // Without a bearer the settings endpoint must not change anything.
    let unauthorized = server.settings(None, r#"{"readOnly":true}"#);
    assert_eq!(unauthorized.status, 401);
    assert_eq!(
        unauthorized.json()["error"],
        serde_json::json!("unauthorized")
    );
    assert_eq!(
        server.config(None).json()["readOnly"],
        serde_json::json!(false)
    );
    let wrong = server.settings(Some("bogus-token"), r#"{"readOnly":true}"#);
    assert_eq!(wrong.status, 401);
    assert_eq!(
        server.config(None).json()["readOnly"],
        serde_json::json!(false)
    );

    let token = server.client_token();
    let authed = server.config(Some(&token)).json();
    let info = authed["server"].as_object().expect("server info");
    assert_eq!(
        info["backend"],
        serde_json::json!("fake-acp-settings-auth.sh")
    );

    // Invalid patches are rejected and leave the state untouched.
    for body in [
        r#"{"branding":{"name":"x"}}"#,
        r#"{"features":{"NotAFeature":true}}"#,
        r#"{"readOnly":"yes"}"#,
        "{}",
        "not json",
    ] {
        let response = server.settings(Some(&token), body);
        assert_eq!(response.status, 400, "body={body} resp={}", response.text());
        assert!(response.json().get("error").is_some());
    }
    assert_eq!(
        server.config(Some(&token)).json()["readOnly"],
        serde_json::json!(false)
    );
}

#[test]
fn settings_update_persists_across_restart() {
    let dir = TempDir::new("settings-write");
    write_index(&dir.path.join("dist"), "settings-write");
    {
        let server = Server::start(&dir, "settings-write", &[]);
        let token = server.client_token();
        let response = server.settings(
            Some(&token),
            r#"{"readOnly":true,"features":{"Terminal":false}}"#,
        );
        assert_eq!(response.status, 200, "resp={}", response.text());
        let updated = response.json();
        assert_eq!(updated["readOnly"], serde_json::json!(true));
        assert_eq!(updated["features"]["Terminal"], serde_json::json!(false));
        assert_eq!(
            updated["workspace"],
            serde_json::json!(server.workspace.to_string_lossy())
        );
        // In-memory state is visible on the next GET.
        assert_eq!(
            server.config(Some(&token)).json()["readOnly"],
            serde_json::json!(true)
        );
    }
    let on_disk: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(dir.path.join("data").join("config.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(on_disk["readOnly"], serde_json::json!(true));
    assert_eq!(on_disk["features"]["Terminal"], serde_json::json!(false));
    assert_eq!(on_disk["branding"]["name"], serde_json::json!("司舵"));

    // A fresh server process reloads what was persisted.
    let restarted = Server::start(&dir, "settings-write", &[]);
    let config = restarted.config(None).json();
    assert_eq!(config["readOnly"], serde_json::json!(true));
    assert_eq!(config["features"]["Terminal"], serde_json::json!(false));

    // Turning readOnly back off is accepted once the state differs.
    let token = restarted.client_token();
    let toggled = restarted.settings(Some(&token), r#"{"readOnly":false}"#);
    assert_eq!(toggled.status, 200, "resp={}", toggled.text());
    assert_eq!(toggled.json()["readOnly"], serde_json::json!(false));
}

#[test]
fn rejects_untrusted_host_and_origin() {
    let dir = TempDir::new("fence");
    write_index(&dir.path.join("dist"), "fence");
    let server = Server::start(&dir, "fence", &[]);

    let bad_host = server.raw_request("GET", "/", &[("Host", "evil.example")], &[]);
    assert_eq!(bad_host.status, 403);

    let bad_origin = server.raw_request(
        "GET",
        "/config.json",
        &[("Origin", "https://evil.example")],
        &[],
    );
    assert_eq!(bad_origin.status, 403);

    let good_origin = server.raw_request(
        "GET",
        "/config.json",
        &[("Origin", "http://127.0.0.1:1")],
        &[],
    );
    // Origin port differs from the listening port → still untrusted.
    assert_eq!(good_origin.status, 403);

    let ok = server.raw_request(
        "GET",
        "/",
        &[("Origin", &format!("http://{}", server.host_header))],
        &[],
    );
    assert_eq!(ok.status, 200);
}

#[test]
fn loads_custom_runtime_config_and_falls_back_when_invalid() {
    let dir = TempDir::new("config-valid");
    write_index(&dir.path.join("dist"), "config");
    std::fs::create_dir_all(dir.path.join("data")).unwrap();
    std::fs::write(
        dir.path.join("data").join("config.json"),
        r#"{"readOnly":true,"branding":{"name":"MySiduo"},"features":{"Terminal":false,"Bogus":true}}"#,
    )
    .unwrap();
    let server = Server::start(&dir, "config-valid", &[]);
    let config = server.config(None).json();
    assert_eq!(config["readOnly"], serde_json::json!(true));
    assert_eq!(config["branding"]["name"], serde_json::json!("MySiduo"));
    assert_eq!(config["features"]["Terminal"], serde_json::json!(false));
    assert!(config["features"].get("Bogus").is_none());

    let dir2 = TempDir::new("config-invalid");
    write_index(&dir2.path.join("dist"), "config-invalid");
    std::fs::create_dir_all(dir2.path.join("data")).unwrap();
    std::fs::write(
        dir2.path.join("data").join("config.json"),
        "{ not valid json",
    )
    .unwrap();
    let server2 = Server::start(&dir2, "config-invalid", &[]);
    let config2 = server2.config(None).json();
    assert_eq!(config2["readOnly"], serde_json::json!(false));
    assert_eq!(config2["branding"]["name"], serde_json::json!("司舵"));
}

#[test]
fn workspace_routes_are_authenticated_and_confined_to_the_root() {
    let dir = TempDir::new("workspace");
    write_index(&dir.path.join("dist"), "workspace");
    // On Windows the TempDir root and the candidate path differ in verbatim
    // (`\\?\`) form: the root passed to --workspace is non-verbatim, but
    // PathBuf::to_string_lossy() on GitHub's temp dir can already carry the
    // verbatim prefix. resolve_candidate() strips the prefix on both sides, so
    // the test must hand it the same shape the server saw at startup.
    let dir_root = dir.path.canonicalize().unwrap();
    let server = Server::start(&dir, "workspace", &[]);
    let token = server.client_token();
    let target = dir_root.join("new-project").join("nested");
    let target_text = target.to_string_lossy().to_string();
    let body = serde_json::json!({"path": target_text}).to_string();
    let auth = format!("Bearer {token}");

    // Without a valid client token nothing is created.
    let unauthorized = server.raw_request(
        "POST",
        "/api/workspace",
        &[("Content-Type", "application/json")],
        body.as_bytes(),
    );
    assert_eq!(unauthorized.status, 401);
    assert!(!target.exists());
    let wrong = server.raw_request(
        "POST",
        "/api/workspace/active",
        &[
            ("Content-Type", "application/json"),
            ("Authorization", "Bearer bogus-token"),
        ],
        body.as_bytes(),
    );
    assert_eq!(wrong.status, 401);

    // Authed create makes the directory, activates it, and reports it.
    let created = server.raw_request(
        "POST",
        "/api/workspace",
        &[
            ("Content-Type", "application/json"),
            ("Authorization", &auth),
        ],
        body.as_bytes(),
    );
    assert_eq!(created.status, 200, "resp={}", created.text());
    let canonical = target.canonicalize().unwrap();
    assert_eq!(
        created.json()["path"].as_str(),
        Some(canonical.to_string_lossy().as_ref())
    );
    assert!(canonical.is_dir());
    let config = server.config(Some(&token)).json();
    assert_eq!(
        config["workspace"].as_str(),
        Some(canonical.to_string_lossy().as_ref())
    );
    assert!(config["server"]["workspacesRoot"].as_str().is_some());
    assert!(config["capabilities"]["workspaceCreate"]
        .as_bool()
        .unwrap_or(false));

    // Switching to an existing directory works; a missing or outside one does not.
    let other = dir.path.join("existing-project");
    std::fs::create_dir_all(&other).unwrap();
    let other_text = std::fs::canonicalize(&other).unwrap();
    let switch_body = serde_json::json!({"path": other_text.to_string_lossy()}).to_string();
    let switched = server.raw_request(
        "POST",
        "/api/workspace/active",
        &[
            ("Content-Type", "application/json"),
            ("Authorization", &auth),
        ],
        switch_body.as_bytes(),
    );
    assert_eq!(switched.status, 200, "resp={}", switched.text());
    assert_eq!(
        server.config(Some(&token)).json()["workspace"].as_str(),
        Some(other_text.to_string_lossy().as_ref())
    );

    let missing_body =
        serde_json::json!({"path": other.join("missing").to_string_lossy()}).to_string();
    let missing = server.raw_request(
        "POST",
        "/api/workspace/active",
        &[
            ("Content-Type", "application/json"),
            ("Authorization", &auth),
        ],
        missing_body.as_bytes(),
    );
    assert_eq!(missing.status, 400);

    let outside = std::env::temp_dir().join(format!("siduo-outside-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&outside);
    let outside_body = serde_json::json!({"path": outside.to_string_lossy()}).to_string();
    let escaped = server.raw_request(
        "POST",
        "/api/workspace",
        &[
            ("Content-Type", "application/json"),
            ("Authorization", &auth),
        ],
        outside_body.as_bytes(),
    );
    assert_eq!(escaped.status, 400);
    assert!(!outside.exists());

    let relative = server.raw_request(
        "POST",
        "/api/workspace",
        &[
            ("Content-Type", "application/json"),
            ("Authorization", &auth),
        ],
        br#"{"path":"relative/project"}"#,
    );
    assert_eq!(relative.status, 400);
    let parent = server.raw_request(
        "POST",
        "/api/workspace",
        &[
            ("Content-Type", "application/json"),
            ("Authorization", &auth),
        ],
        serde_json::json!({"path": format!("{}/../escape", dir.path.display())})
            .to_string()
            .as_bytes(),
    );
    assert_eq!(parent.status, 400);
    let bad_json = server.raw_request(
        "POST",
        "/api/workspace",
        &[
            ("Content-Type", "application/json"),
            ("Authorization", &auth),
        ],
        b"not json",
    );
    assert_eq!(bad_json.status, 400);
}

#[test]
fn read_only_mode_rejects_file_workspace_and_checkout_writes() {
    let dir = TempDir::new("readonly");
    write_index(&dir.path.join("dist"), "readonly");
    let server = Server::start(&dir, "readonly", &["--read-only"]);
    let token = server.client_token();
    let auth = format!("Bearer {token}");
    let post_json = |path: &str, body: &str| {
        server.raw_request(
            "POST",
            path,
            &[
                ("Content-Type", "application/json"),
                ("Authorization", &auth),
            ],
            body.as_bytes(),
        )
    };

    std::fs::write(server.workspace.join("note.txt"), "original").unwrap();
    let write = post_json(
        "/api/files/write",
        r#"{"relative":"note.txt","content":"changed"}"#,
    );
    assert_eq!(write.status, 403, "resp={}", write.text());
    assert_eq!(
        std::fs::read_to_string(server.workspace.join("note.txt")).unwrap(),
        "original"
    );

    let create = post_json("/api/files/create", r#"{"relative":"new.txt"}"#);
    assert_eq!(create.status, 403, "resp={}", create.text());
    assert!(!server.workspace.join("new.txt").exists());

    let create_workspace = post_json(
        "/api/workspace",
        &serde_json::json!({"path": dir.path.join("readonly-new").to_string_lossy()})
            .to_string()
            .to_string(),
    );
    assert_eq!(
        create_workspace.status,
        403,
        "resp={}",
        create_workspace.text()
    );
    assert!(!dir.path.join("readonly-new").exists());

    let checkout = post_json("/api/git/checkout", r#"{"branch":"main"}"#);
    assert_eq!(checkout.status, 403, "resp={}", checkout.text());
}

#[test]
fn backend_registry_routes_are_authenticated_and_keep_secrets_write_only() {
    let dir = TempDir::new("backends");
    write_index(&dir.path.join("dist"), "backends");
    let server = Server::start(&dir, "backends", &[]);
    let token = server.client_token();
    let auth = format!("Bearer {token}");
    let post_json = |path: &str, body: &str| {
        server.raw_request(
            "POST",
            path,
            &[
                ("Content-Type", "application/json"),
                ("Authorization", &auth),
            ],
            body.as_bytes(),
        )
    };

    // Every backend management route requires a client token.
    assert_eq!(
        server.raw_request("GET", "/api/backends", &[], &[]).status,
        401
    );
    assert_eq!(
        server
            .raw_request(
                "POST",
                "/api/backends/save",
                &[("Content-Type", "application/json")],
                br#"{"profile":{}}"#,
            )
            .status,
        401
    );

    let config = server.config(Some(&token)).json();
    assert_eq!(config["capabilities"]["backends"], serde_json::json!(true));
    assert_eq!(config["backends"]["activeId"], serde_json::json!("bundled"));
    assert_eq!(
        config["backends"]["profiles"][0]["builtin"],
        serde_json::json!(true)
    );

    let list = server.raw_request("GET", "/api/backends", &[("Authorization", &auth)], &[]);
    assert_eq!(list.status, 200);
    assert_eq!(
        list.json()["profiles"][0]["id"],
        serde_json::json!("bundled")
    );

    let profile = serde_json::json!({
        "id": "ext-a",
        "name": "External A",
        "transport": {
            "kind": "stdio",
            "command": "/bin/echo",
            "args": ["hello"],
            "cwd": "",
            "envNames": ["EXT_KEY"]
        }
    });
    let saved = post_json(
        "/api/backends/save",
        &serde_json::json!({"profile": profile}).to_string(),
    );
    assert_eq!(saved.status, 200, "resp={}", saved.text());
    let saved_list = saved.json();
    assert_eq!(saved_list["profiles"].as_array().unwrap().len(), 2);
    let entry = saved_list["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "ext-a")
        .unwrap()
        .clone();
    assert_eq!(entry["trusted"], serde_json::json!(true));
    assert!(entry["trustedHash"].as_str().is_some());

    // Unsupported transports are rejected with an actionable message, while a
    // plain ws:// WebSocket profile can be saved.
    let terminal = serde_json::json!({
        "profile": {"id": "term", "name": "Term", "transport": {"kind": "terminal", "command": "x", "args": [], "cwd": "", "envNames": []}}
    });
    let rejected = post_json("/api/backends/save", &terminal.to_string());
    assert_eq!(rejected.status, 400);
    assert!(rejected.json()["error"].as_str().unwrap().contains("终端"));
    let ws = serde_json::json!({
        "profile": {"id": "ws", "name": "WS", "transport": {"kind": "webSocket", "url": "ws://127.0.0.1:9/acp"}}
    });
    let saved_ws = post_json("/api/backends/save", &ws.to_string());
    assert_eq!(saved_ws.status, 200, "resp={}", saved_ws.text());
    let removed_ws = post_json("/api/backends/delete", r#"{"id":"ws"}"#);
    assert_eq!(removed_ws.status, 200, "resp={}", removed_ws.text());

    // Static test view.
    let tested = post_json(
        "/api/backends/test",
        &serde_json::json!({"profile": profile}).to_string(),
    );
    assert_eq!(tested.status, 200);
    assert_eq!(tested.json()["ok"], serde_json::json!(true));
    assert_eq!(tested.json()["hash"].as_str().map(str::len), Some(40));

    // Credentials are write-only: set/present work, nothing echoes the value.
    let set_env = post_json(
        "/api/backends/env/set",
        r#"{"profileId":"ext-a","name":"EXT_KEY","value":"super-secret-value"}"#,
    );
    assert_eq!(set_env.status, 200);
    assert!(!set_env.text().contains("super-secret-value"));
    let present = post_json(
        "/api/backends/env/present",
        r#"{"profileId":"ext-a","name":"EXT_KEY"}"#,
    );
    assert_eq!(present.json(), serde_json::json!(true));
    let undeclared = post_json(
        "/api/backends/env/set",
        r#"{"profileId":"ext-a","name":"OTHER","value":"x"}"#,
    );
    assert_eq!(undeclared.status, 400);
    assert!(!server
        .config(Some(&token))
        .text()
        .contains("super-secret-value"));
    assert!(!server
        .raw_request("GET", "/api/backends", &[("Authorization", &auth)], &[])
        .text()
        .contains("super-secret-value"));

    // Select moves activeId; set-default only moves defaultId.
    let selected = post_json("/api/backends/select", r#"{"id":"ext-a"}"#);
    assert_eq!(selected.status, 200, "resp={}", selected.text());
    assert_eq!(selected.json()["activeId"], serde_json::json!("ext-a"));
    assert_eq!(
        server.config(Some(&token)).json()["backends"]["activeId"],
        serde_json::json!("ext-a")
    );
    let defaulted = post_json("/api/backends/set-default", r#"{"id":"bundled"}"#);
    assert_eq!(defaulted.status, 200, "resp={}", defaulted.text());
    assert_eq!(defaulted.json()["activeId"], serde_json::json!("ext-a"));
    assert_eq!(defaulted.json()["defaultId"], serde_json::json!("bundled"));
    let missing = post_json("/api/backends/select", r#"{"id":"nope"}"#);
    assert_eq!(missing.status, 400);

    let deleted = post_json("/api/backends/delete", r#"{"id":"ext-a"}"#);
    assert_eq!(deleted.status, 200, "resp={}", deleted.text());
    assert_eq!(deleted.json()["profiles"].as_array().unwrap().len(), 1);
    assert_eq!(deleted.json()["activeId"], serde_json::json!("bundled"));

    // Persisted registry reloads across a restart of the server.
    let recreated = post_json(
        "/api/backends/save",
        &serde_json::json!({"profile": profile}).to_string(),
    );
    assert_eq!(recreated.status, 200);
    drop(server);
    let restarted = Server::start(&dir, "backends", &[]);
    let token = restarted.client_token();
    let config = restarted.config(Some(&token)).json();
    assert_eq!(config["backends"]["profiles"].as_array().unwrap().len(), 2);
}

fn run_expecting_failure(args: &[String]) -> std::process::Output {
    let output = Command::new(bin())
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("run siduo-serve");
    assert!(
        !output.status.success(),
        "expected failure, got {:?}",
        output.status
    );
    output
}

#[test]
fn startup_failures_exit_non_zero_with_actionable_errors() {
    let dir = TempDir::new("failures");
    let dist = dir.path.join("dist");
    let workspace = dir.path.join("workspace");
    let data = dir.path.join("data");
    std::fs::create_dir_all(&dist).unwrap();
    write_index(&dist, "ok");
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    let backend = backend_script(&dir.path, "failures");

    let base = |host: &str, port: &str| -> Vec<String> {
        vec![
            "--host".into(),
            host.into(),
            "--port".into(),
            port.into(),
            "--workspace".into(),
            workspace.to_str().unwrap().into(),
            "--backend".into(),
            backend.to_str().unwrap().into(),
            "--dist".into(),
            dist.to_str().unwrap().into(),
            "--data-dir".into(),
            data.to_str().unwrap().into(),
        ]
    };

    // Wildcard bind is rejected.
    let out = run_expecting_failure(&base("0.0.0.0", "0"));
    assert!(String::from_utf8_lossy(&out.stderr).contains("通配"));

    // Non-loopback without explicit opt-in is rejected.
    let out = run_expecting_failure(&base("192.0.2.10", "0"));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--allow-non-loopback"));

    // Missing workspace.
    let mut args = base("127.0.0.1", "0");
    let index = args.iter().position(|a| a == "--workspace").unwrap();
    args[index + 1] = dir.path.join("nope").to_str().unwrap().into();
    let out = run_expecting_failure(&args);
    assert!(String::from_utf8_lossy(&out.stderr).contains("工作区"));

    // Missing backend.
    let mut args = base("127.0.0.1", "0");
    let index = args.iter().position(|a| a == "--backend").unwrap();
    args[index + 1] = dir.path.join("nope-acp").to_str().unwrap().into();
    let out = run_expecting_failure(&args);
    assert!(String::from_utf8_lossy(&out.stderr).contains("后端"));

    // Missing index.html.
    let empty_dist = dir.path.join("empty-dist");
    std::fs::create_dir_all(&empty_dist).unwrap();
    let mut args = base("127.0.0.1", "0");
    let index = args.iter().position(|a| a == "--dist").unwrap();
    args[index + 1] = empty_dist.to_str().unwrap().into();
    let out = run_expecting_failure(&args);
    assert!(String::from_utf8_lossy(&out.stderr).contains("index.html"));

    // Port already in use.
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let busy_port = listener.local_addr().unwrap().port();
    let out = run_expecting_failure(&base("127.0.0.1", &busy_port.to_string()));
    assert!(String::from_utf8_lossy(&out.stderr).contains("无法监听"));
    drop(listener);
}

#[cfg(unix)]
mod websocket {
    use super::*;

    fn masked_frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
        let mask = [0x21u8, 0x43, 0x65, 0x87];
        let mut out = vec![0x80 | opcode];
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

    fn read_server_text(stream: &mut TcpStream) -> String {
        let mut head = [0u8; 2];
        stream.read_exact(&mut head).unwrap();
        let opcode = head[0] & 0x0f;
        let len7 = head[1] & 0x7f;
        let length = match len7 {
            126 => {
                let mut bytes = [0u8; 2];
                stream.read_exact(&mut bytes).unwrap();
                u16::from_be_bytes(bytes) as usize
            }
            127 => {
                let mut bytes = [0u8; 8];
                stream.read_exact(&mut bytes).unwrap();
                u64::from_be_bytes(bytes) as usize
            }
            other => other as usize,
        };
        let mut payload = vec![0u8; length];
        stream.read_exact(&mut payload).unwrap();
        assert_eq!(opcode, 0x1, "expected a text frame");
        String::from_utf8_lossy(&payload).into_owned()
    }

    #[test]
    fn acp_websocket_bridges_text_frames_to_fake_backend() {
        let dir = TempDir::new("ws");
        write_index(&dir.path.join("dist"), "ws");
        let server = Server::start(&dir, "ws", &[]);
        let token = server.client_token();

        let mut stream = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let request = format!(
            "GET /acp?token={token} HTTP/1.1\r\nHost: {}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",
            server.host_header
        );
        stream.write_all(request.as_bytes()).unwrap();

        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        loop {
            stream.read_exact(&mut byte).unwrap();
            head.push(byte[0]);
            if head.ends_with(b"\r\n\r\n") {
                break;
            }
        }
        let head = String::from_utf8_lossy(&head).into_owned();
        assert!(head.starts_with("HTTP/1.1 101"), "upgrade failed: {head}");
        assert!(
            head.contains("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="),
            "accept key missing: {head}"
        );

        let initialize = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
        stream
            .write_all(&masked_frame(0x1, initialize.as_bytes()))
            .unwrap();
        let reply = read_server_text(&mut stream);
        assert!(
            reply.contains("\"protocolVersion\":1"),
            "unexpected reply: {reply}"
        );
        assert!(reply.contains("\"fake\":true"), "unexpected reply: {reply}");

        // Close frame; then the backend child must be gone soon.
        stream.write_all(&masked_frame(0x8, &[0x03, 0xe8])).unwrap();
        drop(stream);

        // The server stays up; its child process (the fake backend) must be
        // reaped when the WebSocket closes. `pgrep -P <server-pid>` looks at
        // real child processes only, so the server's own `--backend` argument
        // cannot produce a false match.
        let server_pid = server.child.id().to_string();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let probe = Command::new("sh")
                .arg("-c")
                .arg(format!("pgrep -P {server_pid} >/dev/null 2>&1"))
                .status()
                .unwrap();
            if !probe.success() {
                break;
            }
            assert!(Instant::now() < deadline, "backend child was left behind");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn open_ws(server: &Server, query: &str, token: &str) -> TcpStream {
        let mut stream = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let request = format!(
            "GET /acp?token={token}{query} HTTP/1.1\r\nHost: {}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",
            server.host_header
        );
        stream.write_all(request.as_bytes()).unwrap();
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        loop {
            stream.read_exact(&mut byte).unwrap();
            head.push(byte[0]);
            if head.ends_with(b"\r\n\r\n") {
                break;
            }
        }
        let head = String::from_utf8_lossy(&head).into_owned();
        assert!(head.starts_with("HTTP/1.1 101"), "upgrade failed: {head}");
        stream
    }

    #[test]
    fn routes_each_websocket_to_the_requested_backend_concurrently() {
        let dir = TempDir::new("ws-multi");
        write_index(&dir.path.join("dist"), "ws-multi");
        let server = Server::start(&dir, "ws-multi", &[]);
        let token = server.client_token();
        let auth = format!("Bearer {token}");
        let script = backend_script(&dir.path, "ext-a");
        let profile = serde_json::json!({
            "id": "ext-a",
            "name": "External A",
            "transport": {
                "kind": "stdio",
                "command": script.to_string_lossy(),
                "args": [],
                "cwd": "",
                "envNames": []
            }
        });
        let saved = server.raw_request(
            "POST",
            "/api/backends/save",
            &[
                ("Content-Type", "application/json"),
                ("Authorization", &auth),
            ],
            serde_json::json!({"profile": profile})
                .to_string()
                .as_bytes(),
        );
        assert_eq!(saved.status, 200, "resp={}", saved.text());

        // Unknown backend id is rejected before the upgrade.
        let unknown = server.raw_request(
            "GET",
            &format!("/acp?token={token}&backend=nope"),
            &[
                ("Upgrade", "websocket"),
                ("Connection", "Upgrade"),
                ("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ=="),
                ("Sec-WebSocket-Version", "13"),
            ],
            &[],
        );
        assert_eq!(unknown.status, 400);

        // One WS to the active (bundled) backend and one explicitly to ext-a,
        // both alive at the same time and served by different processes.
        let mut bundled = open_ws(&server, "", &token);
        let mut external = open_ws(&server, "&backend=ext-a", &token);
        let initialize = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
        bundled
            .write_all(&masked_frame(0x1, initialize.as_bytes()))
            .unwrap();
        external
            .write_all(&masked_frame(0x1, initialize.as_bytes()))
            .unwrap();
        let bundled_reply = read_server_text(&mut bundled);
        let external_reply = read_server_text(&mut external);
        assert!(
            bundled_reply.contains("\"tag\":\"ws-multi\""),
            "unexpected bundled reply: {bundled_reply}"
        );
        assert!(
            external_reply.contains("\"tag\":\"ext-a\""),
            "unexpected external reply: {external_reply}"
        );
        bundled
            .write_all(&masked_frame(0x8, &[0x03, 0xe8]))
            .unwrap();
        external
            .write_all(&masked_frame(0x8, &[0x03, 0xe8]))
            .unwrap();
        drop(bundled);
        drop(external);
    }

    #[test]
    fn sigterm_closes_the_listener_and_exits() {
        let dir = TempDir::new("sigterm");
        write_index(&dir.path.join("dist"), "sigterm");
        let mut server = Server::start(&dir, "sigterm", &[]);

        let status = Command::new("kill")
            .arg("-TERM")
            .arg(server.child.id().to_string())
            .status()
            .unwrap();
        assert!(status.success());

        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Ok(Some(exit)) = server.child.try_wait() {
                assert!(exit.success(), "server did not exit cleanly: {exit:?}");
                break;
            }
            assert!(
                Instant::now() < deadline,
                "server did not exit after SIGTERM"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}
