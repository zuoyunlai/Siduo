#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("Siduo desktop currently supports Windows only");

mod acceptance_sheet;
mod acp_bridge;
mod adapter_facts;
mod app_store;
mod audit;
mod audit_log;
mod backend;
mod backend_discovery;
mod backend_presets;
mod backend_profile;
mod backend_runtime;
mod bootstrap;
mod claude_agents;
mod drafts;
mod engine_settings;
mod example_workspace;
mod features;
mod fsutil;
mod goose;
mod governance;
mod hooks_info;
mod html_preview;
mod image_cache;
mod image_preview;
mod library;
mod local_control;
mod local_http;
mod log_viewer;
mod logging;
mod lsp;
mod mcp_import;
mod mcp_oauth;
mod mcp_oauth_proxy;
mod mcp_registry;
mod mcp_secrets;
mod media;
mod native_apps;
mod native_recipes;
mod native_schedules;
mod native_skills;
mod notify;
mod orchestration;
mod pairing;
mod persist;
mod platform;
mod preview_proxy;
mod process_util;
mod provider_models;
mod query;
mod recipe_sources;
mod redaction;
mod redaction_settings;
mod remote_fs;
mod remote_ssh;
mod review_package;
mod runtime_monitor;
#[cfg(windows)]
mod save_dialog;
#[cfg(not(windows))]
#[path = "save_dialog_unix.rs"]
mod save_dialog;
mod secret_broker;
mod secrets;
mod session_db;
mod sidecar_events;
mod siduo_mcp;
mod skill_collection;
mod skill_files;
mod skill_pack;
mod skill_probe;
mod snapshot_maintenance;
mod snapshots;
mod symbol_index;
mod team_assets;
#[cfg(windows)]
mod terminal;
#[cfg(not(windows))]
#[path = "terminal_unix.rs"]
mod terminal;
mod terminal_backend;
mod theme_fetch;
mod thread_store;
mod transcript_archive;
mod updater;
mod voice;
mod workspace;
mod workspace_scope;
mod workspace_trust;
mod workspace_watch;
mod ws_url_policy;

use goose::{prepare_goose_home, ActiveBackend, BackendRunStatus, BackendState};
use tauri::Manager;

pub fn data_root() -> Result<std::path::PathBuf, String> {
    let local = dirs::data_local_dir().ok_or_else(|| "无法获取本地数据目录".to_string())?;
    let root = local.join("Siduo");
    let legacy = local.join("RustCode");
    if !root.exists() && legacy.is_dir() {
        match std::fs::rename(&legacy, &root) {
            Ok(()) => {}
            // An older build may still hold files in the legacy directory; keep using it.
            Err(error) if legacy.is_dir() => {
                crate::log_warn!("app",
                    "failed to migrate data directory {} -> {}: {error}; using the legacy directory",
                    legacy.display(),
                    root.display()
                );
                return Ok(legacy);
            }
            Err(error) => return Err(error.to_string()),
        }
    }
    std::fs::create_dir_all(&root).map_err(|error| error.to_string())?;
    Ok(root)
}

