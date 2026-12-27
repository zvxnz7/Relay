//! Typed management messages. Authorization is enforced by the host.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Grants {
    pub metrics: bool,
    pub terminal: bool,
    pub power: bool,
    pub services: bool,
    #[serde(default)]
    pub processes: bool,
    #[serde(default)]
    pub terminate_processes: bool,
    /// Read server inventories and logs.
    #[serde(default)]
    pub admin_read: bool,
    /// Change server state and run container terminals.
    #[serde(default)]
    pub admin_control: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Disk {
    pub name: String,
    pub mount: String,
    pub total: u64,
    pub available: u64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Network {
    pub name: String,
    pub received_per_second: u64,
    pub sent_per_second: u64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Temperature {
    pub name: String,
    pub celsius: f32,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Metrics {
    pub cpu_percent: f32,
    pub memory_total: u64,
    pub memory_used: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    pub uptime_seconds: u64,
    pub disks: Vec<Disk>,
    pub networks: Vec<Network>,
    pub temperatures: Vec<Temperature>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Request {
    Metrics,
    Terminal,
    Power {
        action: PowerAction,
    },
    Services {
        engine: ServiceEngine,
        action: ServiceAction,
        name: Option<String>,
    },
    /// Open an interactive pseudo-terminal using a host-supported shell.
    InteractiveTerminal {
        shell: TerminalShell,
        rows: u16,
        cols: u16,
    },
    /// Enumerate processes without collecting command lines.
    Processes,
    /// Terminate only the process with the supplied creation token.
    TerminateProcess {
        pid: u32,
        started: String,
    },
    /// Sample system and hardware telemetry.
    Monitor,
    /// Inspect host power support without changing its state.
    PowerCapabilities,
    /// Schedule a power action on the host. Schedules are local to the agent.
    SchedulePower {
        action: PowerAction,
        #[serde(rename = "delaySeconds")]
        delay_seconds: u32,
    },
    ScheduledPower,
    CancelPower {
        id: u64,
    },
    Administration {
        request: crate::administration::AdminRequest,
    },
    ContainerTerminal {
        container: String,
        rows: u16,
        cols: u16,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorSnapshot {
    pub metrics: Metrics,
    pub cpu_model: Option<String>,
    pub cpu_frequency_mhz: Option<u64>,
    pub logical_cores: u32,
    pub physical_cores: Option<u32>,
    pub operating_system: Option<String>,
    pub disks: Vec<DiskActivity>,
    pub gpus: Vec<Gpu>,
    pub batteries: Vec<Battery>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskActivity {
    pub mount: String,
    pub read_per_second: Option<u64>,
    pub write_per_second: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gpu {
    pub name: String,
    pub utilization_percent: Option<u32>,
    pub temperature_celsius: Option<u32>,
    pub memory_used: Option<u64>,
    pub memory_total: Option<u64>,
    pub power_watts: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Battery {
    pub name: String,
    pub percent: f32,
    pub charging: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    pub cpu_percent: f32,
    pub memory: u64,
    pub started: Option<String>,
}

/// A fixed set of shells. The host resolves these to local executables.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TerminalShell {
    #[default]
    Default,
    PowerShell,
    CommandPrompt,
    Bash,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PowerAction {
    Shutdown,
    Restart,
    Sleep,
    Hibernate,
    Lock,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PowerCapability {
    pub action: PowerAction,
    pub available: Option<bool>,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledOperation {
    pub id: u64,
    pub action: PowerAction,
    pub execute_at: u64,
    pub status: ScheduleStatus,
    pub detail: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScheduleStatus {
    Pending,
    Executing,
    Completed,
    Cancelled,
    Failed,
    Revoked,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ServiceEngine {
    Docker,
    Systemd,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ServiceAction {
    List,
    Start,
    Stop,
    Restart,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Response {
    Metrics {
        sample: Metrics,
    },
    TerminalReady,
    Services {
        output: String,
    },
    Completed,
    Error {
        message: String,
    },
    Processes {
        processes: Vec<ProcessInfo>,
        truncated: bool,
    },
    Monitor {
        sample: MonitorSnapshot,
    },
    PowerCapabilities {
        capabilities: Vec<PowerCapability>,
    },
    ScheduledPower {
        operations: Vec<ScheduledOperation>,
    },
    PowerScheduled {
        operation: ScheduledOperation,
    },
    Administration {
        response: crate::administration::AdminResponse,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn management_requests_match_the_desktop_json_interface() {
        assert_eq!(
            serde_json::from_value::<Request>(json!("monitor")).unwrap(),
            Request::Monitor
        );
        assert_eq!(
            serde_json::from_value::<Request>(json!("processes")).unwrap(),
            Request::Processes
        );
        assert_eq!(
            serde_json::from_value::<Request>(
                json!({"terminateProcess": {"pid": 42, "started": "0000000000000001"}})
            )
            .unwrap(),
            Request::TerminateProcess {
                pid: 42,
                started: "0000000000000001".into()
            }
        );
        assert_eq!(
            serde_json::from_value::<Request>(
                json!({"schedulePower": {"action": "sleep", "delaySeconds": 60}})
            )
            .unwrap(),
            Request::SchedulePower {
                action: PowerAction::Sleep,
                delay_seconds: 60
            }
        );
        assert_eq!(
            serde_json::from_value::<TerminalShell>(json!("powerShell")).unwrap(),
            TerminalShell::PowerShell
        );
    }

    #[test]
    fn older_local_grants_default_new_permissions_to_denied() {
        let grants: Grants = serde_json::from_value(json!({
            "metrics": true, "terminal": false, "power": false, "services": false
        }))
        .unwrap();
        assert!(grants.metrics);
        assert!(!grants.processes && !grants.terminate_processes);
        assert!(!grants.admin_read && !grants.admin_control);
    }
}
