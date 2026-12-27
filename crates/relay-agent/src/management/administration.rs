//! Bounded, typed administration through the host's installed tools.
use super::{Result, command_capture_in, command_output, valid_service_name};
use relay_protocol::administration::{
    Action, AdminRequest, AdminResponse, Asset, Container, Engine, ScheduledTask, Service,
};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    io::Read,
    path::{Path, PathBuf},
};

const LIMIT: usize = 128;
const CONTAINER_FORMAT: &str = r#"{"id":{{json .ID}},"name":{{json .Names}},"image":{{json .Image}},"state":{{json .State}},"status":{{json .Status}},"project":{{json (.Label "com.docker.compose.project")}}}"#;
const STATS_FORMAT: &str =
    r#"{"id":{{json .ID}},"cpu":{{json .CPUPerc}},"memory":{{json .MemPerc}}}"#;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct HostConfig {
    projects: Vec<ConfiguredProject>,
    shortcuts: Vec<Shortcut>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfiguredProject {
    name: String,
    directory: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Shortcut {
    name: String,
    program: PathBuf,
    args: Vec<String>,
}

fn host_config(directory: &Path) -> Result<HostConfig> {
    let file = match std::fs::File::open(directory.join("server-administration.json")) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(HostConfig::default());
        }
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    file.take(65537).read_to_end(&mut bytes)?;
    if bytes.len() > 65536 {
        return Err("Server administration configuration is too large".into());
    }
    let config: HostConfig = serde_json::from_slice(&bytes)?;
    if config.projects.len() + config.shortcuts.len() > LIMIT {
        return Err("Too many configured administration entries".into());
    }
    let mut names = std::collections::BTreeSet::new();
    for project in &config.projects {
        if name(&project.name).is_err()
            || !project.directory.is_absolute()
            || !names.insert(&project.name)
        {
            return Err("Invalid or duplicate configured Compose project".into());
        }
    }
    names.clear();
    for shortcut in &config.shortcuts {
        if name(&shortcut.name).is_err()
            || !shortcut.program.is_absolute()
            || shortcut.args.len() > 64
            || shortcut
                .args
                .iter()
                .any(|arg| arg.len() > 4096 || arg.contains('\0'))
            || !names.insert(&shortcut.name)
        {
            return Err("Invalid or duplicate configured shortcut".into());
        }
    }
    Ok(config)
}

pub(crate) fn container_id(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn name(value: &str) -> Result<&str> {
    valid_service_name(value)
        .then_some(value)
        .ok_or_else(|| "Invalid resource name".into())
}

fn confirmed(value: bool) -> Result<()> {
    if value {
        Ok(())
    } else {
        Err("This operation requires confirmation".into())
    }
}

fn json_lines<T: for<'de> Deserialize<'de>>(output: &str) -> Result<(Vec<T>, bool)> {
    let mut items = Vec::new();
    let mut lines = output.lines().filter(|line| !line.trim().is_empty());
    for line in lines.by_ref().take(LIMIT) {
        items.push(serde_json::from_str(line)?);
    }
    Ok((items, lines.next().is_some()))
}

#[derive(Deserialize)]
struct RawContainer {
    id: String,
    name: String,
    image: String,
    state: String,
    status: String,
    project: Option<String>,
}

#[derive(Deserialize)]
struct Stats {
    id: String,
    cpu: String,
    memory: String,
}

fn percent(value: &str) -> Option<f64> {
    value
        .strip_suffix('%')?
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v >= 0.0)
}

