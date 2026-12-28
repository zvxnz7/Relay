//! Relay application entry point.
//!
//! The desktop binary delegates to [`run`].

mod commands;
mod error;

pub use error::{AppError, Result};
use tauri::Manager;

/// Builds and runs the Relay desktop application.
pub fn run() {
    #[cfg(target_os = "linux")]
    let instance = {
        let directory =
            relay_identity::default_data_dir(relay_identity::DataRole::Controller).join("instance");
        match relay_instance::Instance::acquire(&directory) {
            Ok(relay_instance::Acquired::Primary(instance)) => instance,
            Ok(relay_instance::Acquired::Activated) => return,
            Err(error) => {
                eprintln!("Could not acquire the Relay desktop instance: {error}");
                return;
            }
        }
    };
    let builder = tauri::Builder::default();
    #[cfg(windows)]
    let builder = builder
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            commands::background::show_window(app);
        }))
        .plugin(tauri_plugin_notification::init());
    let builder = builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .arg("--relay-login")
                .build(),
        )
        .manage(commands::session::Session::default())
        .manage(commands::management::TerminalState::default())
        .manage(commands::updates::Updates::new())
        .manage(commands::connections::Connections::new())
        .manage(relay_agent::monitoring::Monitor::default())
        .setup(|app| {
            let executable = if cfg!(windows) {
                "ffmpeg.exe"
            } else {
                "ffmpeg"
            };
            let bundled = app.path().resolve(
                format!("relay-runtime/{executable}"),
                tauri::path::BaseDirectory::Resource,
            )?;
            #[cfg(debug_assertions)]
            let bundled = if bundled.is_file() {
                bundled
            } else {
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("relay-runtime")
                    .join(executable)
            };
            if bundled.is_file() {
                relay_media::configure_bundled_ffmpeg(bundled)?;
            } else if cfg!(debug_assertions) {
                tracing::warn!(
                    "Bundled FFmpeg is unavailable. Run node scripts/prepare-media.mjs."
                );
            } else {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "The bundled FFmpeg runtime is missing. Reinstall Relay.",
                )
                .into());
            }
            #[cfg(target_os = "linux")]
            {
                let handle = app.handle().clone();
                app.manage(instance.listen(move || commands::background::show_window(&handle))?);
            }
            commands::devices::setup(app)?;
            commands::background::setup(app)?;
            commands::shortcuts::setup(app);
            commands::updates::setup(app);
            commands::connections::setup(app);
            Ok(())
        })
        .on_window_event(commands::background::window_event)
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
            commands::native::audio_outputs,
            commands::native::audio_inputs,
            commands::devices::devices_list,
            commands::devices::device_pair,
            commands::devices::device_confirm,
            commands::devices::device_cancel,
            commands::devices::device_retry,
            commands::devices::device_disconnect,
            commands::devices::device_forget,
            commands::devices::devices_add,
            commands::devices::devices_pair_id,
            commands::devices::devices_pair_invitation,
            commands::devices::devices_add_internet,
            commands::devices::host_invitation_create,
            commands::devices::host_invitation_revoke,
            commands::devices::host_status,
            commands::devices::host_start,
            commands::devices::host_stop,
            commands::devices::host_pair_respond,
            commands::devices::host_revoke,
            commands::devices::unattended_enable,
            commands::devices::unattended_disable,
            commands::background::background_get,
            commands::background::background_set,
            commands::updates::updates_get,
            commands::updates::updates_automatic,
            commands::updates::updates_check,
            commands::updates::updates_install,
            commands::connections::connections_list,
            commands::connections::connection_reconnect,
            commands::connections::connection_forget,
            commands::connections::connection_screens,
            commands::connections::connection_quick_connect,
        ]);
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_global_shortcut::Builder::new().build());
    builder
        .build(tauri::generate_context!())
        .expect("error building Relay")
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                commands::background::shutdown(app);
            }
        });
}
