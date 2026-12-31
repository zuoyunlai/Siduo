use crate::acp_bridge::AcpBridge;
use crate::goose::{
    configure_goose_command, generate_token, prepare_goose_home, resolve_goose_binary,
    wait_for_discovered_sidecar, BackendState, SIDECAR_READY_TIMEOUT,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicU16;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tauri::State;

const MAX_PROBES: usize = 2;
const PROBE_TIMEOUT_SECS: u64 = 60;
/// Ceiling for reaping a probe child after its kill; same bounded reap pattern
/// as the SSH supervisor, so a stuck probe never blocks exit (FR-010).
const PROBE_REAP_BUDGET: Duration = Duration::from_secs(2);
const STALE_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

pub struct ProbePaths {
    pub root: PathBuf,
    pub home: PathBuf,
    pub workspace: PathBuf,
}

pub fn probe_paths(base: &Path, probe_id: &str) -> ProbePaths {
    let root = base.join("probes").join(probe_id);
    ProbePaths {
        home: root.join("goose-home"),
        workspace: root.join("workspace"),
        root,
    }
}

pub fn safe_skill_dir(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
            out.push(ch);
        } else {
            out.push('-');
        }
    }
    let out = out.trim_end_matches(['.', ' ']);
    if out.is_empty() || !out.chars().any(|ch| ch.is_ascii_alphanumeric()) {
        return "skill".to_string();
    }
    let stem = out.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    if reserved {
        return "skill".to_string();
    }
    out.to_string()
}

const MAX_PROBE_NAME_CHARS: usize = 128;
const MAX_PROBE_DESCRIPTION_CHARS: usize = 2048;
const MAX_PROBE_CONTENT_BYTES: usize = 1024 * 1024;

fn validate_probe_request(request: &SkillProbeRequest) -> Result<(), String> {
    let name = request.name.trim();
    if name.is_empty() {
        return Err("探测技能名称不能为空".to_string());
    }
    if request.name.chars().count() > MAX_PROBE_NAME_CHARS
        || request.name.chars().any(char::is_control)
    {
        return Err("探测技能名称过长或包含控制字符".to_string());
    }
    let description = request.description.trim();
    if description.chars().count() > MAX_PROBE_DESCRIPTION_CHARS
        || request.description.chars().any(char::is_control)
    {
        return Err("探测技能描述过长或包含控制字符".to_string());
    }
    if request.content.trim().is_empty() {
        return Err("探测技能内容不能为空".to_string());
    }
    if request.content.len() > MAX_PROBE_CONTENT_BYTES {
        return Err("探测技能内容超过 1 MB".to_string());
    }
    Ok(())
}

fn frontmatter_value(label: &str, value: &str) -> Result<String, String> {
    if value.contains(['\r', '\n']) {
        return Err(format!("技能{label}不能包含换行"));
    }
    let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
    Ok(format!("\"{escaped}\""))
}

pub fn write_probe_workspace(
    workspace: &Path,
    name: &str,
    description: &str,
    content: &str,
) -> Result<(), String> {
    let name_value = frontmatter_value("名称", name)?;
    let description_value = frontmatter_value("描述", description)?;
    let directory = workspace
        .join(".agents")
        .join("skills")
        .join(safe_skill_dir(name));
    fs::create_dir_all(&directory).map_err(|error| format!("无法创建探测技能目录：{error}"))?;
    let text =
        format!("---\nname: {name_value}\ndescription: {description_value}\n---\n\n{content}\n");
    fs::write(directory.join("SKILL.md"), text)
        .map_err(|error| format!("无法写入探测技能：{error}"))
}