async fn containers() -> Result<AdminResponse> {
    let output = command_output(
        "docker",
        &[
            "ps",
            "--all",
            "--no-trunc",
            "--last",
            "129",
            "--format",
            CONTAINER_FORMAT,
        ],
    )
    .await?;
    let (raw, truncated) = json_lines::<RawContainer>(&output)?;
    let running: Vec<_> = raw
        .iter()
        .filter(|c| c.state == "running" && container_id(&c.id))
        .map(|c| c.id.as_str())
        .collect();
    let (stats, usage_error) = if !running.is_empty() {
        let mut args = vec![
            "stats",
            "--no-stream",
            "--no-trunc",
            "--format",
            STATS_FORMAT,
        ];
        args.extend(running);
        match command_output("docker", &args)
            .await
            .and_then(|output| json_lines::<Stats>(&output).map(|(stats, _)| stats))
        {
            Ok(stats) => (stats, None),
            Err(error) => (Vec::new(), Some(error.to_string())),
        }
    } else {
        (Vec::new(), None)
    };
    let stats: BTreeMap<_, _> = stats.into_iter().map(|s| (s.id.clone(), s)).collect();
    let containers = raw
        .into_iter()
        .map(|c| {
            let usage = stats.get(&c.id);
            Container {
                id: c.id.clone(),
                name: c.name,
                image: c.image,
                state: c.state,
                status: c.status,
                project: c.project.filter(|s| !s.is_empty()),
                cpu_percent: usage.and_then(|s| percent(&s.cpu)),
                memory_percent: usage.and_then(|s| percent(&s.memory)),
            }
        })
        .collect();
    Ok(AdminResponse::Containers {
        containers,
        truncated,
        usage_error,
    })
}

#[derive(Deserialize)]
struct Image {
    #[serde(rename = "Repository")]
    repository: String,
    #[serde(rename = "Tag")]
    tag: String,
    #[serde(rename = "Size")]
    size: String,
}

#[derive(Deserialize)]
struct Volume {
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "Driver")]
    driver: String,
}

async fn assets() -> Result<AdminResponse> {
    let images = command_output("docker", &["image", "ls", "--format", "{{json .}}"]).await?;
    let volumes = command_output("docker", &["volume", "ls", "--format", "{{json .}}"]).await?;
    let (images, images_truncated) = json_lines::<Image>(&images)?;
    let (volumes, volumes_truncated) = json_lines::<Volume>(&volumes)?;
    Ok(AdminResponse::Assets {
        images: images
            .into_iter()
            .map(|i| Asset {
                name: format!("{}:{}", i.repository, i.tag),
                detail: i.size,
            })
            .collect(),
        volumes: volumes
            .into_iter()
            .map(|v| Asset {
                name: v.name,
                detail: v.driver,
            })
            .collect(),
        truncated: images_truncated || volumes_truncated,
    })
}

#[derive(Deserialize)]
struct Project {
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "Status")]
    status: String,
    #[serde(rename = "ConfigFiles", default)]
    files: String,
}

async fn projects() -> Result<(Vec<Project>, bool)> {
    let output = command_output("docker", &["compose", "ls", "--all", "--format", "json"]).await?;
    let projects: Vec<Project> = serde_json::from_str(&output)?;
    let truncated = projects.len() > LIMIT;
    Ok((projects.into_iter().take(LIMIT).collect(), truncated))
}

