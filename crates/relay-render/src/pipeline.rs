//! Capture, persistent encoding and decoding, and presentation. The sink and
//! source can be replaced independently by an authenticated transport adapter.
use crate::{
    CursorView, NativeRenderer, RenderError, Result,
    stream::{
        Delivery, EncodedSink, EncodedSource, StreamConfig, StreamControl, StreamEvent,
        StreamPacket,
    },
};
use bytes::BytesMut;
use relay_media::{
    CaptureSession, CaptureStatistics, CodecConfig, Cursor, DecoderBackend, DisplayId,
    EncodedFrame, EncoderChoice, EncoderConfig, EncoderKind, MediaError, MediaTime,
    NativeDecodedFrame, NativeDecoder, NativeEncoder, RawFrame, Size, open_capture,
};
#[cfg(windows)]
use relay_media::{GpuCaptureSession, GpuFrame, NativeGpuEncoder};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

#[derive(Clone, Debug)]
pub enum CaptureSource {
    Monitor(DisplayId),
    Synthetic(Size),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CapturePath {
    /// Try same-adapter D3D11 first on Windows, then use CPU frames.
    #[default]
    Auto,
    Gpu,
    Cpu,
}

#[derive(Clone, Debug)]
pub struct ProducerConfig {
    pub source: CaptureSource,
    /// None follows the source resolution, rounded down to even dimensions.
    pub output_size: Option<Size>,
    pub fps: u32,
    pub bitrate: u32,
    pub encoder: EncoderChoice,
    pub path: CapturePath,
    pub duration: Option<Duration>,
}

impl ProducerConfig {
    pub fn validate(&self) -> Result<()> {
        let size = self.output_size.unwrap_or(Size {
            width: 2,
            height: 2,
        });
        EncoderConfig {
            input_size: size,
            output_size: size,
            fps: self.fps,
            bitrate: self.bitrate,
            choice: self.encoder,
        }
        .validate()?;
        if self
            .duration
            .is_some_and(|d| d.is_zero() || d > Duration::from_secs(86_400))
        {
            return Err(RenderError::Invalid(
                "duration must be at most one day and positive".into(),
            ));
        }
        if let CaptureSource::Synthetic(size) = self.source {
            size.bgra_len()?;
        }
        Ok(())
    }
}

/// Bounded latency samples. The first 65,536 observations are retained.
#[derive(Clone, Debug, Default)]
pub struct Latencies {
    samples: Vec<Duration>,
    count: u64,
    total: Duration,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct LatencySummary {
    pub count: u64,
    pub mean_ms: f64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
}

impl Latencies {
    pub fn record(&mut self, value: Duration) {
        self.count += 1;
        self.total = self.total.saturating_add(value);
        if self.samples.len() < 65_536 {
            self.samples.push(value);
        }
    }
    pub fn summary(&self) -> LatencySummary {
        if self.samples.is_empty() {
            return LatencySummary::default();
        }
        let mut samples = self.samples.clone();
        samples.sort_unstable();
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        let percentile =
            |p: usize| ms(samples[(samples.len() * p).div_ceil(100).saturating_sub(1)]);
        LatencySummary {
            count: self.count,
            mean_ms: self.total.as_secs_f64() * 1000.0 / self.count as f64,
            p50_ms: percentile(50),
            p95_ms: percentile(95),
            p99_ms: percentile(99),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ProducerStats {
    pub source_updates: u64,
    pub capture_rate_drops: u64,
    pub pool_drops: u64,
    pub captured: u64,
    pub encoded: u64,
    pub paced_drops: u64,
    pub codec_drops: u64,
    pub stream_drops: u64,
    pub source_skipped: u64,
    pub capture_errors: u64,
    pub bytes: u64,
    pub capture: Latencies,
    pub encode: Latencies,
    pub source_age: Latencies,
    pub elapsed: Duration,
    pub path: String,
    pub encoder: String,
    pub fallback: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct ConsumerStats {
    pub decoded: u64,
    pub presented: u64,
    pub dropped: u64,
    pub discontinuities: u64,
    pub decode: Latencies,
    pub queue: Latencies,
    pub present: Latencies,
    pub end_to_end: Latencies,
}

struct Pacer {
    period: u64,
    next: Option<u64>,
}
impl Pacer {
    fn new(fps: u32) -> Self {
        Self {
            period: 1_000_000 / u64::from(fps),
            next: None,
        }
    }
    fn accept(&mut self, time: MediaTime) -> bool {
        let now = time.0;
        let due = self.next.unwrap_or(now);
        let tolerance = (self.period / 8).min(1000);
        if now.saturating_add(tolerance) < due {
            return false;
        }
        self.next = Some(if now > due.saturating_add(self.period) {
            now.saturating_add(self.period)
        } else {
            due.saturating_add(self.period)
        });
        true
    }
}

trait FrameInfo {
    fn size(&self) -> Size;
    fn timestamp(&self) -> MediaTime;
    fn cursor(&self) -> Option<Cursor>;
    fn capture_latency(&self) -> Duration;
    fn source_age(&self) -> Option<Duration>;
    fn skipped(&self) -> u32;
}
impl FrameInfo for RawFrame {
    fn size(&self) -> Size {
        self.size
    }
    fn timestamp(&self) -> MediaTime {
        self.timestamp
    }
    fn cursor(&self) -> Option<Cursor> {
        self.cursor.clone()
    }
    fn capture_latency(&self) -> Duration {
        self.capture_latency.unwrap_or_default()
    }
    fn source_age(&self) -> Option<Duration> {
        self.source_age
    }
    fn skipped(&self) -> u32 {
        self.source_frames_skipped
    }
}
#[cfg(windows)]
impl FrameInfo for GpuFrame {
    fn size(&self) -> Size {
        self.size
    }
    fn timestamp(&self) -> MediaTime {
        self.timestamp
    }
    fn cursor(&self) -> Option<Cursor> {
        self.cursor.clone()
    }
    fn capture_latency(&self) -> Duration {
        self.capture_latency
    }
    fn source_age(&self) -> Option<Duration> {
        self.source_age
    }
    fn skipped(&self) -> u32 {
        self.source_frames_skipped
    }
}

trait Source<F> {
    fn next(&mut self, timeout: Duration, control: &StreamControl) -> Result<Option<F>>;
    fn recycle(&mut self, _frame: F) {}
    fn statistics(&self) -> Option<CaptureStatistics> {
        None
    }
}
trait Codec<F> {
    fn submit(&mut self, frame: &F) -> relay_media::Result<()>;
    fn receive(&mut self) -> relay_media::Result<Option<EncodedFrame>>;
    fn finish(&mut self) -> relay_media::Result<()>;
    fn keyframe(&mut self);
    fn bitrate(&mut self, bitrate: u32) -> relay_media::Result<()>;
    fn replace(&mut self, config: EncoderConfig, frame: &F) -> relay_media::Result<()>;
    fn changed(&self, frame: &F, config: &EncoderConfig) -> relay_media::Result<bool>;
    fn kind(&self) -> EncoderKind;
}
impl Codec<RawFrame> for NativeEncoder {
    fn submit(&mut self, f: &RawFrame) -> relay_media::Result<()> {
        self.submit(f)
    }
    fn receive(&mut self) -> relay_media::Result<Option<EncodedFrame>> {
        self.receive()
    }
    fn finish(&mut self) -> relay_media::Result<()> {
        self.finish()
    }
    fn keyframe(&mut self) {
        self.request_keyframe();
    }
    fn bitrate(&mut self, n: u32) -> relay_media::Result<()> {
        self.set_bitrate(n)
    }
    fn replace(&mut self, config: EncoderConfig, _: &RawFrame) -> relay_media::Result<()> {
        self.reconfigure(config)
    }
    fn changed(&self, frame: &RawFrame, config: &EncoderConfig) -> relay_media::Result<bool> {
        Ok(frame.size != config.input_size)
    }
    fn kind(&self) -> EncoderKind {
        self.kind()
    }
}
#[cfg(windows)]
impl Codec<GpuFrame> for NativeGpuEncoder {
    fn submit(&mut self, f: &GpuFrame) -> relay_media::Result<()> {
        self.submit(f)
    }
    fn receive(&mut self) -> relay_media::Result<Option<EncodedFrame>> {
        self.receive()
    }
    fn finish(&mut self) -> relay_media::Result<()> {
        self.finish()
    }
    fn keyframe(&mut self) {
        self.request_keyframe();
    }
    fn bitrate(&mut self, n: u32) -> relay_media::Result<()> {
        self.set_bitrate(n)
    }
    fn replace(&mut self, config: EncoderConfig, f: &GpuFrame) -> relay_media::Result<()> {
        *self = Self::new(config, &f.device()?)?;
        Ok(())
    }
    fn changed(&self, frame: &GpuFrame, config: &EncoderConfig) -> relay_media::Result<bool> {
        Ok(frame.size != config.input_size || !self.uses_device(&frame.device()?))
    }
    fn kind(&self) -> EncoderKind {
        self.kind()
    }
}

struct CpuSource {
    capture: Option<Box<dyn CaptureSession>>,
    pattern: Option<Pattern>,
}
impl Source<RawFrame> for CpuSource {
    fn next(&mut self, timeout: Duration, control: &StreamControl) -> Result<Option<RawFrame>> {
        if let Some(pattern) = &mut self.pattern {
            return pattern.next(control);
        }
        Ok(self
            .capture
            .as_mut()
            .expect("capture source")
            .next_frame(timeout)?)
    }
    fn recycle(&mut self, frame: RawFrame) {
        if let Some(pattern) = &mut self.pattern {
            pattern.recycle(frame);
        }
    }
    fn statistics(&self) -> Option<CaptureStatistics> {
        self.capture.as_ref().and_then(|c| c.capture_statistics())
    }
}
#[cfg(windows)]
struct GpuSource(GpuCaptureSession);
#[cfg(windows)]
impl Source<GpuFrame> for GpuSource {
    fn next(&mut self, timeout: Duration, _: &StreamControl) -> Result<Option<GpuFrame>> {
        Ok(self.0.next_frame(timeout)?)
    }
    fn statistics(&self) -> Option<CaptureStatistics> {
        Some(self.0.statistics())
    }
}

/// Reuses a BGRA buffer for a deterministic, moving, in-memory test source.
struct Pattern {
    size: Size,
    base: Vec<u8>,
    buffer: Option<BytesMut>,
    previous: Option<(usize, usize)>,
    start: Instant,
    next: Instant,
    period: Duration,
    sequence: u64,
}
impl Pattern {
    fn new(size: Size, fps: u32) -> Result<Self> {
        let mut base = vec![0; size.bgra_len()?];
        for (i, p) in base.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = i % size.width as usize;
            let y = i / size.width as usize;
            p.copy_from_slice(&[
                (x / 8) as u8,
                (y / 8) as u8,
                if (x / 64 + y / 64) % 2 == 0 { 70 } else { 110 },
                255,
            ]);
        }
        let buffer = BytesMut::from(base.as_slice());
        let now = Instant::now();
        Ok(Self {
            size,
            base,
            buffer: Some(buffer),
            previous: None,
            start: now,
            next: now,
            period: Duration::from_secs_f64(1.0 / f64::from(fps)),
            sequence: 0,
        })
    }
    fn next(&mut self, control: &StreamControl) -> Result<Option<RawFrame>> {
        while let Some(wait) = self.next.checked_duration_since(Instant::now()) {
            if control.cancelled() {
                return Ok(None);
            }
            std::thread::sleep(wait.min(Duration::from_millis(10)));
        }
        if control.cancelled() {
            return Ok(None);
        }
        let started = Instant::now();
        let mut pixels = self
            .buffer
            .take()
            .ok_or_else(|| RenderError::Invalid("pattern buffer still leased".into()))?;
        let width = self.size.width as usize;
        let height = self.size.height as usize;
        let band = (width / 10).max(1);
        if let Some((old_x, old_y)) = self.previous {
            for y in 0..height {
                let begin = (y * width + old_x) * 4;
                let end = (y * width + (old_x + band).min(width)) * 4;
                pixels[begin..end].copy_from_slice(&self.base[begin..end]);
            }
            let row = old_y * width * 4;
            pixels[row..row + width * 4].copy_from_slice(&self.base[row..row + width * 4]);
        }
        let x = (self.sequence as usize * 13) % (width - band + 1);
        let y = (self.sequence as usize * 5) % height;
        for row in 0..height {
            for col in x..(x + band).min(width) {
                let i = (row * width + col) * 4;
                pixels[i..i + 4].copy_from_slice(&[50, 180, 230, 255]);
            }
        }
        for p in pixels[y * width * 4..(y + 1) * width * 4]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
        {
            p.copy_from_slice(&[200, 80, 40, 255]);
        }
        self.previous = Some((x, y));
        let timestamp = MediaTime::from_duration(self.start.elapsed());
        let mut frame = RawFrame::new(self.size, self.sequence, timestamp, pixels.freeze())?;
        self.sequence += 1;
        self.next += self.period;
        if self.next < started {
            self.next = started + self.period;
        }
        frame.capture_latency = Some(started.elapsed());
        Ok(Some(frame))
    }
    fn recycle(&mut self, frame: RawFrame) {
        self.buffer = Some(
            frame
                .pixels
                .try_into_mut()
                .unwrap_or_else(|p| BytesMut::from(p.as_ref())),
        );
    }
}

#[derive(Clone)]
struct Meta {
    cursor: Option<Cursor>,
    size: Size,
    capture: Duration,
    age: Option<Duration>,
    available: Instant,
}
fn encoder_config(config: &ProducerConfig, input: Size) -> EncoderConfig {
    let output_size = config.output_size.unwrap_or(Size {
        width: input.width & !1,
        height: input.height & !1,
    });
    EncoderConfig {
        input_size: input,
        output_size,
        fps: config.fps,
        bitrate: config.bitrate,
        choice: config.encoder,
    }
}

fn drain<F, E: Codec<F>, T: EncodedSink>(
    encoder: &mut E,
    sink: &mut T,
    control: &StreamControl,
    pending: &mut BTreeMap<u64, Meta>,
    config: &EncoderConfig,
    access_unit: &mut u64,
    stats: &mut ProducerStats,
) -> Result<()> {
    while let Some(frame) = encoder.receive()? {
        let meta = pending
            .remove(&frame.timestamp.0)
            .ok_or_else(|| RenderError::Stream {
                stage: "encode",
                detail: "missing frame metadata".into(),
            })?;
        stats.encoded += 1;
        stats.bytes += frame.data.len() as u64;
        stats.encode.record(frame.encode_latency);
        let configuration = frame.config.clone().map(|codec: CodecConfig| StreamConfig {
            codec,
            fps: config.fps,
            bitrate: config.bitrate,
        });
        let packet = StreamPacket {
            access_unit: *access_unit,
            frame,
            configuration,
            cursor: meta.cursor,
            cursor_space: meta.size,
            capture_latency: meta.capture,
            source_age: meta.age,
            captured_at: Some(meta.available),
            produced_at: None,
        };
        *access_unit += 1;
        if sink.send(packet)? == Delivery::NeedKeyframe {
            stats.stream_drops += 1;
            control.request_keyframe();
        }
    }
    Ok(())
}

fn run_frames<F: FrameInfo, S: Source<F>, E: Codec<F>, T: EncodedSink>(
    mut source: S,
    mut first: Option<F>,
    codec: (E, EncoderConfig),
    config: &ProducerConfig,
    sink: &mut T,
    control: &StreamControl,
    mut stats: ProducerStats,
) -> Result<ProducerStats> {
    let (mut encoder, mut codec_config) = codec;
    let start = Instant::now();
    let mut pacer = Pacer::new(config.fps);
    let mut pending = BTreeMap::new();
    let mut access_unit = 0;
    let mut consecutive_errors = 0;
    stats.encoder = encoder.kind().to_string();
    while !control.cancelled() && config.duration.is_none_or(|d| start.elapsed() < d) {
        let frame = if first.is_some() {
            first.take()
        } else {
            match source.next(Duration::from_millis(25), control) {
                Ok(frame) => {
                    consecutive_errors = 0;
                    frame
                }
                Err(e) => {
                    stats.capture_errors += 1;
                    consecutive_errors += 1;
                    if consecutive_errors >= 3 {
                        return Err(e);
                    }
                    continue;
                }
            }
        };
        let Some(frame) = frame else {
            continue;
        };
        let available = Instant::now();
        stats.captured += 1;
        stats.capture.record(frame.capture_latency());
        stats.source_skipped += u64::from(frame.skipped());
        if let Some(age) = frame.source_age() {
            stats.source_age.record(age);
        }
        if !pacer.accept(frame.timestamp()) {
            stats.paced_drops += 1;
            source.recycle(frame);
            continue;
        }
        if encoder.changed(&frame, &codec_config)? {
            codec_config = encoder_config(config, frame.size());
            encoder.replace(codec_config.clone(), &frame)?;
            pending.clear();
        }
        if control.take_keyframe_request() {
            encoder.keyframe();
        }
        if let Some(bitrate) = control.take_bitrate_request() {
            drain(
                &mut encoder,
                sink,
                control,
                &mut pending,
                &codec_config,
                &mut access_unit,
                &mut stats,
            )?;
            if encoder.bitrate(bitrate).is_err() {
                codec_config.bitrate = bitrate;
                encoder.replace(codec_config.clone(), &frame)?;
                pending.clear();
            } else {
                codec_config.bitrate = bitrate;
            }
            encoder.keyframe();
        }
        let ts = frame.timestamp().0;
        let meta = Meta {
            cursor: frame.cursor(),
            size: frame.size(),
            capture: frame.capture_latency(),
            age: frame.source_age(),
            available,
        };
        pending.insert(ts, meta);
        match encoder.submit(&frame) {
            Ok(()) => {}
            Err(MediaError::Backpressure) => {
                pending.remove(&ts);
                stats.codec_drops += 1;
            }
            Err(e) => return Err(e.into()),
        }
        source.recycle(frame);
        drain(
            &mut encoder,
            sink,
            control,
            &mut pending,
            &codec_config,
            &mut access_unit,
            &mut stats,
        )?;
    }
    if let Err(e) = encoder.finish() {
        if !matches!(e, MediaError::Backpressure) {
            return Err(e.into());
        }
        drain(
            &mut encoder,
            sink,
            control,
            &mut pending,
            &codec_config,
            &mut access_unit,
            &mut stats,
        )?;
        encoder.finish()?;
    }
    drain(
        &mut encoder,
        sink,
        control,
        &mut pending,
        &codec_config,
        &mut access_unit,
        &mut stats,
    )?;
    stats.elapsed = start.elapsed();
    if let Some(native) = source.statistics() {
        stats.source_updates = native.updates;
        stats.capture_rate_drops = native.rate_limited;
        stats.pool_drops = native.pool_dropped;
    } else {
        stats.source_updates = stats.captured;
    }
    Ok(stats)
}

fn first_frame<F, S: Source<F>>(source: &mut S, control: &StreamControl) -> Result<F> {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !control.cancelled() && Instant::now() < deadline {
        if let Some(frame) = source.next(Duration::from_millis(50), control)? {
            return Ok(frame);
        }
    }
    if control.cancelled() {
        return Err(RenderError::Closed);
    }
    Err(RenderError::Stream {
        stage: "capture",
        detail: "no source update within five seconds".into(),
    })
}

fn cpu_producer<T: EncodedSink>(
    config: &ProducerConfig,
    sink: &mut T,
    control: &StreamControl,
    fallback: Option<String>,
) -> Result<ProducerStats> {
    let mut source = match &config.source {
        CaptureSource::Monitor(id) => {
            let mut capture = open_capture(id)?;
            capture.set_frame_rate_limit(config.fps)?;
            CpuSource {
                capture: Some(capture),
                pattern: None,
            }
        }
        CaptureSource::Synthetic(size) => CpuSource {
            capture: None,
            pattern: Some(Pattern::new(*size, config.fps)?),
        },
    };
    let first = first_frame(&mut source, control)?;
    let codec_config = encoder_config(config, first.size);
    let encoder = NativeEncoder::new(codec_config.clone())?;
    let stats = ProducerStats {
        path: "CPU BGRA".into(),
        fallback,
        ..Default::default()
    };
    run_frames(
        source,
        Some(first),
        (encoder, codec_config),
        config,
        sink,
        control,
        stats,
    )
}

#[cfg(windows)]
fn gpu_producer<T: EncodedSink>(
    id: &DisplayId,
    config: &ProducerConfig,
    sink: &mut T,
    control: &StreamControl,
) -> Result<ProducerStats> {
    let mut source = GpuSource(GpuCaptureSession::open(id)?);
    source.0.set_frame_rate_limit(config.fps)?;
    let first = first_frame(&mut source, control)?;
    let codec_config = encoder_config(config, first.size);
    let encoder = NativeGpuEncoder::new(codec_config.clone(), &first.device()?)?;
    let stats = ProducerStats {
        path: "D3D11 same-device".into(),
        ..Default::default()
    };
    run_frames(
        source,
        Some(first),
        (encoder, codec_config),
        config,
        sink,
        control,
        stats,
    )
}

/// Runs on the capture thread. The sink receives complete access units.
pub fn run_producer<T: EncodedSink>(
    config: ProducerConfig,
    sink: &mut T,
    control: StreamControl,
) -> Result<ProducerStats> {
    let result = (|| {
        config.validate()?;
        if control.cancelled() {
            return Ok(ProducerStats::default());
        }
        #[cfg(windows)]
        if let CaptureSource::Monitor(id) = &config.source
            && config.path != CapturePath::Cpu
        {
            // GPU initialization errors may be recovered before any packet is sent.
            // Once a stream has started, propagate errors to preserve ordering.
            let mut probe = GpuCaptureSession::open(id);
            if let Ok(ref mut capture) = probe {
                capture.set_frame_rate_limit(config.fps)?;
                let first = first_frame(&mut GpuSourceBorrow(capture), &control);
                if let Ok(ref frame) = first {
                    let cc = encoder_config(&config, frame.size);
                    if let Ok(encoder) = NativeGpuEncoder::new(cc.clone(), &frame.device()?) {
                        let source = GpuSource(probe.unwrap());
                        return run_frames(
                            source,
                            Some(first.unwrap()),
                            (encoder, cc),
                            &config,
                            sink,
                            &control,
                            ProducerStats {
                                path: "D3D11 same-device".into(),
                                ..Default::default()
                            },
                        );
                    }
                }
            }
            drop(probe);
            if control.cancelled() {
                return Err(RenderError::Closed);
            }
            if config.path == CapturePath::Gpu {
                return gpu_producer(id, &config, sink, &control);
            }
            return cpu_producer(
                &config,
                sink,
                &control,
                Some("same-device GPU initialization unavailable".into()),
            );
        }
        if config.path == CapturePath::Gpu {
            return Err(RenderError::Invalid(
                "GPU capture requires a Windows monitor source".into(),
            ));
        }
        cpu_producer(&config, sink, &control, None)
    })();
    let result = match result {
        Err(RenderError::Closed) if control.cancelled() => Ok(ProducerStats::default()),
        other => other,
    };
    match &result {
        Ok(_) => sink.finish(),
        Err(e) => sink.fail("producer", e.to_string()),
    }
    result
}

/// One short capture and encoding measurement. The timing includes capture
/// availability and encoding, but excludes decoding and presentation.
#[derive(Clone, Debug)]
pub struct CalibrationSample {
    pub path: CapturePath,
    pub choice: EncoderChoice,
    pub encoder: String,
    pub encoded_fps: f64,
    pub processing_ms: f64,
    pub failure: Option<String>,
}

pub struct Calibration {
    pub config: ProducerConfig,
    pub samples: Vec<CalibrationSample>,
}

struct DiscardSink;
impl EncodedSink for DiscardSink {
    fn send(&mut self, _: StreamPacket) -> Result<Delivery> {
        Ok(Delivery::Accepted)
    }
    fn finish(&mut self) {}
    fn fail(&mut self, _: &'static str, _: String) {}
}

fn best_sample(samples: &[CalibrationSample], target_fps: u32) -> Option<usize> {
    let target = f64::from(target_fps) * 0.9;
    samples
        .iter()
        .enumerate()
        .filter(|(_, s)| s.failure.is_none() && s.encoded_fps > 0.0 && s.processing_ms.is_finite())
        .min_by(|(_, a), (_, b)| {
            let a_sustains = a.encoded_fps >= target;
            let b_sustains = b.encoded_fps >= target;
            b_sustains.cmp(&a_sustains).then_with(|| {
                if a_sustains && b_sustains {
                    a.processing_ms.total_cmp(&b.processing_ms)
                } else {
                    b.encoded_fps
                        .total_cmp(&a.encoded_fps)
                        .then_with(|| a.processing_ms.total_cmp(&b.processing_ms))
                }
            })
        })
        .map(|(index, _)| index)
}

/// Measure candidate paths sequentially before starting a stream. Use moving
/// desktop content and a short duration. The returned configuration retains
/// the original stream duration. No packets leave the process.
pub fn calibrate(
    config: &ProducerConfig,
    duration: Duration,
    control: &StreamControl,
) -> Result<Calibration> {
    config.validate()?;
    if !(Duration::from_millis(250)..=Duration::from_secs(3)).contains(&duration) {
        return Err(RenderError::Invalid(
            "calibration duration must be 250 ms to 3 s".into(),
        ));
    }
    let candidates = {
        #[cfg(windows)]
        {
            if matches!(config.source, CaptureSource::Monitor(_)) {
                vec![
                    (CapturePath::Gpu, EncoderChoice::Auto),
                    (
                        CapturePath::Cpu,
                        EncoderChoice::Explicit(EncoderKind::Nvenc),
                    ),
                    (CapturePath::Cpu, EncoderChoice::Auto),
                ]
            } else {
                vec![(CapturePath::Cpu, EncoderChoice::Auto)]
            }
        }
        #[cfg(not(windows))]
        {
            vec![(CapturePath::Cpu, EncoderChoice::Auto)]
        }
    };
    let mut samples: Vec<CalibrationSample> = Vec::new();
    for (path, choice) in candidates {
        if control.cancelled() {
            return Err(RenderError::Closed);
        }
        // CPU auto selects NVENC first on Windows, so avoid repeating a
        // successful NVENC probe.
        if choice == EncoderChoice::Auto
            && path == CapturePath::Cpu
            && samples.iter().any(|s| {
                s.path == CapturePath::Cpu
                    && s.choice == EncoderChoice::Explicit(EncoderKind::Nvenc)
                    && s.failure.is_none()
            })
        {
            continue;
        }
        let mut trial = config.clone();
        trial.path = path;
        trial.encoder = choice;
        trial.duration = Some(duration);
        let sample = match run_producer(trial, &mut DiscardSink, control.clone()) {
            Ok(stats) if stats.encoded >= 3 && !stats.elapsed.is_zero() => CalibrationSample {
                path,
                choice,
                encoder: stats.encoder,
                encoded_fps: stats.encoded as f64 / stats.elapsed.as_secs_f64(),
                processing_ms: stats.capture.summary().mean_ms + stats.encode.summary().mean_ms,
                failure: None,
            },
            Ok(_) => CalibrationSample {
                path,
                choice,
                encoder: String::new(),
                encoded_fps: 0.0,
                processing_ms: 0.0,
                failure: Some("too few source updates for calibration".into()),
            },
            Err(error) => CalibrationSample {
                path,
                choice,
                encoder: String::new(),
                encoded_fps: 0.0,
                processing_ms: 0.0,
                failure: Some(error.to_string()),
            },
        };
        samples.push(sample);
    }
    if control.cancelled() {
        return Err(RenderError::Closed);
    }
    let index = best_sample(&samples, config.fps).ok_or_else(|| RenderError::Stream {
        stage: "calibration",
        detail: format!("no path produced enough frames: {samples:?}"),
    })?;
    let mut selected = config.clone();
    selected.path = samples[index].path;
    selected.encoder = samples[index].choice;
    Ok(Calibration {
        config: selected,
        samples,
    })
}

#[cfg(windows)]
struct GpuSourceBorrow<'a>(&'a mut GpuCaptureSession);
#[cfg(windows)]
impl Source<GpuFrame> for GpuSourceBorrow<'_> {
    fn next(&mut self, timeout: Duration, _: &StreamControl) -> Result<Option<GpuFrame>> {
        Ok(self.0.next_frame(timeout)?)
    }
}

#[derive(Clone)]
struct DecodeMeta {
    cursor: Option<Cursor>,
    cursor_space: Size,
    captured_at: Option<Instant>,
}

/// Decodes and presents on the calling thread. This keeps D3D11 surfaces on
/// their owning presentation thread until their GPU work has been submitted.
pub struct Consumer {
    backend: DecoderBackend,
    software_fallback: bool,
    decoder: Option<NativeDecoder>,
    config: Option<StreamConfig>,
    pending: BTreeMap<u64, DecodeMeta>,
    control: StreamControl,
    stats: ConsumerStats,
}

impl Consumer {
    pub fn new(backend: DecoderBackend, control: StreamControl) -> Self {
        Self {
            backend,
            software_fallback: false,
            decoder: None,
            config: None,
            pending: BTreeMap::new(),
            control,
            stats: ConsumerStats::default(),
        }
    }

    pub fn stats(&self) -> &ConsumerStats {
        &self.stats
    }
    pub fn frame_size(&self) -> Option<Size> {
        self.config.as_ref().map(|c| c.codec.size)
    }

    fn configure(&mut self, config: StreamConfig) -> Result<()> {
        let changed = self
            .config
            .as_ref()
            .is_none_or(|old| old.codec != config.codec);
        if changed {
            let backend = if self.software_fallback {
                DecoderBackend::Software
            } else {
                self.backend
            };
            self.decoder = Some(NativeDecoder::new(config.codec.clone(), backend)?);
            self.pending.clear();
        }
        self.config = Some(config);
        Ok(())
    }

    fn recover(&mut self) -> Result<()> {
        self.pending.clear();
        if let Some(decoder) = &mut self.decoder {
            decoder.discontinuity();
        }
        self.control.request_keyframe();
        self.stats.discontinuities += 1;
        if self.backend == DecoderBackend::Auto
            && !self.software_fallback
            && let Some(config) = &self.config
        {
            self.decoder = Some(NativeDecoder::new(
                config.codec.clone(),
                DecoderBackend::Software,
            )?);
            self.software_fallback = true;
        }
        Ok(())
    }

    fn drain_decoded(&mut self, mut renderer: Option<&mut NativeRenderer>) -> Result<()> {
        loop {
            let decoded = match self.decoder.as_mut().expect("configured decoder").receive() {
                Ok(Some(frame)) => frame,
                Ok(None) => break,
                Err(_) => {
                    self.stats.dropped += 1;
                    self.recover()?;
                    break;
                }
            };
            let (time, latency) = match &decoded {
                NativeDecodedFrame::Cpu(frame) => (frame.frame.timestamp, frame.decode_latency),
                #[cfg(windows)]
                NativeDecodedFrame::D3d11(frame) => (frame.timestamp, frame.decode_latency),
            };
            let meta = self
                .pending
                .remove(&time.0)
                .ok_or_else(|| RenderError::Stream {
                    stage: "decode",
                    detail: "missing decoded frame metadata".into(),
                })?;
            self.stats.decoded += 1;
            self.stats.decode.record(latency);
            let cursor = meta.cursor.as_ref().map(|cursor| CursorView {
                cursor,
                space: meta.cursor_space,
            });
            if let Some(view) = renderer.as_deref_mut() {
                let presentation = match &decoded {
                    NativeDecodedFrame::Cpu(frame) => view.present(&frame.frame, cursor)?,
                    #[cfg(windows)]
                    NativeDecodedFrame::D3d11(frame) => view.present_gpu(frame, cursor)?,
                };
                self.stats.presented += 1;
                self.stats.present.record(presentation.submit_latency);
            }
            if let Some(captured) = meta.captured_at {
                self.stats.end_to_end.record(captured.elapsed());
            }
        }
        Ok(())
    }

    /// Returns false after an explicit end event. Queue waiting, codec
    /// processing and native submission are measured separately.
    pub fn process(
        &mut self,
        event: StreamEvent,
        mut renderer: Option<&mut NativeRenderer>,
    ) -> Result<bool> {
        match event {
            StreamEvent::Configuration(config) => self.configure(config)?,
            StreamEvent::Discontinuity => {
                self.pending.clear();
                if let Some(decoder) = &mut self.decoder {
                    decoder.discontinuity();
                }
                self.stats.discontinuities += 1;
            }
            StreamEvent::Failure { stage, detail } => {
                return Err(RenderError::Stream { stage, detail });
            }
            StreamEvent::End => {
                if self.decoder.is_some() {
                    let finish = self.decoder.as_mut().unwrap().finish();
                    if let Err(e) = finish {
                        if !matches!(e, MediaError::Backpressure) {
                            return Err(e.into());
                        }
                        self.drain_decoded(renderer.as_deref_mut())?;
                        self.decoder.as_mut().unwrap().finish()?;
                    }
                    self.drain_decoded(renderer)?;
                }
                return Ok(false);
            }
            StreamEvent::Packet(packet) => {
                if let Some(queued) = packet.produced_at {
                    self.stats.queue.record(queued.elapsed());
                }
                let Some(decoder) = self.decoder.as_mut() else {
                    self.stats.dropped += 1;
                    self.control.request_keyframe();
                    return Ok(true);
                };
                let timestamp = packet.frame.timestamp.0;
                let submitted = decoder.submit(&packet.frame);
                if submitted.is_err() {
                    self.stats.dropped += 1;
                    self.recover()?;
                    return Ok(true);
                }
                self.pending.insert(
                    timestamp,
                    DecodeMeta {
                        cursor: packet.cursor,
                        cursor_space: packet.cursor_space,
                        captured_at: packet.captured_at,
                    },
                );
                self.drain_decoded(renderer)?;
            }
        }
        Ok(true)
    }

    pub fn step<S: EncodedSource>(
        &mut self,
        source: &mut S,
        timeout: Duration,
        renderer: Option<&mut NativeRenderer>,
    ) -> Result<bool> {
        match source.receive(timeout)? {
            Some(event) => self.process(event, renderer),
            None => Ok(true),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calibration_prefers_sustainable_low_latency_then_highest_fps() {
        let sample = |fps, ms| CalibrationSample {
            path: CapturePath::Cpu,
            choice: EncoderChoice::Auto,
            encoder: "test".into(),
            encoded_fps: fps,
            processing_ms: ms,
            failure: None,
        };
        let mut samples = vec![sample(60.0, 15.0), sample(55.0, 8.0), sample(50.0, 3.0)];
        assert_eq!(best_sample(&samples, 60), Some(1));
        samples[0].encoded_fps = 52.0;
        samples[1].encoded_fps = 51.0;
        assert_eq!(best_sample(&samples, 60), Some(0));
        samples[0].failure = Some("failed".into());
        assert_eq!(best_sample(&samples, 60), Some(1));
        assert_eq!(best_sample(&[], 60), None);
    }

    #[test]
    fn cancellation_before_start_ends_without_opening_a_codec() {
        let control = StreamControl::default();
        control.cancel();
        let (mut sink, mut source) = crate::stream::local_channel(2).unwrap();
        let stats = run_producer(
            ProducerConfig {
                source: CaptureSource::Synthetic(Size::new(320, 180).unwrap()),
                output_size: None,
                fps: 60,
                bitrate: 2_000_000,
                encoder: EncoderChoice::Auto,
                path: CapturePath::Cpu,
                duration: None,
            },
            &mut sink,
            control,
        )
        .unwrap();
        assert_eq!(stats.encoded, 0);
        assert!(matches!(
            source.receive(Duration::ZERO).unwrap(),
            Some(StreamEvent::End)
        ));
    }
    #[test]
    fn pacing_handles_jitter_and_stalls() {
        let mut p = Pacer::new(60);
        assert!(p.accept(MediaTime(0)));
        assert!(!p.accept(MediaTime(5_000)));
        assert!(p.accept(MediaTime(16_400)));
        assert!(!p.accept(MediaTime(20_000)));
        assert!(p.accept(MediaTime(1_000_000)));
        assert!(!p.accept(MediaTime(1_001_000)));
    }
    #[test]
    fn latency_percentiles_are_bounded_and_repeatable() {
        let mut l = Latencies::default();
        for n in 1..=100 {
            l.record(Duration::from_millis(n));
        }
        let s = l.summary();
        assert_eq!(s.count, 100);
        assert_eq!(s.mean_ms, 50.5);
        assert_eq!(s.p50_ms, 50.0);
        assert_eq!(s.p95_ms, 95.0);
        assert_eq!(s.p99_ms, 99.0);
    }
    #[test]
    fn synthetic_roundtrip_and_cancel() {
        use crate::stream::local_channel;
        let (mut sink, mut source) = local_channel(3).unwrap();
        let control = StreamControl::default();
        let producer_control = control.clone();
        let worker = std::thread::spawn(move || {
            run_producer(
                ProducerConfig {
                    source: CaptureSource::Synthetic(Size::new(160, 90).unwrap()),
                    output_size: None,
                    fps: 30,
                    bitrate: 1_000_000,
                    encoder: EncoderChoice::Explicit(EncoderKind::X264),
                    path: CapturePath::Cpu,
                    duration: Some(Duration::from_millis(500)),
                },
                &mut sink,
                producer_control,
            )
        });
        let mut consumer = Consumer::new(DecoderBackend::Software, control.clone());
        while consumer
            .step(&mut source, Duration::from_secs(2), None)
            .unwrap()
        {
            if consumer.stats.decoded >= 3 {
                control.cancel();
            }
        }
        let stats = worker.join().unwrap().unwrap();
        assert!(stats.encoded >= 3);
        assert!(consumer.stats.decoded >= 3);
        assert_eq!(consumer.stats.presented, 0);
    }
}
