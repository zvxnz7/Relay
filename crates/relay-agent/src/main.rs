//! relay-agent binary: runs the agent (default) and exposes the local
//! approval CLI (`pair list/approve/deny`, `trust list/revoke`).

#[cfg(all(feature = "desktop", target_os = "linux"))]
mod headless;
#[cfg(windows)]
mod windows_service_host;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use clap::{Parser, Subcommand};

use relay_agent::{AgentConfig, AgentRuntime, DEFAULT_PORT};
use relay_identity::{DataRole, default_data_dir};
use relay_pairing::{
    PairingRegistry, PairingRegistryConfig, PairingStatus, TrustStore, current_time_ms,
};

#[derive(Parser)]
#[command(
    name = "relay-agent",
    version,
    about = "Relay agent: lets controllers discover, pair with and monitor this machine"
)]
struct Cli {
    /// Directory holding the agent identity, trust store and pairing registry.
    #[arg(long, global = true, value_name = "DIR")]
    data_dir: Option<PathBuf>,

    /// Address the agent binds for relay connections.
    #[arg(long, global = true, value_name = "ADDR")]
    bind: Option<SocketAddr>,

    /// Human-readable device name (defaults to the hostname).
    #[arg(long, global = true, value_name = "NAME")]
    name: Option<String>,

    /// Use a self-hosted HTTPS iroh relay for incoming connections.
    #[arg(long, global = true, value_name = "URL")]
    relay_url: Option<String>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Run the agent (the default when no subcommand is given).
    Run,
    /// Run the restricted, non-interactive service host.
    Service,
    /// Share a selected monitor with a single explicitly authorized peer.
    #[cfg(feature = "desktop")]
    Share(ShareOptions),
    /// Start a temporary private X11 desktop with a terminal (Linux).
    #[cfg(all(feature = "desktop", target_os = "linux"))]
    Headless(headless::Options),
    /// Pairing requests and local approval.
    Pair {
        #[command(subcommand)]
        command: PairCommand,
    },
    /// Trusted devices.
    Trust {
        #[command(subcommand)]
        command: TrustCommand,
    },
    /// Configure local management permissions for paired controllers.
    Management {
        #[command(subcommand)]
        command: ManagementCommand,
    },
    /// Configure read-only folders for authorized file sessions.
    #[cfg(feature = "desktop")]
    Libraries {
        #[command(subcommand)]
        command: LibraryCommand,
    },
}

#[cfg(feature = "desktop")]
#[derive(Subcommand)]
enum LibraryCommand {
    List,
    Add { name: String, path: PathBuf },
    Remove { id: String },
}

#[derive(Subcommand)]
enum ManagementCommand {
    List,
    Grant {
        peer: String,
        #[arg(long)]
        metrics: bool,
        #[arg(long)]
        terminal: bool,
        #[arg(long)]
        power: bool,
        #[arg(long)]
        services: bool,
        #[arg(long)]
        processes: bool,
        #[arg(long)]
        terminate_processes: bool,
        /// Read Docker, service and scheduled task inventories and logs.
        #[arg(long)]
        admin_read: bool,
        /// Control services, containers and scheduled tasks.
        #[arg(long)]
        admin_control: bool,
    },
    Revoke {
        peer: String,
    },
}

#[cfg(feature = "desktop")]
#[derive(clap::Args)]
struct ShareOptions {
    /// Internal application launched inside the private headless display.
    #[cfg(target_os = "linux")]
    #[arg(long, hide = true)]
    private_application: Option<PathBuf>,
    #[cfg(target_os = "linux")]
    #[arg(long, hide = true, allow_hyphen_values = true)]
    private_app_arg: Vec<std::ffi::OsString>,
    /// One-based display number (omit to list displays).
    #[arg(long)]
    monitor: Option<usize>,
    /// Use a one-use fingerprint session instead of a saved pairing.
    #[arg(long)]
    one_use: bool,
    /// Full fingerprint of a previously paired controller.
    #[arg(long)]
    peer: Option<String>,
    /// Allow keyboard and mouse control until release.
    #[arg(long)]
    control: bool,
    /// Allow bidirectional clipboard synchronization.
    #[arg(long)]
    clipboard: bool,
    /// Allow inbox file exchange.
    #[arg(long)]
    files: bool,
    /// Sync copied regular files as well as text and images. Requires --clipboard and --files.
    #[arg(long, requires_all = ["clipboard", "files"])]
    clipboard_files: bool,
    /// Share the system output audio with the controller.
    #[arg(long)]
    audio: bool,
    /// Accept the controller's microphone for playback on this computer.
    #[arg(long, conflicts_with = "audio")]
    microphone: bool,
}

