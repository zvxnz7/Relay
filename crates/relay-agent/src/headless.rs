//! Linux-only foreground display. xvfb-run manages the private Xauthority
//! cookie, display selection and cleanup when the child agent exits.
use std::{
    ffi::OsString,
    fmt, io,
    net::SocketAddr,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    str::FromStr,
};

/// Even dimensions keep the private display compatible with video encoders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dimensions {
    width: u32,
    height: u32,
}

impl FromStr for Dimensions {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let (width, height) = value.split_once('x').ok_or("Use WIDTHxHEIGHT")?;
        let width: u32 = width.parse().map_err(|_| "Invalid width")?;
        let height: u32 = height.parse().map_err(|_| "Invalid height")?;
        if !(640..=4096).contains(&width)
            || !(480..=4096).contains(&height)
            || !width.is_multiple_of(2)
            || !height.is_multiple_of(2)
            || u64::from(width) * u64::from(height) > 4096 * 2160
        {
            return Err("Use even dimensions from 640x480 up to 4096x2160 pixels");
        }
        Ok(Self { width, height })
    }
}

impl fmt::Display for Dimensions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

#[derive(clap::Args)]
pub struct Options {
    /// Private display size in pixels.
    #[arg(long, default_value = "1280x720")]
    size: Dimensions,
    /// Absolute path to a graphical application. Defaults to xterm.
    #[arg(long)]
    application: Option<PathBuf>,
    /// Argument for the application. Repeat as needed, using --app-arg=VALUE.
    #[arg(long, requires = "application", allow_hyphen_values = true)]
    app_arg: Vec<OsString>,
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
    if let Some(application) = &options.application {
        validate_application(application)?;
    }
    let mut required = vec!["Xvfb", "xauth", "xvfb-run"];
    if options.application.is_none() {
        required.push("xterm");
    }
    for name in required {
        if !std::env::var_os("PATH")
            .is_some_and(|p| std::env::split_paths(&p).any(|dir| dir.join(name).is_file()))
        {
            return Err(io::Error::other(format!(
                "{name} missing. Install xvfb, xauth, ffmpeg and the selected application."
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
    let screen = format!(
        "-screen 0 {}x24 -nolisten tcp -noreset -fp built-ins",
        options.size
    );
    cmd.args(["-n", "190", "-a", "-s", &screen])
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
    if let Some(application) = &options.application {
        cmd.arg("--private-application").arg(application);
        for arg in &options.app_arg {
            let mut value = OsString::from("--private-app-arg=");
            value.push(arg);
            cmd.arg(value);
        }
    }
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
        "Private X11 display · {}. Control runs as the current user. Closing the application ends sharing.",
        options.size
    );
    Err(cmd.exec())
}

fn validate_application(path: &Path) -> io::Result<()> {
    if !path.is_absolute() || !path.is_file() {
        return Err(io::Error::other(
            "Application must be an absolute path to a file",
        ));
    }
    Ok(())
}

pub struct PrivateApplication(Child);
impl PrivateApplication {
    pub fn start_if_requested(
        application: Option<&Path>,
        args: &[OsString],
    ) -> io::Result<Option<Self>> {
        if std::env::var_os("RELAY_PRIVATE_TERMINAL").is_none() {
            if application.is_some() || !args.is_empty() {
                return Err(io::Error::other(
                    "Private applications require headless mode",
                ));
            }
            return Ok(None);
        }
        let mut command = if let Some(application) = application {
            validate_application(application)?;
            let mut command = Command::new(application);
            command.args(args);
            command
        } else {
            let mut command = Command::new("xterm");
            command.args([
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
            ]);
            command
        };
        let child = command
            .env_remove("RELAY_PRIVATE_TERMINAL")
            .env_remove("RELAY_RELAY_TOKEN")
            .stdin(Stdio::null())
            .spawn()?;
        let mut terminal = Self(child);
        std::thread::sleep(std::time::Duration::from_millis(300));
        if terminal.exited()? {
            return Err(io::Error::other(
                "Private application exited during startup",
            ));
        }
        Ok(Some(terminal))
    }
    pub fn exited(&mut self) -> io::Result<bool> {
        Ok(self.0.try_wait()?.is_some())
    }
}
impl Drop for PrivateApplication {
    fn drop(&mut self) {
        if let Err(e) = self.0.kill() {
            eprintln!("Private application cleanup: {e}")
        }
        if let Err(e) = self.0.wait() {
            eprintln!("Private application wait: {e}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_display_dimensions() {
        assert_eq!(
            "1920x1080".parse::<Dimensions>().unwrap().to_string(),
            "1920x1080"
        );
        assert!("3840x2160".parse::<Dimensions>().is_ok());
        assert!("1080x1920".parse::<Dimensions>().is_ok());
        for invalid in [
            "0x0",
            "1281x720",
            "4096x4096",
            "1920x1080 -nolisten tcp",
            "1280X720",
        ] {
            assert!(invalid.parse::<Dimensions>().is_err(), "{invalid}");
        }
    }

    #[test]
    fn application_must_be_an_absolute_file() {
        assert!(validate_application(Path::new("xterm")).is_err());
        assert!(validate_application(Path::new("/")).is_err());
        assert!(validate_application(&std::env::current_exe().unwrap()).is_ok());
    }
}
