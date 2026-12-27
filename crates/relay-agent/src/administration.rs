//! Host-side server administration using installed native tools and existing OS permissions.
use relay_protocol::administration::{Action, AdminRequest, AdminResponse, Item, Kind};
use serde::Deserialize;
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{io::AsyncReadExt, process::Command};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const OUTPUT_LIMIT: u64 = 64 * 1024;
const MAX_ITEMS: usize = 256;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Config {
    projects: Vec<Project>,
    shortcuts: Vec<Shortcut>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Project {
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

pub(crate) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 200
        && id.as_bytes()[0].is_ascii_alphanumeric()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.@:-".contains(&b))
}
fn valid_task(id: &str) -> bool {
    id.starts_with('\\')
        && id.len() <= 200
        && !id.contains("..")
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"\\ _.-".contains(&b))
}
fn config(dir: &Path) -> Result<Config> {
    let path = dir.join("server-administration.json");
    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(e) => return Err(e.into()),
    };
    use std::io::Read;
    let mut bytes = Vec::new();
    file.take(OUTPUT_LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > OUTPUT_LIMIT {
        return Err("Administration configuration is too large".into());
    }
    let cfg: Config = serde_json::from_slice(&bytes)?;
    if cfg.projects.len() + cfg.shortcuts.len() > MAX_ITEMS {
        return Err("Too many configured entries".into());
    }
    Ok(cfg)
}
async fn run(program: &str, args: &[&str], cwd: Option<&Path>) -> Result<String> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    #[cfg(windows)]
    {
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Cannot start {program}: {e}"))?;
    let out = child.stdout.take().ok_or("Missing command output")?;
    let err = child.stderr.take().ok_or("Missing command error output")?;
    let result = tokio::time::timeout(Duration::from_secs(20), async {
        let read = |r: tokio::process::ChildStdout| async move {
            let mut data = Vec::new();
            r.take(OUTPUT_LIMIT + 1).read_to_end(&mut data).await?;
            Ok::<_, std::io::Error>(data)
        };
        let read_err = async move {
            let mut data = Vec::new();
            err.take(OUTPUT_LIMIT + 1).read_to_end(&mut data).await?;
            Ok::<_, std::io::Error>(data)
        };
        let (out, err, status) = tokio::try_join!(read(out), read_err, child.wait())?;
        Ok::<_, std::io::Error>((out, err, status))
    })
    .await??;
    if result.0.len() as u64 > OUTPUT_LIMIT || result.1.len() as u64 > OUTPUT_LIMIT {
        return Err("Command output exceeded limit".into());
    }
    if !result.2.success() {
        return Err(format!("{program}: {}", String::from_utf8_lossy(&result.1).trim()).into());
    }
    let mut text = String::from_utf8_lossy(&result.0).trim().to_owned();
    if args.first() == Some(&"logs") && !result.1.is_empty() {
        text.push('\n');
        text.push_str(String::from_utf8_lossy(&result.1).trim());
    }
    Ok(text)
}
fn field(v: &Value, key: &str) -> String {
    v.get(key)
        .map(|x| {
            x.as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| x.to_string())
        })
        .unwrap_or_default()
}
fn json_rows(text: &str) -> Result<Vec<Value>> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        return Ok(match value {
            Value::Array(a) => a,
            Value::Object(_) => vec![value],
            _ => return Err("Unexpected command output".into()),
        });
    }
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| Ok(serde_json::from_str(l)?))
        .collect()
}
fn items(rows: Vec<Value>, keys: [&str; 4]) -> Vec<Item> {
    rows.into_iter()
        .take(MAX_ITEMS)
        .map(|v| Item {
            id: field(&v, keys[0]),
            name: field(&v, keys[1]),
            state: field(&v, keys[2]),
            detail: field(&v, keys[3]),
        })
        .filter(|i| !i.id.is_empty())
        .collect()
}
fn merge_systemd_units(loaded: Vec<Item>, files: &str) -> Vec<Item> {
    let mut remaining: std::collections::BTreeMap<_, _> = loaded
        .into_iter()
        .map(|item| (item.id.clone(), item))
        .collect();
    let mut result = Vec::new();
    for line in files.lines() {
        let mut fields = line.split_whitespace();
        let (Some(id), Some(startup)) = (fields.next(), fields.next()) else {
            continue;
        };
        if !id.ends_with(".service") {
            continue;
        }
        let mut item = remaining.remove(id).unwrap_or_else(|| Item {
            id: id.into(),
            name: id.into(),
            state: "unloaded".into(),
            detail: String::new(),
        });
        if !item.detail.is_empty() {
            item.detail.push_str(" | ");
        }
        item.detail.push_str(&format!("Startup {startup}"));
        result.push(item);
    }
    result.extend(remaining.into_values());
    result.truncate(MAX_ITEMS);
    result
}
async fn list(kind: Kind, dir: &Path) -> Result<Vec<Item>> {
    match kind {
        Kind::Containers => {
            let raw = run("docker", &["ps", "--all", "--format", "{{json .}}"], None).await?;
            let mut rows = items(json_rows(&raw)?, ["ID", "Names", "Status", "Image"]);
            let stats = run(
                "docker",
                &["stats", "--all", "--no-stream", "--format", "{{json .}}"],
                None,
            )
            .await
            .and_then(|text| json_rows(&text));
            match stats {
                Ok(stats) => {
                    for stat in stats {
                        let id = field(&stat, "ID");
                        if let Some(row) = rows
                            .iter_mut()
                            .find(|r| r.id.starts_with(&id) && !id.is_empty())
                        {
                            row.detail.push_str(&format!(
                                " | CPU {} | RAM {}",
                                field(&stat, "CPUPerc"),
                                field(&stat, "MemUsage")
                            ));
                        }
                    }
                }
                Err(error) => {
                    for row in &mut rows {
                        row.detail
                            .push_str(&format!(" | Usage unavailable: {error}"));
                    }
                }
            }
            Ok(rows)
        }
        Kind::Images => Ok(items(
            json_rows(&run("docker", &["images", "--format", "{{json .}}"], None).await?)?,
            ["ID", "Repository", "Tag", "Size"],
        )),
        Kind::Volumes => Ok(items(
            json_rows(&run("docker", &["volume", "ls", "--format", "{{json .}}"], None).await?)?,
            ["Name", "Name", "Driver", "Scope"],
        )),
        Kind::Compose => {
            let cfg = config(dir)?;
            if cfg.projects.is_empty() {
                return Ok(Vec::new());
            }
            let projects = json_rows(
                &run(
                    "docker",
                    &["compose", "ls", "--all", "--format", "json"],
                    None,
                )
                .await?,
            )?;
            Ok(cfg
                .projects
                .into_iter()
                .filter(|p| valid_id(&p.name))
                .map(|p| {
                    let state = projects
                        .iter()
                        .find(|row| field(row, "Name") == p.name)
                        .map(|row| field(row, "Status"))
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "not running".into());
                    Item {
                        id: p.name.clone(),
                        name: p.name,
                        state,
                        detail: p.directory.display().to_string(),
                    }
                })
                .collect())
        }
        Kind::Shortcuts => Ok(config(dir)?
            .shortcuts
            .into_iter()
            .filter(|s| valid_id(&s.name))
            .map(|s| Item {
                id: s.name.clone(),
                name: s.name,
                state: "configured".into(),
                detail: String::new(),
            })
            .collect()),
        Kind::Systemd if cfg!(target_os = "linux") => {
            let loaded = run(
                "systemctl",
                &[
                    "list-units",
                    "--type=service",
                    "--all",
                    "--no-pager",
                    "--output=json",
                ],
                None,
            )
            .await?;
            let files = run(
                "systemctl",
                &[
                    "list-unit-files",
                    "--type=service",
                    "--no-pager",
                    "--no-legend",
                ],
                None,
            )
            .await?;
            Ok(merge_systemd_units(
                items(
                    json_rows(&loaded)?,
                    ["unit", "description", "active", "sub"],
                ),
                &files,
            ))
        }
        Kind::ScheduledTasks if cfg!(target_os = "linux") => Ok(items(
            json_rows(
                &run(
                    "systemctl",
                    &["list-timers", "--all", "--no-pager", "--output=json"],
                    None,
                )
                .await?,
            )?,
            ["unit", "unit", "activates", "next"],
        )),
        Kind::WindowsServices if cfg!(windows) => {
            let script = "@(Get-Service | Select-Object Name,DisplayName,@{n='Status';e={$_.Status.ToString()}},StartType) | ConvertTo-Json -Compress -Depth 3";
            Ok(items(
                json_rows(
                    &run(
                        "powershell.exe",
                        &["-NoProfile", "-NonInteractive", "-Command", script],
                        None,
                    )
                    .await?,
                )?,
                ["Name", "DisplayName", "Status", "StartType"],
            ))
        }
        Kind::ScheduledTasks if cfg!(windows) => {
            let script = "@(Get-ScheduledTask | Select-Object @{n='Id';e={$_.TaskPath+$_.TaskName}},TaskName,@{n='State';e={$_.State.ToString()}}) | ConvertTo-Json -Compress";
            Ok(items(
                json_rows(
                    &run(
                        "powershell.exe",
                        &["-NoProfile", "-NonInteractive", "-Command", script],
                        None,
                    )
                    .await?,
                )?,
                ["Id", "TaskName", "State", ""],
            ))
        }
        _ => Err("This administration backend is unavailable on this operating system".into()),
    }
}
async fn act(kind: Kind, id: &str, action: Action, confirmed: bool, dir: &Path) -> Result<()> {
    if !confirmed {
        return Err("Explicit confirmation is required".into());
    }
    if !(if kind == Kind::ScheduledTasks && cfg!(windows) {
        valid_task(id)
    } else if kind == Kind::WindowsServices && cfg!(windows) {
        !id.is_empty()
            && id.len() <= 200
            && id.as_bytes()[0].is_ascii_alphanumeric()
            && id == id.trim()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.@:- ".contains(&b))
    } else {
        valid_id(id)
    }) {
        return Err("Invalid resource identifier".into());
    }
    let verb = match action {
        Action::Start => "start",
        Action::Stop => "stop",
        Action::Restart => "restart",
        Action::Enable => "enable",
        Action::Disable => "disable",
        Action::Remove => "rm",
    };
    match kind {
        Kind::Containers
            if matches!(
                action,
                Action::Start | Action::Stop | Action::Restart | Action::Remove
            ) =>
        {
            run("docker", &[verb, id], None).await?;
        }
        Kind::Images if action == Action::Remove => {
            run("docker", &["image", "rm", id], None).await?;
        }
        Kind::Volumes if action == Action::Remove => {
            run("docker", &["volume", "rm", id], None).await?;
        }
        Kind::Compose
            if matches!(
                action,
                Action::Start | Action::Stop | Action::Restart | Action::Remove
            ) =>
        {
            let cfg = config(dir)?;
            let project = cfg
                .projects
                .iter()
                .find(|p| p.name == id)
                .ok_or("Unknown configured project")?;
            if !project.directory.is_absolute() || !project.directory.is_dir() {
                return Err("Invalid project directory".into());
            }
            let sub = match action {
                Action::Start => "up",
                Action::Remove => "down",
                _ => verb,
            };
            let mut args = vec!["compose", "--project-name", id, sub];
            if action == Action::Start {
                args.push("-d");
            }
            run("docker", &args, Some(&project.directory)).await?;
        }
        Kind::Systemd | Kind::ScheduledTasks if cfg!(target_os = "linux") => {
            if action == Action::Remove {
                return Err("Removing systemd units is unsupported".into());
            }
            run("systemctl", &["--no-ask-password", verb, "--", id], None).await?;
        }
        Kind::WindowsServices if cfg!(windows) => {
            let script = match action {
                Action::Start => format!("Start-Service -Name '{id}' -ErrorAction Stop"),
                Action::Stop => format!("Stop-Service -Name '{id}' -ErrorAction Stop"),
                Action::Restart => format!("Restart-Service -Name '{id}' -ErrorAction Stop"),
                Action::Enable => {
                    format!("Set-Service -Name '{id}' -StartupType Automatic -ErrorAction Stop")
                }
                Action::Disable => {
                    format!("Set-Service -Name '{id}' -StartupType Disabled -ErrorAction Stop")
                }
                _ => return Err("Unsupported service action".into()),
            };
            run(
                "powershell.exe",
                &["-NoProfile", "-NonInteractive", "-Command", &script],
                None,
            )
            .await?;
        }
        Kind::ScheduledTasks if cfg!(windows) => {
            if action == Action::Restart {
                run("schtasks.exe", &["/End", "/TN", id], None).await?;
                run("schtasks.exe", &["/Run", "/TN", id], None).await?;
                return Ok(());
            }
            let flag = match action {
                Action::Start => "/Run",
                Action::Stop => "/End",
                Action::Enable | Action::Disable => "/Change",
                _ => return Err("Unsupported task action".into()),
            };
            let extra = match action {
                Action::Enable => Some("/Enable"),
                Action::Disable => Some("/Disable"),
                _ => None,
            };
            let mut args = vec![flag, "/TN", id];
            if let Some(e) = extra {
                args.push(e);
            }
            run("schtasks.exe", &args, None).await?;
        }
        _ => return Err("Unsupported action for this resource".into()),
    }
    Ok(())
}
pub(crate) async fn execute(request: AdminRequest, dir: &Path) -> Result<AdminResponse> {
    match request {
        AdminRequest::List { kind } => Ok(AdminResponse::Items {
            items: list(kind, dir).await?,
        }),
        AdminRequest::Act {
            kind,
            id,
            action,
            confirmed,
        } => {
            act(kind, &id, action, confirmed, dir).await?;
            Ok(AdminResponse::Completed)
        }
        AdminRequest::Logs { kind, id } => {
            if !valid_id(&id) {
                return Err("Invalid resource identifier".into());
            }
            let text = match kind {
                Kind::Containers => {
                    run("docker", &["logs", "--tail", "200", "--", &id], None).await?
                }
                Kind::Systemd if cfg!(target_os = "linux") => {
                    run("journalctl", &["--no-pager", "-n", "200", "-u", &id], None).await?
                }
                _ => return Err("Logs are unavailable for this resource".into()),
            };
            Ok(AdminResponse::Text { text })
        }
        AdminRequest::RunShortcut { id, confirmed } => {
            if !confirmed || !valid_id(&id) {
                return Err("Confirmation and a valid shortcut are required".into());
            }
            let cfg = config(dir)?;
            let shortcut = cfg
                .shortcuts
                .iter()
                .find(|s| s.name == id)
                .ok_or("Unknown shortcut")?;
            if !shortcut.program.is_absolute() || shortcut.args.len() > 32 {
                return Err("Invalid shortcut configuration".into());
            }
            let program = shortcut.program.to_str().ok_or("Invalid program path")?;
            let args: Vec<&str> = shortcut.args.iter().map(String::as_str).collect();
            Ok(AdminResponse::Text {
                text: run(program, &args, None).await?,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_options_and_shell_metacharacters() {
        for id in ["", "--help", "x;whoami", "a/b", "a\nb"] {
            assert!(!valid_id(id));
        }
        assert!(valid_id("web.service"));
        assert!(valid_task(r"\Folder\My Task"));
        assert!(!valid_task(r"\..\Bad"));
    }
    #[test]
    fn parses_docker_lines_and_empty_output() {
        let rows =
            json_rows("{\"ID\":\"a\",\"Names\":\"web\",\"Status\":\"Up\",\"Image\":\"nginx\"}\n")
                .unwrap();
        assert_eq!(
            items(rows, ["ID", "Names", "Status", "Image"])[0].name,
            "web"
        );
        assert!(json_rows("").unwrap().is_empty());
    }
    #[test]
    fn combines_installed_and_loaded_services() {
        let loaded = vec![Item {
            id: "web.service".into(),
            name: "Web".into(),
            state: "active".into(),
            detail: "running".into(),
        }];
        let rows = merge_systemd_units(
            loaded,
            "web.service enabled enabled\nother.service disabled enabled\n",
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].state, "active");
        assert_eq!(rows[0].detail, "running | Startup enabled");
        assert_eq!(rows[1].state, "unloaded");
    }

    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "Read-only native Windows service smoke test"]
    async fn windows_services_are_enumerated() {
        let services = list(Kind::WindowsServices, Path::new("."))
            .await
            .expect("service enumeration");
        assert!(!services.is_empty());
        assert!(
            services
                .iter()
                .all(|s| !s.id.is_empty() && !s.state.is_empty())
        );
    }

    #[tokio::test]
    async fn actions_require_confirmation_before_execution() {
        assert!(
            act(Kind::Containers, "web", Action::Stop, false, Path::new("."))
                .await
                .is_err()
        );
    }
}
