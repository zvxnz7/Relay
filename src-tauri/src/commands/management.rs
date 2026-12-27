//! Local and paired-host management. Host grants can only be changed locally.
use crate::{AppError, Result};
use relay_agent::management::{self, GrantStore, ManagementConnection};
use relay_identity::{DataRole, default_data_dir};
use relay_pairing::TrustStore;
use relay_protocol::{
    Message,
    management::{Grants, Metrics, MonitorSnapshot, Request, Response},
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

/// Sample the local system using the shared, bounded monitoring cache.
#[tauri::command]
pub async fn local_monitor(
    state: tauri::State<'_, relay_agent::monitoring::Monitor>,
) -> Result<MonitorSnapshot> {
    let monitor = state.inner().clone();
    tokio::task::spawn_blocking(move || monitor.sample())
        .await
        .map_err(error)?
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
    Resize { rows: u16, cols: u16 },
    Stop,
}
#[derive(Default)]
pub struct TerminalState {
    running: Mutex<BTreeMap<u64, mpsc::Sender<TerminalCommand>>>,
    next: AtomicU64,
}

impl TerminalState {
    pub(crate) async fn has_active(&self) -> bool {
        !self.running.lock().await.is_empty()
    }
}

#[derive(Clone, serde::Serialize)]
struct TerminalOutput {
    id: u64,
    data: Vec<u8>,
}
#[derive(Clone, serde::Serialize)]
struct TerminalEnded {
    id: u64,
    message: String,
}

fn dimensions(rows: u16, cols: u16) -> Result<()> {
    if !(1..=300).contains(&rows) || !(1..=500).contains(&cols) {
        return Err(error(
            "Terminal dimensions must be 1–300 rows and 1–500 columns",
        ));
    }
    Ok(())
}

/// Open a host-authorized native terminal. Each tab has an independent session.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn terminal_start(
    app: tauri::AppHandle,
    state: tauri::State<'_, TerminalState>,
    peer: String,
    endpoint: String,
    shell: relay_protocol::management::TerminalShell,
    container: Option<String>,
    rows: u16,
    cols: u16,
) -> Result<u64> {
    dimensions(rows, cols)?;
    let mut running = state.running.lock().await;
    if running.len() >= 8 {
        return Err(error("At most eight terminals may be open"));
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
            request: match container {
                Some(container) => Request::ContainerTerminal {
                    container,
                    rows,
                    cols,
                },
                None => Request::InteractiveTerminal { shell, rows, cols },
            },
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
    running.insert(id, sender);
    drop(running);
    tauri::async_runtime::spawn(async move {
        let _transport = transport;
        let read = async {
            loop {
                match relay_transport::connection::recv_message(&mut rx)
                    .await
                    .map_err(error)?
                {
                    Message::TerminalOutputBytes { data } if data.len() <= 4096 => {
                        app.emit("terminal-output", TerminalOutput { id, data })
                            .map_err(error)?;
                    }
                    _ => return Err(error("Unexpected terminal output")),
                }
            }
        };
        let write = async {
            while let Some(command) = commands.recv().await {
                let (message, stop) = match command {
                    TerminalCommand::Input(data) => (Message::TerminalInput { data }, false),
                    TerminalCommand::Resize { rows, cols } => {
                        (Message::TerminalResize { rows, cols }, false)
                    }
                    TerminalCommand::Stop => (Message::TerminalClose, true),
                };
                relay_transport::connection::send_message(&mut tx, &message)
                    .await
                    .map_err(error)?;
                if stop {
                    break;
                }
            }
            Ok::<(), AppError>(())
        };
        let result: Result<()> = tokio::select! { r = read => r, r = write => r };
        connection.close(0u32.into(), b"Terminal closed");
        let state = app.state::<TerminalState>();
        state.running.lock().await.remove(&id);
        let message = result
            .err()
            .map(|e| e.to_string())
            .unwrap_or_else(|| "Terminal closed".into());
        if let Err(e) = app.emit("terminal-ended", TerminalEnded { id, message }) {
            tracing::warn!(%e, "Could not report terminal closure");
        }
    });
    Ok(id)
}

async fn terminal_command(state: &TerminalState, id: u64, command: TerminalCommand) -> Result<()> {
    let sender = state
        .running
        .lock()
        .await
        .get(&id)
        .cloned()
        .ok_or_else(|| error("Terminal is no longer open"))?;
    sender.send(command).await.map_err(error)
}

#[tauri::command]
pub async fn terminal_send(
    state: tauri::State<'_, TerminalState>,
    id: u64,
    data: String,
) -> Result<()> {
    if data.is_empty() || data.len() > 4096 {
        return Err(error("Invalid terminal input"));
    }
    terminal_command(&state, id, TerminalCommand::Input(data)).await
}

#[tauri::command]
pub async fn terminal_resize(
    state: tauri::State<'_, TerminalState>,
    id: u64,
    rows: u16,
    cols: u16,
) -> Result<()> {
    dimensions(rows, cols)?;
    terminal_command(&state, id, TerminalCommand::Resize { rows, cols }).await
}

#[tauri::command]
pub async fn terminal_stop(state: tauri::State<'_, TerminalState>, id: u64) -> Result<()> {
    terminal_command(&state, id, TerminalCommand::Stop).await
}
