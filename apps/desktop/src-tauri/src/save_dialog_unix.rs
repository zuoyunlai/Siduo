//! Non-Windows save dialog.
//!
//! `save_dialog.rs` is the Win32 `GetSaveFileNameW` implementation. Outside
//! Windows the browser UI saves through its own download path, so this command
//! reports an explicit unsupported error instead of failing to compile.

use tauri::WebviewWindow;

#[tauri::command]
pub fn save_file_as(
    _window: WebviewWindow,
    _default_name: String,
    _content: String,
    _title: String,
    _filter_label: String,
    _extension: Option<String>,
) -> Result<Option<String>, String> {
    Err("当前系统暂不支持原生保存对话框".to_string())
}
