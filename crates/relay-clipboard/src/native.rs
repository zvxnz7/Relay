//! Native clipboard access. Construction requires explicit activation.
use crate::{Activation, Error, Format, Representation, Result, Snapshot, SyncEngine, Update};
use clipboard_rs::{
    Clipboard, ClipboardContent, ClipboardContext, ClipboardHandler, ClipboardWatcher,
    ClipboardWatcherContext, ContentFormat, RustImageData, WatcherShutdown, common::RustImage,
};
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, SyncSender},
    thread::{self, JoinHandle},
};

#[derive(Clone, Copy)]
pub struct NativeActivation(());
impl NativeActivation {
    /// Call only after the user explicitly enables native clipboard access.
    pub fn confirmed() -> Self {
        Self(())
    }
}
#[derive(Clone, Copy)]
pub struct Capabilities {
    pub text: bool,
    pub html: bool,
    pub rtf: bool,
    pub image: bool,
    pub files: bool,
}
pub struct NativeClipboard {
    context: ClipboardContext,
}
pub struct NativeRead {
    pub snapshot: Snapshot,
    /// Local-only paths. Resolve against an authorized share before creating a transfer offer.
    pub local_files: Vec<PathBuf>,
}
impl NativeClipboard {
    pub fn open(_: NativeActivation) -> Result<Self> {
        Ok(Self {
            context: ClipboardContext::new().map_err(|_| Error::Native)?,
        })
    }
    pub fn capabilities(&self) -> Capabilities {
        Capabilities {
            text: true,
            html: true,
            rtf: true,
            image: true,
            files: true,
        }
    }
    /// Formats currently offered by the clipboard owner on this desktop.
    pub fn available(&self) -> Result<Vec<Format>> {
        self.context
            .available_formats()
            .map_err(|_| Error::Native)?;
        Ok([
            Format::Text,
            Format::Html,
            Format::Rtf,
            Format::Image,
            Format::Files,
        ]
        .into_iter()
        .filter(|f| self.context.has(native_format(*f)))
        .collect())
    }
    pub fn read(&self, formats: &[Format], max_bytes: usize) -> Result<NativeRead> {
        self.read_excluding(formats, max_bytes, &[])
    }
    pub fn read_excluding(
        &self,
        formats: &[Format],
        max_bytes: usize,
        excluded: &[String],
    ) -> Result<NativeRead> {
        let offered = self
            .context
            .available_formats()
            .map_err(|_| Error::Native)?;
        // Password managers use these markers to request exclusion from clipboard history.
        if offered.iter().any(|f| {
            let f = f.to_ascii_lowercase();
            f.contains("excludeclipboardcontentfrommonitorprocessing")
                || f.contains("passwordmanagerhint")
                || f.contains("canincludeinclipboardhistory")
                || f.contains("canincludeinclipboardcloudclipboard")
                || excluded.iter().any(|name| f == name.to_ascii_lowercase())
        }) {
            return Err(Error::Disabled);
        }
        let mut requested = Vec::new();
        for f in formats {
            let native = native_format(*f);
            if self.context.has(native.clone()) {
                requested.push(native);
            }
        }
        let contents = self.context.get(&requested).map_err(|_| Error::Native)?;
        let mut snapshot = Snapshot::default();
        let mut local_files = Vec::new();
        for item in contents {
            let rep = match item {
                ClipboardContent::Text(s) => Representation::Text(s),
                ClipboardContent::Html(s) => Representation::Html(native_html(s)),
                ClipboardContent::Rtf(s) => Representation::Rtf(s),
                ClipboardContent::Image(image) => {
                    let (width, height) = image.get_size();
                    let size = u64::from(width)
                        .checked_mul(u64::from(height))
                        .and_then(|v| v.checked_mul(4))
                        .ok_or(Error::Invalid)?;
                    if size > max_bytes.min(crate::HARD_LIMIT) as u64 {
                        return Err(Error::Invalid);
                    }
                    let rgba = image.to_rgba8().map_err(|_| Error::Native)?.into_raw();
                    Representation::Image {
                        width,
                        height,
                        rgba,
                    }
                }
                ClipboardContent::Files(files) => {
                    if files.len() > relay_files::transfer::MAX_ENTRIES {
                        return Err(Error::Invalid);
                    }
                    let mut total = 0usize;
                    for file in files {
                        total = total.checked_add(file.len()).ok_or(Error::Invalid)?;
                        if total > max_bytes.min(crate::HARD_LIMIT) {
                            return Err(Error::Invalid);
                        }
                        local_files.push(local_file_reference(&file)?);
                    }
                    continue;
                }
                ClipboardContent::Other(..) => continue,
            };
            snapshot.representations.push(rep);
        }
        if !snapshot.representations.is_empty() {
            snapshot.hash(max_bytes)?;
        }
        Ok(NativeRead {
            snapshot,
            local_files,
        })
    }
    /// Remote file manifests cannot be written as local file paths. Publish only verified downloads.
    pub fn write(&self, snapshot: &Snapshot, max_bytes: usize) -> Result<()> {
        snapshot.hash(max_bytes)?;
        let mut contents = Vec::new();
        let mut representations: Vec<_> = snapshot.representations.iter().collect();
        // The Windows adapter clears the clipboard when setting an image.
        representations.sort_by_key(|r| !matches!(r, Representation::Image { .. }));
        for rep in representations {
            contents.push(match rep {
                Representation::Text(s) => ClipboardContent::Text(s.clone()),
                Representation::Html(s) => ClipboardContent::Html(s.clone()),
                Representation::Rtf(s) => ClipboardContent::Rtf(s.clone()),
                Representation::Image {
                    width,
                    height,
                    rgba,
                } => {
                    let image = image::RgbaImage::from_raw(*width, *height, rgba.clone())
                        .ok_or(Error::Invalid)?;
                    ClipboardContent::Image(RustImageData::from_dynamic_image(
                        image::DynamicImage::ImageRgba8(image),
                    ))
                }
                Representation::Files(_) => return Err(Error::FilePreparation),
            });
        }
        self.context.set(contents).map_err(|_| Error::Native)
    }
    /// Paths must refer to locally verified, explicitly pasted files.
    pub fn publish_downloaded_files(&self, paths: &[PathBuf]) -> Result<()> {
        if paths.is_empty() || paths.len() > relay_files::transfer::MAX_ENTRIES {
            return Err(Error::Invalid);
        }
        if paths.iter().any(|path| !path.is_absolute()) {
            return Err(Error::Invalid);
        }
        let files = paths
            .iter()
            .map(|p| {
                let path = p.to_str().ok_or(Error::Invalid)?;
                #[cfg(target_os = "linux")]
                {
                    if !p.is_absolute() {
                        return Err(Error::Invalid);
                    }
                    Ok(format!(
                        "file://{}",
                        percent_encoding::utf8_percent_encode(path, FILE_URI_ESCAPE)
                    ))
                }
                #[cfg(windows)]
                {
                    Ok(path.to_owned())
                }
            })
            .collect::<Result<Vec<_>>>()?;
        self.context.set_files(files).map_err(|_| Error::Native)
    }
}

