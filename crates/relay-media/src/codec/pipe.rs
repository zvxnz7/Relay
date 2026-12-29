use super::{
    VideoCodec,
    mp4::{self, VideoRecord},
};
use crate::{LatestQueue, MediaError, MediaTime, Result, Size};
use bytes::Bytes;
use std::{
    collections::VecDeque,
    io::{Read, Write},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub(super) struct Job {
    pub bytes: Bytes,
    pub sequence: u64,
    pub timestamp: MediaTime,
    pub submitted: Instant,
}

#[derive(Clone, Copy)]
struct Metadata {
    sequence: u64,
    timestamp: MediaTime,
    submitted: Instant,
}

pub(super) struct Output {
    pub bytes: Vec<u8>,
    pub sequence: u64,
    pub timestamp: MediaTime,
    pub latency: Duration,
    pub keyframe: bool,
    pub avc: Option<VideoRecord>,
}

#[derive(Clone, Copy)]
pub(super) enum OutputFormat {
    FlvAvc,
    FragmentedMp4(VideoCodec),
    Bgra(Size),
}

enum OutputSender {
    Compressed(mpsc::SyncSender<Output>),
    Decoded(Arc<LatestQueue<Output>>),
}

enum OutputReceiver {
    Compressed(mpsc::Receiver<Output>),
    Decoded(Arc<LatestQueue<Output>>),
}

impl OutputSender {
    fn send(&self, output: Output) -> Result<()> {
        match self {
            Self::Decoded(queue) => queue.push(output).map(|_| ()),
            Self::Compressed(sender) => sender.try_send(output).map_err(|error| match error {
                mpsc::TrySendError::Full(_) => MediaError::Backpressure,
                mpsc::TrySendError::Disconnected(_) => MediaError::Closed,
            }),
        }
    }

    fn close(&self) {
        if let Self::Decoded(queue) = self {
            queue.close();
        }
    }
}

struct PendingState {
    items: VecDeque<Metadata>,
    stopped: bool,
}

struct Pending {
    state: Mutex<PendingState>,
    ready: Condvar,
}

impl Pending {
    fn push(&self, meta: Metadata) -> bool {
        let mut state = self.state.lock().expect("pending mutex poisoned");
        while state.items.len() >= 16 && !state.stopped {
            state = self.ready.wait(state).expect("pending mutex poisoned");
        }
        if state.stopped {
            return false;
        }
        state.items.push_back(meta);
        true
    }
    fn pop(&self) -> Result<Metadata> {
        let mut state = self.state.lock().expect("pending mutex poisoned");
        let item = state
            .items
            .pop_front()
            .ok_or_else(|| MediaError::Codec("codec produced an unexpected frame".into()))?;
        self.ready.notify_one();
        Ok(item)
    }
    fn stop(&self) {
        let mut state = self.state.lock().expect("pending mutex poisoned");
        state.stopped = true;
        self.ready.notify_all();
    }
    fn remaining(&self) -> usize {
        self.state
            .lock()
            .expect("pending mutex poisoned")
            .items
            .len()
    }
}

#[derive(Default)]
struct SharedError {
    failure: Mutex<Option<String>>,
    stderr: Mutex<Vec<u8>>,
}

impl SharedError {
    fn fail(&self, message: impl Into<String>) {
        self.failure
            .lock()
            .expect("error mutex poisoned")
            .get_or_insert_with(|| message.into());
    }
    fn check(&self) -> Result<()> {
        let failure = self.failure.lock().expect("error mutex poisoned").clone();
        if let Some(message) = failure {
            let stderr = self.stderr.lock().expect("stderr mutex poisoned");
            let detail = String::from_utf8_lossy(&stderr);
            return Err(MediaError::Codec(if detail.trim().is_empty() {
                message
            } else {
                format!("{message}: {}", detail.trim())
            }));
        }
        Ok(())
    }
}

pub(super) struct Pipe {
    input: Arc<LatestQueue<Job>>,
    output: OutputReceiver,
    pub(super) ready: Arc<tokio::sync::Notify>,
    child: Arc<Mutex<Child>>,
    pending: Arc<Pending>,
    error: Arc<SharedError>,
    finished: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    drop_stale: bool,
}

impl Pipe {
    pub fn spawn(mut command: Command, format: OutputFormat) -> Result<Self> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| MediaError::Codec(format!("cannot start FFmpeg: {e}")))?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| MediaError::Codec("missing FFmpeg stdin".into()))?;
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| MediaError::Codec("missing FFmpeg stdout".into()))?;
        let mut stderr = child
            .stderr
            .take()
            .ok_or_else(|| MediaError::Codec("missing FFmpeg stderr".into()))?;
        let child = Arc::new(Mutex::new(child));
        let input = Arc::new(LatestQueue::<Job>::new(2)?);
        let pending = Arc::new(Pending {
            state: Mutex::new(PendingState {
                items: VecDeque::new(),
                stopped: false,
            }),
            ready: Condvar::new(),
        });
        let error = Arc::new(SharedError::default());
        let finished = Arc::new(AtomicBool::new(false));
        // Decoded pictures have no downstream reference dependencies. Keep
        // only the newest one so a slow renderer cannot retain eight 4K
        // surfaces or replay a backlog. Compressed packets stay ordered.
        let ready = Arc::new(tokio::sync::Notify::new());
        let signal = ready.clone();
        let (tx, output) = match format {
            OutputFormat::Bgra(_) => {
                let queue = Arc::new(LatestQueue::new(1)?);
                (
                    OutputSender::Decoded(Arc::clone(&queue)),
                    OutputReceiver::Decoded(queue),
                )
            }
            OutputFormat::FlvAvc | OutputFormat::FragmentedMp4(_) => {
                let (tx, rx) = mpsc::sync_channel(8);
                (OutputSender::Compressed(tx), OutputReceiver::Compressed(rx))
            }
        };
        let mut threads = Vec::new();
        {
            let error = Arc::clone(&error);
            threads.push(thread::spawn(move || {
                let mut buf = [0; 2048];
                loop {
                    match stderr.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let mut log = error.stderr.lock().expect("stderr mutex poisoned");
                            log.extend_from_slice(&buf[..n]);
                            if log.len() > 16_384 {
                                let extra = log.len() - 16_384;
                                log.drain(..extra);
                            }
                        }
                    }
                }
            }));
        }
        {
            let input = Arc::clone(&input);
            let pending = Arc::clone(&pending);
            let error = Arc::clone(&error);
            let child = Arc::clone(&child);
            threads.push(thread::spawn(move || {
                while let Some(job) = input.pop() {
                    let meta = Metadata {
                        sequence: job.sequence,
                        timestamp: job.timestamp,
                        submitted: job.submitted,
                    };
                    if !pending.push(meta) {
                        break;
                    }
                    if let Err(e) = stdin.write_all(&job.bytes) {
                        error.fail(format!("FFmpeg input failed: {e}"));
                        input.abort();
                        pending.stop();
                        let _ = child.lock().expect("child mutex poisoned").kill();
                        break;
                    }
                }
                // Closing stdin lets FFmpeg flush its final frame and exit.
            }));
        }
        {
            let input = Arc::clone(&input);
            let pending = Arc::clone(&pending);
            let error = Arc::clone(&error);
            let child = Arc::clone(&child);
            let finished = Arc::clone(&finished);
            threads.push(thread::spawn(move || {
                let mut avc = None;
                let mut fragment_key = None;
                let result = (|| -> Result<()> {
                    if matches!(format, OutputFormat::FlvAvc) {
                        super::flv::read_header(&mut stdout)?;
                    }
                    loop {
                        let packet = match format {
                            OutputFormat::FlvAvc => {
                                let Some((bytes, keyframe)) =
                                    super::flv::read_sample(&mut stdout, &mut avc)?
                                else {
                                    break;
                                };
                                (bytes, keyframe, avc.clone())
                            }
                            OutputFormat::FragmentedMp4(codec) => {
                                let Some((kind, payload)) = mp4::read_box(&mut stdout)? else {
                                    break;
                                };
                                match &kind {
                                    b"moov" => {
                                        avc = match codec {
                                            VideoCodec::H264 => {
                                                Some(mp4::avcc_from_moov(&payload)?)
                                            }
                                            VideoCodec::Hevc => {
                                                Some(mp4::hvcc_from_moov(&payload)?)
                                            }
                                            VideoCodec::Av1 => mp4::av1c_from_moov(&payload)?,
                                        };
                                        continue;
                                    }
                                    b"moof" if codec == VideoCodec::Av1 => {
                                        fragment_key = Some(mp4::fragment_keyframe(&payload)?);
                                        continue;
                                    }
                                    b"mdat" if codec == VideoCodec::Av1 => {
                                        let keyframe = fragment_key.take().ok_or_else(|| {
                                            MediaError::Codec("missing AV1 fragment flags".into())
                                        })?;
                                        if keyframe
                                            && let Some(sequence) =
                                                mp4::av1_sequence_header(&payload)?
                                        {
                                            avc = Some(VideoRecord {
                                                length_size: 0,
                                                parameter_sets: sequence,
                                            });
                                        }
                                        let record = avc.as_ref().ok_or_else(|| {
                                            MediaError::Codec("missing AV1 sequence header".into())
                                        })?;
                                        // Raw OBU streams need a temporal delimiter before each
                                        // temporal unit. MP4 samples omit it.
                                        let mut bytes = Vec::with_capacity(payload.len() + 2);
                                        if !payload.starts_with(&[0x12, 0x00]) {
                                            bytes.extend_from_slice(&[0x12, 0x00]);
                                        }
                                        bytes.extend_from_slice(&payload);
                                        (bytes, keyframe, Some(record.clone()))
                                    }
                                    b"mdat" => {
                                        let cfg: &VideoRecord = avc.as_ref().ok_or_else(|| {
                                            MediaError::Codec(
                                                "missing codec configuration before media".into(),
                                            )
                                        })?;
                                        let (bytes, keyframe) = if codec == VideoCodec::Hevc {
                                            mp4::hevc_annex_b(&payload, cfg)?
                                        } else {
                                            mp4::annex_b(&payload, cfg)?
                                        };
                                        (bytes, keyframe, Some(cfg.clone()))
                                    }
                                    _ => continue,
                                }
                            }
                            OutputFormat::Bgra(size) => {
                                let len = size.bgra_len()?;
                                let mut bytes = vec![0; len];
                                match stdout.read(&mut bytes) {
                                    Ok(0) => break,
                                    Ok(n) => stdout.read_exact(&mut bytes[n..])?,
                                    Err(e) => return Err(e.into()),
                                }
                                (bytes, false, None)
                            }
                        };
                        let meta = pending.pop()?;
                        let output = Output {
                            bytes: packet.0,
                            keyframe: packet.1,
                            avc: packet.2,
                            sequence: meta.sequence,
                            timestamp: meta.timestamp,
                            latency: meta.submitted.elapsed(),
                        };
                        tx.send(output)?;
                        signal.notify_one();
                    }
                    let status = child.lock().expect("child mutex poisoned").wait()?;
                    if !status.success() {
                        return Err(MediaError::Codec(format!("FFmpeg exited with {status}")));
                    }
                    if pending.remaining() != 0 {
                        return Err(MediaError::Codec(
                            "FFmpeg ended before producing all submitted frames".into(),
                        ));
                    }
                    Ok(())
                })();
                if let Err(e) = result {
                    error.fail(e.to_string());
                    input.abort();
                    pending.stop();
                    let _ = child.lock().expect("child mutex poisoned").kill();
                }
                tx.close();
                finished.store(true, Ordering::Release);
            }));
        }
        Ok(Self {
            input,
            output,
            ready,
            child,
            pending,
            error,
            finished,
            threads,
            drop_stale: !matches!(format, OutputFormat::Bgra(_)),
        })
    }

    pub fn submit(&self, bytes: Bytes, sequence: u64, timestamp: MediaTime) -> Result<bool> {
        self.error.check()?;
        let job = Job {
            bytes,
            sequence,
            timestamp,
            submitted: Instant::now(),
        };
        if self.drop_stale {
            self.input.push(job)
        } else {
            self.input.try_push(job).map(|()| false)
        }
    }
    pub fn receive(&self, timeout: Duration) -> Result<Option<Output>> {
        self.error.check()?;
        let value = match &self.output {
            OutputReceiver::Compressed(rx) => rx.recv_timeout(timeout).ok(),
            OutputReceiver::Decoded(queue) => queue.pop_timeout(timeout),
        };
        self.error.check()?;
        Ok(value)
    }
    pub fn finish(&self) {
        self.input.close();
    }
    pub fn finished(&self) -> bool {
        self.finished.load(Ordering::Acquire)
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        self.input.abort();
        self.pending.stop();
        let _ = self.child.lock().expect("child mutex poisoned").kill();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
        let _ = self.child.lock().expect("child mutex poisoned").wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(sequence: u64) -> Output {
        Output {
            bytes: vec![sequence as u8],
            sequence,
            timestamp: MediaTime(sequence),
            latency: Duration::ZERO,
            keyframe: false,
            avc: None,
        }
    }

    #[test]
    fn decoded_output_replaces_stale_frames() {
        let queue = Arc::new(LatestQueue::new(1).unwrap());
        let sender = OutputSender::Decoded(Arc::clone(&queue));
        sender.send(output(1)).unwrap();
        sender.send(output(2)).unwrap();
        sender.send(output(3)).unwrap();
        sender.close();
        assert_eq!(queue.pop_timeout(Duration::ZERO).unwrap().sequence, 3);
        assert!(queue.pop_timeout(Duration::ZERO).is_none());
    }

    #[test]
    fn compressed_output_rejects_overflow_without_eviction() {
        let (tx, rx) = mpsc::sync_channel(1);
        let sender = OutputSender::Compressed(tx);
        sender.send(output(1)).unwrap();
        assert!(matches!(
            sender.send(output(2)),
            Err(MediaError::Backpressure)
        ));
        assert_eq!(rx.recv().unwrap().sequence, 1);
    }
}