fn initialize_backend(app: &tauri::App) -> Result<(), String> {
    let root = data_root()?;
    logging::init(root.join("logs"));
    audit_log::init(root.join("logs"));
    if let Err(error) = audit::hydrate_from_root(&root) {
        crate::log_warn!("audit", "failed to load persisted audit stats: {error}");
    }
    if features::is_enabled(&root, features::SHARED_LIBRARY) {
        // Startup MCP registry health pass: provision the builtin entry, prune
        // dangling grants and retry failed credential cleanups.
        match mcp_registry::repair_registry_health(&root) {
            Ok(health) => {
                if health.missing_builtin
                    || !health.dangling_grants.is_empty()
                    || !health.duplicate_names.is_empty()
                    || !health.pending_cleanups.is_empty()
                {
                    crate::log_warn!(
                        "mcp",
                        "startup MCP registry health has unresolved issues: {} dangling grant(s), {} duplicate name group(s), {} pending cleanup(s), missing_builtin={}",
                        health.dangling_grants.len(),
                        health.duplicate_names.len(),
                        health.pending_cleanups.len(),
                        health.missing_builtin
                    );
                }
            }
            Err(error) => {
                crate::log_warn!("mcp", "startup MCP registry health repair failed: {error}");
            }
        }
    }

    // A missing backend binary is fatal: without it the app has no backend to
    // talk to, and the dialog is the only way the user learns why. The exit
    // makes the error arm diverge, so the success path needs no fallback
    // value that could hide a failed lookup.
    let goose_bin = match goose::resolve_goose_binary() {
        Ok(binary) => binary,
        Err(error) => {
            platform::show_error_dialog("司舵启动失败", &error);
            std::process::exit(1);
        }
    };
    let pid_file = root.join("goose-sidecar.pid");
    platform::kill_stale_sidecar(&pid_file)
        .map_err(|error| format!("无法清理旧的司舵后端进程：{error}"))?;

    let home = prepare_goose_home(&root).map_err(|error| error.to_string())?;
    crate::skill_probe::sweep_stale_probes(&root, std::time::Duration::from_secs(24 * 60 * 60));

    let sessions_db = home
        .join("Block")
        .join("goose")
        .join("data")
        .join("sessions")
        .join("sessions.db");
    let session_db_outcome = session_db::ensure_readable(&sessions_db, &goose_bin, &home);
    match &session_db_outcome {
        Ok(session_db::SessionDbOutcome::Repaired { backup }) => {
            crate::log_error!(
                "app",
                "repaired sessions.db; backup at {}",
                backup.display()
            );
        }
        Ok(session_db::SessionDbOutcome::Quarantined { backup }) => {
            crate::log_error!(
                "app",
                "sessions.db is unrecoverable; moved aside; backup at {}",
                backup.display()
            );
        }
        Ok(session_db::SessionDbOutcome::Untouched) => {}
        Err(error) => crate::log_error!("app", "failed to check sessions.db: {error}"),
    }
    let session_db_notice = session_db_outcome.ok().and_then(|outcome| outcome.notice());

    let token = goose::try_generate_token()?;
    let broker = crate::secret_broker::SecretBroker::start()
        .map_err(|error| format!("无法启动密钥代理：{error}"))?;
    let cwd = match std::env::var("SIDUO_WORKSPACE") {
        Ok(path) => path,
        Err(_) => dirs::home_dir()
            .ok_or_else(|| "无法获取用户主目录".to_string())?
            .to_string_lossy()
            .into_owned(),
    };

    // Startup honors the recorded selection only (the feature flag lives in the
    // UI's localStorage). An unreadable file is not fatal: the bundled backend is
    // the documented default (FR-002).
    let backends = backend::load(&root).unwrap_or_else(|error| {
        crate::log_error!("backend", "{error}");
        backend::BackendsFile::default()
    });
    crate::skill_pack::sync_external_bundled_skills(&backends.profiles);
    let plan = crate::bootstrap::startup_plan_with_features(&root, &backends);
    let (active, status) = match &plan {
        crate::bootstrap::StartupPlan::Bundled => {
            (ActiveBackend::Bundled, BackendRunStatus::Starting)
        }
        crate::bootstrap::StartupPlan::External(profile) => (
            ActiveBackend::External {
                id: profile.id.clone(),
                kind: backend::transport_kind(&profile.transport),
            },
            BackendRunStatus::Starting,
        ),
        crate::bootstrap::StartupPlan::Blocked(problems) => (
            crate::bootstrap::active_backend(&backends),
            BackendRunStatus::error(problems.join("；")),
        ),
    };

    let active_workspace = crate::workspace_trust::normalize_key(std::path::Path::new(&cwd));
    app.manage(BackendState {
        token,
        broker_url: broker.url.clone(),
        broker_token: broker.token.clone(),
        cwd,
        home,
        pid_file,
        exiting: std::sync::atomic::AtomicBool::new(false),
        runtimes: std::sync::Arc::new(crate::backend_runtime::RuntimeRegistry::new()),
        apply_epoch: std::sync::atomic::AtomicU64::new(0),
        active: std::sync::RwLock::new(active),
        status: std::sync::RwLock::new(status),
        remote_state: std::sync::RwLock::new(crate::bootstrap::RemoteConnectionState::Idle),
        remote_reason: std::sync::RwLock::new(None),
        remote_profile_id: std::sync::RwLock::new(None),
        remote_active: std::sync::atomic::AtomicBool::new(false),
        diagnostics: std::sync::Mutex::new(std::collections::VecDeque::new()),
        remote_error_type: std::sync::RwLock::new(None),
        remote_error_details: std::sync::RwLock::new(None),
        active_workspace: std::sync::RwLock::new(Some(active_workspace)),
        session_db_notice,
    });
    app.manage(broker);

    let state = app.state::<BackendState>();

    match &plan {
        // FR-002: the built-in path keeps its spawn loop, its fail-fast exit and
        // its sidecar-only event plumbing. The two halves are called directly so
        // each keeps the message it always reported: only the spawn loop carries
        // the log-file suffix.
        crate::bootstrap::StartupPlan::Bundled => {
            crate::bootstrap::start_bundled_sidecar(&state).map_err(|error| {
                format!(
                    "{error}。日志：{}",
                    goose::sidecar_log_path(&state.home).display()
                )
            })?;
            // The bridge helper already returns the user-facing reason prefixed
            // with "无法启动 ACP 票据代理", so it is reported verbatim here: the
            // pre-T008 bridge failure never carried the log suffix, and a second
            // prefix would double it.
            crate::bootstrap::start_bundled_bridge(&state)?;
            start_preview_proxy(app)?;
            // The cold start can finish after the WebView attached its
            // `backend://changed` listener (the window shows while the sidecar
            // readies). Without this broadcast a UI whose first `init` raced the
            // bridge stays on the failure banner until a manual restart.
            crate::bootstrap::emit_backend_changed(app.handle(), &state);

            crate::sidecar_events::watch_oauth(
                app.handle().clone(),
                goose::sidecar_log_path(&state.home),
            );
        }
        // An external backend never blocks window creation and never exits: a
        // failure only becomes a visible `error` status (FR-015, NFR-003).
        crate::bootstrap::StartupPlan::External(profile) => {
            start_preview_proxy(app)?;
            let handle = app.handle().clone();
            let profile = profile.clone();
            // Captured before the thread does any work: a switch bumps
            // `apply_epoch` while this start is spawning and thereby supersedes
            // it, and the late store is refused instead of clobbering the
            // switched-to backend. A `backend_save`/`backend_delete`/death-monitor
            // bump of the public generation deliberately does not, because it
            // leaves this start as the owner of the runtime.
            let expected_apply_epoch = state.apply_epoch.load(std::sync::atomic::Ordering::SeqCst);
            std::thread::spawn(move || {
                let state = handle.state::<BackendState>();
                match crate::bootstrap::apply_external(&state, &profile, expected_apply_epoch) {
                    // A cancel during exit and a start that already lost the
                    // runtime to a switch are not failures: stay silent.
                    Err(error) if crate::backend::is_cancelled(&error) => {}
                    Err(error) if crate::bootstrap::is_superseded(&error) => {}
                    _ => crate::bootstrap::emit_backend_changed(&handle, &state),
                }
            });
        }
        crate::bootstrap::StartupPlan::Blocked(problems) => {
            crate::log_error!(
                "backend",
                "external backend configuration cannot start: {}",
                problems.join("；")
            );
            start_preview_proxy(app)?;
            crate::bootstrap::emit_backend_changed(app.handle(), &state);
        }
    }

    runtime_monitor::spawn_external_backend_monitor(app);
    runtime_monitor::spawn_extra_runtime_monitor(app);
    // Also for external plans: a switch back to the built-in backend (EB T009)
    // can store the first sidecar long after startup, and that one needs the same
    // death monitor as a bundled cold start.
    runtime_monitor::spawn_sidecar_monitor(app);

    Ok(())
}

