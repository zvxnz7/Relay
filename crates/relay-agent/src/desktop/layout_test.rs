//! Opt-in end-to-end resize test. Only a private, same-user Xvfb may be changed.
use super::*;
use std::{
    ffi::OsStr,
    os::{
        fd::AsRawFd,
        linux::net::SocketAddrExt,
        unix::{
            ffi::OsStrExt,
            net::{SocketAddr as UnixAddress, UnixStream},
        },
    },
    process::Command,
    thread,
};

fn private_xvfb() -> Result<()> {
    if std::env::var("RELAY_TEST_PRIVATE_XVFB").as_deref() != Ok("1") {
        return Err("Run this test through scripts/test-display-recovery-linux.py".into());
    }
    let authority = PathBuf::from(std::env::var_os("XAUTHORITY").ok_or("Missing XAUTHORITY")?);
    let expected = PathBuf::from(
        std::env::var_os("RELAY_TEST_XAUTHORITY").ok_or("Missing private authority path")?,
    );
    if !authority.is_file() || authority.canonicalize()? != expected.canonicalize()? {
        return Err("The display must use the private test authority".into());
    }
    let display = std::env::var("DISPLAY")?;
    let number = display
        .strip_prefix(':')
        .ok_or("The display must use a local X socket")?;
    let number = number.strip_suffix(".0").unwrap_or(number);
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return Err("Invalid private display number".into());
    }
    let verify_peer = |socket: &UnixStream| -> Result<libc::pid_t> {
        let mut credentials: libc::ucred = unsafe { std::mem::zeroed() };
        let mut length = std::mem::size_of_val(&credentials) as libc::socklen_t;
        let result = unsafe {
            libc::getsockopt(
                socket.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&mut credentials as *mut libc::ucred).cast(),
                &mut length,
            )
        };
        if result != 0
            || length as usize != std::mem::size_of_val(&credentials)
            || credentials.uid != unsafe { libc::geteuid() }
            || credentials.pid <= 0
            || std::fs::read_to_string(format!("/proc/{}/comm", credentials.pid))?.trim() != "Xvfb"
        {
            return Err("Refusing to resize a display that is not this user's Xvfb".into());
        }
        let command = std::fs::read(format!("/proc/{}/cmdline", credentials.pid))?;
        let args: Vec<_> = command.split(|&byte| byte == 0).collect();
        let private_authority = args
            .windows(2)
            .any(|pair| pair[0] == b"-auth" && OsStr::from_bytes(pair[1]) == authority.as_os_str());
        let no_tcp = args
            .windows(2)
            .any(|pair| pair[0] == b"-nolisten" && pair[1] == b"tcp");
        let tcp_enabled = args
            .windows(2)
            .any(|pair| pair[0] == b"-listen" && pair[1] == b"tcp");
        if !private_authority || !no_tcp || tcp_enabled {
            return Err(
                "Refusing to resize an Xvfb without the private authority and TCP disabled".into(),
            );
        }
        Ok(credentials.pid)
    };
    let socket_name = format!("/tmp/.X11-unix/X{number}");
    let socket = UnixStream::connect(&socket_name)?;
    let pid = verify_peer(&socket)?;
    // X11 clients may prefer the abstract socket. It must identify the same server.
    let abstract_address = UnixAddress::from_abstract_name(socket_name.as_bytes())?;
    match UnixStream::connect_addr(&abstract_address) {
        Ok(socket) if verify_peer(&socket)? == pid => {}
        Ok(_) => return Err("The private X11 sockets have different servers".into()),
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) => {}
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

fn xrandr(args: &[&str]) -> Result<()> {
    let output = Command::new("xrandr").args(args).output()?;
    if !output.status.success() {
        return Err(format!("xrandr failed: {}", String::from_utf8_lossy(&output.stderr)).into());
    }
    Ok(())
}

struct Sessions {
    host: Desktop,
    controller: Desktop,
}

impl Sessions {
    fn statuses(&mut self) -> Result<(Status, Status)> {
        let host = self.host.status()?;
        let controller = self.controller.status()?;
        for status in [&host, &controller] {
            if status.phase == "error" {
                return Err(format!("Desktop session failed: {}", status.detail).into());
            }
        }
        Ok((host, controller))
    }
}