pub fn copy_probe_config(app_home: &Path, probe_home: &Path) -> Result<(), String> {
    let source = app_home.join("Block").join("goose").join("config");
    let target = probe_home.join("Block").join("goose").join("config");
    fs::create_dir_all(&target).map_err(|error| format!("无法创建探测配置目录：{error}"))?;
    for name in ["config.yaml", "capabilities.json", "AGENTS.md"] {
        let from = source.join(name);
        if from.is_file() {
            fs::copy(&from, target.join(name))
                .map_err(|error| format!("无法复制探测配置 {name}：{error}"))?;
        }
    }
    let providers = source.join("custom_providers");
    if providers.is_dir() {
        copy_dir(&providers, &target.join("custom_providers"))?;
    }
    Ok(())
}

fn copy_dir(source: &Path, target: &Path) -> Result<(), String> {
    fs::create_dir_all(target).map_err(|error| format!("无法创建目录：{error}"))?;
    let entries = fs::read_dir(source).map_err(|error| format!("无法读取目录：{error}"))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let destination = target.join(entry.file_name());
        if path.is_dir() {
            copy_dir(&path, &destination)?;
        } else if path.is_file() {
            fs::copy(&path, &destination)
                .map_err(|error| format!("无法复制文件 {}：{error}", path.display()))?;
        }
    }
    Ok(())
}

pub fn sweep_stale_probes(base: &Path, max_age: Duration) {
    let probes = base.join("probes");
    let Ok(entries) = fs::read_dir(&probes) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let stale = fs::metadata(&path)
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|elapsed| elapsed >= max_age);
        if stale {
            let _ = fs::remove_dir_all(&path);
        }
    }
}

struct Probe {
    child: Option<crate::platform::ManagedChild>,
    proxy: Option<AcpBridge>,
    paths: Option<ProbePaths>,
}

static PROBES: OnceLock<Mutex<HashMap<String, Probe>>> = OnceLock::new();

fn reserve_probe(probe_id: &str) -> Result<(), String> {
    let mut map = probes().lock().map_err(|_| "探测状态不可用".to_string())?;
    if map.len() >= MAX_PROBES {
        return Err("同时最多运行两个技能探测".to_string());
    }
    map.insert(
        probe_id.to_string(),
        Probe {
            child: None,
            proxy: None,
            paths: None,
        },
    );
    Ok(())
}

struct ProbeReservation {
    probe_id: String,
    committed: bool,
}

impl ProbeReservation {
    fn new(probe_id: String) -> Result<Self, String> {
        reserve_probe(&probe_id)?;
        Ok(Self {
            probe_id,
            committed: false,
        })
    }

    fn commit(mut self) {
        self.committed = true;
    }
}

impl Drop for ProbeReservation {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        if let Ok(mut map) = probes().lock() {
            map.remove(&self.probe_id);
        }
    }
}

fn cleanup_probe_root(paths: &ProbePaths) {
    let _ = fs::remove_dir_all(&paths.root);
}

fn prepare_probe(
    paths: &ProbePaths,
    app_home: &Path,
    name: &str,
    description: &str,
    content: &str,
) -> Result<(), String> {
    if let Err(error) = prepare_goose_home(&paths.root) {
        cleanup_probe_root(paths);
        return Err(format!("无法准备探测配置：{error}"));
    }
    if let Err(error) = copy_probe_config(app_home, &paths.home) {
        cleanup_probe_root(paths);
        return Err(error);
    }
    if let Err(error) = write_probe_workspace(&paths.workspace, name, description, content) {
        cleanup_probe_root(paths);
        return Err(error);
    }
    // Probes run with GOOSE_DISABLE_GLOBAL_SKILLS=1, which also hides the
    // app-managed global skills. Put a project-level copy in the probe
    // workspace so the methodology skills stay available, never shadowing the
    // draft skill under test.
    if let Err(error) = crate::skill_pack::write_probe_pack(&paths.workspace, &safe_skill_dir(name))
    {
        cleanup_probe_root(paths);
        return Err(format!("无法写入探测工作区技能：{error}"));
    }
    Ok(())
}

