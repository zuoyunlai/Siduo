use std::net::IpAddr;
use std::path::PathBuf;

const DEFAULT_PORT: u16 = 8790;
const DEFAULT_MAX_WS: usize = 4;

#[derive(Debug, Clone)]
pub struct Config {
    pub host: IpAddr,
    pub port: u16,
    pub workspace: PathBuf,
    pub workspaces_root: PathBuf,
    pub backend: PathBuf,
    pub dist: PathBuf,
    pub data_dir: PathBuf,
    pub public_url: Option<String>,
    pub trusted_hosts: Vec<String>,
    pub read_only: bool,
    pub allow_non_loopback: bool,
    pub max_ws: usize,
}

pub enum Action {
    // Boxed so the enum stays small: Config dwarfs the unit variants.
    Run(Box<Config>),
    Help,
    Version,
}

pub fn help_text() -> String {
    [
        "siduo-serve - Siduo 无头服务器模式（浏览器对话 MVP）",
        "",
        "用法：siduo-serve [选项]",
        "",
        "  --host <IP>            监听地址，默认 127.0.0.1（不接受 0.0.0.0 / :: 通配）",
        "  --port <PORT>          监听端口，默认 8790；0 表示自动分配",
        "  --workspace <DIR>      工作区目录，默认当前目录",
        "  --workspaces-root <DIR> 允许网页端新建/切换工作区的根目录；默认是 --workspace 的上级目录",
        "  --backend <PATH>       ACP 后端可执行文件，默认在 PATH 查找 goose-acp",
        "  --dist <DIR>           前端构建产物目录（含 index.html），默认 ./ui/dist",
        "  --data-dir <DIR>       数据/日志目录，默认 $XDG_DATA_HOME/Siduo 或 ~/.local/share/Siduo",
        "  --public-url <URL>     对外访问根地址（反代场景），如 https://siduo.example.com/",
        "  --trusted-host <AUTH>  额外接受的 Host/Origin（可重复），如 siduo.example.com",
        "  --read-only            以只读模式启动（网页端隐藏输入）",
        "  --allow-non-loopback   允许绑定非回环地址（默认拒绝）",
        "  --max-connections <N>  并发 WebSocket 会话上限，默认 4",
        "  --version              打印版本",
        "  --help                 打印本帮助",
    ]
    .join("\n")
}

fn env_nonempty(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn default_workspace() -> PathBuf {
    env_nonempty("SIDUO_WORKSPACE")
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn default_data_dir() -> PathBuf {
    if let Some(dir) = env_nonempty("SIDUO_DATA_DIR") {
        return PathBuf::from(dir);
    }
    if cfg!(windows) {
        if let Some(local) = env_nonempty("LOCALAPPDATA") {
            return PathBuf::from(local).join("Siduo");
        }
        if let Some(profile) = env_nonempty("USERPROFILE") {
            return PathBuf::from(profile)
                .join("AppData")
                .join("Local")
                .join("Siduo");
        }
    } else if let Some(xdg) = env_nonempty("XDG_DATA_HOME") {
        return PathBuf::from(xdg).join("Siduo");
    } else if let Some(home) = env_nonempty("HOME") {
        return PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("Siduo");
    }
    PathBuf::from(".siduo-data")
}

fn default_dist() -> PathBuf {
    if let Some(dir) = env_nonempty("SIDUO_UI_DIST") {
        return PathBuf::from(dir);
    }
    let cwd_candidate = std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("ui")
        .join("dist");
    if cwd_candidate.join("index.html").is_file() {
        return cwd_candidate;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for candidate in [
                dir.join("ui").join("dist"),
                dir.join("..").join("ui").join("dist"),
                dir.join("..").join("..").join("ui").join("dist"),
            ] {
                if candidate.join("index.html").is_file() {
                    return candidate;
                }
            }
        }
    }
    cwd_candidate
}

fn resolve_backend(raw: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(raw);
    let looks_like_path =
        path.is_absolute() || raw.contains('/') || raw.contains('\\') || raw.starts_with('.');
    if looks_like_path {
        return Ok(path);
    }
    let search = std::env::var_os("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&search) {
        let candidate = dir.join(raw);
        if candidate.is_file() {
            return Ok(candidate);
        }
        if cfg!(windows) {
            for ext in ["exe", "cmd", "bat"] {
                let with_ext = dir.join(format!("{raw}.{ext}"));
                if with_ext.is_file() {
                    return Ok(with_ext);
                }
            }
        }
    }
    Err(format!(
        "找不到后端可执行文件 `{raw}`（请用 --backend 指定 goose-acp 的路径，或设置 SIDUO_ACP_BACKEND）"
    ))
}

fn parse_host(raw: &str) -> Result<IpAddr, String> {
    raw.trim()
        .parse::<IpAddr>()
        .map_err(|_| format!("--host 必须是具体的 IPv4/IPv6 地址，收到 `{raw}`"))
}

fn parse_port(raw: &str) -> Result<u16, String> {
    raw.trim()
        .parse::<u16>()
        .map_err(|_| format!("--port 必须是 0-65535 的数字，收到 `{raw}`"))
}

fn parse_bool(raw: &str) -> Result<bool, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        _ => Err(format!("布尔值不合法：`{raw}`")),
    }
}