async fn compose_control(
    project: &str,
    action: Action,
    confirm: bool,
    directory: &Path,
) -> Result<()> {
    confirmed(confirm)?;
    name(project)?;
    let config = host_config(directory)?;
    if let Some(configured) = config.projects.iter().find(|p| p.name == project) {
        if !configured.directory.is_dir() {
            return Err("Configured Compose directory does not exist".into());
        }
        let mut args = vec!["compose", "--project-name", project];
        match action {
            Action::Up => args.extend(["up", "--detach"]),
            Action::Down => args.push("down"),
            Action::Start => args.push("start"),
            Action::Stop => args.push("stop"),
            Action::Restart => args.push("restart"),
            _ => return Err("Unsupported Compose action".into()),
        }
        command_capture_in("docker", &args, Some(&configured.directory)).await?;
        return Ok(());
    }
    // Resolve the configuration on the host. A controller cannot supply a path.
    let (projects, _) = projects().await?;
    let project = projects
        .iter()
        .find(|p| p.name == project)
        .ok_or("Compose project not found")?;
    let path = std::path::Path::new(&project.files);
    if !path.is_absolute()
        || project.files.contains([',', '\n', '\r', '\0'])
        || project.files.len() > 4096
    {
        return Err("Compose projects with missing or multiple configuration files require local management".into());
    }
    let mut args = vec![
        "compose",
        "--project-name",
        &project.name,
        "--file",
        &project.files,
    ];
    match action {
        Action::Up => args.extend(["up", "--detach"]),
        Action::Down => args.push("down"),
        Action::Start => args.push("start"),
        Action::Stop => args.push("stop"),
        Action::Restart => args.push("restart"),
        _ => return Err("Unsupported Compose action".into()),
    }
    command_output("docker", &args).await?;
    Ok(())
}

async fn services(engine: Engine) -> Result<AdminResponse> {
    let services = match engine {
        Engine::Systemd if cfg!(target_os = "linux") => {
            let units = command_output(
                "systemctl",
                &[
                    "list-units",
                    "--type=service",
                    "--all",
                    "--plain",
                    "--no-pager",
                    "--no-legend",
                ],
            )
            .await?;
            let files = command_output(
                "systemctl",
                &[
                    "list-unit-files",
                    "--type=service",
                    "--no-pager",
                    "--no-legend",
                ],
            )
            .await?;
            let startup: BTreeMap<_, _> = files
                .lines()
                .filter_map(|line| {
                    let mut fields = line.split_whitespace();
                    Some((fields.next()?, fields.next()?))
                })
                .collect();
            let mut list = Vec::new();
            for line in units.lines() {
                let mut fields = line.split_whitespace();
                let (Some(unit), Some(_), Some(active), Some(sub)) =
                    (fields.next(), fields.next(), fields.next(), fields.next())
                else {
                    continue;
                };
                list.push(Service {
                    name: unit.into(),
                    label: fields.collect::<Vec<_>>().join(" "),
                    state: format!("{active} ({sub})"),
                    startup: startup.get(unit).map(|s| (*s).into()),
                });
            }
            for (unit, mode) in startup {
                if !list.iter().any(|service| service.name == unit) {
                    list.push(Service {
                        name: unit.into(),
                        label: unit.into(),
                        state: "Not loaded".into(),
                        startup: Some(mode.into()),
                    });
                }
            }
            list
        }
        Engine::Windows if cfg!(windows) => {
            #[derive(Deserialize)]
            struct WindowsService {
                #[serde(rename = "Name")]
                name: String,
                #[serde(rename = "DisplayName")]
                label: String,
                #[serde(rename = "Status")]
                state: String,
                #[serde(rename = "StartType")]
                startup: String,
            }
            let script = "[Console]::OutputEncoding=[Text.UTF8Encoding]::new(); ConvertTo-Json -Compress -InputObject @(Get-Service | Select-Object -First 129 Name,DisplayName,@{n='Status';e={$_.Status.ToString()}},@{n='StartType';e={$_.StartType.ToString()}})";
            let output = command_output(
                "powershell.exe",
                &["-NoProfile", "-NonInteractive", "-Command", script],
            )
            .await?;
            serde_json::from_str::<Vec<WindowsService>>(&output)?
                .into_iter()
                .map(|s| Service {
                    name: s.name,
                    label: s.label,
                    state: s.state,
                    startup: Some(s.startup),
                })
                .collect()
        }
        _ => return Err("This service manager is unavailable on the host".into()),
    };
    let truncated = services.len() > LIMIT;
    Ok(AdminResponse::Services {
        services: services.into_iter().take(LIMIT).collect(),
        truncated,
    })
}