#[derive(Subcommand)]
enum PairCommand {
    /// Create a single-use invitation to share privately with the controller.
    Invite,
    /// Invalidate the current unused invitation.
    RevokeInvite,
    /// List pending pairing requests with their confirmation codes.
    List,
    /// Approve a pending pairing request.
    Approve {
        /// The request identifier shown by `relay-agent pair list`.
        request_id: String,
    },
    /// Deny a pending pairing request.
    Deny {
        /// The request identifier shown by `relay-agent pair list`.
        request_id: String,
    },
}

#[derive(Subcommand)]
enum TrustCommand {
    /// List trusted devices.
    List,
    /// Revoke trust for a device by its identifier.
    Revoke {
        /// The device identifier (or its first characters).
        device_id: String,
    },
}

fn main() {
    let mut cli = Cli::parse();
    if matches!(&cli.command, Some(Command::Service))
        && cli.data_dir.as_ref().is_none_or(|path| !path.is_absolute())
    {
        eprintln!("Service mode requires an absolute --data-dir");
        std::process::exit(2);
    }
    if matches!(&cli.command, Some(Command::Service)) && cli.relay_url.is_some() {
        eprintln!("Restricted services cannot enable internet hosting");
        std::process::exit(2);
    }
    #[cfg(windows)]
    if matches!(&cli.command, Some(Command::Service)) {
        let result =
            windows_service_host::dispatch(cli.bind, cli.data_dir.clone(), cli.name.clone());
        if let Err(error) = result {
            eprintln!("Windows service failed: {error}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(all(feature = "desktop", target_os = "linux"))]
    if let Some(Command::Headless(options)) = &cli.command {
        if let Err(e) = headless::launch(
            cli.bind,
            cli.data_dir.as_deref(),
            cli.name.as_deref(),
            cli.relay_url.as_deref(),
            options,
        ) {
            eprintln!("Headless startup failed: {e}");
            std::process::exit(1);
        }
        return;
    }
    let data_dir = cli
        .data_dir
        .take()
        .unwrap_or_else(|| default_data_dir(DataRole::Agent));

    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "relay_agent=info,relay_transport=info,mdns_sd=warn".into());
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let runtime = tokio::runtime::Runtime::new().expect("failed to create tokio runtime");
    let code = runtime.block_on(run(cli, data_dir));
    std::process::exit(code);
}

async fn run(cli: Cli, data_dir: PathBuf) -> i32 {
    match cli.command {
        #[cfg(all(feature = "desktop", target_os = "linux"))]
        Some(Command::Headless(_)) => unreachable!("handled before starting Tokio"),
        #[cfg(feature = "desktop")]
        Some(Command::Share(options)) => {
            match share(cli.bind, &data_dir, cli.name, cli.relay_url, options).await {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("Desktop session failed: {e}");
                    1
                }
            }
        }
        None | Some(Command::Run) => {
            let config = AgentConfig {
                data_dir: data_dir.clone(),
                bind_addr: cli
                    .bind
                    .unwrap_or_else(|| SocketAddr::from(([0, 0, 0, 0], DEFAULT_PORT))),
                display_name: cli.name,
                pairing: PairingRegistryConfig::default(),
            };
            match AgentRuntime::start(config).await {
                Ok(agent) => {
                    let _hosted = if let Some(url) = cli.relay_url.as_deref() {
                        match internet_host(url, agent.local_addr(), &data_dir).await {
                            Ok(hosted) => {
                                println!("Pairing ticket · {}", hosted.ticket());
                                Some(hosted)
                            }
                            Err(error) => {
                                eprintln!("Internet hosting failed: {error}");
                                agent.shutdown().await;
                                return 1;
                            }
                        }
                    } else {
                        None
                    };
                    println!("Listening on {}. Press Ctrl+C to stop.", agent.local_addr());
                    supervise(agent).await
                }
                Err(error) => {
                    eprintln!("relay agent failed to start: {error}");
                    1
                }
            }
        }
        Some(Command::Service) => {
            let config = AgentConfig {
                data_dir,
                bind_addr: cli
                    .bind
                    .unwrap_or_else(|| SocketAddr::from(([0, 0, 0, 0], DEFAULT_PORT))),
                display_name: cli.name,
                pairing: PairingRegistryConfig::default(),
            };
            match AgentRuntime::start_restricted(config).await {
                Ok(agent) => supervise(agent).await,
                Err(error) => {
                    eprintln!("Restricted service failed to start: {error}");
                    1
                }
            }
        }
        Some(Command::Pair { command }) => pair_command(command, &data_dir),
        Some(Command::Trust { command }) => trust_command(command, &data_dir),
        Some(Command::Management { command }) => management_command(command, &data_dir),
        #[cfg(feature = "desktop")]
        Some(Command::Libraries { command }) => library_command(command, data_dir),
    }
}

async fn internet_host(
    url: &str,
    bound: SocketAddr,
    directory: &std::path::Path,
) -> Result<relay_connectivity::Hosted, Box<dyn std::error::Error + Send + Sync>> {
    if !bound.is_ipv4() || !(bound.ip().is_unspecified() || bound.ip().is_loopback()) {
        return Err("Internet hosting requires a wildcard or loopback IPv4 address".into());
    }
    let token = std::env::var("RELAY_RELAY_TOKEN").ok();
    relay_connectivity::Hosted::start(
        url,
        token.as_deref(),
        SocketAddr::from(([127, 0, 0, 1], bound.port())),
        Some(directory),
    )
    .await
}

async fn supervise(agent: AgentRuntime) -> i32 {
    let result = tokio::select! {
        signal = shutdown_signal() => signal.map_err(|error| error.to_string()),
        _ = agent.wait_for_failure() => Err("A core agent task stopped unexpectedly".into()),
    };
    agent.shutdown().await;
    match result {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("Agent stopped with an error: {error}");
            1
        }
    }
}

