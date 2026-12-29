//! Non-Windows terminal module.
//!
//! The Windows implementation lives in `terminal.rs` and is built on ConPTY. This
//! module exists so the crate compiles outside Windows and every command fails
//! explicitly instead of pretending a terminal exists. A real Unix PTY backend
//! is a separate change; until then Windows is the only platform with terminals.

use serde::Serialize;
use tauri::{AppHandle, State};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalInfo {
    pub id: String,
    pub running: bool,
    pub exit_code: Option<i32>,
    pub cwd: String,
    pub shell: String,
    pub cols: u16,
    pub rows: u16,
    pub kind: String,
    pub profile_id: Option<String>,
}

/// Holds no terminals on non-Windows: there is no terminal implementation yet.
#[derive(Default)]
pub struct TerminalState;

fn unsupported<T>() -> Result<T, String> {
    Err("当前系统暂不支持内置终端（终端目前仅提供 Windows ConPTY 实现）".to_string())
}

pub(crate) fn terminal_info_by_id(_state: &TerminalState, _id: &str) -> Option<TerminalInfo> {
    None
}

pub(crate) fn stop_backend_terminal_for_profile(
    _state: &TerminalState,
    _profile_id: &str,
) -> Result<Option<TerminalInfo>, String> {
    Ok(None)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_backend_terminal(
    _app: &AppHandle,
    _state: &TerminalState,
    _id: &str,
    _profile_id: &str,
    _workspace: &str,
    _argv: &[String],
    _extra_env: &[(String, String)],
    _on_exit: Option<Box<dyn Fn(i32) + Send>>,
) -> Result<TerminalInfo, String> {
    unsupported()
}

pub(crate) fn stop_all_terminals(_state: &TerminalState) -> Result<(), String> {
    Ok(())
}

#[tauri::command(async)]
pub fn terminal_start(
    _backend: State<'_, crate::goose::BackendState>,
    _app: AppHandle,
    _state: State<'_, TerminalState>,
    _workspace: String,
) -> Result<TerminalInfo, String> {
    unsupported()
}

#[tauri::command(async)]
pub async fn terminal_start_ssh(
    _profile_id: String,
    _workspace: String,
    _app: AppHandle,
    _backend_state: State<'_, crate::goose::BackendState>,
    _state: State<'_, TerminalState>,
) -> Result<TerminalInfo, String> {
    unsupported()
}

#[tauri::command(async)]
pub fn terminal_input(
    _state: State<'_, TerminalState>,
    _id: String,
    _data: String,
) -> Result<(), String> {
    unsupported()
}

#[tauri::command(async)]
pub fn terminal_resize(
    _state: State<'_, TerminalState>,
    _id: String,
    _cols: u16,
    _rows: u16,
) -> Result<TerminalInfo, String> {
    unsupported()
}

#[tauri::command(async)]
pub fn terminal_stop(_state: State<'_, TerminalState>, _id: String) -> Result<(), String> {
    Ok(())
}

#[tauri::command(async)]
pub fn terminal_stop_all(_state: State<'_, TerminalState>) -> Result<(), String> {
    Ok(())
}

#[tauri::command(async)]
pub fn terminal_list(_state: State<'_, TerminalState>) -> Result<Vec<TerminalInfo>, String> {
    Ok(Vec::new())
}

#[tauri::command(async)]
pub fn terminal_restart(
    _backend: State<'_, crate::goose::BackendState>,
    _app: AppHandle,
    _state: State<'_, TerminalState>,
    _id: String,
    _workspace: String,
) -> Result<TerminalInfo, String> {
    unsupported()
}

#[tauri::command(async)]
pub fn terminal_snapshot(_state: State<'_, TerminalState>, _id: String) -> Result<String, String> {
    unsupported()
}
