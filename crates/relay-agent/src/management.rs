//! Explicitly authorized management over the existing authenticated agent endpoint.
use relay_identity::{DeviceIdentity, cert_der_from_pem};
use relay_pairing::TrustStore;
use relay_protocol::{
    Message,
    management::{
        Disk, Grants, Metrics, Network, PowerAction, Request, Response, ServiceAction,
        ServiceEngine, Temperature,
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
        Request::Terminal => grants.terminal,
        Request::Power { .. } => grants.power,
        Request::Services { .. } => grants.services,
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
    if matches!(request, Request::Terminal) {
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

pub(crate) async fn serve(
    mut session: AgentSession,
    request: Request,
    directory: &Path,
    peer: &str,
    trust: Arc<TrustStore>,
    shutdown: watch::Receiver<bool>,
) -> Result<()> {
    let store = GrantStore::new(directory);
    trust.refresh()?;
    if !trust.contains(peer) || !allowed(&store.get(peer)?, &request) {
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
        Request::Terminal => {
            terminal(
                session,
                directory.to_owned(),
                peer.to_owned(),
                trust,
                shutdown,
            )
            .await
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
                    if !trust.contains(&peer) || !store.get(&peer)?.terminal {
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
    let mut child = Command::new(program)
        .args(args)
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
    Ok(String::from_utf8_lossy(&stdout).into_owned())
}

async fn power(action: PowerAction) -> Result<()> {
    #[cfg(windows)]
    {
        match action {
            PowerAction::Shutdown => {
                command_output("shutdown.exe", &["/s", "/t", "0"]).await?;
            }
            PowerAction::Restart => {
                command_output("shutdown.exe", &["/r", "/t", "0"]).await?;
            }
            PowerAction::Sleep => {
                tokio::task::spawn_blocking(|| {
                    // SetSuspendState uses the current user's OS privileges.
                    if unsafe {
                        windows_sys::Win32::System::Power::SetSuspendState(false, false, false)
                    } {
                        Ok(())
                    } else {
                        Err(std::io::Error::last_os_error())
                    }
                })
                .await??;
            }
        }
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        let verb = match action {
            PowerAction::Shutdown => "poweroff",
            PowerAction::Restart => "reboot",
            PowerAction::Sleep => "suspend",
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
        let mut connection = connect(client_dir.path(), host_id.device_id(), addr).await?;
        connection
            .session
            .send(&Message::ManagementRequest {
                request: Request::Terminal,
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
            .send(&Message::TerminalInput {
                data: "echo relay-terminal-check\n".into(),
            })
            .await?;
        let output = tokio::time::timeout(Duration::from_secs(8), async {
            loop {
                if let Message::TerminalOutput { data } = connection.session.recv().await?
                    && data.contains("relay-terminal-check")
                {
                    return Ok::<_, Box<dyn std::error::Error + Send + Sync>>(());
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