fn probes() -> &'static Mutex<HashMap<String, Probe>> {
    PROBES.get_or_init(|| Mutex::new(HashMap::new()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillProbeRequest {
    pub name: String,
    pub description: String,
    pub content: String,
    pub provider: Option<String>,
    pub model: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillProbeSession {
    pub probe_id: String,
    pub acp_url: String,
    pub ticket: String,
    pub cwd: String,
    pub timeout_secs: u64,
}

pub fn probe_env() -> Vec<(&'static str, &'static str)> {
    vec![
        ("GOOSE_DISABLE_GLOBAL_SKILLS", "1"),
        // The probe workspace is an app-created temp directory; an empty trust
        // file means "trust this workspace" so the draft skill is visible.
        ("SIDUO_WORKSPACE_TRUST_FILE", ""),
    ]
}

#[tauri::command(async)]
pub fn start_skill_probe(
    state: State<'_, BackendState>,
    request: SkillProbeRequest,
) -> Result<SkillProbeSession, String> {
    crate::workspace_scope::require_local_scope(&state)?;
    validate_probe_request(&request)?;
    let probe_id = generate_token();
    let reservation = ProbeReservation::new(probe_id.clone())?;

    let base = state
        .home
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| state.home.clone());
    sweep_stale_probes(&base, STALE_AFTER);

    let paths = probe_paths(&base, &probe_id);
    prepare_probe(
        &paths,
        &state.home,
        &request.name,
        &request.description,
        &request.content,
    )?;

    let token = generate_token();
    let mut extra = probe_env();
    if let Some(provider) = request.provider.as_deref() {
        extra.push(("GOOSE_PROVIDER", provider));
    }
    if let Some(model) = request.model.as_deref() {
        extra.push(("GOOSE_MODEL", model));
    }
    let goose_binary = resolve_goose_binary()?;
    let mut command = configure_goose_command(
        Command::new(goose_binary),
        &paths.home,
        &token,
        &state.broker_url,
        &state.broker_token,
        &extra,
    );
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = match command.spawn() {
        Ok(child) => crate::platform::ManagedChild::from_std(child),
        Err(error) => {
            cleanup_probe_root(&paths);
            return Err(format!("无法启动探测引擎：{error}"));
        }
    };

    let Some(port) = wait_for_discovered_sidecar(&mut child, &token, SIDECAR_READY_TIMEOUT) else {
        let _ = child.kill();
        let _ = child.wait();
        let _ = fs::remove_dir_all(&paths.root);
        return Err("探测引擎启动超时".to_string());
    };
    let upstream = Arc::new(AtomicU16::new(port));
    let proxy = AcpBridge::start(upstream, token).map_err(|error| {
        let _ = child.kill();
        let _ = child.wait();
        let _ = fs::remove_dir_all(&paths.root);
        format!("无法启动探测代理：{error}")
    })?;

    let session = SkillProbeSession {
        probe_id: probe_id.clone(),
        acp_url: format!("ws://127.0.0.1:{}/acp#ticket-auth", proxy.port),
        ticket: proxy.ticket.clone(),
        cwd: paths.workspace.to_string_lossy().to_string(),
        timeout_secs: PROBE_TIMEOUT_SECS,
    };

    let inserted = probes().lock().map_err(|_| "探测状态不可用".to_string());
    match inserted {
        Ok(mut map) => {
            map.insert(
                probe_id.clone(),
                Probe {
                    child: Some(child),
                    proxy: Some(proxy),
                    paths: Some(paths),
                },
            );
            reservation.commit();
            // Audit C9: PROBE_TIMEOUT_SECS used to be advisory — honoured only
            // by the UI. If the UI never calls `stop_skill_probe` (crash,
            // missed handler), the probe engine held one of the two slots
            // until the app exited and new probes were refused. Reap it
            // server-side; a UI stop before the deadline removes the entry so
            // the reaper becomes a no-op.
            let reaper_probe_id = probe_id;
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(PROBE_TIMEOUT_SECS));
                let probe = probes()
                    .lock()
                    .ok()
                    .and_then(|mut map| map.remove(&reaper_probe_id));
                if let Some(probe) = probe {
                    stop_probe(probe);
                }
            });
        }
        Err(error) => {
            let _ = child.kill();
            let _ = crate::process_util::reap_within(PROBE_REAP_BUDGET, || child.try_wait());
            drop(proxy);
            cleanup_probe_root(&paths);
            return Err(error);
        }
    }

    Ok(session)
}