async fn shutdown_signal() -> std::io::Result<()> {
    #[cfg(unix)]
    {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
        tokio::select! {
            result = tokio::signal::ctrl_c() => result,
            _ = terminate.recv() => Ok(()),
        }
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c().await
}

fn management_command(command: ManagementCommand, directory: &std::path::Path) -> i32 {
    use relay_agent::management::GrantStore;
    use relay_protocol::management::Grants;
    let store = GrantStore::new(directory);
    let result = (|| -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        match command {
            ManagementCommand::List => {
                for (peer, grants) in store.list()? {
                    println!("{peer}  {}", serde_json::to_string(&grants)?);
                }
            }
            command => {
                let trust = TrustStore::open(TrustStore::in_directory(directory))?;
                let (peer, grants) = match command {
                    ManagementCommand::Grant {
                        peer,
                        metrics,
                        terminal,
                        power,
                        services,
                        processes,
                        terminate_processes,
                        admin_read,
                        admin_control,
                    } => (
                        peer,
                        Grants {
                            metrics,
                            terminal,
                            power,
                            services,
                            processes,
                            terminate_processes,
                            admin_read,
                            admin_control,
                        },
                    ),
                    ManagementCommand::Revoke { peer } => (peer, Grants::default()),
                    ManagementCommand::List => unreachable!(),
                };
                store.set(&trust, &peer, grants)?;
                println!("Management permissions updated for {peer}.");
            }
        }
        Ok(())
    })();
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("Management policy error: {e}");
            1
        }
    }
}