#[tauri::command]
fn session_db_notice(
    state: tauri::State<'_, goose::BackendState>,
) -> Option<session_db::SessionDbNotice> {
    state.session_db_notice.clone()
}

fn start_preview_proxy(app: &tauri::App) -> Result<(), String> {
    let preview = preview_proxy::PreviewProxy::start()
        .map_err(|error| format!("无法启动预览代理：{error}"))?;
    app.manage(preview_proxy::PreviewState::new(preview));
    Ok(())
}

/// How long the exit watchdog waits for `RunEvent::Exit` before it takes over
/// (FR-010). A healthy teardown finishes in milliseconds; the grace keeps the
/// watchdog from racing it while staying inside the 2 s budget
/// `integrated-terminal-tabs` FR-008 gives the child processes.
const EXIT_WATCHDOG_GRACE: std::time::Duration = std::time::Duration::from_millis(1000);

/// Ceiling for the sidecar reap after its kill. The job object close below
/// terminates the tree anyway, so waiting longer buys nothing and would delay
/// the exit.
const SIDECAR_REAP_BUDGET: std::time::Duration = std::time::Duration::from_secs(2);

/// Stops every child, listener and handle Siduo owns. Shared by `RunEvent::Exit`
/// and the exit watchdog, and safe to call more than once: every step goes
/// through a `take_*`/idempotent entry point, so a second pass only finds empty
/// slots (FR-010).
fn run_exit_cleanup(app: &tauri::AppHandle) {
    // Probe children are sidecar-like `goose` processes outside the sidecar job.
    crate::skill_probe::stop_all();
    // A cached SFTP channel is a live ssh.exe child; leaving it running
    // would strand the process (and its -I identity key) after exit.
    if let Some(sftp) = app.try_state::<remote_fs::SftpState>() {
        sftp.close_all();
    }
    let Some(state) = app.try_state::<BackendState>() else {
        if let Ok(root) = data_root() {
            platform::clear_sidecar_pid(&root.join("goose-sidecar.pid"));
        }
        return;
    };
    state
        .exiting
        .store(true, std::sync::atomic::Ordering::SeqCst);
    if let Some(mut child) = state.runtimes.take_sidecar_child() {
        let _ = child.kill();
        // Bounded reap: a sidecar that ignores the kill must not hold the exit.
        if crate::process_util::reap_within(SIDECAR_REAP_BUDGET, || child.try_wait())
            != crate::process_util::Reap::Exited
        {
            crate::log_warn!(
                "app",
                "bundled sidecar did not exit within {} ms after kill; closing its job object instead",
                SIDECAR_REAP_BUDGET.as_millis()
            );
        }
    }
    // A restart may have spawned a replacement that is not in
    // `child` yet; its pid file is the only handle to it.
    if let Err(error) = platform::kill_stale_sidecar(&state.pid_file) {
        crate::log_warn!("app", "failed to kill a stale sidecar on exit: {error}");
    }
    platform::clear_sidecar_pid(&state.pid_file);
    // Active and pooled runtimes own their process trees; stopping
    // their supervisors and dropping every bridge leaves nothing behind.
    drop(state.take_proxy());
    state.shutdown_all_runtimes();
    // Last handle on the sidecar tree: `KILL_ON_JOB_CLOSE` takes every process
    // still in the job, including children that outlive their parent.
    platform::close_job(state.runtimes.take_sidecar_job());
}