#[tauri::command(async)]
pub fn stop_skill_probe(probe_id: String) {
    let probe = probes()
        .lock()
        .ok()
        .and_then(|mut map| map.remove(&probe_id));
    if let Some(probe) = probe {
        stop_probe(probe);
    }
}

pub fn stop_all() {
    let drained: Vec<Probe> = probes()
        .lock()
        .map(|mut map| map.drain().map(|(_, probe)| probe).collect())
        .unwrap_or_default();
    for probe in drained {
        stop_probe(probe);
    }
}

fn stop_probe(mut probe: Probe) {
    if let Some(mut child) = probe.child.take() {
        let _ = child.kill();
        // Bounded reap: the app exit path calls this, and a probe that ignores
        // the kill must not hold the exit open (FR-010).
        if crate::process_util::reap_within(PROBE_REAP_BUDGET, || child.try_wait())
            != crate::process_util::Reap::Exited
        {
            crate::log_warn!(
                "skill_probe",
                "probe child did not exit within {} ms after kill",
                PROBE_REAP_BUDGET.as_millis()
            );
        }
    }
    drop(probe.proxy.take());
    if let Some(paths) = probe.paths.take() {
        let _ = fs::remove_dir_all(&paths.root);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    fn unique_root() -> PathBuf {
        std::env::temp_dir().join(format!(
            "siduo-skill-probe-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn writes_the_draft_skill_inside_the_probe_workspace() {
        let base = unique_root();
        let paths = probe_paths(&base, "p1");
        write_probe_workspace(
            &paths.workspace,
            "my skill",
            "当用户要导出时使用",
            "先确认格式。",
        )
        .unwrap();

        let text = fs::read_to_string(
            paths
                .workspace
                .join(".agents")
                .join("skills")
                .join("my-skill")
                .join("SKILL.md"),
        )
        .unwrap();
        assert!(text.contains("name: \"my skill\""));
        assert!(text.contains("description: \"当用户要导出时使用\""));
        assert!(text.contains("先确认格式。"));
        fs::remove_dir_all(base).ok();
    }

    #[test]
    fn quotes_and_escapes_frontmatter_values() {
        let base = unique_root();
        let paths = probe_paths(&base, "p2");
        write_probe_workspace(&paths.workspace, "a\"b\\c", "desc: injected", "body").unwrap();

        let text = fs::read_to_string(
            paths
                .workspace
                .join(".agents")
                .join("skills")
                .join("a-b-c")
                .join("SKILL.md"),
        )
        .unwrap();
        assert!(text.contains("name: \"a\\\"b\\\\c\""));
        assert!(text.contains("description: \"desc: injected\""));
        fs::remove_dir_all(base).ok();
    }

    #[test]
    fn rejects_multiline_frontmatter_values() {
        let base = unique_root();
        let paths = probe_paths(&base, "p3");
        let error =
            write_probe_workspace(&paths.workspace, "skill", "line1\ninjected: true", "body")
                .unwrap_err();
        assert!(error.contains("换行"), "{error}");
        assert!(!paths
            .workspace
            .join(".agents")
            .join("skills")
            .join("skill")
            .join("SKILL.md")
            .exists());
        fs::remove_dir_all(base).ok();
    }

    #[test]
    fn probe_slots_are_reserved_before_the_engine_starts() {
        stop_all();
        assert!(reserve_probe("p1").is_ok());
        assert!(reserve_probe("p2").is_ok());
        assert!(reserve_probe("p3").is_err());
        stop_all();
    }

    fn request(name: &str, description: &str, content: &str) -> SkillProbeRequest {
        SkillProbeRequest {
            name: name.to_string(),
            description: description.to_string(),
            content: content.to_string(),
            provider: None,
            model: None,
        }
    }

    #[test]
    fn rejects_oversized_or_control_probe_requests_before_spawning() {
        assert!(validate_probe_request(&request("demo", "desc", "body")).is_ok());
        assert!(validate_probe_request(&request("", "desc", "body")).is_err());
        assert!(validate_probe_request(&request("a\nb", "desc", "body")).is_err());
        assert!(validate_probe_request(&request("demo", "d\n", "body")).is_err());
        assert!(validate_probe_request(&request("demo", "desc", " ")).is_err());
        assert!(validate_probe_request(&request(&"n".repeat(129), "desc", "body")).is_err());
        assert!(validate_probe_request(&request("demo", &"d".repeat(2049), "body")).is_err());
        assert!(
            validate_probe_request(&request("demo", "desc", &"x".repeat(1024 * 1024 + 1))).is_err()
        );
    }

    #[test]
    fn keeps_hostile_skill_names_inside_the_workspace() {
        assert_eq!(safe_skill_dir("../a b"), "..-a-b");
        assert_eq!(safe_skill_dir("技能"), "skill");
        assert_eq!(safe_skill_dir(""), "skill");
        assert_eq!(safe_skill_dir("CON"), "skill");
        assert_eq!(safe_skill_dir("plan."), "plan");
    }

    #[test]
    fn copies_only_the_engine_config_files() {
        let app = unique_root();
        let home = app.join("goose-home");
        let config = home.join("Block").join("goose").join("config");
        fs::create_dir_all(config.join("custom_providers")).unwrap();
        fs::write(config.join("config.yaml"), "GOOSE_MODEL: deepseek-chat\n").unwrap();
        fs::write(config.join("capabilities.json"), "{}").unwrap();
        fs::write(config.join("AGENTS.md"), "bootstrap").unwrap();
        fs::write(config.join("extensions.yaml"), "ignored").unwrap();

        let probe_home = app.join("probe-home");
        copy_probe_config(&home, &probe_home).unwrap();

        assert!(probe_home.join("Block/goose/config/config.yaml").exists());
        assert!(probe_home
            .join("Block/goose/config/capabilities.json")
            .exists());
        assert!(probe_home.join("Block/goose/config/AGENTS.md").exists());
        assert!(!probe_home
            .join("Block/goose/config/extensions.yaml")
            .exists());
        fs::remove_dir_all(app).ok();
    }

    #[test]
    fn sweeps_probe_directories_older_than_the_limit() {
        let base = unique_root();
        let stale = probe_paths(&base, "old");
        fs::create_dir_all(&stale.root).unwrap();
        sweep_stale_probes(&base, Duration::from_secs(0));
        assert!(!stale.root.exists());
        fs::remove_dir_all(base).ok();
    }

    #[test]
    fn probe_env_disables_global_skills() {
        assert!(probe_env().contains(&("GOOSE_DISABLE_GLOBAL_SKILLS", "1")));
    }

    #[test]
    fn probe_env_trusts_the_temporary_workspace() {
        assert!(probe_env().contains(&("SIDUO_WORKSPACE_TRUST_FILE", "")));
    }

    #[test]
    fn unknown_probe_ids_are_ignored() {
        stop_skill_probe("missing".to_string());
    }

    #[test]
    fn cleans_up_when_probe_preparation_fails() {
        let base = unique_root();
        let paths = probe_paths(&base, "p1");
        let blocked = paths
            .workspace
            .join(".agents")
            .join("skills")
            .join("my-skill")
            .join("SKILL.md");
        fs::create_dir_all(&blocked).unwrap();
        let app_home = base.join("app-home");
        fs::create_dir_all(&app_home).unwrap();

        let result = prepare_probe(&paths, &app_home, "my skill", "desc", "body");

        assert!(result.is_err());
        assert!(!paths.root.exists());
        fs::remove_dir_all(base).ok();
    }
}
