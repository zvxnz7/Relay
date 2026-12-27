//! Windows SCM integration. This process never opens an interactive desktop.
use std::{net::SocketAddr, path::PathBuf, sync::OnceLock, time::Duration};

use relay_agent::{AgentConfig, AgentRuntime, DEFAULT_PORT};
use relay_pairing::PairingRegistryConfig;
use tokio::sync::watch;
use windows_service::{
    define_windows_service,
    service::{
        ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus,
        ServiceType,
    },
    service_control_handler::{self, ServiceControlHandlerResult},
    service_dispatcher,
};

const SERVICE_NAME: &str = "RelayAgent";
static CONFIG: OnceLock<AgentConfig> = OnceLock::new();

define_windows_service!(ffi_service_main, service_main);

/// Enter the Service Control Manager dispatcher. Console invocation is rejected
/// by Windows, and no service is installed or configured by this function.
pub fn dispatch(
    bind: Option<SocketAddr>,
    data_dir: Option<PathBuf>,
    name: Option<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = data_dir
        .filter(|path| path.is_absolute())
        .ok_or("An absolute service data directory is required")?;
    CONFIG
        .set(AgentConfig {
            data_dir,
            bind_addr: bind.unwrap_or_else(|| SocketAddr::from(([0, 0, 0, 0], DEFAULT_PORT))),
            display_name: name,
            pairing: PairingRegistryConfig::default(),
        })
        .map_err(|_| "Service configuration was already initialized")?;
    service_dispatcher::start(SERVICE_NAME, ffi_service_main)?;
    Ok(())
}

fn status(state: ServiceState, exit_code: ServiceExitCode) -> ServiceStatus {
    ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: state,
        controls_accepted: if state == ServiceState::Running {
            ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
        } else {
            ServiceControlAccept::empty()
        },
        exit_code,
        checkpoint: if state == ServiceState::StartPending {
            1
        } else {
            0
        },
        wait_hint: if state == ServiceState::StartPending {
            Duration::from_secs(30)
        } else {
            Duration::ZERO
        },
        process_id: None,
    }
}

fn service_main(_: Vec<std::ffi::OsString>) {
    if let Err(error) = run_service() {
        eprintln!("Relay service failed: {error}");
        if let Some(config) = CONFIG.get()
            && let Err(log_error) = record_error(&config.data_dir, &error.to_string())
        {
            eprintln!("Could not record service failure: {log_error}");
        }
    }
}

fn record_error(directory: &std::path::Path, message: &str) -> std::io::Result<()> {
    use std::io::Write;
    // The administrator must provision a protected service data directory.
    let path = directory.join("service-errors.log");
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    if file.metadata()?.len() > 64 * 1024 {
        file.set_len(0)?;
    }
    writeln!(file, "{} {message}", relay_pairing::current_time_ms())
}

fn run_service() -> Result<(), Box<dyn std::error::Error>> {
    let (stop, mut stopped) = watch::channel(false);
    let handle = service_control_handler::register(SERVICE_NAME, move |control| match control {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            let _ = stop.send(true);
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    })?;
    handle.set_service_status(status(
        ServiceState::StartPending,
        ServiceExitCode::Win32(0),
    ))?;
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let config = CONFIG
            .get()
            .ok_or("Service configuration is missing")?
            .clone();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            let agent = AgentRuntime::start_restricted(config).await?;
            if let Err(error) =
                handle.set_service_status(status(ServiceState::Running, ServiceExitCode::Win32(0)))
            {
                agent.shutdown().await;
                return Err(error.into());
            }
            let failed = if *stopped.borrow() {
                false
            } else {
                tokio::select! {
                    _ = stopped.changed() => false,
                    _ = agent.wait_for_failure() => true,
                }
            };
            handle
                .set_service_status(status(ServiceState::StopPending, ServiceExitCode::Win32(0)))?;
            agent.shutdown().await;
            if failed {
                Err("A core agent task stopped unexpectedly".into())
            } else {
                Ok(())
            }
        })
    })();
    let exit_code = if result.is_ok() {
        ServiceExitCode::Win32(0)
    } else {
        ServiceExitCode::Win32(1)
    };
    handle.set_service_status(status(ServiceState::Stopped, exit_code))?;
    result
}