pub fn parse<I: IntoIterator<Item = String>>(args: I) -> Result<Action, String> {
    let mut host: IpAddr = match env_nonempty("SIDUO_SERVE_HOST") {
        Some(raw) => parse_host(&raw)?,
        None => IpAddr::from([127, 0, 0, 1]),
    };
    let mut port: u16 = match env_nonempty("SIDUO_SERVE_PORT") {
        Some(raw) => parse_port(&raw)?,
        None => DEFAULT_PORT,
    };
    let mut workspace = default_workspace();
    let mut workspaces_root_raw: Option<String> = env_nonempty("SIDUO_WORKSPACES_ROOT");
    let mut backend_raw: Option<String> = None;
    let mut dist = default_dist();
    let mut data_dir = default_data_dir();
    let mut public_url: Option<String> = env_nonempty("SIDUO_PUBLIC_URL");
    let mut trusted_hosts: Vec<String> = env_nonempty("SIDUO_TRUSTED_HOSTS")
        .map(|value| {
            value
                .split(',')
                .map(|part| part.trim().to_string())
                .filter(|part| !part.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let mut read_only = match env_nonempty("SIDUO_SERVE_READ_ONLY") {
        Some(raw) => parse_bool(&raw)?,
        None => false,
    };
    let mut allow_non_loopback = match env_nonempty("SIDUO_SERVE_ALLOW_NON_LOOPBACK") {
        Some(raw) => parse_bool(&raw)?,
        None => false,
    };
    let mut max_ws: usize = DEFAULT_MAX_WS;

    let mut args = args.into_iter();
    let _program = args.next();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => return Ok(Action::Help),
            "--version" | "-V" => return Ok(Action::Version),
            "--read-only" => read_only = true,
            "--allow-non-loopback" => allow_non_loopback = true,
            "--host" => {
                let value = args.next().ok_or("--host 缺少参数值")?;
                host = parse_host(&value)?;
            }
            "--port" => {
                let value = args.next().ok_or("--port 缺少参数值")?;
                port = parse_port(&value)?;
            }
            "--workspace" => {
                let value = args.next().ok_or("--workspace 缺少参数值")?;
                workspace = PathBuf::from(value);
            }
            "--workspaces-root" => {
                workspaces_root_raw = Some(args.next().ok_or("--workspaces-root 缺少参数值")?);
            }
            "--backend" => {
                backend_raw = Some(args.next().ok_or("--backend 缺少参数值")?);
            }
            "--dist" => {
                let value = args.next().ok_or("--dist 缺少参数值")?;
                dist = PathBuf::from(value);
            }
            "--data-dir" => {
                let value = args.next().ok_or("--data-dir 缺少参数值")?;
                data_dir = PathBuf::from(value);
            }
            "--public-url" => {
                public_url = Some(args.next().ok_or("--public-url 缺少参数值")?);
            }
            "--trusted-host" => {
                trusted_hosts.push(args.next().ok_or("--trusted-host 缺少参数值")?);
            }
            "--max-connections" => {
                let value = args.next().ok_or("--max-connections 缺少参数值")?;
                max_ws = value
                    .parse::<usize>()
                    .map_err(|_| format!("--max-connections 必须是正整数，收到 `{value}`"))?;
                if max_ws == 0 {
                    return Err("--max-connections 必须大于 0".to_string());
                }
            }
            other => {
                return Err(format!("未知参数 `{other}`（用 --help 查看可用参数）"));
            }
        }
    }

    let backend = resolve_backend(
        backend_raw
            .or_else(|| env_nonempty("SIDUO_ACP_BACKEND"))
            .as_deref()
            .unwrap_or("goose-acp"),
    )?;

    let mut config = Config {
        host,
        port,
        workspace,
        workspaces_root: workspaces_root_raw.map(PathBuf::from).unwrap_or_default(),
        backend,
        dist,
        data_dir,
        public_url,
        trusted_hosts,
        read_only,
        allow_non_loopback,
        max_ws,
    };
    config.validate()?;
    Ok(Action::Run(Box::new(config)))
}

impl Config {
    fn validate(&mut self) -> Result<(), String> {
        if self.host.is_unspecified() {
            return Err(format!(
                "--host {} 是通配地址，会暴露到所有网络接口；请绑定一个具体地址（例如 127.0.0.1）",
                self.host
            ));
        }
        if !self.host.is_loopback() && !self.allow_non_loopback {
            return Err(format!(
                "--host {} 不是回环地址；默认拒绝，如确需非回环监听请显式加 --allow-non-loopback 并前置 TLS 反向代理",
                self.host
            ));
        }

        let workspace = std::fs::canonicalize(&self.workspace).map_err(|error| {
            format!("工作区目录不可用：{}（{error}）", self.workspace.display())
        })?;
        if !workspace.is_dir() {
            return Err(format!("工作区路径不是目录：{}", workspace.display()));
        }
        std::fs::read_dir(&workspace)
            .map_err(|error| format!("工作区目录无读取权限：{}（{error}）", workspace.display()))?;
        let root = if self.workspaces_root.as_os_str().is_empty() {
            workspace.parent().map(PathBuf::from).ok_or_else(|| {
                "无法从 --workspace 推导工作区根目录，请用 --workspaces-root 指定".to_string()
            })?
        } else {
            self.workspaces_root.clone()
        };
        let root = std::fs::canonicalize(&root)
            .map_err(|error| format!("工作区根目录不可用：{}（{error}）", root.display()))?;
        if !root.is_dir() {
            return Err(format!("工作区根目录不是目录：{}", root.display()));
        }
        if !workspace.starts_with(&root) {
            return Err(format!(
                "--workspace（{}）必须位于 --workspaces-root（{}）之内",
                workspace.display(),
                root.display()
            ));
        }
        self.workspaces_root = root;
        self.workspace = workspace;

        let backend = std::fs::canonicalize(&self.backend).map_err(|error| {
            format!(
                "找不到后端可执行文件：{}（{error}）",
                self.backend.display()
            )
        })?;
        if !backend.is_file() {
            return Err(format!("后端路径不是文件：{}", backend.display()));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&backend)
                .map_err(|error| format!("无法读取后端可执行文件：{error}"))?
                .permissions()
                .mode();
            if mode & 0o111 == 0 {
                return Err(format!("后端文件没有可执行权限：{}", backend.display()));
            }
        }
        self.backend = backend;

        let dist = std::fs::canonicalize(&self.dist).map_err(|error| {
            format!("前端构建产物目录不可用：{}（{error}）", self.dist.display())
        })?;
        if !dist.is_dir() {
            return Err(format!("前端构建产物路径不是目录：{}", dist.display()));
        }
        if !dist.join("index.html").is_file() {
            return Err(format!(
                "前端构建产物目录缺少 index.html：{}（先构建 ui，或用 --dist 指定）",
                dist.display()
            ));
        }
        self.dist = dist;

        std::fs::create_dir_all(&self.data_dir)
            .map_err(|error| format!("无法创建数据目录 {}：{error}", self.data_dir.display()))?;
        self.data_dir = std::fs::canonicalize(&self.data_dir)
            .map_err(|error| format!("数据目录不可用：{error}"))?;

        if let Some(raw) = self.public_url.clone() {
            let normalized = normalize_public_url(&raw)?;
            self.public_url = Some(normalized);
        }

        let mut normalized_hosts = Vec::with_capacity(self.trusted_hosts.len());
        for raw in &self.trusted_hosts {
            normalized_hosts.push(normalize_trusted_host(raw)?);
        }
        self.trusted_hosts = normalized_hosts;

        Ok(())
    }
}