#[cfg(feature = "desktop")]
fn library_command(command: LibraryCommand, data_dir: PathBuf) -> i32 {
    use relay_files::libraries::LibraryStore;
    let store = LibraryStore::new(data_dir);
    let result = match command {
        LibraryCommand::List => store.list().map(|libraries| {
            for library in libraries {
                println!(
                    "{}  {}  {}",
                    library.id,
                    library.name,
                    library.path.display()
                );
            }
        }),
        LibraryCommand::Add { name, path } => store.add(name, &path).map(|library| {
            println!("Shared {} ({})", library.name, library.id);
        }),
        LibraryCommand::Remove { id } => match id.parse() {
            Ok(id) => store.remove(id).map(|()| println!("Library removed.")),
            Err(error) => {
                eprintln!("Invalid library ID: {error}");
                return 1;
            }
        },
    };
    match result {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("Library configuration failed: {error}");
            1
        }
    }
}

fn open_registry(data_dir: &std::path::Path) -> Result<PairingRegistry, String> {
    PairingRegistry::open(data_dir, PairingRegistryConfig::default())
        .map_err(|error| error.to_string())
}

fn open_trust_store(data_dir: &std::path::Path) -> Result<TrustStore, String> {
    TrustStore::open(TrustStore::in_directory(data_dir)).map_err(|error| error.to_string())
}

fn pair_command(command: PairCommand, data_dir: &std::path::Path) -> i32 {
    let registry = match open_registry(data_dir) {
        Ok(registry) => registry,
        Err(error) => {
            eprintln!("cannot open pairing registry: {error}");
            return 1;
        }
    };

    match command {
        PairCommand::Invite => {
            let result = relay_identity::DeviceIdentity::load_or_create(data_dir)
                .map_err(|error| error.to_string())
                .and_then(|identity| {
                    relay_pairing::invitation::InvitationStore::new(data_dir)
                        .issue(identity.device_id())
                        .map_err(|error| error.to_string())
                });
            match result {
                Ok((invitation, _)) => {
                    println!("{invitation}");
                    eprintln!(
                        "Share privately. This invitation expires in 24 hours and can be used once."
                    );
                    0
                }
                Err(error) => {
                    eprintln!("Could not create invitation: {error}");
                    1
                }
            }
        }
        PairCommand::RevokeInvite => {
            match relay_pairing::invitation::InvitationStore::new(data_dir).revoke() {
                Ok(()) => {
                    println!("Invitation revoked.");
                    0
                }
                Err(error) => {
                    eprintln!("Could not revoke invitation: {error}");
                    1
                }
            }
        }
        PairCommand::List => {
            if let Err(error) = registry.sweep_expired(current_time_ms()) {
                eprintln!("cannot sweep pairing requests: {error}");
                return 1;
            }
            let requests = registry.list();
            if requests.is_empty() {
                println!("No pending pairing requests.");
                return 0;
            }
            println!(
                "{:<28}  {:<20}  {:<8}  {:<10}  STATUS",
                "REQUEST ID", "CONTROLLER", "CODE", "EXPIRES IN"
            );
            for request in requests {
                let remaining = request
                    .expires_at_ms
                    .saturating_sub(current_time_ms())
                    .min(u32::MAX as u64);
                let expires = format!("{}s", Duration::from_millis(remaining).as_secs());
                println!(
                    "{:<28}  {:<20}  {:<8}  {:<10}  {:?}",
                    request.request_id,
                    truncate(&request.controller_name, 20),
                    request.short_auth_string,
                    expires,
                    request.status,
                );
            }
            println!();
            println!("Approve with: relay-agent pair approve <REQUEST ID>");
            0
        }
        PairCommand::Approve { request_id } => {
            match registry.set_status(&request_id, PairingStatus::Approved) {
                Ok(()) => {
                    if let Some(request) = registry.get(&request_id) {
                        println!(
                            "Approved pairing from {} (code {}). The controller finishes pairing automatically.",
                            request.controller_name, request.short_auth_string
                        );
                    } else {
                        println!("Approved {request_id}.");
                    }
                    0
                }
                Err(error) => {
                    eprintln!("could not approve {request_id}: {error}");
                    1
                }
            }
        }
        PairCommand::Deny { request_id } => {
            match registry.set_status(&request_id, PairingStatus::Denied) {
                Ok(()) => {
                    println!("Denied pairing request {request_id}.");
                    0
                }
                Err(error) => {
                    eprintln!("could not deny {request_id}: {error}");
                    1
                }
            }
        }
    }
}