async fn control(engine: Engine, target: &str, action: Action, confirm: bool) -> Result<()> {
    confirmed(confirm)?;
    name(target)?;
    match engine {
        Engine::Docker => {
            if !container_id(target) {
                return Err("A full container ID is required".into());
            }
            let verb = match action {
                Action::Start => "start",
                Action::Stop => "stop",
                Action::Restart => "restart",
                _ => return Err("Unsupported container action".into()),
            };
            command_output("docker", &[verb, target]).await?;
        }
        Engine::Systemd if cfg!(target_os = "linux") => {
            let verb = match action {
                Action::Start => "start",
                Action::Stop => "stop",
                Action::Restart => "restart",
                Action::Enable => "enable",
                Action::Disable => "disable",
                _ => return Err("Unsupported service action".into()),
            };
            command_output("systemctl", &["--no-ask-password", verb, target]).await?;
        }
        Engine::Windows if cfg!(windows) => {
            // The validated name cannot contain PowerShell quoting or metacharacters.
            let script = match action {
                Action::Start => format!("Start-Service -Name '{target}' -ErrorAction Stop"),
                Action::Stop => format!("Stop-Service -Name '{target}' -ErrorAction Stop"),
                Action::Restart => format!("Restart-Service -Name '{target}' -ErrorAction Stop"),
                Action::Enable => {
                    format!("Set-Service -Name '{target}' -StartupType Automatic -ErrorAction Stop")
                }
                Action::Disable => {
                    format!("Set-Service -Name '{target}' -StartupType Disabled -ErrorAction Stop")
                }
                _ => return Err("Unsupported service action".into()),
            };
            command_output(
                "powershell.exe",
                &["-NoProfile", "-NonInteractive", "-Command", &script],
            )
            .await?;
        }
        _ => return Err("This service manager is unavailable on the host".into()),
    }
    Ok(())
}

fn task_name(value: &str) -> bool {
    value.starts_with('\\')
        && value.len() <= 256
        && value.len() > 1
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"\\ _.()-".contains(&b))
}

fn timer_name(value: &str) -> bool {
    valid_service_name(value) && value.ends_with(".timer")
}

fn timer_service(value: &str) -> Option<&str> {
    let value = value.trim();
    (valid_service_name(value) && value.ends_with(".service")).then_some(value)
}

#[derive(Deserialize)]
struct SystemdTimer {
    unit: String,
    activates: Option<String>,
}

fn timer_inventory(output: &str) -> Result<AdminResponse> {
    let timers: Vec<SystemdTimer> = serde_json::from_str(output)?;
    let truncated = timers.len() > LIMIT;
    let tasks = timers
        .into_iter()
        .take(LIMIT)
        .filter(|timer| timer_name(&timer.unit))
        .map(|timer| ScheduledTask {
            name: timer.unit,
            state: timer.activates.map_or_else(
                || "Activation unknown".into(),
                |unit| format!("Triggers {unit}"),
            ),
        })
        .collect();
    Ok(AdminResponse::Tasks { tasks, truncated })
}

async fn run_timer(name: &str) -> Result<()> {
    if !timer_name(name) {
        return Err("Invalid systemd timer".into());
    }
    // Resolve the activated unit on the host. A controller cannot supply an
    // arbitrary service name in place of a timer.
    let triggers = command_output(
        "systemctl",
        &["show", "--property=Triggers", "--value", "--", name],
    )
    .await?;
    let service = timer_service(&triggers).ok_or("Timer does not activate a single service")?;
    command_output("systemctl", &["--no-ask-password", "start", "--", service]).await?;
    Ok(())
}

