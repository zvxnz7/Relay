//! Linux-only foreground display. xvfb-run manages the private Xauthority
//! cookie, display selection and cleanup when the child agent exits.
use std::{
    io,
    net::SocketAddr,
    os::unix::process::CommandExt,
    path::Path,
    process::{Child, Command, Stdio},
};

#[derive(clap::Args)]
pub struct Options {
    /// Use a one-use fingerprint session instead of a saved pairing.
    #[arg(long)]
    pub one_use: bool,
    /// Full fingerprint of a previously paired controller.
    #[arg(long)]
    pub peer: Option<String>,
    /// Allow remote keyboard and mouse access to this account's shell.
    #[arg(long)]
    control: bool,
    /// Synchronize text and images with the virtual display.
    #[arg(long)]
    clipboard: bool,
    /// Allow incoming files in ~/Relay Inbox.
    #[arg(long)]
    files: bool,
    /// Share system output audio when a PulseAudio server is available.
    #[arg(long)]
    audio: bool,
}

pub fn launch(
    bind: Option<SocketAddr>,
    data_dir: Option<&Path>,
    name: Option<&str>,
    relay_url: Option<&str>,
    options: &Options,
) -> io::Result<()> {
    for name in ["Xvfb", "xauth", "xterm", "xvfb-run"] {
        if !std::env::var_os("PATH")
            .is_some_and(|p| std::env::split_paths(&p).any(|dir| dir.join(name).is_file()))
        {
            return Err(io::Error::other(format!(
                "{name} missing. Install xvfb, xauth, xterm and ffmpeg."
            )));
        }
    }
    let ffmpeg = std::env::var_os("RELAY_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
    if !Command::new(ffmpeg)
        .arg("-version")
        .stdout(Stdio::null())
        .status()?
        .success()
    {
        return Err(io::Error::other("FFmpeg is unavailable"));
    }
    let mut cmd = Command::new("xvfb-run");
    cmd.args([
        "-n",
        "190",
        "-a",
        "-s",
        "-screen 0 1280x720x24 -nolisten tcp -noreset -fp built-ins",
    ])
    .arg(std::env::current_exe()?)
    .env("RELAY_PRIVATE_TERMINAL", "1")
    .env("XDG_SESSION_TYPE", "x11");
    for key in [
        "DISPLAY",
        "XAUTHORITY",
        "WAYLAND_DISPLAY",
        "WAYLAND_SOCKET",
        "DBUS_SESSION_BUS_ADDRESS",
        "SSH_AUTH_SOCK",
    ] {
        cmd.env_remove(key);
    }
    if let Some(address) = bind {
        cmd.arg("--bind").arg(address.to_string());
    }
    if let Some(dir) = data_dir {
        cmd.arg("--data-dir").arg(dir);
    }
    if let Some(name) = name {
        cmd.arg("--name").arg(name);
    }
    if let Some(url) = relay_url {
        cmd.arg("--relay-url").arg(url);
    }
    cmd.args(["share", "--monitor", "1"]);
    if options.one_use {
        cmd.arg("--one-use");
    }
    if let Some(peer) = &options.peer {
        cmd.arg("--peer").arg(peer);
    }
    for (enabled, flag) in [
        (options.control, "--control"),
        (options.clipboard, "--clipboard"),
        (options.files, "--files"),
        (options.audio, "--audio"),
    ] {
        if enabled {
            cmd.arg(flag);
        }
    }
    eprintln!(
        "Private X11 terminal · 1280 × 720. Control gives shell access as the current user. Closing this session terminates the virtual display."
    );
    Err(cmd.exec())
}

pub struct Terminal(Child);
impl Terminal {
    pub fn start_if_requested() -> io::Result<Option<Self>> {
        if std::env::var_os("RELAY_PRIVATE_TERMINAL").is_none() {
            return Ok(None);
        }
        let child = Command::new("xterm")
            .args([
                "-title",
                "Relay · Linux terminal",
                "-geometry",
                "154x48+12+12",
                "-bg",
                "#111827",
                "-fg",
                "#e5e7eb",
                "-fn",
                "fixed",
                "-sb",
            ])
            .env_remove("RELAY_PRIVATE_TERMINAL")
            .env_remove("RELAY_RELAY_TOKEN")
            .stdin(Stdio::null())
            .spawn()?;
        let mut terminal = Self(child);
        std::thread::sleep(std::time::Duration::from_millis(300));
        if terminal.exited()? {
            return Err(io::Error::other("xterm exited during startup"));
        }
        Ok(Some(terminal))
    }
    pub fn exited(&mut self) -> io::Result<bool> {
        Ok(self.0.try_wait()?.is_some())
    }
}
impl Drop for Terminal {
    fn drop(&mut self) {
        if let Err(e) = self.0.kill() {
            eprintln!("Terminal cleanup: {e}")
        }
        if let Err(e) = self.0.wait() {
            eprintln!("Terminal wait: {e}")
        }
    }
}
