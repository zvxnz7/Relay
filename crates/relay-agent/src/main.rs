//! relay-agent binary: runs the agent (default) and exposes the local
//! approval CLI (`pair list/approve/deny`, `trust list/revoke`).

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

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Run the agent (the default when no subcommand is given).
    Run,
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
}

#[derive(Subcommand)]
enum PairCommand {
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
        None | Some(Command::Run) => {
            let config = AgentConfig {
                data_dir,
                bind_addr: cli
                    .bind
                    .unwrap_or_else(|| SocketAddr::from(([0, 0, 0, 0], DEFAULT_PORT))),
                display_name: cli.name,
                pairing: PairingRegistryConfig::default(),
            };
            match AgentRuntime::start(config).await {
                Ok(agent) => {
                    agent.shutdown().await;
                    0
                }
                Err(error) => {
                    eprintln!("relay agent failed to start: {error}");
                    1
                }
            }
        }
        Some(Command::Pair { command }) => pair_command(command, &data_dir),
        Some(Command::Trust { command }) => trust_command(command, &data_dir),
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
        PairCommand::List => {
            registry.sweep_expired(current_time_ms());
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
                1 => match store.remove(&matches[0].device_id) {
                    Ok(true) => {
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
                },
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