async fn tasks() -> Result<AdminResponse> {
    if cfg!(target_os = "linux") {
        let output = command_output(
            "systemctl",
            &["list-timers", "--all", "--no-pager", "--output=json"],
        )
        .await?;
        return timer_inventory(&output);
    }
    if !cfg!(windows) {
        return Err("Scheduled task management requires Windows or systemd".into());
    }
    #[derive(Deserialize)]
    struct Task {
        #[serde(rename = "TaskName")]
        name: String,
        #[serde(rename = "TaskPath")]
        path: String,
        #[serde(rename = "State")]
        state: String,
    }
    let script = "[Console]::OutputEncoding=[Text.UTF8Encoding]::new(); ConvertTo-Json -Compress -InputObject @(Get-ScheduledTask | Select-Object -First 129 TaskName,TaskPath,@{n='State';e={$_.State.ToString()}})";
    let output = command_output(
        "powershell.exe",
        &["-NoProfile", "-NonInteractive", "-Command", script],
    )
    .await?;
    let tasks: Vec<Task> = serde_json::from_str(&output)?;
    let truncated = tasks.len() > LIMIT;
    Ok(AdminResponse::Tasks {
        tasks: tasks
            .into_iter()
            .take(LIMIT)
            .map(|t| ScheduledTask {
                name: format!("{}{}", t.path, t.name),
                state: t.state,
            })
            .collect(),
        truncated,
    })
}

