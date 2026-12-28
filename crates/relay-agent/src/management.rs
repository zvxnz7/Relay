//! Explicitly authorized management over the existing authenticated agent endpoint.
pub(crate) mod administration;
use relay_identity::{DeviceIdentity, cert_der_from_pem};
use relay_pairing::TrustStore;
use relay_protocol::{
    Message,
    management::{
        Disk, Grants, Metrics, Network, PowerAction, PowerCapability, Request, Response,
        ServiceAction, ServiceEngine, Temperature, TerminalShell,
    },
};
use relay_transport::{AgentSession, ClientTransport, ConnectMode, RelayConnection};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use sysinfo::{Components, Disks, Networks, System};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    sync::{mpsc, watch},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const MAX_GRANTS: usize = 128;
const OUTPUT_LIMIT: usize = 64 * 1024;
const INPUT_LIMIT: usize = 4096;

#[derive(Default, Serialize, Deserialize)]
struct GrantFile {
    peers: BTreeMap<String, Grants>,
}

/// Local host policy. The network protocol cannot change this file.
pub struct GrantStore(PathBuf);
impl GrantStore {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self(directory.into())
    }
    fn read(&self) -> Result<GrantFile> {
        let file = match std::fs::File::open(self.0.join("management-grants.json")) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(GrantFile::default()),
            Err(e) => return Err(e.into()),
        };
        let mut bytes = Vec::new();
        file.take(64 * 1024 + 1).read_to_end(&mut bytes)?;
        if bytes.len() > 64 * 1024 {
            return Err("Management policy too large".into());
        }
        let grants: GrantFile = serde_json::from_slice(&bytes)?;
        if grants.peers.len() > MAX_GRANTS {
            return Err("Too many management grants".into());
        }
        Ok(grants)
    }
    pub fn list(&self) -> Result<BTreeMap<String, Grants>> {
        Ok(self.read()?.peers)
    }
    pub fn get(&self, peer: &str) -> Result<Grants> {
        Ok(self.read()?.peers.remove(peer).unwrap_or_default())
    }
    /// Only a local user may grant a previously paired identity.
    pub fn set(&self, trust: &TrustStore, peer: &str, grants: Grants) -> Result<()> {
        trust.refresh()?;
        if peer.len() != 64
            || !peer.bytes().all(|b| b.is_ascii_hexdigit())
            || (grants != Grants::default() && !trust.contains(peer))
        {
            return Err("Management grants require a paired controller".into());
        }
        std::fs::create_dir_all(&self.0)?;
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.0.join(".management.lock"))?;
        fs2::FileExt::lock_exclusive(&lock)?;
        let mut file = self.read()?;
        if grants == Grants::default() {
            file.peers.remove(peer);
        } else {
            if !file.peers.contains_key(peer) && file.peers.len() >= MAX_GRANTS {
                return Err("Management grant limit reached".into());
            }
            file.peers.insert(peer.to_owned(), grants);
        }
        let mut temp = tempfile::NamedTempFile::new_in(&self.0)?;
        serde_json::to_writer_pretty(&mut temp, &file)?;
        temp.flush()?;
        temp.as_file().sync_all()?;
        temp.persist(self.0.join("management-grants.json"))?;
        Ok(())
    }
}

/// Sample only system-wide metrics. No process names or command lines are collected.
pub fn metrics() -> Metrics {
    let mut system = System::new();
    system.refresh_cpu_usage();
    let mut networks = Networks::new_with_refreshed_list();
    let start = std::time::Instant::now();
    std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL.max(Duration::from_millis(250)));
    system.refresh_cpu_usage();
    system.refresh_memory();
    networks.refresh(true);
    let elapsed = start.elapsed().as_secs_f64().max(0.001);
    let disks = Disks::new_with_refreshed_list();
    let components = Components::new_with_refreshed_list();
    Metrics {
        cpu_percent: system.global_cpu_usage(),
        memory_total: system.total_memory(),
        memory_used: system.used_memory(),
        swap_total: system.total_swap(),
        swap_used: system.used_swap(),
        uptime_seconds: System::uptime(),
        disks: disks
            .iter()
            .take(64)
            .map(|d| Disk {
                name: d.name().to_string_lossy().into_owned(),
                mount: d.mount_point().display().to_string(),
                total: d.total_space(),
                available: d.available_space(),
            })
            .collect(),
        networks: networks
            .iter()
            .take(64)
            .map(|(name, data)| Network {
                name: name.clone(),
                received_per_second: (data.received() as f64 / elapsed) as u64,
                sent_per_second: (data.transmitted() as f64 / elapsed) as u64,
            })
            .collect(),
        temperatures: components
            .iter()
            .take(64)
            .filter_map(|c| {
                c.temperature()
                    .filter(|v| v.is_finite())
                    .map(|celsius| Temperature {
                        name: c.label().to_owned(),
                        celsius,
                    })
            })
            .collect(),
    }
}

