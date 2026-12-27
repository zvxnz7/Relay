//! Foreground sessions. Commands are local to the main webview.
use crate::{AppError, Result};
use relay_agent::desktop::{Desktop, Flow, Request, Status};
use relay_identity::DataRole;
use serde::Serialize;
use std::{collections::BTreeMap, path::PathBuf, sync::Mutex};
use tauri::State;

#[derive(Default)]
pub struct Session(Mutex<Pool>);

#[derive(Default)]
struct Pool {
    desktops: BTreeMap<String, Desktop>,
    flow: Option<Flow>,
}

fn error(e: impl ToString) -> AppError {
    AppError::Controller(e.to_string())
}

fn running(status: &Status) -> bool {
    matches!(status.phase.as_str(), "connecting" | "connected")
}

#[derive(Serialize)]
pub struct SessionInfo {
    id: String,
    #[serde(flatten)]
    status: Status,
}

impl Pool {
    fn list(&mut self) -> Result<Vec<SessionInfo>> {
        let mut result = Vec::new();
        let mut idle = Vec::new();
        for (id, desktop) in &mut self.desktops {
            let status = desktop.status().map_err(error)?;
            if status.phase == "idle" {
                idle.push(id.clone());
            } else {
                result.push(SessionInfo {
                    id: id.clone(),
                    status,
                });
            }
        }
        for id in idle {
            self.desktops.remove(&id);
        }
        Ok(result)
    }

    fn start(&mut self, request: Request) -> Result<()> {
        let statuses = self.list()?;
        let active: Vec<_> = statuses.iter().filter(|s| running(&s.status)).collect();
        if active.len() >= 16
            || (request.host && !active.is_empty())
            || active.iter().any(|s| s.status.host)
        {
            return Err(error(
                "Sharing requires an exclusive session, and at most 16 views can be open",
            ));
        }
        let id = if request.host {
            "host".to_owned()
        } else {
            format!("view:{}", request.display)
        };
        if active.iter().any(|s| s.id == id) {
            return Err(error("This display already has a session"));
        }
        self.desktops
            .retain(|id, _| active.iter().any(|session| &session.id == id));
        let role = if request.host {
            DataRole::Agent
        } else {
            DataRole::Controller
        };
        let mut desktop = Desktop::for_role(role).map_err(error)?;
        if !request.host && request.control {
            if self.flow.as_ref().is_none_or(Flow::is_stopped) {
                self.flow = Some(Flow::new().map_err(error)?);
            }
            let flow = self
                .flow
                .as_ref()
                .ok_or_else(|| error("Input flow unavailable"))?
                .handle();
            desktop.start_with_flow(request, flow).map_err(error)?;
        } else {
            desktop.start(request).map_err(error)?;
        }
        self.desktops.insert(id, desktop);
        Ok(())
    }

    fn stop(&mut self, id: Option<&str>) -> Result<()> {
        if let Some(id) = id {
            self.desktops
                .get_mut(id)
                .ok_or_else(|| error("Session no longer exists"))?
                .stop()
                .map_err(error)?;
        } else {
            for desktop in self.desktops.values_mut() {
                desktop.stop().map_err(error)?;
            }
        }
        Ok(())
    }

    fn send_file(&mut self, id: Option<&str>, path: PathBuf) -> Result<()> {
        let id = match id {
            Some(id) => id.to_owned(),
            None => {
                let eligible: Vec<_> = self
                    .list()?
                    .into_iter()
                    .filter(|s| s.status.phase == "connected" && s.status.files)
                    .map(|s| s.id)
                    .collect();
                if eligible.len() != 1 {
                    return Err(error("Select one session with file access"));
                }
                eligible[0].clone()
            }
        };
        self.desktops
            .get_mut(&id)
            .ok_or_else(|| error("Session no longer exists"))?
            .send_file(path)
            .map_err(error)
    }
}

/// Enumerate local session workers and their current status.
#[tauri::command]
pub fn sessions_list(state: State<'_, Session>) -> Result<Vec<SessionInfo>> {
    state.0.lock().map_err(error)?.list()
}

/// The local user authorizes a specific key, display and capabilities.
#[tauri::command]
pub fn session_start(state: State<'_, Session>, request: Request) -> Result<()> {
    state.0.lock().map_err(error)?.start(request)
}

/// Stop one session or, when no ID is supplied, all sessions.
#[tauri::command]
pub fn session_stop(state: State<'_, Session>, id: Option<String>) -> Result<()> {
    state.0.lock().map_err(error)?.stop(id.as_deref())
}

/// Accept only a local path for an explicitly authorized file session.
#[tauri::command]
pub fn session_send_file(
    state: State<'_, Session>,
    path: PathBuf,
    id: Option<String>,
) -> Result<()> {
    state
        .0
        .lock()
        .map_err(error)?
        .send_file(id.as_deref(), path)
}

#[derive(Serialize)]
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
    fn empty_pool_rejects_file_sends_and_can_stop() {
        let mut pool = Pool::default();
        assert!(pool.list().unwrap().is_empty());
        assert!(pool.send_file(None, "test".into()).is_err());
        assert!(pool.send_file(Some("missing"), "test".into()).is_err());
        pool.stop(None).unwrap();
    }
}