/// Starts the exit watchdog once. `RunEvent::Exit` is not guaranteed: wry
/// destroys the `WebView2` host on the main thread and a hang there means the
/// exit loop never runs, leaving a windowless process with a live sidecar.
/// Nothing else on that thread can take over (the event loop is blocked), so the
/// recovery lives on its own thread.
fn start_exit_watchdog(app: tauri::AppHandle) {
    static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if STARTED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(EXIT_WATCHDOG_GRACE);
        // No window-set probe here on purpose: `Manager::webview_windows` takes
        // the app manager's window lock, and a hung main thread holding that lock
        // would block the watchdog on the very thing it exists for. The label
        // gate in the caller already scoped this to the single main window.
        let exit_delivered = app
            .try_state::<BackendState>()
            .is_some_and(|state| state.exiting.load(std::sync::atomic::Ordering::SeqCst));
        crate::log_warn!(
            "app",
            "main window is gone but the process is still running (RunEvent::Exit delivered: {exit_delivered}); running the exit cleanup from the watchdog thread"
        );
        run_exit_cleanup(&app);
        crate::log_warn!(
            "app",
            "exit cleanup finished on the watchdog path; ending the process"
        );
        // `AppHandle::exit` would only post to the blocked event loop.
        std::process::exit(0);
    });
}

/// Tauri implementation of the governance EventSink trait.
/// Emits blocked events through Tauri's event system to the frontend.
struct TauriEventSink(tauri::AppHandle);

impl crate::governance::hooks::EventSink for TauriEventSink {
    fn emit(&self, event: &str, payload: serde_json::Value) {
        use tauri::Emitter;
        let _ = self.0.emit(event, payload);
    }
}