pub fn normalize_public_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    let (scheme, rest) = if let Some(rest) = lower.strip_prefix("https://") {
        ("https", rest)
    } else if let Some(rest) = lower.strip_prefix("http://") {
        ("http", rest)
    } else {
        return Err(format!(
            "--public-url 必须以 http:// 或 https:// 开头，收到 `{raw}`"
        ));
    };
    if rest.is_empty() {
        return Err(format!("--public-url 缺少主机名：`{raw}`"));
    }
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty()
        || authority.contains('@')
        || authority.contains('?')
        || authority.contains('#')
    {
        return Err(format!("--public-url 的主机部分不合法：`{raw}`"));
    }
    Ok(format!("{scheme}://{authority}"))
}

pub fn normalize_trusted_host(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return Err("--trusted-host 不能为空".to_string());
    }
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(&trimmed);
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err(format!("--trusted-host 不合法：`{raw}`"));
    }
    Ok(authority.to_string())
}

pub fn authority_of_url(url: &str) -> String {
    let lower = url.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .unwrap_or(&lower);
    rest.split('/').next().unwrap_or(rest).to_string()
}

fn host_with_brackets(host: IpAddr) -> String {
    match host {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => format!("[{v6}]"),
    }
}

/// The Host/Origin fence (FR-008, NFR-001). An authority matches an entry
/// exactly, or a bare-hostname entry matches any port of that host.
#[derive(Debug, Clone)]
pub struct HostFence {
    entries: Vec<String>,
}

