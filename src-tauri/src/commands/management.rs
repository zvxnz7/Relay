//! Local and paired-host management. Host grants can only be changed locally.
use crate::{AppError, Result};
use relay_agent::management::{self, GrantStore, ManagementConnection};
use relay_identity::{DataRole, default_data_dir};
use relay_pairing::TrustStore;
use relay_protocol::{
    Message,
    management::{Grants, Metrics, Request, Response},
};
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    sync::atomic::{AtomicU64, Ordering},
};
use tauri::{Emitter, Manager};
use tokio::sync::{Mutex, mpsc};

fn error(e: impl ToString) -> AppError {
    AppError::Controller(e.to_string())
}
fn address(value: &str) -> Result<SocketAddr> {
    let address: SocketAddr = value.parse().map_err(error)?;
    if address.port() == 0 || address.ip().is_unspecified() {
        return Err(error("Enter a reachable address"));
    }
    Ok(address)
}

#[tauri::command]
pub async fn local_metrics() -> Result<Metrics> {
    tokio::task::spawn_blocking(management::metrics)
        .await
        .map_err(error)
}

/// Requires a locally paired host and a separate grant on that host.
#[tauri::command]
pub async fn management_request(
    peer: String,
    endpoint: String,
    request: Request,
) -> Result<Response> {
    management::request(
        &default_data_dir(DataRole::Controller),
        &peer,
        address(&endpoint)?,
        request,
    )
    .await
    .map_err(error)
}

#[tauri::command]
pub fn management_grants() -> Result<BTreeMap<String, Grants>> {
    GrantStore::new(default_data_dir(DataRole::Agent))
        .list()
        .map_err(error)
}

/// A local user explicitly grants or revokes permissions for a paired controller.
#[tauri::command]
pub fn management_set_grants(peer: String, grants: Grants) -> Result<()> {
    let directory = default_data_dir(DataRole::Agent);
    let trust = TrustStore::open(TrustStore::in_directory(&directory)).map_err(error)?;
    GrantStore::new(directory)
        .set(&trust, &peer, grants)
        .map_err(error)
}

/// Sends a magic packet from this computer to the user-specified address.
#[tauri::command]
pub async fn wake_device(mac: String, endpoint: String) -> Result<()> {
    management::wake(&mac, address(&endpoint)?)
        .await
        .map_err(error)
}

enum TerminalCommand {
    Input(String),
    Stop,
}
struct Running {
    id: u64,
    sender: mpsc::Sender<TerminalCommand>,
}
#[derive(Default)]
pub struct TerminalState {
    running: Mutex<Option<Running>>,
    next: AtomicU64,
}

/// Open a shell only after the remote host confirms its local terminal grant.
#[tauri::command]
pub async fn terminal_start(
    app: tauri::AppHandle,
    state: tauri::State<'_, TerminalState>,
    peer: String,
    endpoint: String,
) -> Result<()> {
    let mut running = state.running.lock().await;
    if running.is_some() {
        return Err(error("A terminal is already open"));
    }
    let ManagementConnection {
        endpoint: transport,
        mut session,
    } = tokio::time::timeout(
        std::time::Duration::from_secs(8),
        management::connect(
            &default_data_dir(DataRole::Controller),
            &peer,
            address(&endpoint)?,
        ),
    )
    .await
    .map_err(error)?
    .map_err(error)?;
    session
        .send(&Message::ManagementRequest {
            request: Request::Terminal,
        })
        .await
        .map_err(error)?;
    match tokio::time::timeout(std::time::Duration::from_secs(10), session.recv())
        .await
        .map_err(error)?
        .map_err(error)?
    {
        Message::ManagementResponse {
            response: Response::TerminalReady,
        } => {}
        Message::ManagementResponse {
            response: Response::Error { message },
        } => return Err(error(message)),
        _ => return Err(error("Unexpected terminal response")),
    }
    let (connection, mut tx, mut rx) = session.into_streams();
    let (sender, mut commands) = mpsc::channel::<TerminalCommand>(32);
    let id = state.next.fetch_add(1, Ordering::Relaxed);
    *running = Some(Running { id, sender });
    drop(running);
    tauri::async_runtime::spawn(async move {
        let _transport = transport;
        let read = async {
            loop {
                match relay_transport::connection::recv_message(&mut rx)
                    .await
                    .map_err(error)?
                {
                    Message::TerminalOutput { data } if data.len() <= 4096 => {
                        app.emit("terminal-output", data).map_err(error)?;
                    }
                    _ => return Err(error("Unexpected terminal output")),
                }
            }
        };
        let write = async {
            while let Some(command) = commands.recv().await {
                let message = match command {
                    TerminalCommand::Input(data) => Message::TerminalInput { data },
                    TerminalCommand::Stop => {
                        relay_transport::connection::send_message(&mut tx, &Message::TerminalClose)
                            .await
                            .map_err(error)?;
                        return Ok(());
                    }
                };
                relay_transport::connection::send_message(&mut tx, &message)
                    .await
                    .map_err(error)?;
            }
            Ok::<(), AppError>(())
        };
        let result: Result<()> = tokio::select! { r = read => r, r = write => r };
        connection.close(0u32.into(), b"Terminal closed");
        let state = app.state::<TerminalState>();
        let mut running = state.running.lock().await;
        if running.as_ref().is_some_and(|r| r.id == id) {
            *running = None;
        }
        let detail = result
            .err()
            .map(|e| e.to_string())
            .unwrap_or_else(|| "Terminal closed".into());
        if let Err(e) = app.emit("terminal-ended", detail) {
            tracing::warn!(%e, "Could not report terminal closure");
        }
    });
    Ok(())
}

#[tauri::command]
pub async fn terminal_send(state: tauri::State<'_, TerminalState>, data: String) -> Result<()> {
    if data.is_empty() || data.len() > 4096 || data.contains('\0') {
        return Err(error("Invalid terminal input"));
    }
    let sender = state
        .running
        .lock()
        .await
        .as_ref()
        .map(|r| r.sender.clone())
        .ok_or_else(|| error("No terminal is open"))?;
    sender
        .send(TerminalCommand::Input(data))
        .await
        .map_err(error)
}

#[tauri::command]
pub async fn terminal_stop(state: tauri::State<'_, TerminalState>) -> Result<()> {
    let sender = state
        .running
        .lock()
        .await
        .as_ref()
        .map(|r| r.sender.clone());
    if let Some(sender) = sender {
        sender.send(TerminalCommand::Stop).await.map_err(error)?;
    }
    Ok(())
}