fn main() {
    if !platform::ensure_single_instance() {
        return;
    }

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(pairing::PairingState::new())
        .manage(local_control::LocalControlState::default())
        .manage(workspace_watch::WatchState::default())
        .manage(symbol_index::SymbolIndexState::default())
        .manage(lsp::LspState::default())
        .manage(drafts::DraftsState::default())
        .manage(terminal::TerminalState::default())
        .manage(remote_fs::SftpState::default())
        .manage(media::MediaState::default())
        .manage(image_cache::ImageCacheState::default())
        .manage(html_preview::HtmlState::default())
        .setup(|app| {
            crate::native_schedules::spawn_scheduler(app.handle().clone());
            crate::orchestration::register_app_handle(app.handle().clone());
            // Inject the Tauri event sink into governance hooks (H2: EventSink decoupling).
            let handle = app.handle().clone();
            crate::governance::hooks::set_event_sink(Box::new(TauriEventSink(handle.clone())));
            if let Err(message) = initialize_backend(app) {
                platform::show_error_dialog("司舵启动失败", &message);
                std::process::exit(1);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            session_db_notice,
            bootstrap::bootstrap,
            bootstrap::set_provider_key,
            bootstrap::has_provider_key,
            bootstrap::clear_provider_key,
            bootstrap::restart_backend,
            bootstrap::app_diagnostics,
            bootstrap::backend_diagnostics,
            bootstrap::backend_list,
            bootstrap::backend_runtime_ensure,
            bootstrap::backend_runtime_stop,
            bootstrap::backend_save,
            bootstrap::backend_delete,
            bootstrap::backend_select,
            bootstrap::backend_set_default,
            thread_store::thread_list,
            thread_store::thread_upsert,
            thread_store::thread_set_binding,
            thread_store::thread_delete,
            bootstrap::backend_status,
            features::features_get,
            features::features_set,
            bootstrap::backend_test,
            bootstrap::backend_test_cancel,
            bootstrap::backend_probe_presets,
            backend_discovery::backend_discover,
            mcp_registry::mcp_registry_list,
            mcp_registry::mcp_grants_list,
            mcp_registry::mcp_registry_overview,
            mcp_registry::mcp_registry_health,
            mcp_registry::mcp_registry_repair,
            mcp_registry::mcp_registry_save,
            mcp_registry::mcp_registry_delete,
            mcp_registry::mcp_registry_diagnose,
            mcp_registry::mcp_grant_set,
            mcp_registry::mcp_grant_clear,
            mcp_registry::mcp_pending_cleanup_retry,
            mcp_registry::mcp_secret_set,
            mcp_registry::mcp_secret_clear,
            mcp_registry::mcp_secret_present,
            mcp_import::mcp_import_scan,
            mcp_import::mcp_import_apply,
            mcp_oauth::mcp_oauth_begin,
            mcp_oauth::mcp_oauth_device_begin,
            mcp_oauth::mcp_oauth_device_poll,
            mcp_oauth::mcp_oauth_complete_loopback,
            mcp_oauth::mcp_oauth_complete_paste,
            mcp_oauth::mcp_oauth_status,
            mcp_oauth::mcp_oauth_refresh,
            mcp_oauth::mcp_oauth_sign_out,
            orchestration::orchestration_list,
            orchestration::orchestration_changes,
            orchestration::orchestration_policy_get,
            orchestration::orchestration_policy_set,
            orchestration::orchestration_settle_turn,
            orchestration::orchestration_answer_gate,
            orchestration::orchestration_answer_ask,
            orchestration::orchestration_claim_wake,
            orchestration::orchestration_ack_wake,
            orchestration::orchestration_claim_dispatch,
            orchestration::orchestration_ack_dispatch,
            orchestration::orchestration_collaboration_start,
            orchestration::orchestration_collaboration_finish,
            orchestration::orchestration_collaboration_cancel,
            audit::audit_stats,
            governance::report::governance_report,
            governance::selfcheck::governance_selfcheck,
            governance::hooks::governance_turn_hooks,
            governance::proc::governance_process_state,
            governance::proc::governance_set_restricted_token,
            siduo_mcp::siduo_mcp_status,
            library::library_list,
            library::library_plan,
            library::library_apply,
            library::library_remove,
            library::siduo_stub_sync,
            skill_pack::restore_bundled_skills,
            library::library_bindings_list,
            library::library_binding_set,
            library::library_copy_remote,
            library::library_skill_get,
            library::library_skill_save,
            library::library_skill_delete,
            library::library_global_skill_list,
            library::library_global_skill_get,
            library::library_global_skill_save,
            library::library_global_skill_delete,
            library::library_global_skill_copy_to_workspace,
            bootstrap::backend_resolve_preset,
            bootstrap::backend_env_set,
            bootstrap::backend_env_clear,
            bootstrap::backend_env_present,
            bootstrap::backend_token_set,
            bootstrap::backend_token_clear,
            bootstrap::backend_token_present,
            bootstrap::remote_test,
            bootstrap::remote_connect,
            bootstrap::remote_disconnect,
            bootstrap::remote_status,
            remote_fs::remote_fs_list,
            remote_fs::remote_fs_read_text,
            remote_fs::remote_fs_stat,
            remote_fs::remote_fs_realpath,
            redaction_settings::get_redaction_rules,
            redaction_settings::save_redaction_rules,
            redaction_settings::preview_redaction,
            log_viewer::list_logs,
            log_viewer::read_log,
            log_viewer::clear_logs,
            engine_settings::read_engine_settings,
            engine_settings::save_engine_setting,
            engine_settings::list_prompts,
            engine_settings::save_prompt,
            engine_settings::reset_prompt,
            engine_settings::has_typesafe_key,
            engine_settings::set_typesafe_key,
            voice::read_voice_settings,
            voice::save_voice_settings,
            voice::set_voice_key,
            voice::clear_voice_key,
            provider_models::list_model_providers,
            provider_models::list_invalid_model_providers,
            provider_models::delete_invalid_model_provider,
            provider_models::get_default_model,
            provider_models::set_default_model,
            provider_models::save_model_provider,
            provider_models::delete_model_provider,
            provider_models::set_model_provider_key,
            provider_models::clear_model_provider_key,
            provider_models::fetch_provider_models,
            provider_models::test_model_provider_connection,
            provider_models::export_model_providers,
            provider_models::import_model_providers,
            provider_models::reset_model_provider,
            pairing::start_pairing,
            pairing::stop_pairing,
            pairing::pairing_status,
            pairing::pairing_clients,
            pairing::revoke_pairing_client,
            local_control::start_local_control,
            local_control::stop_local_control,
            local_control::local_control_status,
            preview_proxy::preview_open,
            preview_proxy::preview_close,
            preview_proxy::preview_status,
            snapshots::snapshot_status,
            snapshots::snapshot_checkpoint,
            snapshots::snapshot_finish,
            snapshots::snapshot_mark_raced,
            snapshots::snapshot_warm,
            snapshots::snapshot_plan_undo,
            snapshots::snapshot_undo,
            snapshots::snapshot_restore_overwritten,
            snapshot_maintenance::snapshot_usage,
            snapshot_maintenance::snapshot_prune,
            local_control::local_control_respond,
            local_control::local_control_publish,
            drafts::draft_get,
            drafts::draft_list,
            drafts::draft_set,
            drafts::draft_delete,
            transcript_archive::archive_transcript_write,
            transcript_archive::archive_transcript_list,
            transcript_archive::archive_transcript_read,
            transcript_archive::archive_transcript_delete,
            terminal::terminal_start,
            terminal::terminal_start_ssh,
            terminal::terminal_input,
            terminal::terminal_resize,
            terminal::terminal_stop,
            terminal::terminal_stop_all,
            terminal::terminal_list,
            terminal::terminal_restart,
            terminal::terminal_snapshot,
            hooks_info::list_hooks,
            hooks_info::native_hook_add,
            hooks_info::native_hook_delete,
            skill_collection::fetch_skill_collection,
            skill_collection::fetch_remote_text,
            recipe_sources::read_recipe_sources,
            recipe_sources::write_recipe_sources,
            app_store::read_app_store,
            app_store::write_app_store,
            skill_probe::start_skill_probe,
            skill_probe::stop_skill_probe,
            claude_agents::list_claude_agents,
            claude_agents::native_agent_create,
            claude_agents::native_agent_update,
            claude_agents::native_agent_delete,
            workspace::validate_workspace,
            workspace::workspace_set_active,
            example_workspace::prepare_example_workspace,
            team_assets::team_assets_export,
            team_assets::team_assets_import_plan,
            team_assets::team_assets_import_apply,
            workspace::create_workspace,
            workspace::list_workspace_dir,
            workspace::search_workspace_files,
            workspace::read_workspace_file,
            workspace::read_workspace_image,
            workspace::read_workspace_file_meta,
            workspace::cancel_workspace_read,
            media::prepare_workspace_media,
            media::release_workspace_media,
            html_preview::prepare_workspace_html,
            html_preview::release_workspace_html,
            html_preview::prepare_app_html,
            html_preview::release_app_html,
            workspace::write_workspace_file,
            save_dialog::save_file_as,
            review_package::write_review_package,
            acceptance_sheet::write_acceptance_sheet,
            workspace::create_workspace_entry,
            workspace::rename_workspace_entry,
            workspace::delete_workspace_entry,
            workspace::workspace_git_branch,
            workspace::workspace_git_branches,
            workspace::workspace_git_status,
            workspace::workspace_git_diff,
            workspace::workspace_git_log,
            workspace::workspace_git_worktrees,
            workspace::workspace_git_worktree_diff_stat,
            workspace::workspace_git_worktree_commit,
            workspace::workspace_git_worktree_create,
            workspace::workspace_git_worktree_remove,
            terminal_backend::terminal_backend_capabilities,
            terminal_backend::terminal_backend_start,
            terminal_backend::terminal_backend_start_saved,
            terminal_backend::terminal_backend_stop,
            terminal_backend::terminal_backend_list,
            terminal_backend::terminal_backend_status,
            workspace::pick_workspace_folder,
            workspace::workspace_git_checkout,
            workspace::search_workspace_entries,
            workspace::search_workspace_contents,
            workspace::reveal_path,
            workspace::open_path,
            workspace_trust::workspace_trust_status,
            workspace_trust::set_workspace_trust,
            workspace_trust::list_workspace_trust,
            workspace_watch::watch_workspace,
            workspace_watch::unwatch_workspace,
            symbol_index::index_workspace,
            symbol_index::search_symbols,
            symbol_index::file_outline,
            symbol_index::update_workspace_file,
            lsp::lsp_diagnostics,
            lsp::lsp_invalidate_cache,
            skill_files::skill_supporting_digests,
            native_skills::native_skill_targets,
            native_skills::native_skill_scope,
            native_skills::native_skill_list,
            native_skills::native_skill_create,
            native_skills::native_skill_update,
            native_skills::native_skill_delete,
            native_skills::native_skill_import,
            native_skills::native_skill_supporting_files,
            native_apps::native_app_list,
            native_apps::native_app_import,
            native_apps::native_app_export,
            native_apps::native_app_delete,
            native_recipes::host_recipe_list,
            native_recipes::host_recipe_save,
            native_recipes::host_recipe_delete,
            native_recipes::host_recipe_to_yaml,
            native_recipes::host_recipe_parse,
            native_schedules::host_schedule_list,
            native_schedules::host_schedule_save,
            native_schedules::host_schedule_delete,
            native_schedules::host_schedule_set_paused,
            native_schedules::host_schedule_run_now,
            native_schedules::host_schedule_collect_due,
            native_schedules::host_schedule_confirm_run,
            native_schedules::host_schedule_release_run,
            notify::notify_turn_done,
            notify::set_window_title,
            updater::check_update,
            updater::install_update,
            theme_fetch::fetch_theme_url
        ])
        .build(tauri::generate_context!());
    let app = match app {
        Ok(app) => app,
        Err(error) => {
            platform::show_error_dialog("司舵启动失败", &error.to_string());
            return;
        }
    };
    app.run(|app, event| match event {
        tauri::RunEvent::Exit => run_exit_cleanup(app),
        // This callback runs before wry removes the destroyed window (and with
        // it the `WebView2` host) on the main thread, so it is the last reliable
        // anchor before a hang there swallows `RunEvent::Exit` (FR-010).
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::Destroyed,
            ..
        } => {
            // Only the main window means the app is on its way out; a future
            // second window closing must not take the process down.
            if label == "main" {
                start_exit_watchdog(app.clone());
            }
        }
        _ => {}
    });
}