fn trust_command(command: TrustCommand, data_dir: &std::path::Path) -> i32 {
    let store = match open_trust_store(data_dir) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("cannot open trust store: {error}");
            return 1;
        }
    };

    match command {
        TrustCommand::List => {
            let devices = store.list();
            if devices.is_empty() {
                println!("No trusted devices.");
                return 0;
            }
            println!("{:<64}  {:<20}  {:<8}  PAIRED", "DEVICE ID", "NAME", "OS");
            for device in devices {
                let paired = unix_to_string(device.paired_at_ms);
                println!(
                    "{:<64}  {:<20}  {:<8}  {paired}",
                    device.device_id,
                    truncate(&device.name, 20),
                    device.os,
                );
            }
            0
        }
        TrustCommand::Revoke { device_id } => {
            // Allow prefixes: match the unique device whose id starts with it.
            let matches: Vec<_> = store
                .list()
                .into_iter()
                .filter(|device| device.device_id.starts_with(device_id.as_str()))
                .collect();
            match matches.len() {
                0 => {
                    eprintln!("no trusted device starts with {device_id}");
                    1
                }
                1 => {
                    match store.remove(&matches[0].device_id) {
                        Ok(true) => {
                            if let Err(error) = relay_agent::management::GrantStore::new(data_dir)
                                .set(&store, &matches[0].device_id, Default::default())
                            {
                                eprintln!(
                                    "Trust revoked, but management policy cleanup failed: {error}"
                                );
                                return 1;
                            }
                            println!(
                                "Revoked trust for {} ({}).",
                                matches[0].name, matches[0].device_id
                            );
                            0
                        }
                        Ok(false) => {
                            eprintln!("device disappeared before revocation");
                            1
                        }
                        Err(error) => {
                            eprintln!("could not revoke: {error}");
                            1
                        }
                    }
                }
                _ => {
                    eprintln!("ambiguous device id {device_id}; matches:");
                    for device in matches {
                        eprintln!("  {} ({})", device.name, device.device_id);
                    }
                    1
                }
            }
        }
    }
}