pub(crate) async fn execute(request: AdminRequest, directory: &Path) -> Result<AdminResponse> {
    match request {
        AdminRequest::Containers => containers().await,
        AdminRequest::DockerAssets => assets().await,
        AdminRequest::ComposeProjects => {
            let config = host_config(directory)?;
            let (projects, mut truncated) = projects().await?;
            let mut assets: Vec<_> = projects
                .into_iter()
                .map(|p| Asset {
                    name: p.name,
                    detail: p.status,
                })
                .collect();
            for project in config.projects {
                if !assets.iter().any(|p| p.name == project.name) {
                    assets.push(Asset {
                        name: project.name,
                        detail: "Configured, not running".into(),
                    });
                }
            }
            truncated |= assets.len() > LIMIT;
            assets.truncate(LIMIT);
            Ok(AdminResponse::Projects {
                projects: assets,
                truncated,
            })
        }
        AdminRequest::Services { engine } => services(engine).await,
        AdminRequest::Control {
            engine,
            name,
            action,
            confirmed,
        } => {
            control(engine, &name, action, confirmed).await?;
            Ok(AdminResponse::Completed)
        }
        AdminRequest::ComposeControl {
            project,
            action,
            confirmed,
        } => {
            compose_control(&project, action, confirmed, directory).await?;
            Ok(AdminResponse::Completed)
        }
        AdminRequest::Logs {
            engine,
            name: target,
        } => {
            name(&target)?;
            let output = match engine {
                Engine::Docker if container_id(&target) => {
                    super::command_log(
                        "docker",
                        &["logs", "--tail", "200", "--timestamps", &target],
                    )
                    .await?
                }
                Engine::Systemd if cfg!(target_os = "linux") => {
                    super::command_log(
                        "journalctl",
                        &[
                            "--no-pager",
                            "--output=short-iso",
                            "-n",
                            "200",
                            "--unit",
                            &target,
                        ],
                    )
                    .await?
                }
                _ => return Err("Logs are unavailable for this resource".into()),
            };
            Ok(AdminResponse::Text { output })
        }
        AdminRequest::ScheduledTasks => tasks().await,
        AdminRequest::Shortcuts => Ok(AdminResponse::Shortcuts {
            names: host_config(directory)?
                .shortcuts
                .into_iter()
                .map(|s| s.name)
                .collect(),
        }),
        AdminRequest::RunShortcut {
            name: shortcut,
            confirmed: confirm,
        } => {
            confirmed(confirm)?;
            name(&shortcut)?;
            let config = host_config(directory)?;
            let entry = config
                .shortcuts
                .iter()
                .find(|s| s.name == shortcut)
                .ok_or("Unknown host shortcut")?;
            let program = entry
                .program
                .to_str()
                .ok_or("Invalid shortcut program path")?;
            let args: Vec<_> = entry.args.iter().map(String::as_str).collect();
            let (stdout, stderr) = command_capture_in(program, &args, None).await?;
            Ok(AdminResponse::Text {
                output: format!("{stdout}{stderr}"),
            })
        }
        AdminRequest::RunTask {
            name,
            confirmed: confirm,
        } => {
            confirmed(confirm)?;
            if cfg!(target_os = "linux") {
                run_timer(&name).await?;
            } else if cfg!(windows) && task_name(&name) {
                command_output("schtasks.exe", &["/Run", "/TN", &name]).await?;
            } else {
                return Err("Invalid scheduled task".into());
            }
            Ok(AdminResponse::Completed)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_ids_and_confirmations() {
        assert!(container_id(&"a".repeat(64)));
        assert!(!container_id("--privileged"));
        assert!(name("worker@one.service").is_ok());
        assert!(name("x;whoami").is_err());
        assert!(confirmed(false).is_err());
        assert!(task_name(r"\Microsoft\Task 1"));
        assert!(!task_name(r"\task' & whoami"));
        assert!(timer_name("backup.timer"));
        assert!(!timer_name("--evil.timer"));
        assert_eq!(timer_service("backup.service\n"), Some("backup.service"));
        assert_eq!(timer_service("a.service b.service"), None);
        assert_eq!(timer_service("--evil.service"), None);
        assert_eq!(percent("12.5%"), Some(12.5));
        assert_eq!(percent("NaN%"), None);
    }

    #[test]
    fn timer_inventory_uses_only_valid_timer_units() {
        let result = timer_inventory(r#"[{"unit":"backup.timer","activates":"backup.service"},{"unit":"--bad.timer","activates":null}]"#).unwrap();
        let AdminResponse::Tasks { tasks, truncated } = result else {
            panic!("expected tasks")
        };
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].name, "backup.timer");
        assert_eq!(tasks[0].state, "Triggers backup.service");
        assert!(!truncated);
    }

    #[test]
    fn limits_json_inventory() {
        let input = (0..129)
            .map(|_| "{\"id\":\"a\",\"cpu\":\"1%\",\"memory\":\"2%\"}")
            .collect::<Vec<_>>()
            .join("\n");
        let (items, truncated) = json_lines::<Stats>(&input).unwrap();
        assert_eq!(items.len(), LIMIT);
        assert!(truncated);
    }

    #[test]
    fn host_configuration_rejects_untrusted_paths_and_duplicates() {
        let directory = tempfile::tempdir().unwrap();
        assert!(host_config(directory.path()).unwrap().shortcuts.is_empty());
        let path = directory.path().join("server-administration.json");
        std::fs::write(
            &path,
            r#"{"shortcuts":[{"name":"bad","program":"relative","args":[]}] }"#,
        )
        .unwrap();
        assert!(host_config(directory.path()).is_err());
        let program = directory.path().join("tool");
        let entry = serde_json::json!({"name":"disk", "program":program, "args":["-h"]});
        std::fs::write(
            &path,
            serde_json::json!({"shortcuts":[entry.clone(), entry]}).to_string(),
        )
        .unwrap();
        assert!(host_config(directory.path()).is_err());
    }

    #[tokio::test]
    async fn shortcut_requires_confirmation_before_lookup() {
        let directory = tempfile::tempdir().unwrap();
        let result = execute(
            AdminRequest::RunShortcut {
                name: "example".into(),
                confirmed: false,
            },
            directory.path(),
        )
        .await;
        assert!(result.unwrap_err().to_string().contains("confirmation"));
    }

    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "reads the local Windows service and scheduled task inventories"]
    async fn windows_read_only_inventory_smoke() {
        assert!(matches!(
            services(Engine::Windows).await.unwrap(),
            AdminResponse::Services { .. }
        ));
        assert!(matches!(
            tasks().await.unwrap(),
            AdminResponse::Tasks { .. }
        ));
    }
}
