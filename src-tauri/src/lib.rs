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
    let builder = tauri::Builder::default().manage(commands::session::Session::default());
    #[cfg(not(feature = "experimental-devices"))]
    let builder = builder.invoke_handler(tauri::generate_handler![
        commands::app::app_info,
        commands::session::session_status,
        commands::session::session_start,
        commands::session::session_stop,
        commands::session::session_displays,
        commands::session::session_send_file,
        commands::native::native_report
    ]);
    #[cfg(feature = "experimental-devices")]
    let builder = builder
        .setup(commands::devices::setup)
        .invoke_handler(tauri::generate_handler![
            commands::app::app_info,
            commands::session::session_status,
            commands::session::session_start,
            commands::session::session_stop,
            commands::session::session_displays,
            commands::session::session_send_file,
            commands::native::native_report,
            commands::devices::devices_list,
            commands::devices::device_pair,
            commands::devices::device_confirm,
            commands::devices::device_cancel,
            commands::devices::device_retry,
            commands::devices::device_disconnect,
            commands::devices::device_forget,
        ]);
    builder
        .run(tauri::generate_context!())
        .expect("error while running Relay");
}
