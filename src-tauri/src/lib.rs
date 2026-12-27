//! Relay application entry point.
//!
//! The binary target (`main.rs`) delegates to [`run`] so the same
//! application can also be embedded on mobile platforms (Tauri convention).

mod commands;
mod error;

pub use error::{AppError, Result};

/// Builds and runs the Relay desktop application.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default()
        .manage(commands::session::Session::default())
        .manage(commands::management::TerminalState::default())
        .manage(relay_agent::monitoring::Monitor::default())
        .setup(|app| {
            commands::devices::setup(app)?;
            commands::shortcuts::setup(app);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app::app_info,
            commands::session::sessions_list,
            commands::session::session_start,
            commands::session::session_stop,
            commands::session::session_displays,
            commands::session::session_send_file,
            commands::session::session_send_files,
            commands::session::library_request,
            commands::session::drag_downloaded,
            commands::session::libraries_list,
            commands::session::libraries_add,
            commands::session::libraries_remove,
            commands::shortcuts::shortcuts_get,
            commands::shortcuts::shortcuts_set,
            commands::management::local_metrics,
            commands::management::local_monitor,
            commands::management::management_request,
            commands::management::management_grants,
            commands::management::management_set_grants,
            commands::management::wake_device,
            commands::management::terminal_start,
            commands::management::terminal_send,
            commands::management::terminal_resize,
            commands::management::terminal_stop,
            commands::native::native_report,
            commands::devices::devices_list,
            commands::devices::device_pair,
            commands::devices::device_confirm,
            commands::devices::device_cancel,
            commands::devices::device_retry,
            commands::devices::device_disconnect,
            commands::devices::device_forget,
            commands::devices::devices_add,
            commands::devices::host_status,
            commands::devices::host_start,
            commands::devices::host_stop,
            commands::devices::host_pair_respond,
            commands::devices::host_revoke,
        ]);
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_global_shortcut::Builder::new().build());
    builder
        .run(tauri::generate_context!())
        .expect("error while running Relay");
}
