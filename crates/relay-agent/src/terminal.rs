//! Native, bounded pseudo-terminal sessions for authorized management access.
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use relay_protocol::management::TerminalShell;
use std::{
    io::{Read, Write},
    sync::{Mutex, mpsc as blocking},
};
use tokio::sync::mpsc;

pub(crate) const INPUT_LIMIT: usize = 4096;
const OUTPUT_LIMIT: usize = 4096;
pub(crate) type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub(crate) fn size(rows: u16, cols: u16) -> Result<PtySize> {
    if !(1..=300).contains(&rows) || !(1..=500).contains(&cols) {
        return Err("Terminal dimensions must be 1–300 rows and 1–500 columns".into());
    }
    Ok(PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    })
}

fn command(shell: TerminalShell) -> Result<CommandBuilder> {
    #[cfg(windows)]
    let program = match shell {
        TerminalShell::Default | TerminalShell::PowerShell => "powershell.exe",
        TerminalShell::CommandPrompt => "cmd.exe",
        TerminalShell::Bash => return Err("Bash is unavailable on this host".into()),
    };
    #[cfg(target_os = "linux")]
    let program = match shell {
        TerminalShell::Default if !std::path::Path::new("/bin/bash").is_file() => "/bin/sh",
        TerminalShell::Default | TerminalShell::Bash => "/bin/bash",
        TerminalShell::PowerShell | TerminalShell::CommandPrompt => {
            return Err("This shell is unavailable on this host".into());
        }
    };
    #[cfg(not(any(windows, target_os = "linux")))]
    let program = return Err("Interactive terminals are unavailable on this platform".into());
    let mut command = CommandBuilder::new(program);
    #[cfg(windows)]
    if matches!(shell, TerminalShell::Default | TerminalShell::PowerShell) {
        command.args(["-NoLogo", "-NoProfile"]);
    }
    command.env("TERM", "xterm-256color");
    Ok(command)
}

pub(crate) enum Output {
    Data(Vec<u8>),
    Closed,
    Error(String),
}

/// Owns the child and closes it when the session or its authorization ends.
pub(crate) struct Terminal {
    master: Mutex<Box<dyn MasterPty + Send>>,
    child: Box<dyn Child + Send + Sync>,
    input: blocking::SyncSender<Vec<u8>>,
    #[cfg(windows)]
    job: Option<std::os::windows::io::OwnedHandle>,
}

#[cfg(windows)]
fn create_job() -> Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::JobObjects::*;
    let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if raw.is_null() {
        return Err(std::io::Error::last_os_error().into());
    }
    let job = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    if unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            &limits as *const _ as _,
            std::mem::size_of_val(&limits) as u32,
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(job)
}

impl Terminal {
    pub(crate) fn open(
        shell: TerminalShell,
        rows: u16,
        cols: u16,
    ) -> Result<(Self, mpsc::Receiver<Output>)> {
        Self::open_command(command(shell)?, rows, cols)
    }

    pub(crate) fn open_container(
        container: &str,
        rows: u16,
        cols: u16,
    ) -> Result<(Self, mpsc::Receiver<Output>)> {
        if !crate::management::administration::container_id(container) {
            return Err("Invalid container ID".into());
        }
        let mut command = CommandBuilder::new("docker");
        command.args(["exec", "-it", container, "/bin/sh"]);
        command.env("TERM", "xterm-256color");
        Self::open_command(command, rows, cols)
    }