fn truncate(value: &str, width: usize) -> String {
    if value.chars().count() <= width {
        value.to_owned()
    } else {
        let mut out: String = value.chars().take(width.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn unix_to_string(milliseconds: u64) -> String {
    // Show the relative age plus the raw timestamp for unambiguity.
    let age = current_time_ms().saturating_sub(milliseconds);
    let age_string = if age < 60_000 {
        format!("{}s ago", age / 1000)
    } else if age < 3_600_000 {
        format!("{}m ago", age / 60_000)
    } else if age < 86_400_000 {
        format!("{}h ago", age / 3_600_000)
    } else {
        format!("{}d ago", age / 86_400_000)
    };
    format!("{age_string} ({milliseconds})")
}

#[cfg(feature = "desktop")]
async fn share(
    bind: Option<SocketAddr>,
    data_dir: &std::path::Path,
    name: Option<String>,
    relay_url: Option<String>,
    options: ShareOptions,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let ShareOptions {
        #[cfg(target_os = "linux")]
        private_application,
        #[cfg(target_os = "linux")]
        private_app_arg,
        monitor,
        one_use,
        peer,
        control,
        clipboard,
        files,
        clipboard_files,
        audio,
        microphone,
    } = options;
    use relay_agent::desktop::{Desktop, Request};
    #[cfg(target_os = "linux")]
    let mut terminal = headless::PrivateApplication::start_if_requested(
        private_application.as_deref(),
        &private_app_arg,
    )?;
    let displays = relay_media::enumerate_displays()?;
    for (i, d) in displays.iter().enumerate() {
        println!(
            "{} · {} ({} × {})",
            i + 1,
            d.name,
            d.size.width,
            d.size.height
        )
    }
    let Some(index) = monitor else { return Ok(()) };
    let display = displays
        .get(index.checked_sub(1).ok_or("Invalid monitor")?)
        .ok_or("Invalid monitor")?;
    let address = bind.unwrap_or_else(|| SocketAddr::from(([0, 0, 0, 0], 51821)));
    let mut _pairing_hosted = None;
    let pairing = if one_use {
        None
    } else {
        let port = address
            .port()
            .checked_sub(1)
            .filter(|p| *p > 0)
            .ok_or("Desktop port must be at least 2")?;
        let runtime = AgentRuntime::start(AgentConfig {
            data_dir: data_dir.to_owned(),
            bind_addr: SocketAddr::new(address.ip(), port),
            display_name: name,
            pairing: PairingRegistryConfig::default(),
        })
        .await?;
        println!(
            "Pairing service {} · fingerprint {}",
            runtime.local_addr(),
            runtime.device_id()
        );
        if let Some(url) = relay_url.as_deref() {
            let hosted = internet_host(url, runtime.local_addr(), data_dir).await?;
            println!("Pairing ticket · {}", hosted.ticket());
            _pairing_hosted = Some(hosted);
        }
        if let Some(error) = runtime.discovery_error() {
            eprintln!("mDNS unavailable: {error}. Pair by IP.");
        }
        Some(runtime)
    };
    let mut desktop = if one_use {
        Desktop::new()?
    } else {
        Desktop::paired(data_dir.to_owned())?
    };
    if one_use {
        println!("One-use fingerprint {}", desktop.status()?.fingerprint);
    }
    println!(
        "Share {} · control {control} · clipboard {clipboard} · files {files} · audio {audio} · microphone {microphone}.",
        display.name
    );
    let peer = match peer {
        Some(peer) => peer,
        None => {
            println!(
                "{} Ctrl+C ends sharing.",
                if one_use {
                    "Enter the trusted controller fingerprint to authorize."
                } else {
                    "Pair from Relay, approve with `relay-agent pair approve <id>` in another terminal, then enter the paired controller fingerprint."
                }
            );
            let mut peer = String::new();
            std::io::stdin().read_line(&mut peer)?;
            peer
        }
    };
    desktop.start(Request {
        host: true,
        keep_available: false,
        address,
        peer: peer.trim().to_owned(),
        display: display.id.0.clone(),
        control,
        clipboard,
        files,
        clipboard_files,
        audio,
        microphone,
        audio_options: Default::default(),
        gamepad: false,
        windowed: false,
        video_profile: Default::default(),
        keyboard_mapping: Default::default(),
        internet: relay_url.map(|relay_url| relay_connectivity::InternetConfig {
            relay_url,
            ticket: String::new(),
            relay_token: std::env::var("RELAY_RELAY_TOKEN").ok(),
        }),
    })?;
    let mut last = String::new();
    let mut last_ticket = String::new();
    loop {
        #[cfg(target_os = "linux")]
        if let Some(term) = terminal.as_mut()
            && term.exited()?
        {
            desktop.stop()?;
            terminal = None;
        }
        let status = desktop.status()?;
        if let Some(ticket) = status.internet_ticket.as_ref()
            && ticket != &last_ticket
        {
            println!("Desktop connection ticket · {ticket}");
            last_ticket = ticket.clone();
        }
        if status.detail != last {
            println!("{}", status.detail);
            last = status.detail.clone();
        }
        match status.phase.as_str() {
            "idle" => {
                if let Some(runtime) = pairing {
                    runtime.shutdown().await;
                }
                return Ok(());
            }
            "error" => return Err(status.detail.into()),
            _ => {}
        }
        tokio::select! {
            r=tokio::signal::ctrl_c()=>{r?;desktop.stop()?;}
            _=tokio::time::sleep(Duration::from_millis(150))=>{}
        }
    }
}
