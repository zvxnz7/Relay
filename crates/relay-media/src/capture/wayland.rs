//! Portal consent via ashpd, with PipeWire frames consumed by GStreamer's pipewiresrc.
use super::{CaptureSession, Display, DisplayId};
use crate::{MediaError, MediaTime, RawFrame, Rect, Result, Size};
use ashpd::desktop::screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType};
use std::{
    io::Read,
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::{net::UnixStream, process::CommandExt},
    },
    process::{Child, Command, Stdio},
    sync::{Arc, Condvar, Mutex, mpsc},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

fn error(message: impl std::fmt::Display) -> MediaError {
    MediaError::Capture(format!("Wayland portal: {message}"))
}

fn start_gstreamer(fd: &OwnedFd, node: u32, size: Size) -> Result<(Child, UnixStream)> {
    let (reader, writer) = UnixStream::pair()?;
    let portal_fd = fd.as_raw_fd();
    let stream_fd = writer.as_raw_fd();
    let mut command = Command::new("gst-launch-1.0");
    command
        .args([
            "-q",
            "pipewiresrc",
            &format!("fd={portal_fd}"),
            &format!("path={node}"),
            "!",
            "videoconvert",
            "!",
            "videoscale",
            "!",
            &format!(
                "video/x-raw,format=BGRA,width={},height={}",
                size.width, size.height
            ),
            "!",
            "queue",
            "max-size-buffers=1",
            "leaky=downstream",
            "!",
            "fdsink",
            &format!("fd={stream_fd}"),
            "sync=false",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit());
    // Both descriptors are CLOEXEC in the parent. Only the child inherits these two.
    unsafe {
        command.pre_exec(move || {
            for fd in [portal_fd, stream_fd] {
                if libc::fcntl(fd, libc::F_SETFD, 0) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    let child = command
        .spawn()
        .map_err(|e| error(format!("start gst-launch-1.0: {e}")))?;
    drop(writer);
    Ok((child, reader))
}

async fn portal_worker(
    size: Size,
    ready: mpsc::Sender<Result<(Display, Child, UnixStream)>>,
    stop: tokio::sync::oneshot::Receiver<()>,
) -> Result<()> {
    let proxy = Screencast::new().await.map_err(error)?;
    let session = proxy
        .create_session(Default::default())
        .await
        .map_err(error)?;
    proxy
        .select_sources(
            &session,
            SelectSourcesOptions::default()
                .set_sources(Some(SourceType::Monitor.into()))
                .set_cursor_mode(CursorMode::Embedded)
                .set_multiple(false),
        )
        .await
        .map_err(error)?
        .response()
        .map_err(error)?;
    let response = proxy
        .start(&session, None, Default::default())
        .await
        .map_err(error)?
        .response()
        .map_err(error)?;
    let stream = response
        .streams()
        .first()
        .ok_or_else(|| error("no monitor selected"))?;
    let node = stream.pipe_wire_node_id();
    let fd = proxy
        .open_pipe_wire_remote(&session, Default::default())
        .await
        .map_err(error)?;
    let (child, reader) = start_gstreamer(&fd, node, size)?;
    let (x, y) = stream.position().unwrap_or((0, 0));
    let display = Display {
        id: DisplayId(format!("wayland:portal:{node}")),
        name: "Portal-selected monitor".into(),
        size,
        bounds: Rect {
            x,
            y,
            width: size.width,
            height: size.height,
        },
        refresh_hz: None,
        adapter: "PipeWire portal".into(),
    };
    if let Err(failed) = ready.send(Ok((display, child, reader))) {
        if let Ok((_, mut child, _)) = failed.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
        return Ok(());
    }
    // Keep the portal session and its file descriptor alive until capture stops.
    let _ = stop.await;
    let _ = session.close().await;
    drop(fd);
    Ok(())
}

struct State {
    latest: Option<RawFrame>,
    ended: bool,
    failure: Option<String>,
}

pub(super) struct Session {
    display: Display,
    state: Arc<(Mutex<State>, Condvar)>,
    child: Option<Child>,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    threads: Vec<JoinHandle<()>>,
}

impl Session {
    pub(super) fn open(size: Size, fps: u32) -> Result<Self> {
        let len = size.bgra_len()?;
        if !(1..=240).contains(&fps) {
            return Err(MediaError::InvalidConfig("fps must be 1..=240".into()));
        }
        let (ready_tx, ready_rx) = mpsc::channel();
        let (stop_tx, stop_rx) = tokio::sync::oneshot::channel();
        let portal = thread::spawn(move || {
            let report = ready_tx.clone();
            let result = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(error)
                .and_then(|runtime| runtime.block_on(portal_worker(size, ready_tx, stop_rx)));
            if let Err(e) = result {
                let _ = report.send(Err(e));
            }
        });
        let (display, child, mut socket) = match ready_rx.recv().map_err(error)? {
            Ok(value) => value,
            Err(e) => {
                let _ = portal.join();
                return Err(e);
            }
        };
        let state = Arc::new((
            Mutex::new(State {
                latest: None,
                ended: false,
                failure: None,
            }),
            Condvar::new(),
        ));
        let reader_state = Arc::clone(&state);
        let reader = thread::spawn(move || {
            let started = Instant::now();
            let mut sequence = 0;
            loop {
                let mut pixels = vec![0; len];
                match socket.read_exact(&mut pixels) {
                    Ok(()) => {
                        let frame = RawFrame::new(
                            size,
                            sequence,
                            MediaTime::from_duration(started.elapsed()),
                            pixels,
                        );
                        let mut state = reader_state.0.lock().expect("portal state poisoned");
                        match frame {
                            Ok(frame) => state.latest = Some(frame),
                            Err(e) => {
                                state.failure = Some(e.to_string());
                                state.ended = true;
                                break;
                            }
                        }
                        sequence += 1;
                        reader_state.1.notify_one();
                        // The compositor controls update rate. Bound the delivery rate requested by the caller.
                        drop(state);
                        thread::sleep(Duration::from_secs_f64(1.0 / f64::from(fps)));
                    }
                    Err(e) => {
                        let mut state = reader_state.0.lock().expect("portal state poisoned");
                        state.ended = true;
                        state.failure = Some(format!("PipeWire/GStreamer stream ended: {e}"));
                        reader_state.1.notify_all();
                        break;
                    }
                }
            }
        });
        Ok(Self {
            display,
            state,
            child: Some(child),
            stop: Some(stop_tx),
            threads: vec![reader, portal],
        })
    }
    pub(super) fn display(&self) -> &Display {
        &self.display
    }
}

impl CaptureSession for Session {
    fn next_frame(&mut self, timeout: Duration) -> Result<Option<RawFrame>> {
        if self.child.is_none() {
            return Err(MediaError::Closed);
        }
        let state = self.state.0.lock().expect("portal state poisoned");
        let (mut state, _) = self
            .state
            .1
            .wait_timeout_while(state, timeout, |s| s.latest.is_none() && !s.ended)
            .expect("portal state poisoned");
        if let Some(frame) = state.latest.take() {
            return Ok(Some(frame));
        }
        if state.ended {
            return Err(error(state.failure.as_deref().unwrap_or("stream ended")));
        }
        Ok(None)
    }

    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
    }
}
