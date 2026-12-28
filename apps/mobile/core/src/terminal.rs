//! Independently authorized interactive terminal, with bounded output buffering.
use crate::{
    controller::{Controller, Route},
    wire::Result,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use relay_protocol::{
    Message,
    management::{Request, Response, TerminalShell},
};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::{mpsc, watch};

enum Action {
    Input(String),
    Resize(u16, u16),
}
pub struct Terminal {
    actions: mpsc::Sender<Action>,
    stop: watch::Sender<bool>,
    output: Arc<Mutex<VecDeque<Value>>>,
}
impl Terminal {
    pub async fn start(
        controller: Arc<Controller>,
        id: String,
        route: Option<Route>,
        shell: TerminalShell,
        rows: u16,
        cols: u16,
    ) -> Result<Self> {
        if !(2..=200).contains(&rows) || !(2..=400).contains(&cols) {
            return Err("Invalid terminal size".into());
        }
        let (mut connection, tunnel) = controller.trusted(&id, route).await?;
        let trusted_cert = connection.peer_cert_der().to_vec();
        connection
            .send(&Message::ManagementRequest {
                request: Request::InteractiveTerminal { shell, rows, cols },
            })
            .await?;
        match tokio::time::timeout(Duration::from_secs(10), connection.recv()).await?? {
            Message::ManagementResponse {
                response: Response::TerminalReady,
            } => {}
            Message::ManagementResponse {
                response: Response::Error { message },
            }
            | Message::Error { message, .. } => return Err(message.into()),
            _ => return Err("Terminal was not authorized".into()),
        }
        controller.verify_trust(&id, &trusted_cert)?;
        let (actions, mut action_rx) = mpsc::channel(32);
        let (stop, mut stopped) = watch::channel(false);
        let output = Arc::new(Mutex::new(VecDeque::new()));
        let events = output.clone();
        tokio::spawn(async move {
            let _tunnel = tunnel;
            let result: Result<()> = async {
                let mut tick = tokio::time::interval(Duration::from_secs(2));
                loop {
                    tokio::select! {
                        _ = stopped.changed() => { let _ = connection.send(&Message::TerminalClose).await; return Ok(()); }
                        _ = tick.tick() => {
                            controller.verify_trust(&id, &trusted_cert)?;
                        }
                        action = action_rx.recv() => {
                            let message = match action {
                                Some(Action::Input(data)) => Message::TerminalInput {data},
                                Some(Action::Resize(rows,cols)) => Message::TerminalResize {rows,cols},
                                None => { connection.send(&Message::TerminalClose).await?; return Ok(()); }
                            };
                            connection.send(&message).await?;
                        }
                        message = connection.recv() => match message? {
                            Message::TerminalOutputBytes {data} if data.len() <= 4096 => {
                                let mut queue = events.lock().map_err(|_| "Terminal output unavailable")?;
                                if queue.len() >= 128 { return Err("Terminal output exceeded the buffer limit".into()); }
                                queue.push_back(json!({"kind":"output","data":STANDARD.encode(data)}));
                            }
                            Message::TerminalOutput {data} if data.len() <= 4096 => {
                                let mut queue = events.lock().map_err(|_| "Terminal output unavailable")?;
                                if queue.len() >= 128 { return Err("Terminal output exceeded the buffer limit".into()); }
                                queue.push_back(json!({"kind":"output","data":STANDARD.encode(data.as_bytes())}));
                            }
                            Message::TerminalClose | Message::Goodbye {..} => return Ok(()),
                            Message::Error {message,..} => return Err(message.into()),
                            _ => return Err("Unexpected terminal message".into()),
                        }
                    }
                }
            }.await;
            connection.close("Terminal ended");
            let mut queue = events.lock().unwrap_or_else(|e| e.into_inner());
            if queue.len() >= 128 {
                queue.pop_front();
            }
            queue.push_back(json!({"kind":"ended","detail":result.err().map(|e|e.to_string()).unwrap_or_else(||"Terminal closed".into())}));
        });
        Ok(Self {
            actions,
            stop,
            output,
        })
    }
    pub fn input(&self, data: String) -> Result<()> {
        if data.is_empty() || data.len() > 4096 || data.contains('\0') {
            return Err("Invalid terminal input".into());
        }
        self.actions
            .try_send(Action::Input(data))
            .map_err(|_| "Terminal queue unavailable".into())
    }
    pub fn resize(&self, rows: u16, cols: u16) -> Result<()> {
        if !(2..=200).contains(&rows) || !(2..=400).contains(&cols) {
            return Err("Invalid terminal size".into());
        }
        self.actions
            .try_send(Action::Resize(rows, cols))
            .map_err(|_| "Terminal queue unavailable".into())
    }
    pub fn poll(&self) -> Option<Value> {
        self.output.lock().ok()?.pop_front()
    }
    pub fn stop(&self) {
        self.stop.send_replace(true);
    }
}
impl Drop for Terminal {
    fn drop(&mut self) {
        self.stop();
    }
}
