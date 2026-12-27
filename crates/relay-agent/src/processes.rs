//! Process inspection and identity-bound termination using native OS handles.
use relay_protocol::management::ProcessInfo;
use std::time::Duration;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const LIMIT: usize = 1024;

pub(crate) fn list() -> (Vec<ProcessInfo>, bool) {
    let mut system = System::new();
    let refresh = ProcessRefreshKind::nothing().with_cpu().with_memory();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh);
    std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL.max(Duration::from_millis(250)));
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh);
    let mut processes = system.processes().iter().collect::<Vec<_>>();
    processes.sort_unstable_by_key(|(pid, _)| pid.as_u32());
    let truncated = processes.len() > LIMIT;
    let processes = processes
        .into_iter()
        .take(LIMIT)
        .map(|(pid, process)| {
            let pid = pid.as_u32();
            ProcessInfo {
                pid,
                name: process
                    .name()
                    .to_string_lossy()
                    .chars()
                    .scan(0usize, |bytes, c| {
                        *bytes += c.len_utf8();
                        (*bytes <= 96).then_some(c)
                    })
                    .collect(),
                cpu_percent: if process.cpu_usage().is_finite() {
                    process.cpu_usage().max(0.0)
                } else {
                    0.0
                },
                memory: process.memory(),
                started: token(pid).ok(),
            }
        })
        .collect();
    (processes, truncated)
}

fn validate(pid: u32, started: &str) -> Result<()> {
    if pid <= 1
        || pid == std::process::id()
        || started.len() != 16
        || !started.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("Invalid or protected process identity".into());
    }
    Ok(())
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::Threading::{
            GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
            TerminateProcess,
        },
    };

    fn open(pid: u32, access: u32) -> Result<OwnedHandle> {
        let handle = unsafe { OpenProcess(access, 0, pid) };
        if handle.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
    }

    fn creation(handle: &OwnedHandle) -> Result<String> {
        let mut created: FILETIME = unsafe { std::mem::zeroed() };
        let mut exited = created;
        let mut kernel = created;
        let mut user = created;
        if unsafe {
            GetProcessTimes(
                handle.as_raw_handle(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        } == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(format!(
            "{:016x}",
            ((created.dwHighDateTime as u64) << 32) | created.dwLowDateTime as u64
        ))
    }

    pub(super) fn token(pid: u32) -> Result<String> {
        creation(&open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?)
    }

    pub(super) fn terminate(pid: u32, started: &str) -> Result<()> {
        let handle = open(pid, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE)?;
        if creation(&handle)? != started.to_ascii_lowercase() {
            return Err("Process has changed since it was listed".into());
        }
        if unsafe { TerminateProcess(handle.as_raw_handle(), 1) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    pub(super) fn token(pid: u32) -> Result<String> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat"))?;
        // The process name may contain spaces and closing parentheses.
        let fields = stat.rsplit_once(')').ok_or("Invalid process stat")?.1;
        let ticks: u64 = fields
            .split_whitespace()
            .nth(19)
            .ok_or("Missing process start time")?
            .parse()?;
        Ok(format!("{ticks:016x}"))
    }

    pub(super) fn terminate(pid: u32, started: &str) -> Result<()> {
        // A pidfd refers to the same process even if its numeric PID is reused.
        let raw = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
        if raw < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let fd = unsafe { OwnedFd::from_raw_fd(raw as i32) };
        if token(pid)? != started.to_ascii_lowercase() {
            return Err("Process has changed since it was listed".into());
        }
        let mut poll = libc::pollfd {
            fd: fd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let ready = unsafe { libc::poll(&mut poll, 1, 0) };
        if ready < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        if ready != 0 {
            return Err("Process has already exited".into());
        }
        if unsafe {
            libc::syscall(
                libc::SYS_pidfd_send_signal,
                fd.as_raw_fd(),
                libc::SIGTERM,
                0usize,
                0,
            )
        } < 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod platform {
    use super::*;
    pub(super) fn token(_: u32) -> Result<String> {
        Err("Unsupported platform".into())
    }
    pub(super) fn terminate(_: u32, _: &str) -> Result<()> {
        Err("Unsupported platform".into())
    }
}

fn token(pid: u32) -> Result<String> {
    platform::token(pid)
}

pub(crate) fn terminate(pid: u32, started: &str) -> Result<()> {
    validate(pid, started)?;
    platform::terminate(pid, started)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_protected_and_invalid_identities() {
        assert!(terminate(0, "0000000000000000").is_err());
        assert!(terminate(std::process::id(), "0000000000000000").is_err());
        assert!(terminate(42, "not-a-token").is_err());
    }

    #[test]
    fn only_terminates_the_selected_child() -> Result<()> {
        #[cfg(windows)]
        let mut child = {
            use std::os::windows::process::CommandExt;
            std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 30"])
                .creation_flags(0x08000000)
                .spawn()?
        };
        #[cfg(target_os = "linux")]
        let mut child = std::process::Command::new("/bin/sleep").arg("30").spawn()?;
        let pid = child.id();
        let started = token(pid)?;
        let wrong = if started == "0000000000000000" {
            "0000000000000001"
        } else {
            "0000000000000000"
        };
        assert!(terminate(pid, wrong).is_err());
        assert!(child.try_wait()?.is_none());
        terminate(pid, &started)?;
        assert!(!child.wait()?.success());
        Ok(())
    }
}