impl HostFence {
    pub fn new(host: IpAddr, port: u16, extra: &[String], public_url: Option<&str>) -> Self {
        let mut entries = vec![format!("{}:{port}", host_with_brackets(host))];
        if host.is_loopback() {
            for name in ["127.0.0.1", "localhost", "[::1]"] {
                let entry = format!("{name}:{port}");
                if !entries.contains(&entry) {
                    entries.push(entry);
                }
            }
        }
        for item in extra {
            let item = item.to_ascii_lowercase();
            if !entries.contains(&item) {
                entries.push(item);
            }
        }
        if let Some(url) = public_url {
            let authority = authority_of_url(url);
            if !authority.is_empty() && !entries.contains(&authority) {
                entries.push(authority);
            }
        }
        Self { entries }
    }

    pub fn allows(&self, authority: &str) -> bool {
        let authority = authority.trim().to_ascii_lowercase();
        if authority.is_empty() {
            return false;
        }
        if self.entries.iter().any(|entry| entry == &authority) {
            return true;
        }
        let host_only = host_part(&authority);
        self.entries
            .iter()
            .any(|entry| !entry.contains(':') && entry == &host_only)
    }

    pub fn host_allowed(&self, host_header: Option<&str>) -> bool {
        match host_header {
            Some(value) => self.allows(value),
            None => false,
        }
    }

    /// `Origin` is optional (non-browser clients). When present it must name an
    /// authority this server trusts.
    pub fn origin_allowed(&self, origin: Option<&str>) -> bool {
        match origin {
            None => true,
            Some(value) => match origin_authority(value) {
                Some(authority) => self.allows(&authority),
                None => false,
            },
        }
    }
}

fn host_part(authority: &str) -> String {
    if authority.starts_with('[') {
        if let Some(index) = authority.find(']') {
            return authority[..=index].to_string();
        }
    }
    match authority.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => {
            host.to_string()
        }
        _ => authority.to_string(),
    }
}

pub fn origin_authority(origin: &str) -> Option<String> {
    let lower = origin.trim().to_ascii_lowercase();
    let rest = lower
        .strip_prefix("http://")
        .or_else(|| lower.strip_prefix("https://"))?;
    let authority = rest.split('/').next()?;
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    Some(authority.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_public_url_and_rejects_bad_schemes() {
        assert_eq!(
            normalize_public_url("HTTPS://Siduo.Example.com/").unwrap(),
            "https://siduo.example.com"
        );
        assert!(normalize_public_url("ftp://example.com").is_err());
        assert!(normalize_public_url("https://user@example.com").is_err());
    }

    #[test]
    fn fence_accepts_loopback_aliases_and_ipv6_brackets() {
        let fence = HostFence::new(
            IpAddr::from([127, 0, 0, 1]),
            8790,
            &[
                "siduo.example.com:443".to_string(),
                "proxy.internal".to_string(),
            ],
            Some("https://siduo.example.com"),
        );
        assert!(fence.allows("127.0.0.1:8790"));
        assert!(fence.allows("localhost:8790"));
        assert!(fence.allows("[::1]:8790"));
        assert!(fence.allows("siduo.example.com:443"));
        assert!(fence.allows("siduo.example.com"));
        assert!(fence.allows("proxy.internal:9999"));
        assert!(!fence.allows("evil.example.com"));
        assert!(!fence.host_allowed(None));
    }

    #[test]
    fn origin_fence_requires_trusted_authority() {
        let fence = HostFence::new(
            IpAddr::from([127, 0, 0, 1]),
            8790,
            &[],
            Some("https://siduo.example.com"),
        );
        assert!(fence.origin_allowed(None));
        assert!(fence.origin_allowed(Some("http://127.0.0.1:8790")));
        assert!(fence.origin_allowed(Some("https://siduo.example.com")));
        assert!(!fence.origin_allowed(Some("https://evil.example.com")));
        assert!(!fence.origin_allowed(Some("null")));
    }
}