fn native_html(html: String) -> String {
    #[cfg(windows)]
    {
        // clipboard-rs wraps fragments when writing CF_HTML and returns the
        // entire wrapper when reading. Remove only its exact generated shell.
        if let Some(fragment) = html
            .strip_prefix("<html>\r\n<body>\r\n<!--StartFragment-->")
            .and_then(|s| s.strip_suffix("<!--EndFragment-->\r\n</body>\r\n</html>"))
        {
            return fragment.to_owned();
        }
    }
    html
}
fn native_format(format: Format) -> ContentFormat {
    match format {
        Format::Text => ContentFormat::Text,
        Format::Html => ContentFormat::Html,
        Format::Rtf => ContentFormat::Rtf,
        Format::Image => ContentFormat::Image,
        Format::Files => ContentFormat::Files,
    }
}
#[cfg(target_os = "linux")]
const FILE_URI_ESCAPE: &percent_encoding::AsciiSet = &percent_encoding::CONTROLS
    .add(b' ')
    .add(b'%')
    .add(b'#')
    .add(b'?')
    .add(b'\\');
fn local_file_reference(value: &str) -> Result<PathBuf> {
    if value.len() > 4096 || value.contains('\0') {
        return Err(Error::Invalid);
    }
    if let Some(uri) = value.strip_prefix("file://") {
        let path = if let Some(path) = uri.strip_prefix("localhost/") {
            format!("/{path}")
        } else if uri.starts_with('/') {
            uri.to_owned()
        } else {
            #[cfg(windows)]
            {
                format!("//{uri}")
            }
            #[cfg(not(windows))]
            {
                return Err(Error::Invalid);
            }
        };
        let bytes = path.as_bytes();
        for (i, byte) in bytes.iter().enumerate() {
            if *byte == b'%'
                && (i + 2 >= bytes.len()
                    || !bytes[i + 1].is_ascii_hexdigit()
                    || !bytes[i + 2].is_ascii_hexdigit())
            {
                return Err(Error::Invalid);
            }
        }
        let decoded = percent_encoding::percent_decode_str(&path)
            .decode_utf8()
            .map_err(|_| Error::Invalid)?;
        if decoded.contains('\0') {
            return Err(Error::Invalid);
        }
        let decoded: &str = &decoded;
        #[cfg(windows)]
        let decoded = if decoded.as_bytes().get(2) == Some(&b':') {
            decoded.trim_start_matches('/')
        } else {
            decoded
        };
        let path = PathBuf::from(decoded);
        if !path.is_absolute() {
            return Err(Error::Invalid);
        }
        return Ok(path);
    }
    let path = PathBuf::from(value);
    if !path.is_absolute() {
        return Err(Error::Invalid);
    }
    Ok(path)
}
struct Signal(SyncSender<()>);
impl ClipboardHandler for Signal {
    fn on_clipboard_change(&mut self) {
        let _ = self.0.try_send(());
    }
}
/// Coalesces notifications into a one-element queue. Drop stops and joins the watcher.
pub struct NativeMonitor {
    pub events: Receiver<()>,
    stop: Option<WatcherShutdown>,
    #[cfg(target_os = "linux")]
    wayland_stop: Option<std::os::unix::net::UnixStream>,
    worker: Option<JoinHandle<()>>,
}
impl NativeMonitor {
    pub fn start(_: NativeActivation) -> Result<Self> {
        let (send, events) = mpsc::sync_channel(1);
        #[cfg(target_os = "linux")]
        if matches!(
            ClipboardContext::new().map_err(|_| Error::Native)?,
            ClipboardContext::Wayland(_)
        ) {
            let (stop, worker) = crate::wayland_monitor::start(send)?;
            return Ok(Self {
                events,
                stop: None,
                wayland_stop: Some(stop),
                worker: Some(worker),
            });
        }
        let (ready, wait) = mpsc::sync_channel(1);
        let worker = thread::spawn(move || {
            let Ok(mut watcher) = ClipboardWatcherContext::<Signal>::new() else {
                let _ = ready.send(Err(Error::Native));
                return;
            };
            let stop = watcher.add_handler(Signal(send)).get_shutdown_channel();
            if ready.send(Ok(stop)).is_ok() {
                watcher.start_watch();
            }
        });
        let stop = match wait.recv() {
            Ok(Ok(stop)) => stop,
            _ => {
                let _ = worker.join();
                return Err(Error::Native);
            }
        };
        Ok(Self {
            events,
            stop: Some(stop),
            #[cfg(target_os = "linux")]
            wayland_stop: None,
            worker: Some(worker),
        })
    }
}
impl Drop for NativeMonitor {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            drop(stop);
        }
        #[cfg(target_os = "linux")]
        if let Some(stop) = self.wayland_stop.take() {
            let _ = stop.shutdown(std::net::Shutdown::Both);
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
/// Drives the OS adapter during an explicitly enabled remote session.
pub struct NativeSession {
    engine: SyncEngine,
    clipboard: NativeClipboard,
    monitor: Option<NativeMonitor>,
    formats: Vec<Format>,
    max_bytes: usize,
    excluded: Vec<String>,
    projection_pending: bool,
}
pub struct LocalChange {
    pub updates: Vec<(String, Update)>,
    /// Local-only references. The host must authorize and prepare any file offer.
    pub local_files: Vec<PathBuf>,
}
impl NativeSession {
    pub fn start(
        mut engine: SyncEngine,
        excluded: Vec<String>,
        activation: NativeActivation,
    ) -> Result<Self> {
        engine.activate(Activation::RemoteSession)?;
        let capabilities = engine.capabilities();
        let formats = capabilities.formats;
        let max_bytes = capabilities.max_bytes as usize;
        let clipboard = NativeClipboard::open(activation)?;
        let monitor = if engine.can_send() {
            Some(NativeMonitor::start(activation)?)
        } else {
            None
        };
        Ok(Self {
            engine,
            clipboard,
            monitor,
            formats,
            max_bytes,
            excluded,
            projection_pending: false,
        })
    }
    pub fn poll(&mut self, timeout: std::time::Duration) -> Result<Option<LocalChange>> {
        let Some(read) = self.poll_native(timeout)? else {
            return Ok(None);
        };
        let updates = if read.snapshot.representations.is_empty() {
            Vec::new()
        } else {
            self.engine.local_change(&read.snapshot)?
        };
        Ok(Some(LocalChange {
            updates,
            local_files: read.local_files,
        }))
    }
    /// Stream updates to a bounded host queue. Local file references remain local.
    pub fn poll_with(
        &mut self,
        timeout: std::time::Duration,
        deliver: impl FnMut(&str, Update) -> Result<()>,
    ) -> Result<Option<Vec<PathBuf>>> {
        let Some(read) = self.poll_native(timeout)? else {
            return Ok(None);
        };
        if !read.snapshot.representations.is_empty() {
            self.engine.local_change_with(&read.snapshot, deliver)?;
        }
        Ok(Some(read.local_files))
    }
    fn poll_native(&mut self, timeout: std::time::Duration) -> Result<Option<NativeRead>> {
        let monitor = self.monitor.as_ref().ok_or(Error::Disabled)?;
        match monitor.events.recv_timeout(timeout) {
            Ok(()) => (),
            Err(mpsc::RecvTimeoutError::Timeout) => return Ok(None),
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(Error::Native),
        }
        let read =
            match self
                .clipboard
                .read_excluding(&self.formats, self.max_bytes, &self.excluded)
            {
                Err(Error::Disabled) => return Ok(None),
                other => other?,
            };
        if self.projection_pending && !read.snapshot.representations.is_empty() {
            self.engine.acknowledge_native_projection(&read.snapshot)?;
            self.projection_pending = false;
            return Ok(None);
        }
        Ok(Some(read))
    }
    /// File offers are returned for explicit paste approval. No remote file is opened here.
    pub fn receive(
        &mut self,
        peer: &str,
        update: &Update,
    ) -> Result<Option<relay_files::transfer::Manifest>> {
        let previous = self.engine.clone();
        let Some(snapshot) = self.engine.receive(peer, update)? else {
            return Ok(None);
        };
        let mut files = None;
        let mut native = Snapshot::default();
        for rep in snapshot.representations {
            match rep {
                Representation::Files(manifest) => files = Some(manifest),
                other => native.representations.push(other),
            }
        }
        if !native.representations.is_empty() {
            if let Err(error) = self.clipboard.write(&native, self.max_bytes) {
                self.engine = previous;
                return Err(error);
            }
            self.projection_pending = true;
            if let Ok(projection) =
                self.clipboard
                    .read_excluding(&self.formats, self.max_bytes, &self.excluded)
                && !projection.snapshot.representations.is_empty()
            {
                self.engine
                    .acknowledge_native_projection(&projection.snapshot)?;
                self.projection_pending = false;
            }
        }
        Ok(files)
    }
    pub fn publish_file_offer(
        &mut self,
        manifest: relay_files::transfer::Manifest,
    ) -> Result<Vec<(String, Update)>> {
        self.engine.local_change(&Snapshot {
            representations: vec![Representation::Files(manifest)],
        })
    }
    pub fn disable(&mut self) {
        self.engine.disable();
        self.monitor.take();
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    /// Run clipboard operations only inside a subprocess with a new, noninteractive
    /// window station. Never switch the user's input desktop or use WinSta0.
    #[cfg(windows)]
    #[test]
    #[ignore = "creates an isolated Windows window station"]
    fn isolated_windows_native_clipboard() {
        const CHILD: &str = "RELAY_PRIVATE_WINSTATION_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "native::tests::isolated_windows_native_clipboard",
                    "--ignored",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            while child.try_wait().unwrap().is_none() {
                if std::time::Instant::now() >= deadline {
                    child.kill().unwrap();
                    let _ = child.wait();
                    panic!("private clipboard subprocess timed out");
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            let result = child.wait_with_output().unwrap();
            assert!(
                result.status.success(),
                "private clipboard subprocess failed: {}{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
            return;
        }

        use std::{os::windows::ffi::OsStrExt, ptr};
        use windows_sys::Win32::{
            Foundation::GENERIC_ALL,
            System::StationsAndDesktops::{
                CreateDesktopW, CreateWindowStationW, GetProcessWindowStation,
                SetProcessWindowStation, SetThreadDesktop,
            },
        };
        let wide = |name: &str| {
            std::ffi::OsStr::new(name)
                .encode_wide()
                .chain(Some(0))
                .collect::<Vec<_>>()
        };
        let station_name = wide(&format!("RelayTest-{}", uuid::Uuid::new_v4()));
        let desktop_name = wide("Default");
        // All handles belong to this short-lived subprocess and are closed at exit.
        // Fail closed before any clipboard access if isolation cannot be established.
        unsafe {
            let station = CreateWindowStationW(station_name.as_ptr(), 0, GENERIC_ALL, ptr::null());
            assert!(!station.is_null(), "{}", std::io::Error::last_os_error());
            assert_ne!(
                SetProcessWindowStation(station),
                0,
                "{}",
                std::io::Error::last_os_error()
            );
            assert_eq!(GetProcessWindowStation(), station);
            let desktop = CreateDesktopW(
                desktop_name.as_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                GENERIC_ALL,
                ptr::null(),
            );
            assert!(!desktop.is_null(), "{}", std::io::Error::last_os_error());
            assert_ne!(
                SetThreadDesktop(desktop),
                0,
                "{}",
                std::io::Error::last_os_error()
            );
        }

        let clipboard = NativeClipboard::open(NativeActivation::confirmed()).unwrap();
        let monitor = NativeMonitor::start(NativeActivation::confirmed()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        let snapshot = Snapshot {
            representations: vec![
                Representation::Text("Zażółć 日本語 🙂".into()),
                Representation::Html("<b>Zażółć 日本語</b>".into()),
                Representation::Rtf(r"{\rtf1\b test}".into()),
            ],
        };
        clipboard.write(&snapshot, 4096).unwrap();
        monitor
            .events
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        let read = clipboard
            .read(&[Format::Text, Format::Html, Format::Rtf], 4096)
            .unwrap();
        for expected in &snapshot.representations {
            let matched =
                read.snapshot
                    .representations
                    .iter()
                    .any(|actual| match (expected, actual) {
                        (Representation::Text(a), Representation::Text(b))
                        | (Representation::Html(a), Representation::Html(b))
                        | (Representation::Rtf(a), Representation::Rtf(b)) => a == b,
                        _ => false,
                    });
            assert!(
                matched,
                "{:?} did not round-trip; available formats {:?}",
                expected.format(),
                read.snapshot
                    .representations
                    .iter()
                    .map(Representation::format)
                    .collect::<Vec<_>>()
            );
        }
        let rgba = [17, 34, 51, 128].repeat(4);
        clipboard
            .write(
                &Snapshot {
                    representations: vec![Representation::Image {
                        width: 2,
                        height: 2,
                        rgba: rgba.clone(),
                    }],
                },
                4096,
            )
            .unwrap();
        let read = clipboard.read(&[Format::Image], 4096).unwrap();
        assert!(read.snapshot.representations.iter().any(|r| matches!(r, Representation::Image { width: 2, height: 2, rgba: data } if data == &rgba)));
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("zażółć #%.txt");
        std::fs::write(&path, b"synthetic clipboard test").unwrap();
        clipboard
            .publish_downloaded_files(std::slice::from_ref(&path))
            .unwrap();
        assert_eq!(
            clipboard.read(&[Format::Files], 4096).unwrap().local_files,
            vec![path]
        );
        drop(monitor);
        assert_native_session_suppresses_remote_echo();
    }

    #[test]
    fn local_file_uri_decoding_is_bounded() {
        let path = local_file_reference(if cfg!(windows) {
            "file:///C:/tmp/za%C5%BC%C3%B3%C5%82%C4%87%20test.txt"
        } else {
            "file:///tmp/za%C5%BC%C3%B3%C5%82%C4%87%20test.txt"
        })
        .unwrap();
        assert!(path.to_string_lossy().ends_with("zażółć test.txt"));
        assert!(local_file_reference("file:///tmp/%00bad").is_err());
        assert!(local_file_reference("file:///tmp/%zz").is_err());
        assert!(local_file_reference(&"x".repeat(4097)).is_err());
    }

    /// Run only against an isolated X server supplied by the test operator.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires an explicitly isolated X11 clipboard"]
    fn isolated_x11_roundtrip_and_notifications() {
        require_private_linux_clipboard(false);
        assert_native_roundtrip_and_notifications();
    }

    #[cfg(target_os = "linux")]
    fn assert_native_roundtrip_and_notifications() {
        let activation = NativeActivation::confirmed();
        let clipboard = NativeClipboard::open(activation).unwrap();
        let monitor = NativeMonitor::start(activation).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        let text = "Zażółć gęślą jaźń 日本語 🙂";
        clipboard
            .write(
                &Snapshot {
                    representations: vec![Representation::Text(text.into())],
                },
                4096,
            )
            .unwrap();
        monitor
            .events
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        let read = clipboard.read(&[Format::Text], 4096).unwrap();
        assert!(
            read.snapshot
                .representations
                .iter()
                .any(|r| matches!(r, Representation::Text(s) if s == text))
        );
        let rgba = [17, 34, 51, 128].repeat(4);
        clipboard
            .write(
                &Snapshot {
                    representations: vec![Representation::Image {
                        width: 2,
                        height: 2,
                        rgba: rgba.clone(),
                    }],
                },
                4096,
            )
            .unwrap();
        let read = clipboard.read(&[Format::Image], 4096).unwrap();
        assert!(read.snapshot.representations.iter().any(|r| matches!(r, Representation::Image { width: 2, height: 2, rgba: data } if data == &rgba)));
        drop(monitor);
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires an explicitly isolated X11 clipboard"]
    fn isolated_x11_representations_and_files() {
        require_private_linux_clipboard(false);
        assert_native_representations_and_files();
    }

    #[cfg(target_os = "linux")]
    fn assert_native_representations_and_files() {
        let clipboard = NativeClipboard::open(NativeActivation::confirmed()).unwrap();
        let snapshot = Snapshot {
            representations: vec![
                Representation::Text("Zażółć 日本語".into()),
                Representation::Html("<b>Zażółć 日本語</b>".into()),
                Representation::Rtf(r"{\rtf1\b test}".into()),
            ],
        };
        clipboard.write(&snapshot, 4096).unwrap();
        let read = clipboard
            .read(&[Format::Text, Format::Html, Format::Rtf], 4096)
            .unwrap();
        assert_eq!(
            read.snapshot.hash(4096).unwrap(),
            snapshot.hash(4096).unwrap()
        );

        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("zażółć #%.txt");
        std::fs::write(&path, b"synthetic clipboard test").unwrap();
        clipboard
            .publish_downloaded_files(std::slice::from_ref(&path))
            .unwrap();
        let read = clipboard.read(&[Format::Files], 4096).unwrap();
        assert_eq!(read.local_files, vec![path]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires an explicitly isolated X11 clipboard"]
    fn isolated_x11_session_suppresses_remote_echo() {
        require_private_linux_clipboard(false);
        assert_native_session_suppresses_remote_echo();
    }

    #[cfg(target_os = "linux")]
    fn require_private_linux_clipboard(wayland: bool) {
        assert_eq!(
            std::env::var("RELAY_PRIVATE_CLIPBOARD_TEST").as_deref(),
            Ok("1")
        );
        assert_eq!(std::env::var_os("WAYLAND_DISPLAY").is_some(), wayland);
        assert_eq!(std::env::var_os("DISPLAY").is_some(), !wayland);
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires an explicitly isolated Wayland compositor"]
    fn isolated_wayland_roundtrip_and_notifications() {
        require_private_linux_clipboard(true);
        assert_native_roundtrip_and_notifications();
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires an explicitly isolated Wayland compositor"]
    fn isolated_wayland_representations_and_files() {
        require_private_linux_clipboard(true);
        assert_native_representations_and_files();
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires an explicitly isolated Wayland compositor"]
    fn isolated_wayland_session_suppresses_remote_echo() {
        require_private_linux_clipboard(true);
        assert_native_session_suppresses_remote_echo();
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires an explicitly isolated Wayland compositor"]
    fn isolated_wayland_same_format_image_changes_are_notified() {
        require_private_linux_clipboard(true);
        let activation = NativeActivation::confirmed();
        let clipboard = NativeClipboard::open(activation).unwrap();
        let monitor = NativeMonitor::start(activation).unwrap();
        // Consume any initial selection event before changing the clipboard.
        while monitor.events.try_recv().is_ok() {}
        for value in [17, 91] {
            clipboard
                .write(
                    &Snapshot {
                        representations: vec![Representation::Image {
                            width: 2,
                            height: 2,
                            rgba: [value, 34, 51, 128].repeat(4),
                        }],
                    },
                    4096,
                )
                .unwrap();
            monitor
                .events
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
        }
    }

    #[cfg(any(windows, target_os = "linux"))]
    fn assert_native_session_suppresses_remote_echo() {
        use crate::{Config, Direction, Peer};
        use std::time::{Duration, Instant};

        let config = Config {
            direction: Direction::Both,
            formats: vec![Format::Text],
            max_bytes: 4096,
            compression: false,
        };
        let peer = Peer {
            direction: Direction::Both,
            formats: config.formats.clone(),
            max_bytes: config.max_bytes,
            compression: false,
        };
        let mut local = SyncEngine::new("local".into(), config.clone()).unwrap();
        local.set_peer("remote".into(), peer.clone()).unwrap();
        let mut remote = SyncEngine::new("remote".into(), config).unwrap();
        remote.set_peer("local".into(), peer).unwrap();
        remote.activate(Activation::RemoteSession).unwrap();
        let mut session =
            NativeSession::start(local, vec![], NativeActivation::confirmed()).unwrap();
        let snapshot = Snapshot {
            representations: vec![Representation::Text("remote text".into())],
        };
        let update = remote.local_change(&snapshot).unwrap().remove(0).1;
        session.receive("remote", &update).unwrap();
        let end = Instant::now() + Duration::from_secs(2);
        while let Some(left) = end.checked_duration_since(Instant::now()) {
            if let Some(change) = session.poll(left.min(Duration::from_millis(100))).unwrap() {
                assert!(change.updates.is_empty());
            }
        }

        let clipboard = NativeClipboard::open(NativeActivation::confirmed()).unwrap();
        clipboard
            .write(
                &Snapshot {
                    representations: vec![Representation::Text("new local text".into())],
                },
                4096,
            )
            .unwrap();
        let end = Instant::now() + Duration::from_secs(5);
        let mut sent = false;
        while let Some(left) = end.checked_duration_since(Instant::now()) {
            if let Some(change) = session.poll(left.min(Duration::from_millis(100))).unwrap()
                && !change.updates.is_empty()
            {
                sent = true;
                break;
            }
        }
        session.disable();
        assert!(sent, "a subsequent local change must still be sent");
    }
}
