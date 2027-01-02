mod auth;
mod backends;
mod bridge;
mod claude_agents;
mod config;
mod engine_settings;
mod events;
mod files;
mod git;
mod governance_report;
mod hooks;
mod http;
mod logging;
mod logs;
mod prompts;
mod redaction;
mod runtime_config;
mod signals;
mod snapshots;
mod static_files;
mod vapid;
mod workspaces;
mod ws;

use crate::auth::Auth;
use crate::backends::BackendStore;
use crate::config::{Action, Config, HostFence};
use crate::logging::LogSink;
use crate::runtime_config::RuntimeConfig;
use crate::static_files::StaticFiles;
use std::net::{IpAddr, TcpListener};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let action = match config::parse(args) {
        Ok(action) => action,
        Err(error) => {
            eprintln!("siduo-serve: {error}");
            std::process::exit(2);
        }
    };
    let config = match action {
        Action::Help => {
            println!("{}", config::help_text());
            return;
        }
        Action::Version => {
            println!("siduo-serve {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Action::Run(config) => *config,
    };
    if let Err(error) = run(config) {
        eprintln!("siduo-serve: {error}");
        std::process::exit(1);
    }
}

fn authority(host: IpAddr, port: u16) -> String {
    match host {
        IpAddr::V4(v4) => format!("{v4}:{port}"),
        IpAddr::V6(v6) => format!("[{v6}]:{port}"),
    }
}

fn percent_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.as_bytes() {
        match *byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(*byte as char)
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

fn run(config: Config) -> Result<(), String> {
    let log = Arc::new(LogSink::new(&config.data_dir));
    log.scrub_env_secrets();
    // C3: initialize the shared event broadcast hub.
    events::init_event_hub();

    let launch_token = auth::generate_token()?;
    log.add_secret(&launch_token);

    let listener = TcpListener::bind((config.host, config.port))
        .map_err(|error| format!("无法监听 {}:{}：{error}", config.host, config.port))?;
    let port = listener
        .local_addr()
        .map_err(|error| format!("无法读取监听地址：{error}"))?
        .port();

    let fence = HostFence::new(
        config.host,
        port,
        &config.trusted_hosts,
        config.public_url.as_deref(),
    );
    let runtime = RuntimeConfig::load(&config.data_dir, config.read_only, &log);
    let backends = Arc::new(BackendStore::load(
        &config.data_dir,
        config.backend.clone(),
        log.clone(),
    ));
    // C5: derive VAPID public key from the launch token (stable per server).
    let vapid = vapid::VapidKeys::from_secret(&launch_token);
    let state = Arc::new(http::ServerState {
        auth: Auth::with_store(
            launch_token.clone(),
            128,
            config.data_dir.join("clients.json"),
            config.read_only,
        ),
        fence,
        runtime: Mutex::new(runtime),
        log: log.clone(),
        static_files: StaticFiles::new(config.dist.clone()),
        backend: config.backend.clone(),
        backends,
        workspace: Mutex::new(config.workspace.clone()),
        workspace_root: config.workspaces_root.clone(),
        data_dir: config.data_dir.clone(),
        ws_active: AtomicUsize::new(0),
        max_ws: config.max_ws,
        ws_registry: Mutex::new(Vec::new()),
        vapid_public_key: vapid.public_key,
    });

    let listen_authority = authority(config.host, port);
    let base = match config.public_url.as_deref() {
        Some(url) => url.to_string(),
        None => format!("http://{listen_authority}"),
    };
    let ws_base = if let Some(rest) = base.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = base.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        format!("ws://{listen_authority}")
    };
    let workspace_text = config.workspace.to_string_lossy().to_string();
    let open_url = format!(
        "{base}/#acp={ws_base}/acp&token={launch_token}&cwd={}",
        percent_encode(&workspace_text)
    );

    // Install the signal handlers before announcing the open URL: a client may
    // send SIGTERM as soon as it reads that line, and the flag must already be
    // observed by the accept loop.
    signals::install();

    println!(
        "siduo-serve {} listening on {}",
        env!("CARGO_PKG_VERSION"),
        listen_authority
    );
    println!("workspace: {}", config.workspace.display());
    println!("backend: {}", config.backend.display());
    println!("ui dist: {}", config.dist.display());
    println!("data dir: {}", config.data_dir.display());
    println!("open: {open_url}");

    log.info(
        "server",
        &format!(
            "listening on http://{listen_authority} (workspace={workspace_text}, backend={})",
            config.backend.display()
        ),
    );

    listener
        .set_nonblocking(true)
        .map_err(|error| format!("无法设置非阻塞监听：{error}"))?;

    loop {
        if signals::stop_requested() {
            break;
        }
        match listener.accept() {
            Ok((stream, _peer)) => {
                let _ = stream.set_nonblocking(false);
                let state = state.clone();
                std::thread::spawn(move || {
                    let _ = http::handle_connection(stream, state);
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => {
                log.warn("server", &format!("accept 失败：{error}"));
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }

    log.info("server", "收到退出信号，正在关闭");
    state.shutdown_websockets();
    let deadline = Instant::now() + Duration::from_secs(2);
    while state.ws_active.load(Ordering::SeqCst) > 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    log.info("server", "已退出");
    Ok(())
}
