//! Foreground sessions. Commands are local to the main webview.
use crate::{AppError, Result};
use relay_agent::desktop::{Desktop, Request, Status};
use std::sync::Mutex;
use tauri::State;

#[derive(Default)]
pub struct Session(Mutex<Option<Desktop>>);
fn error(e: impl ToString) -> AppError {
    AppError::Controller(e.to_string())
}
impl Session {
    fn with<T>(&self, action: impl FnOnce(&mut Desktop) -> Result<T>) -> Result<T> {
        let mut slot = self.0.lock().map_err(error)?;
        if slot.is_none() {
            *slot = Some(Desktop::new().map_err(error)?)
        }
        action(slot.as_mut().ok_or_else(|| error("No session manager"))?)
    }
}

/// Local status only. The fingerprint is public and expires after each attempt.
#[tauri::command]
pub fn session_status(state: State<'_, Session>) -> Result<Status> {
    state.with(|d| d.status().map_err(error))
}
/// Local user authorizes a specific key, display and capabilities for one session.
#[tauri::command]
pub fn session_start(state: State<'_, Session>, request: Request) -> Result<()> {
    state.with(|d| d.start(request).map_err(error))
}
/// Revocation always available to the local user.
#[tauri::command]
pub fn session_stop(state: State<'_, Session>) -> Result<()> {
    state.with(|d| d.stop().map_err(error))
}
/// Only accepts a locally supplied path during a mutually authorized file session.
#[tauri::command]
pub fn session_send_file(state: State<'_, Session>, path: std::path::PathBuf) -> Result<()> {
    state.with(|d| d.send_file(path).map_err(error))
}
#[derive(serde::Serialize)]
pub struct Monitor {
    id: String,
    label: String,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}
/// Local monitor metadata only. Never opens a capture session.
#[tauri::command]
pub fn session_displays() -> Result<Vec<Monitor>> {
    Ok(relay_media::enumerate_displays()
        .map_err(error)?
        .into_iter()
        .map(|d| Monitor {
            id: d.id.0,
            label: d.name,
            x: d.bounds.x,
            y: d.bounds.y,
            width: d.bounds.width,
            height: d.bounds.height,
        })
        .collect())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn idle_manager_cannot_send_files() {
        let state = Session::default();
        let fingerprint = state
            .with(|d| Ok(d.status().map_err(error)?.fingerprint))
            .unwrap();
        assert_eq!(fingerprint.len(), 64);
        assert!(
            state
                .with(|d| d.send_file("test".into()).map_err(error))
                .is_err()
        );
    }
}
