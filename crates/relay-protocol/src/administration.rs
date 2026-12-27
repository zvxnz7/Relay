//! Typed, host-authorized workstation and server administration.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Engine {
    Docker,
    Systemd,
    Windows,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Start,
    Stop,
    Restart,
    Enable,
    Disable,
    Up,
    Down,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AdminRequest {
    Containers,
    DockerAssets,
    ComposeProjects,
    Services {
        engine: Engine,
    },
    Logs {
        engine: Engine,
        name: String,
    },
    Control {
        engine: Engine,
        name: String,
        action: Action,
        confirmed: bool,
    },
    ComposeControl {
        project: String,
        action: Action,
        confirmed: bool,
    },
    ScheduledTasks,
    Shortcuts,
    RunShortcut {
        name: String,
        confirmed: bool,
    },
    RunTask {
        name: String,
        confirmed: bool,
    },
}

impl AdminRequest {
    /// Mutating operations require a separate host-side grant.
    pub fn is_read_only(&self) -> bool {
        matches!(
            self,
            Self::Containers
                | Self::DockerAssets
                | Self::ComposeProjects
                | Self::Services { .. }
                | Self::Logs { .. }
                | Self::ScheduledTasks
                | Self::Shortcuts
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Container {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
    pub project: Option<String>,
    pub cpu_percent: Option<f64>,
    pub memory_percent: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Asset {
    pub name: String,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Service {
    pub name: String,
    pub label: String,
    pub state: String,
    pub startup: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledTask {
    pub name: String,
    pub state: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AdminResponse {
    Containers {
        containers: Vec<Container>,
        truncated: bool,
        usage_error: Option<String>,
    },
    Assets {
        images: Vec<Asset>,
        volumes: Vec<Asset>,
        truncated: bool,
    },
    Projects {
        projects: Vec<Asset>,
        truncated: bool,
    },
    Services {
        services: Vec<Service>,
        truncated: bool,
    },
    Tasks {
        tasks: Vec<ScheduledTask>,
        truncated: bool,
    },
    Shortcuts {
        names: Vec<String>,
    },
    Text {
        output: String,
    },
    Completed,
}