fn allowed(grants: &Grants, request: &Request) -> bool {
    match request {
        Request::Metrics => grants.metrics,
        Request::Monitor => grants.metrics,
        Request::Terminal | Request::InteractiveTerminal { .. } => grants.terminal,
        Request::Power { .. } => grants.power,
        Request::PowerCapabilities
        | Request::SchedulePower { .. }
        | Request::ScheduledPower
        | Request::CancelPower { .. } => grants.power,
        // Legacy listings remain readable. Mutations use the confirmed
        // administration request introduced in protocol version 3.
        Request::Services {
            action: ServiceAction::List,
            ..
        } => grants.services,
        Request::Services { .. } => false,
        Request::Administration { request } if request.is_read_only() => grants.admin_read,
        Request::Administration { .. } => grants.admin_control,
        Request::ContainerTerminal { .. } => grants.admin_control && grants.terminal,
        Request::Processes => grants.processes,
        Request::TerminateProcess { .. } => grants.terminate_processes,
    }
}

async fn respond(session: &mut AgentSession, response: Response) -> Result<()> {
    session
        .send(&Message::ManagementResponse { response })
        .await?;
    Ok(())
}

async fn finish_response(session: &mut AgentSession, response: Response) -> Result<()> {
    respond(session, response).await?;
    // Keep the QUIC connection alive until the controller has read the reply.
    let _ = tokio::time::timeout(Duration::from_secs(5), session.connection().closed()).await;
    Ok(())
}

/// Retains the endpoint for the lifetime of the authenticated connection.
pub struct ManagementConnection {
    pub endpoint: ClientTransport,
    pub session: RelayConnection,
}

/// Connect using the local controller identity and the saved certificate pin.
pub async fn connect(
    directory: &Path,
    peer: &str,
    address: SocketAddr,
) -> Result<ManagementConnection> {
    let trust = TrustStore::open(TrustStore::in_directory(directory))?;
    let trusted = trust.get(peer).ok_or("Device is not paired")?;
    let cert = cert_der_from_pem(&trusted.tls_cert_pem)?;
    let id = DeviceIdentity::load(directory)?;
    let endpoint = ClientTransport::new(
        if address.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        }
        .parse()?,
    )?;
    let mut connection = endpoint
        .connect(&id, address, ConnectMode::Pinned { cert_der: &cert })
        .await?;
    if connection.peer_device_id() != peer {
        return Err("Device fingerprint changed".into());
    }
    let info = crate::info::peer_info(
        &id,
        &crate::info::SystemInfo::collect(),
        "Relay controller",
        std::time::Instant::now(),
    );
    connection.handshake(info).await?;
    Ok(ManagementConnection {
        endpoint,
        session: connection,
    })
}