    fn open_command(
        command: CommandBuilder,
        rows: u16,
        cols: u16,
    ) -> Result<(Self, mpsc::Receiver<Output>)> {
        let pair = native_pty_system().openpty(size(rows, cols)?)?;
        let reader = pair.master.try_clone_reader()?;
        let writer = pair.master.take_writer()?;
        #[cfg(windows)]
        let job = create_job()?;
        #[allow(unused_mut)]
        let mut child = pair.slave.spawn_command(command)?;
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
            let assigned = match child.as_raw_handle() {
                Some(handle)
                    if unsafe { AssignProcessToJobObject(job.as_raw_handle(), handle) } != 0 =>
                {
                    Ok(())
                }
                Some(_) => Err(std::io::Error::last_os_error()),
                None => Err(std::io::Error::other("Missing terminal process handle")),
            };
            if let Err(error) = assigned {
                if let Err(kill_error) = child.kill() {
                    tracing::warn!(%kill_error, "Could not terminate unassigned terminal");
                }
                if let Err(wait_error) = child.wait() {
                    tracing::warn!(%wait_error, "Could not reap unassigned terminal");
                }
                return Err(error.into());
            }
        }
        drop(pair.slave);
        let (input, inputs) = blocking::sync_channel::<Vec<u8>>(32);
        let terminal = Self {
            master: Mutex::new(pair.master),
            child,
            input,
            #[cfg(windows)]
            job: Some(job),
        };
        let (output, outputs) = mpsc::channel(16);
        let writer_output = output.clone();
        std::thread::Builder::new()
            .name("relay-pty-input".into())
            .spawn(move || {
                let mut writer = writer;
                while let Ok(data) = inputs.recv() {
                    if let Err(error) = writer.write_all(&data).and_then(|()| writer.flush()) {
                        let _ = writer_output.blocking_send(Output::Error(error.to_string()));
                        break;
                    }
                }
            })?;
        std::thread::Builder::new()
            .name("relay-pty-output".into())
            .spawn(move || {
                let mut reader = reader;
                let mut buffer = [0u8; OUTPUT_LIMIT];
                loop {
                    let message = match reader.read(&mut buffer) {
                        Ok(0) => Output::Closed,
                        Ok(n) => Output::Data(buffer[..n].to_vec()),
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(error) => Output::Error(error.to_string()),
                    };
                    let finished = !matches!(message, Output::Data(_));
                    if output.blocking_send(message).is_err() || finished {
                        break;
                    }
                }
            })?;
        Ok((terminal, outputs))
    }

    pub(crate) fn input(&self, data: String) -> Result<()> {
        if data.is_empty() || data.len() > INPUT_LIMIT {
            return Err("Invalid terminal input".into());
        }
        self.input.try_send(data.into_bytes())?;
        Ok(())
    }

    pub(crate) fn resize(&self, rows: u16, cols: u16) -> Result<()> {
        self.master
            .lock()
            .map_err(|_| "Terminal lock failed")?
            .resize(size(rows, cols)?)?;
        Ok(())
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        #[cfg(windows)]
        drop(self.job.take());
        match self.child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(%error, "Could not check terminal child");
                return;
            }
        }
        #[cfg(target_os = "linux")]
        if let Some(pid) = self
            .child
            .process_id()
            .and_then(|id| i32::try_from(id).ok())
        {
            // The PTY child starts a new session and is its process-group leader.
            if unsafe { libc::kill(-pid, libc::SIGHUP) } != 0 {
                let error = std::io::Error::last_os_error();
                if error.raw_os_error() != Some(libc::ESRCH) {
                    tracing::warn!(%error, "Could not hang up terminal process group");
                }
            }
        }
        if let Err(error) = self.child.kill() {
            tracing::warn!(%error, "Could not terminate terminal child");
        }
        if let Err(error) = self.child.wait() {
            tracing::warn!(%error, "Could not reap terminal child");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_dimensions() {
        assert!(size(24, 80).is_ok());
        assert!(size(0, 80).is_err());
        assert!(size(301, 80).is_err());
        assert!(size(24, 501).is_err());
    }

    #[tokio::test]
    async fn native_terminal_accepts_input_and_resize() -> Result<()> {
        let (terminal, mut output) =
            tokio::task::spawn_blocking(|| Terminal::open(TerminalShell::Default, 24, 80))
                .await??;
        terminal.resize(32, 100)?;
        assert!(terminal.resize(0, 80).is_err());
        #[cfg(target_os = "linux")]
        terminal.input("echo relay-pty-$((2+2))\r".into())?;
        let received = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            let mut bytes = Vec::new();
            #[cfg(windows)]
            let mut replied = false;
            while let Some(message) = output.recv().await {
                match message {
                    Output::Data(data) => {
                        bytes.extend(data);
                        #[cfg(windows)]
                        if !replied && bytes.windows(4).any(|s| s == b"\x1b[6n") {
                            terminal.input("\x1b[1;1R".into()).unwrap();
                            terminal
                                .input("Write-Output (\"relay-pty-\" + (2+2))\r".into())
                                .unwrap();
                            replied = true;
                        }
                        if String::from_utf8_lossy(&bytes).contains("relay-pty-4") {
                            return true;
                        }
                        if bytes.len() > 64 * 1024 {
                            return false;
                        }
                    }
                    _ => return false,
                }
            }
            false
        })
        .await?;
        assert!(received);
        Ok(())
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn command_prompt_runs_in_conpty() -> Result<()> {
        let (terminal, mut output) =
            tokio::task::spawn_blocking(|| Terminal::open(TerminalShell::CommandPrompt, 24, 80))
                .await??;
        let received = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            let mut bytes = Vec::new();
            let mut replied = false;
            while let Some(message) = output.recv().await {
                match message {
                    Output::Data(data) => {
                        bytes.extend(data);
                        if !replied && bytes.windows(4).any(|s| s == b"\x1b[6n") {
                            terminal.input("\x1b[1;1R".into())?;
                            terminal.input("set /a n=2+2\recho relay-cmd-%n%\r".into())?;
                            replied = true;
                        }
                        if String::from_utf8_lossy(&bytes).contains("relay-cmd-4") {
                            return Ok::<bool, Box<dyn std::error::Error + Send + Sync>>(true);
                        }
                        if bytes.len() > 64 * 1024 {
                            break;
                        }
                    }
                    _ => break,
                }
            }
            Ok(false)
        })
        .await??;
        assert!(received);
        Ok(())
    }
}