impl Drop for Sessions {
    fn drop(&mut self) {
        if let Err(error) = self.controller.stop() {
            eprintln!("Could not stop controller: {error}");
        }
        if let Err(error) = self.host.stop() {
            eprintln!("Could not stop host: {error}");
        }
        let deadline = Instant::now() + 5 * SECOND;
        while Instant::now() < deadline {
            if self
                .host
                .status()
                .is_ok_and(|s| s.phase == "idle" || s.phase == "error")
                && self
                    .controller
                    .status()
                    .is_ok_and(|s| s.phase == "idle" || s.phase == "error")
            {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        eprintln!("Desktop session cleanup timed out");
    }
}

fn request(host: bool, address: SocketAddr, peer: String, display: &Display) -> Request {
    Request {
        host,
        keep_available: host,
        address,
        peer,
        display: display.id.0.clone(),
        control: false,
        clipboard: false,
        clipboard_files: false,
        files: false,
        audio: false,
        microphone: false,
        audio_options: Default::default(),
        gamepad: false,
        windowed: false,
        video_profile: Default::default(),
        keyboard_mapping: Default::default(),
        internet: None,
    }
}

fn wait_for(label: &str, mut condition: impl FnMut() -> Result<bool>) -> Result<()> {
    let deadline = Instant::now() + 40 * SECOND;
    while Instant::now() < deadline {
        if condition()? {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(20));
    }
    Err(format!("Timed out waiting for {label}").into())
}

fn resize_and_recover(sessions: &mut Sessions, mode: &str, width: u32, height: u32) -> Result<()> {
    let (host_before, controller_before) = sessions.statuses()?;
    xrandr(&["--output", "screen", "--mode", mode])?;
    let displays = relay_media::enumerate_displays()?;
    assert_eq!(displays.len(), 1);
    assert_eq!(
        (displays[0].size.width, displays[0].size.height),
        (width, height)
    );
    let mut host_reconnecting = false;
    let mut controller_reconnecting = false;
    wait_for("both sessions to reconnect and resume video", || {
        let (host, controller) = sessions.statuses()?;
        host_reconnecting |= host.phase == "connecting";
        controller_reconnecting |= controller.phase == "connecting";
        Ok(host_reconnecting
            && controller_reconnecting
            && host.phase == "connected"
            && controller.phase == "connected"
            && host.frames > host_before.frames + 1
            && controller.frames > controller_before.frames + 1)
    })?;
    println!("Resumed authenticated video at {width}x{height}");
    Ok(())
}

#[test]
#[ignore = "requires a private Xvfb server, xrandr and FFmpeg"]
fn isolated_layout_recovery() -> Result<()> {
    private_xvfb()?;
    let displays = relay_media::enumerate_displays()?;
    if displays.len() != 1 || displays[0].name != "screen" {
        return Err("Expected the single private Xvfb screen".into());
    }
    let display = &displays[0];
    assert_eq!((display.size.width, display.size.height), (1280, 720));
    xrandr(&[
        "--newmode",
        "relay-test-960x540",
        "40.0",
        "960",
        "1008",
        "1040",
        "1080",
        "540",
        "543",
        "548",
        "560",
    ])?;
    xrandr(&["--addmode", "screen", "relay-test-960x540"])?;
    let socket = std::net::UdpSocket::bind("127.0.0.1:0")?;
    let address = socket.local_addr()?;
    drop(socket);
    let mut sessions = Sessions {
        host: Desktop::new()?,
        controller: Desktop::new()?,
    };
    let (host, controller) = sessions.statuses()?;
    sessions
        .host
        .start(request(true, address, controller.fingerprint, display))?;
    sessions
        .controller
        .start(request(false, address, host.fingerprint, display))?;
    wait_for("initial authenticated video", || {
        let (host, controller) = sessions.statuses()?;
        Ok(host.phase == "connected"
            && controller.phase == "connected"
            && host.frames > 1
            && controller.frames > 1)
    })?;
    resize_and_recover(&mut sessions, "relay-test-960x540", 960, 540)?;
    resize_and_recover(&mut sessions, "1280x720", 1280, 720)?;
    Ok(())
}