/// Request one operation. Terminal sessions use the streaming API instead.
pub async fn request(
    directory: &Path,
    peer: &str,
    address: SocketAddr,
    request: Request,
) -> Result<Response> {
    if matches!(
        request,
        Request::Terminal | Request::InteractiveTerminal { .. } | Request::ContainerTerminal { .. }
    ) {
        return Err("Use a terminal session".into());
    }
    let mut connection =
        tokio::time::timeout(Duration::from_secs(8), connect(directory, peer, address)).await??;
    connection
        .session
        .send(&Message::ManagementRequest { request })
        .await?;
    match tokio::time::timeout(Duration::from_secs(30), connection.session.recv()).await?? {
        Message::ManagementResponse { response } => Ok(response),
        _ => Err("Unexpected management response".into()),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn serve(
    mut session: AgentSession,
    request: Request,
    directory: &Path,
    peer: &str,
    trust: Arc<TrustStore>,
    shutdown: watch::Receiver<bool>,
    terminal_permits: Arc<tokio::sync::Semaphore>,
    monitor: crate::monitoring::Monitor,
    scheduler: crate::power_schedule::PowerScheduler,
) -> Result<()> {
    let store = GrantStore::new(directory);
    trust.refresh()?;
    if !crate::trusted_certificate(&trust, peer, session.peer_cert_der())?
        || !allowed(&store.get(peer)?, &request)
    {
        return finish_response(
            &mut session,
            Response::Error {
                message: "Host has not granted this operation".into(),
            },
        )
        .await;
    }
    match request {
        Request::Metrics => {
            let sample = tokio::task::spawn_blocking(metrics).await?;
            finish_response(&mut session, Response::Metrics { sample }).await
        }
        Request::Monitor => {
            let sample = tokio::task::spawn_blocking(move || monitor.sample())
                .await?
                .map_err(|error| -> Box<dyn std::error::Error + Send + Sync> { error.into() })?;
            finish_response(&mut session, Response::Monitor { sample }).await
        }
        Request::Processes => {
            let (processes, truncated) =
                tokio::task::spawn_blocking(crate::processes::list).await?;
            finish_response(
                &mut session,
                Response::Processes {
                    processes,
                    truncated,
                },
            )
            .await
        }
        Request::TerminateProcess { pid, started } => {
            let result =
                tokio::task::spawn_blocking(move || crate::processes::terminate(pid, &started))
                    .await?;
            let response = match result {
                Ok(()) => Response::Completed,
                Err(error) => Response::Error {
                    message: error.to_string(),
                },
            };
            finish_response(&mut session, response).await
        }
        Request::Terminal => {
            let Ok(_permit) = terminal_permits.try_acquire_owned() else {
                return finish_response(
                    &mut session,
                    Response::Error {
                        message: "Too many terminal sessions".into(),
                    },
                )
                .await;
            };
            terminal(
                session,
                directory.to_owned(),
                peer.to_owned(),
                trust,
                shutdown,
            )
            .await
        }
        Request::InteractiveTerminal { shell, rows, cols } => {
            let Ok(_permit) = terminal_permits.try_acquire_owned() else {
                return finish_response(
                    &mut session,
                    Response::Error {
                        message: "Too many terminal sessions".into(),
                    },
                )
                .await;
            };
            interactive_terminal(
                session,
                shell,
                None,
                rows,
                cols,
                directory.to_owned(),
                peer.to_owned(),
                trust,
                shutdown,
            )
            .await
        }
        Request::ContainerTerminal {
            container,
            rows,
            cols,
        } => {
            let Ok(_permit) = terminal_permits.try_acquire_owned() else {
                return finish_response(
                    &mut session,
                    Response::Error {
                        message: "Too many terminal sessions".into(),
                    },
                )
                .await;
            };
            interactive_terminal(
                session,
                TerminalShell::Default,
                Some(container),
                rows,
                cols,
                directory.to_owned(),
                peer.to_owned(),
                trust,
                shutdown,
            )
            .await
        }
        Request::Administration { request } => {
            let response = match administration::execute(request, directory).await {
                Ok(response) => Response::Administration { response },
                Err(error) => Response::Error {
                    message: error.to_string(),
                },
            };
            finish_response(&mut session, response).await
        }
        Request::Power { action } => match power(action).await {
            Ok(()) => finish_response(&mut session, Response::Completed).await,
            Err(e) => {
                finish_response(
                    &mut session,
                    Response::Error {
                        message: e.to_string(),
                    },
                )
                .await
            }
        },
        Request::PowerCapabilities => {
            let capabilities = power_capabilities().await;
            finish_response(&mut session, Response::PowerCapabilities { capabilities }).await
        }
        Request::SchedulePower {
            action,
            delay_seconds,
        } => {
            let auth = crate::power_schedule::Authorization {
                directory: directory.to_owned(),
                peer: peer.to_owned(),
                certificate: session.peer_cert_der().to_vec(),
                trust,
                shutdown,
            };
            let response = match scheduler.schedule(action, delay_seconds, auth) {
                Ok(operation) => Response::PowerScheduled { operation },
                Err(message) => Response::Error { message },
            };
            finish_response(&mut session, response).await
        }
        Request::ScheduledPower => {
            let response = match scheduler.list(peer) {
                Ok(operations) => Response::ScheduledPower { operations },
                Err(message) => Response::Error { message },
            };
            finish_response(&mut session, response).await
        }
        Request::CancelPower { id } => {
            let response = match scheduler.cancel(peer, id) {
                Ok(()) => Response::Completed,
                Err(message) => Response::Error { message },
            };
            finish_response(&mut session, response).await
        }
        Request::Services {
            engine,
            action,
            name,
        } => {
            let response = match services(engine, action, name.as_deref()).await {
                Ok(output) => Response::Services { output },
                Err(e) => Response::Error {
                    message: e.to_string(),
                },
            };
            finish_response(&mut session, response).await
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn interactive_terminal(
    mut session: AgentSession,
    shell: TerminalShell,
    container: Option<String>,
    rows: u16,
    cols: u16,
    directory: PathBuf,
    peer: String,
    trust: Arc<TrustStore>,
    mut shutdown: watch::Receiver<bool>,
) -> Result<()> {
    use crate::terminal::{Output, Terminal};
    let container_terminal = container.is_some();
    let certificate = session.peer_cert_der().to_vec();
    let opened = tokio::task::spawn_blocking(move || match container {
        Some(container) => Terminal::open_container(&container, rows, cols),
        None => Terminal::open(shell, rows, cols),
    })
    .await?;
    let (terminal, mut output) = match opened {
        Ok(opened) => opened,
        Err(error) => {
            return finish_response(
                &mut session,
                Response::Error {
                    message: format!("Cannot open terminal: {error}"),
                },
            )
            .await;
        }
    };
    respond(&mut session, Response::TerminalReady).await?;
    let (_connection, mut tx, mut rx) = session.into_streams();
    let input = async {
        loop {
            match relay_transport::connection::recv_message(&mut rx).await? {
                Message::TerminalInput { data } => terminal.input(data)?,
                Message::TerminalResize { rows, cols } => terminal.resize(rows, cols)?,
                Message::TerminalClose => {
                    return Ok::<(), Box<dyn std::error::Error + Send + Sync>>(());
                }
                _ => return Err("Invalid terminal message".into()),
            }
        }
    };
    let forward = async {
        while let Some(message) = output.recv().await {
            match message {
                Output::Data(data) => {
                    tokio::time::timeout(
                        Duration::from_secs(3),
                        relay_transport::connection::send_message(
                            &mut tx,
                            &Message::TerminalOutputBytes { data },
                        ),
                    )
                    .await??;
                }
                Output::Closed => return Ok::<(), Box<dyn std::error::Error + Send + Sync>>(()),
                Output::Error(error) => return Err(error.into()),
            }
        }
        Ok(())
    };
    let policy = async {
        let store = GrantStore::new(directory);
        let mut tick = tokio::time::interval(Duration::from_secs(2));
        loop {
            tokio::select! {
                _ = tick.tick() => {
                    trust.refresh()?;
                    let grants = store.get(&peer)?;
                    if !crate::trusted_certificate(&trust, &peer, &certificate)?
                        || !grants.terminal || (container_terminal && !grants.admin_control) {
                        return Err("Terminal authorization revoked".into());
                    }
                }
                _ = shutdown.changed() => return Err("Agent stopped".into()),
            }
        }
    };
    let result = tokio::select! {
        result = input => result,
        result = forward => result,
        result = policy => result,
        _ = tokio::time::sleep(Duration::from_secs(15 * 60)) => Err("Terminal session expired".into()),
    };
    // The guard terminates and reaps the shell on every exit path.
    drop(terminal);
    result
}

async fn pump<R: tokio::io::AsyncRead + Unpin>(
    mut reader: R,
    output: mpsc::Sender<String>,
) -> Result<()> {
    let mut buffer = [0u8; 1024];
    loop {
        let n = reader.read(&mut buffer).await?;
        if n == 0 {
            return Ok(());
        }
        output
            .send(String::from_utf8_lossy(&buffer[..n]).into_owned())
            .await?;
    }
}

async fn terminal(
    mut session: AgentSession,
    directory: PathBuf,
    peer: String,
    trust: Arc<TrustStore>,
    mut shutdown: watch::Receiver<bool>,
) -> Result<()> {
    let certificate = session.peer_cert_der().to_vec();
    let mut command = if cfg!(windows) {
        let mut command = Command::new("powershell.exe");
        command.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", "-"]);
        command
    } else {
        let mut command = Command::new("/bin/sh");
        command.arg("-s");
        command
    };
    let mut child = match command
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
    {
        Ok(child) => child,
        Err(e) => {
            return finish_response(
                &mut session,
                Response::Error {
                    message: format!("Cannot start shell: {e}"),
                },
            )
            .await;
        }
    };
    let mut stdin = child.stdin.take().ok_or("Missing shell input")?;
    let stdout = child.stdout.take().ok_or("Missing shell output")?;
    let stderr = child.stderr.take().ok_or("Missing shell errors")?;
    respond(&mut session, Response::TerminalReady).await?;
    let (_connection, mut tx, mut rx) = session.into_streams();
    let input = async {
        loop {
            match relay_transport::connection::recv_message(&mut rx).await? {
                Message::TerminalInput { data }
                    if data.len() <= INPUT_LIMIT && !data.contains('\0') =>
                {
                    stdin.write_all(data.as_bytes()).await?;
                    stdin.flush().await?;
                }
                Message::TerminalClose => {
                    return Ok::<(), Box<dyn std::error::Error + Send + Sync>>(());
                }
                _ => return Err("Invalid terminal input".into()),
            }
        }
    };
    let output = async {
        let (send, mut receive) = mpsc::channel::<String>(16);
        let forward = async {
            while let Some(data) = receive.recv().await {
                relay_transport::connection::send_message(
                    &mut tx,
                    &Message::TerminalOutput { data },
                )
                .await?;
            }
            Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
        };
        tokio::try_join!(pump(stdout, send.clone()), pump(stderr, send), forward)?;
        Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
    };
    let policy = async {
        let store = GrantStore::new(directory);
        let mut tick = tokio::time::interval(Duration::from_secs(2));
        loop {
            tokio::select! {
                _ = tick.tick() => {
                    trust.refresh()?;
                    if !crate::trusted_certificate(&trust, &peer, &certificate)?
                        || !store.get(&peer)?.terminal {
                        return Err("Terminal authorization revoked".into());
                    }
                }
                _ = shutdown.changed() => return Err("Agent stopped".into()),
            }
        }
    };
    // Dropping the child kills the shell when the connection or grant ends.
    tokio::select! {
        result = input => result,
        result = output => result,
        result = policy => result,
        _ = tokio::time::sleep(Duration::from_secs(15 * 60)) => Err("Terminal session expired".into()),
    }
}

async fn command_output(program: &str, args: &[&str]) -> Result<String> {
    let (stdout, _) = command_capture(program, args).await?;
    Ok(stdout)
}

async fn command_log(program: &str, args: &[&str]) -> Result<String> {
    let (stdout, stderr) = command_capture(program, args).await?;
    Ok(format!("{stdout}{stderr}"))
}

async fn command_capture(program: &str, args: &[&str]) -> Result<(String, String)> {
    command_capture_in(program, args, None).await
}

async fn command_capture_in(
    program: &str,
    args: &[&str],
    directory: Option<&Path>,
) -> Result<(String, String)> {
    let mut command = Command::new(program);
    command.args(args);
    #[cfg(windows)]
    command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    if let Some(directory) = directory {
        command.current_dir(directory);
    }
    let mut child = command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let stdout = child.stdout.take().ok_or("Missing command output")?;
    let stderr = child.stderr.take().ok_or("Missing command errors")?;
    async fn bounded<R: tokio::io::AsyncRead + Unpin>(reader: R) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        reader
            .take(OUTPUT_LIMIT as u64 + 1)
            .read_to_end(&mut bytes)
            .await?;
        if bytes.len() > OUTPUT_LIMIT {
            return Err("Command output exceeded limit".into());
        }
        Ok(bytes)
    }
    let (stdout, stderr, status) = tokio::time::timeout(Duration::from_secs(20), async {
        tokio::try_join!(bounded(stdout), bounded(stderr), async {
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(child.wait().await?)
        })
    })
    .await??;
    if !status.success() {
        return Err(format!(
            "Command failed ({status}): {}",
            String::from_utf8_lossy(&stderr)
        )
        .into());
    }
    Ok((
        String::from_utf8_lossy(&stdout).into_owned(),
        String::from_utf8_lossy(&stderr).into_owned(),
    ))
}

pub(crate) async fn power(action: PowerAction) -> Result<()> {
    #[cfg(windows)]
    {
        match action {
            PowerAction::Shutdown => {
                command_output("shutdown.exe", &["/s", "/t", "0"]).await?;
            }
            PowerAction::Restart => {
                command_output("shutdown.exe", &["/r", "/t", "0"]).await?;
            }
            PowerAction::Sleep | PowerAction::Hibernate => {
                tokio::task::spawn_blocking(move || {
                    if unsafe {
                        windows_sys::Win32::System::Power::SetSuspendState(
                            matches!(action, PowerAction::Hibernate),
                            false,
                            false,
                        )
                    } {
                        Ok(())
                    } else {
                        Err(std::io::Error::last_os_error())
                    }
                })
                .await??;
            }
            PowerAction::Lock => {
                if unsafe { windows_sys::Win32::System::Shutdown::LockWorkStation() } == 0 {
                    return Err(std::io::Error::last_os_error().into());
                }
            }
        }
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        if matches!(action, PowerAction::Lock) {
            command_output("loginctl", &["--no-ask-password", "lock-session"]).await?;
            return Ok(());
        }
        let verb = match action {
            PowerAction::Shutdown => "poweroff",
            PowerAction::Restart => "reboot",
            PowerAction::Sleep => "suspend",
            PowerAction::Hibernate => "hibernate",
            PowerAction::Lock => unreachable!(),
        };
        command_output("systemctl", &["--no-ask-password", verb]).await?;
        Ok(())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = action;
        Err("Power control is unavailable on this platform".into())
    }
}

async fn power_capabilities() -> Vec<PowerCapability> {
    let actions = [
        PowerAction::Shutdown,
        PowerAction::Restart,
        PowerAction::Sleep,
        PowerAction::Hibernate,
        PowerAction::Lock,
    ];
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Power::{GetPwrCapabilities, SYSTEM_POWER_CAPABILITIES};
        let mut capabilities = SYSTEM_POWER_CAPABILITIES::default();
        let known = unsafe { GetPwrCapabilities(&mut capabilities) };
        actions.into_iter().map(|action| {
            let available = match action {
                PowerAction::Sleep if known => Some(capabilities.SystemS1 || capabilities.SystemS2 || capabilities.SystemS3 || capabilities.AoAc),
                PowerAction::Hibernate if known => Some(capabilities.SystemS4 && capabilities.HiberFilePresent),
                _ => None,
            };
            PowerCapability { action, available, detail: "Windows checks account privileges and the interactive session when the action is requested".into() }
        }).collect()
    }
    #[cfg(target_os = "linux")]
    {
        let mut result = Vec::new();
        for action in actions {
            let method = match action {
                PowerAction::Shutdown => Some("CanPowerOff"),
                PowerAction::Restart => Some("CanReboot"),
                PowerAction::Sleep => Some("CanSuspend"),
                PowerAction::Hibernate => Some("CanHibernate"),
                PowerAction::Lock => None,
            };
            let (available, detail) = if let Some(method) = method {
                match tokio::time::timeout(
                    Duration::from_secs(2),
                    command_output(
                        "busctl",
                        &[
                            "--system",
                            "call",
                            "org.freedesktop.login1",
                            "/org/freedesktop/login1",
                            "org.freedesktop.login1.Manager",
                            method,
                        ],
                    ),
                )
                .await
                {
                    Ok(Ok(reply)) if reply.trim() == "s \"yes\"" => {
                        (Some(true), "logind reports permission")
                    }
                    Ok(Ok(_)) => (
                        Some(false),
                        "logind requires authorization or does not support this action",
                    ),
                    _ => (None, "logind capability could not be queried"),
                }
            } else {
                (None, "Locking requires a graphical login session")
            };
            result.push(PowerCapability {
                action,
                available,
                detail: detail.into(),
            });
        }
        result
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        actions
            .into_iter()
            .map(|action| PowerCapability {
                action,
                available: Some(false),
                detail: "Unsupported platform".into(),
            })
            .collect()
    }
}

fn valid_service_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.@:-".contains(&b))
}

async fn services(
    engine: ServiceEngine,
    action: ServiceAction,
    name: Option<&str>,
) -> Result<String> {
    if !cfg!(target_os = "linux") {
        return Err("Service management is available on Linux".into());
    }
    if matches!(action, ServiceAction::List) {
        return match engine {
            ServiceEngine::Docker => {
                command_output(
                    "docker",
                    &[
                        "ps",
                        "--all",
                        "--format",
                        "{{.ID}}  {{.Names}}  {{.Status}}",
                    ],
                )
                .await
            }
            ServiceEngine::Systemd => {
                command_output(
                    "systemctl",
                    &[
                        "list-units",
                        "--type=service",
                        "--all",
                        "--no-pager",
                        "--no-legend",
                    ],
                )
                .await
            }
        };
    }
    let name = name
        .filter(|n| valid_service_name(n))
        .ok_or("Invalid service name")?;
    let verb = match action {
        ServiceAction::Start => "start",
        ServiceAction::Stop => "stop",
        ServiceAction::Restart => "restart",
        ServiceAction::List => unreachable!(),
    };
    match engine {
        ServiceEngine::Docker => command_output("docker", &[verb, name]).await,
        ServiceEngine::Systemd => {
            command_output("systemctl", &["--no-ask-password", verb, name]).await
        }
    }
}

/// Send a Wake-on-LAN magic packet from this computer. The destination must be
/// explicitly supplied by the local user.
pub async fn wake(mac: &str, destination: SocketAddr) -> Result<()> {
    let normalized = mac.replace([':', '-'], "");
    if normalized.len() != 12
        || !normalized.bytes().all(|b| b.is_ascii_hexdigit())
        || destination.port() == 0
    {
        return Err("Enter a six-byte MAC address and destination port".into());
    }
    let mut address = [0u8; 6];
    for (i, byte) in address.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&normalized[i * 2..i * 2 + 2], 16)?;
    }
    if address == [0; 6] || address[0] & 1 != 0 {
        return Err("Enter a unicast MAC address".into());
    }
    let mut packet = [0xffu8; 102];
    for i in 0..16 {
        packet[6 + i * 6..12 + i * 6].copy_from_slice(&address);
    }
    let socket = tokio::net::UdpSocket::bind(if destination.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    })
    .await?;
    socket.set_broadcast(true)?;
    if socket.send_to(&packet, destination).await? != packet.len() {
        return Err("Incomplete wake packet".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AgentConfig, AgentRuntime};
    use relay_pairing::TrustedDevice;
    use relay_protocol::PROTOCOL_VERSION;

    #[tokio::test]
    async fn power_capabilities_are_read_only() {
        let capabilities = power_capabilities().await;
        assert_eq!(capabilities.len(), 5);
        assert!(capabilities.iter().all(|c| !c.detail.is_empty()));
    }

    fn pair(store: &TrustStore, identity: &DeviceIdentity) -> Result<()> {
        store.add(TrustedDevice {
            device_id: identity.device_id().into(),
            name: "Test peer".into(),
            os: std::env::consts::OS.into(),
            tls_cert_pem: identity.cert_pem().into(),
            endpoint_hint: None,
            manual_endpoint: false,
            paired_at_ms: 0,
            protocol_version: PROTOCOL_VERSION,
        })?;
        Ok(())
    }

    #[test]
    fn service_names_cannot_inject_options_or_commands() {
        assert!(valid_service_name("docker.service"));
        assert!(valid_service_name("worker@one.service"));
        for invalid in ["", "--help", "a;whoami", "a b", "../service", "$(id)"] {
            assert!(!valid_service_name(invalid));
        }
    }

    #[test]
    fn administration_and_container_terminals_require_separate_grants() {
        let administration = Request::Administration {
            request: relay_protocol::administration::AdminRequest::Containers,
        };
        let terminal = Request::ContainerTerminal {
            container: "a".repeat(64),
            rows: 24,
            cols: 80,
        };
        let mut grants = Grants::default();
        assert!(!allowed(&grants, &administration));
        grants.services = true;
        assert!(!allowed(&grants, &administration));
        grants.admin_read = true;
        assert!(allowed(&grants, &administration));
        assert!(!allowed(&grants, &terminal));
        grants.terminal = true;
        assert!(!allowed(&grants, &terminal));
        let control = Request::Administration {
            request: relay_protocol::administration::AdminRequest::RunTask {
                name: "example".into(),
                confirmed: true,
            },
        };
        assert!(!allowed(&grants, &control));
        grants.admin_control = true;
        assert!(allowed(&grants, &control));
        assert!(allowed(&grants, &terminal));
        assert!(!allowed(
            &grants,
            &Request::Services {
                engine: ServiceEngine::Docker,
                action: ServiceAction::Stop,
                name: Some("test".into()),
            }
        ));
    }

    #[tokio::test]
    async fn wake_packet_is_a_local_udp_datagram() -> Result<()> {
        let socket = tokio::net::UdpSocket::bind("127.0.0.1:0").await?;
        wake("02:11:22:33:44:55", socket.local_addr()?).await?;
        let mut bytes = [0u8; 128];
        let (n, _) =
            tokio::time::timeout(Duration::from_secs(2), socket.recv_from(&mut bytes)).await??;
        assert_eq!(n, 102);
        assert_eq!(&bytes[..6], &[0xff; 6]);
        for i in 0..16 {
            assert_eq!(&bytes[6 + i * 6..12 + i * 6], &[2, 17, 34, 51, 68, 85]);
        }
        assert!(wake("invalid", socket.local_addr()?).await.is_err());
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn restricted_service_denies_operations_even_with_local_grants() -> Result<()> {
        let host_dir = tempfile::tempdir()?;
        let client_dir = tempfile::tempdir()?;
        let host_id = DeviceIdentity::load_or_create(host_dir.path())?;
        let client_id = DeviceIdentity::load_or_create(client_dir.path())?;
        let host_trust = TrustStore::open(TrustStore::in_directory(host_dir.path()))?;
        let client_trust = TrustStore::open(TrustStore::in_directory(client_dir.path()))?;
        pair(&host_trust, &client_id)?;
        pair(&client_trust, &host_id)?;
        GrantStore::new(host_dir.path()).set(
            &host_trust,
            client_id.device_id(),
            Grants {
                metrics: true,
                processes: true,
                power: true,
                services: true,
                terminal: true,
                admin_read: true,
                admin_control: true,
                ..Default::default()
            },
        )?;
        let host = AgentRuntime::start_restricted(AgentConfig {
            data_dir: host_dir.path().to_owned(),
            bind_addr: "127.0.0.1:0".parse()?,
            ..Default::default()
        })
        .await?;
        let address = host.local_addr();
        let metrics = request(
            client_dir.path(),
            host_id.device_id(),
            address,
            Request::Metrics,
        )
        .await?;
        assert!(matches!(metrics, Response::Metrics { .. }));
        for request_kind in [
            Request::Processes,
            Request::PowerCapabilities,
            Request::Administration {
                request: relay_protocol::administration::AdminRequest::Containers,
            },
            Request::ContainerTerminal {
                container: "a".repeat(64),
                rows: 24,
                cols: 80,
            },
        ] {
            // Exercise the endpoint policy directly. The one-shot request helper
            // deliberately refuses terminal requests before opening a connection.
            let mut connection = connect(client_dir.path(), host_id.device_id(), address).await?;
            connection
                .session
                .send(&Message::ManagementRequest {
                    request: request_kind,
                })
                .await?;
            let response = match connection.session.recv().await? {
                Message::ManagementResponse { response } => response,
                _ => return Err("Unexpected management response".into()),
            };
            assert!(
                matches!(response, Response::Error { message } if message.contains("non-interactive"))
            );
        }
        host.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn paired_host_enforces_grants_for_metrics_and_shell() -> Result<()> {
        let host_dir = tempfile::tempdir()?;
        let client_dir = tempfile::tempdir()?;
        let host_id = DeviceIdentity::load_or_create(host_dir.path())?;
        let client_id = DeviceIdentity::load_or_create(client_dir.path())?;
        let host_trust = TrustStore::open(TrustStore::in_directory(host_dir.path()))?;
        let client_trust = TrustStore::open(TrustStore::in_directory(client_dir.path()))?;
        pair(&host_trust, &client_id)?;
        pair(&client_trust, &host_id)?;
        let host = AgentRuntime::start(AgentConfig {
            data_dir: host_dir.path().to_owned(),
            bind_addr: "127.0.0.1:0".parse()?,
            display_name: Some("Management test".into()),
            ..Default::default()
        })
        .await?;
        let addr = host.local_addr();
        let store = GrantStore::new(host_dir.path());
        let denied = request(
            client_dir.path(),
            host_id.device_id(),
            addr,
            Request::Metrics,
        )
        .await?;
        assert!(matches!(denied, Response::Error { .. }));
        store.set(
            &host_trust,
            client_id.device_id(),
            Grants {
                metrics: true,
                terminal: true,
                services: true,
                admin_read: true,
                admin_control: true,
                ..Default::default()
            },
        )?;
        let metrics = request(
            client_dir.path(),
            host_id.device_id(),
            addr,
            Request::Metrics,
        )
        .await?;
        assert!(matches!(metrics, Response::Metrics { sample } if sample.memory_total > 0));
        let unconfirmed = request(
            client_dir.path(),
            host_id.device_id(),
            addr,
            Request::Administration {
                request: relay_protocol::administration::AdminRequest::RunTask {
                    name: r"\Example".into(),
                    confirmed: false,
                },
            },
        )
        .await?;
        assert!(
            matches!(unconfirmed, Response::Error { message } if message.contains("confirmation"))
        );
        let mut connection = connect(client_dir.path(), host_id.device_id(), addr).await?;
        connection
            .session
            .send(&Message::ManagementRequest {
                request: Request::InteractiveTerminal {
                    shell: TerminalShell::Default,
                    rows: 24,
                    cols: 80,
                },
            })
            .await?;
        assert!(matches!(
            connection.session.recv().await?,
            Message::ManagementResponse {
                response: Response::TerminalReady
            }
        ));
        connection
            .session
            .send(&Message::TerminalResize {
                rows: 32,
                cols: 100,
            })
            .await?;
        #[cfg(target_os = "linux")]
        connection
            .session
            .send(&Message::TerminalInput {
                data: "echo relay-terminal-$((2+2))\r".into(),
            })
            .await?;
        let output = tokio::time::timeout(Duration::from_secs(8), async {
            let mut bytes = Vec::new();
            #[cfg(windows)]
            let mut replied = false;
            loop {
                if let Message::TerminalOutputBytes { data } = connection.session.recv().await? {
                    bytes.extend(data);
                    #[cfg(windows)]
                    if !replied && bytes.windows(4).any(|s| s == b"\x1b[6n") {
                        connection
                            .session
                            .send(&Message::TerminalInput {
                                data: "\x1b[1;1R".into(),
                            })
                            .await?;
                        connection
                            .session
                            .send(&Message::TerminalInput {
                                data: "Write-Output (\"relay-terminal-\" + (2+2))\r".into(),
                            })
                            .await?;
                        replied = true;
                    }
                    if String::from_utf8_lossy(&bytes).contains("relay-terminal-4") {
                        return Ok::<_, Box<dyn std::error::Error + Send + Sync>>(());
                    }
                    if bytes.len() > 64 * 1024 {
                        return Err("Terminal output exceeded test limit".into());
                    }
                }
            }
        })
        .await?;
        output?;
        store.set(&host_trust, client_id.device_id(), Grants::default())?;
        tokio::time::timeout(Duration::from_secs(6), async {
            while connection.session.recv().await.is_ok() {}
        })
        .await?;
        let denied = request(
            client_dir.path(),
            host_id.device_id(),
            addr,
            Request::Metrics,
        )
        .await?;
        assert!(matches!(denied, Response::Error { .. }));
        host.shutdown().await;
        Ok(())
    }
}
