use clap::Parser;
use relay_media::{
    CaptureSession, Decoder, DecoderBackend, DisplayId, EncodedFrame, Encoder, EncoderChoice,
    EncoderConfig, EncoderKind, MediaError, MediaTime, RawFrame, Size, enumerate_displays,
    list_encoders, open_capture, open_wayland_capture, probe_encoder,
};
use std::{
    collections::HashSet,
    fs::OpenOptions,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

#[derive(Parser, Debug)]
#[command(about = "Standalone Relay capture and H.264 demonstration")]
struct Args {
    /// List displays available to the native X11 or DXGI backend.
    #[arg(long)]
    list_displays: bool,
    /// List encoders compiled into FFmpeg.
    #[arg(long)]
    list_encoders: bool,
    /// Probe listed encoders with one small frame. Use with --list-encoders.
    #[arg(long, requires = "list_encoders")]
    probe: bool,
    /// Display index or exact display ID.
    #[arg(long, default_value = "0", conflicts_with_all = ["synthetic", "portal"])]
    monitor: String,
    /// Request a Wayland monitor through the desktop portal.
    #[arg(long, conflicts_with = "synthetic")]
    portal: bool,
    /// Generate a moving test pattern without accessing the desktop.
    #[arg(long)]
    synthetic: bool,
    /// Output width. Defaults to the selected display width, rounded down to even.
    #[arg(long, requires = "height")]
    width: Option<u32>,
    /// Output height. Defaults to the selected display height, rounded down to even.
    #[arg(long, requires = "width")]
    height: Option<u32>,
    #[arg(long, default_value_t = 60)]
    fps: u32,
    /// Target bitrate in bits per second.
    #[arg(long, default_value_t = 12_000_000)]
    bitrate: u32,
    /// auto, h264_nvenc, h264_qsv, h264_amf, h264_mf, h264_vaapi, or libx264.
    #[arg(long, default_value = "auto")]
    encoder: String,
    /// Capture duration in seconds.
    #[arg(long, default_value_t = 3.0)]
    duration: f64,
    /// Write an H.264 elementary stream or fragmented MP4 when the extension is .mp4.
    #[arg(long, default_value = "relay-capture.mp4")]
    output: PathBuf,
    /// Allow replacing an existing output file.
    #[arg(long)]
    overwrite: bool,
    /// Decode the output locally and measure decode latency.
    #[arg(long)]
    decode: bool,
    /// Decoder backend for --decode, one of software, auto, d3d11va, or vaapi.
    #[arg(long, default_value = "software")]
    decoder: String,
    /// Show a live ffplay window. Requires ffplay on PATH.
    #[arg(long)]
    preview: bool,
    /// Exclude a separately captured cursor from the video.
    #[arg(long)]
    no_cursor: bool,
    /// Sample NVIDIA device-wide utilization with nvidia-smi.
    #[arg(long)]
    gpu_stats: bool,
}

type DemoResult<T> = Result<T, Box<dyn std::error::Error>>;

struct Resources {
    system: System,
    last: Instant,
    cpu_integral: f64,
    sampled_seconds: f64,
    peak_memory: u64,
    gpu: Vec<String>,
}

impl Resources {
    fn new() -> Self {
        let mut s = Self {
            system: System::new(),
            last: Instant::now(),
            cpu_integral: 0.0,
            sampled_seconds: 0.0,
            peak_memory: 0,
            gpu: Vec::new(),
        };
        s.refresh(false, true);
        s
    }

    fn refresh(&mut self, gpu: bool, warmup: bool) {
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_cpu()
                .with_memory()
                .without_tasks(),
        );
        let root = Pid::from_u32(std::process::id());
        let mut descendants = HashSet::from([root]);
        loop {
            let before = descendants.len();
            for (pid, process) in self.system.processes() {
                if process.parent().is_some_and(|p| descendants.contains(&p)) {
                    descendants.insert(*pid);
                }
            }
            if before == descendants.len() {
                break;
            }
        }
        let (cpu, memory) = descendants
            .iter()
            .filter_map(|p| self.system.process(*p))
            .fold((0.0f64, 0u64), |(cpu, mem), p| {
                (cpu + f64::from(p.cpu_usage()), mem + p.memory())
            });
        self.peak_memory = self.peak_memory.max(memory);
        let now = Instant::now();
        let seconds = now.duration_since(self.last).as_secs_f64();
        if !warmup && seconds >= 0.2 {
            self.cpu_integral += cpu * seconds;
            self.sampled_seconds += seconds;
        }
        self.last = now;
        if gpu
            && let Ok(output) = Command::new("nvidia-smi")
                .args([
                    "--query-gpu=name,utilization.gpu,utilization.encoder,memory.used",
                    "--format=csv,noheader,nounits",
                ])
                .output()
            && output.status.success()
        {
            self.gpu
                .push(String::from_utf8_lossy(&output.stdout).trim().to_owned());
        }
    }
}

struct Preview {
    child: Child,
    stdin: Option<ChildStdin>,
}

impl Preview {
    fn open() -> DemoResult<Self> {
        let mut child = Command::new("ffplay")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-flags",
                "low_delay",
                "-framedrop",
                "-probesize",
                "32",
                "-analyzeduration",
                "0",
                "-f",
                "h264",
                "-i",
                "pipe:0",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()?;
        let stdin = child.stdin.take();
        Ok(Self { child, stdin })
    }
    fn write(&mut self, frame: &EncodedFrame) -> DemoResult<()> {
        self.stdin
            .as_mut()
            .ok_or("preview is closed")?
            .write_all(&frame.data)?;
        Ok(())
    }
}
impl Drop for Preview {
    fn drop(&mut self) {
        self.stdin.take();
        // The preview belongs to this demo. Avoid waiting indefinitely for a closed window.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct VideoOutput {
    writer: Option<BufWriter<Box<dyn Write>>>,
    muxer: Option<Child>,
}

impl VideoOutput {
    fn open(path: &Path, overwrite: bool, fps: u32) -> DemoResult<Self> {
        let file = if overwrite {
            OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(path)?
        } else {
            OpenOptions::new().write(true).create_new(true).open(path)?
        };
        let mp4 = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"));
        let (writer, muxer): (Box<dyn Write>, Option<Child>) = if mp4 {
            let mut child =
                Command::new(std::env::var_os("RELAY_FFMPEG").unwrap_or_else(|| "ffmpeg".into()))
                    .args([
                        "-hide_banner",
                        "-loglevel",
                        "error",
                        "-nostdin",
                        "-fflags",
                        "+genpts",
                        "-framerate",
                        &fps.to_string(),
                        "-f",
                        "h264",
                        "-i",
                        "pipe:0",
                        "-c:v",
                        "copy",
                        "-movflags",
                        "+empty_moov+default_base_moof+frag_keyframe",
                        "-f",
                        "mp4",
                        "pipe:1",
                    ])
                    .stdin(Stdio::piped())
                    .stdout(Stdio::from(file))
                    .stderr(Stdio::inherit())
                    .spawn()?;
            let stdin = child.stdin.take().ok_or("missing muxer stdin")?;
            (Box::new(stdin), Some(child))
        } else {
            (Box::new(file), None)
        };
        Ok(Self {
            writer: Some(BufWriter::new(writer)),
            muxer,
        })
    }

    fn finish(&mut self) -> DemoResult<()> {
        if let Some(mut writer) = self.writer.take() {
            writer.flush()?;
        }
        if let Some(mut muxer) = self.muxer.take()
            && !muxer.wait()?.success()
        {
            return Err("FFmpeg MP4 muxer failed".into());
        }
        Ok(())
    }
}

impl Write for VideoOutput {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.writer.as_mut().expect("output is open").write(data)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.writer.as_mut().expect("output is open").flush()
    }
}

impl Drop for VideoOutput {
    fn drop(&mut self) {
        self.writer.take();
        if let Some(mut child) = self.muxer.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[derive(Default)]
struct Measurements {
    captured: u64,
    capture_ns: u128,
    capture_samples: u64,
    decoded: u64,
    decode_ns: u128,
    repeated: u64,
    skipped_ticks: u64,
    interruptions: u64,
    source_skipped: u64,
    source_age_ns: u128,
    source_age_samples: u64,
    masked: u64,
}

fn record_capture(frame: &RawFrame, m: &mut Measurements) {
    m.captured += 1;
    m.source_skipped += u64::from(frame.source_frames_skipped);
    m.masked += u64::from(frame.protected_content_masked);
    if let Some(t) = frame.source_age {
        m.source_age_ns += t.as_nanos();
        m.source_age_samples += 1;
    }
    if let Some(t) = frame.capture_latency {
        m.capture_ns += t.as_nanos();
        m.capture_samples += 1;
    }
}

fn drain_decoder(decoder: &mut Decoder, m: &mut Measurements, timeout: Duration) -> DemoResult<()> {
    let mut wait = timeout;
    while let Some(frame) = decoder.receive(wait)? {
        m.decoded += 1;
        m.decode_ns += frame.decode_latency.as_nanos();
        wait = Duration::ZERO;
    }
    Ok(())
}

fn handle_packet(
    packet: EncodedFrame,
    writer: &mut VideoOutput,
    preview: &mut Option<Preview>,
    decoder: &mut Option<Decoder>,
    backend: Option<DecoderBackend>,
    m: &mut Measurements,
) -> DemoResult<()> {
    writer.write_all(&packet.data)?;
    if let Some(preview) = preview {
        preview.write(&packet)?;
    }
    if let Some(backend) = backend {
        if decoder.is_none() {
            let config = packet
                .config
                .clone()
                .ok_or("first encoded frame has no decoder configuration")?;
            *decoder = Some(Decoder::new(config, backend)?);
        }
        let decoder = decoder.as_mut().unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match decoder.submit(&packet) {
                Ok(()) => break,
                Err(MediaError::Backpressure) if Instant::now() < deadline => {
                    drain_decoder(decoder, m, Duration::from_millis(20))?;
                }
                Err(e) => return Err(e.into()),
            }
        }
        drain_decoder(decoder, m, Duration::ZERO)?;
    }
    Ok(())
}

fn pattern(size: Size, sequence: u64, timestamp: MediaTime, base: &[u8]) -> DemoResult<RawFrame> {
    let mut pixels = base.to_vec();
    let width = size.width as usize;
    let height = size.height as usize;
    let side = 64.min(width).min(height);
    let x = (sequence as usize * 7) % (width - side + 1);
    let y = (sequence as usize * 3) % (height - side + 1);
    for row in y..y + side {
        for col in x..x + side {
            let p = (row * width + col) * 4;
            pixels[p..p + 4].copy_from_slice(&[255, 255, 255, 255]);
        }
    }
    Ok(RawFrame::new(size, sequence, timestamp, pixels)?)
}

fn pattern_base(size: Size) -> DemoResult<Vec<u8>> {
    let mut pixels = vec![0; size.bgra_len()?];
    for (i, p) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let x = i % size.width as usize;
        let y = i / size.width as usize;
        p.copy_from_slice(&[
            (x & 255) as u8,
            (y & 255) as u8,
            (((x / 8) ^ (y / 8)) & 255) as u8,
            255,
        ]);
    }
    Ok(pixels)
}

fn run(args: Args) -> DemoResult<()> {
    if args.list_displays {
        for (i, d) in enumerate_displays()?.iter().enumerate() {
            println!(
                "{i}: {} | {} | {}x{} at {},{} | {:?} Hz | {}",
                d.id.0,
                d.name,
                d.size.width,
                d.size.height,
                d.bounds.x,
                d.bounds.y,
                d.refresh_hz,
                d.adapter
            );
        }
        return Ok(());
    }
    if args.list_encoders {
        for info in list_encoders()? {
            let status = if !info.compiled {
                "not compiled".into()
            } else if args.probe {
                // Some hardware encoders reject 128-pixel dimensions.
                let size = Size::new(256, 256)?;
                let config = EncoderConfig {
                    input_size: size,
                    output_size: size,
                    fps: 30,
                    bitrate: 1_000_000,
                    choice: EncoderChoice::Explicit(info.kind),
                };
                match probe_encoder(info.kind, &config) {
                    Ok(()) => "probe succeeded".into(),
                    Err(e) => format!("probe failed: {e}"),
                }
            } else {
                "compiled, runtime unverified".into()
            };
            println!(
                "{} ({}) {status}",
                info.kind,
                if info.kind.is_hardware() {
                    "hardware candidate"
                } else {
                    "software"
                }
            );
        }
        return Ok(());
    }
    if !(1..=240).contains(&args.fps)
        || !args.duration.is_finite()
        || !(0.1..=3600.0).contains(&args.duration)
    {
        return Err("fps must be 1..=240 and duration must be 0.1..=3600 seconds".into());
    }
    let backend = match args.decoder.as_str() {
        "software" => DecoderBackend::Software,
        "auto" => DecoderBackend::Auto,
        "d3d11va" => DecoderBackend::D3d11va,
        "vaapi" => DecoderBackend::Vaapi,
        _ => return Err("decoder must be software, auto, d3d11va, or vaapi".into()),
    };
    let backend = args.decode.then_some(backend);
    let requested = match (args.width, args.height) {
        (Some(w), Some(h)) => Some(Size::new(w, h)?),
        _ => None,
    };
    let mut capture: Option<Box<dyn CaptureSession>> = None;
    let mut first = None;
    let input_size = if args.synthetic {
        requested.unwrap_or(Size::new(1280, 720)?)
    } else {
        let display = if args.portal {
            let size = requested.unwrap_or(Size::new(1920, 1080)?);
            let (display, session) = open_wayland_capture(size, args.fps)?;
            capture = Some(session);
            display
        } else {
            let displays = enumerate_displays()?;
            let display = args
                .monitor
                .parse::<usize>()
                .ok()
                .and_then(|i| displays.get(i))
                .or_else(|| {
                    displays
                        .iter()
                        .find(|d| d.id == DisplayId(args.monitor.clone()))
                })
                .ok_or("selected display was not found")?
                .clone();
            capture = Some(open_capture(&display.id)?);
            display
        };
        println!("Capture source {} ({})", display.name, display.id.0);
        let deadline = Instant::now() + Duration::from_secs(5);
        while first.is_none() && Instant::now() < deadline {
            first = capture
                .as_mut()
                .unwrap()
                .next_frame(Duration::from_millis(100))?;
        }
        let frame = first
            .as_ref()
            .ok_or("no frame received within five seconds")?;
        frame.size
    };
    let output_size = requested.unwrap_or(Size {
        width: input_size.width & !1,
        height: input_size.height & !1,
    });
    let choice = if args.encoder == "auto" {
        EncoderChoice::Auto
    } else {
        EncoderChoice::Explicit(args.encoder.parse::<EncoderKind>()?)
    };
    let config = EncoderConfig {
        input_size,
        output_size,
        fps: args.fps,
        bitrate: args.bitrate,
        choice,
    };
    config.validate()?;
    let mut encoder = Encoder::new(config)?;
    println!(
        "Encoder {} | {}x{} -> {}x{} | {} fps | {} bps",
        encoder.kind(),
        input_size.width,
        input_size.height,
        output_size.width,
        output_size.height,
        args.fps,
        args.bitrate
    );
    let mut writer = VideoOutput::open(&args.output, args.overwrite, args.fps)?;
    let mut preview = if args.preview {
        Some(Preview::open()?)
    } else {
        None
    };
    let mut decoder = None;
    let base = if args.synthetic {
        Some(pattern_base(input_size)?)
    } else {
        None
    };
    let mut m = Measurements::default();
    if let Some(frame) = &first {
        record_capture(frame, &mut m);
    }
    let mut resources = Resources::new();
    let start = Instant::now();
    let duration = Duration::from_secs_f64(args.duration);
    let interval = Duration::from_secs_f64(1.0 / f64::from(args.fps));
    let mut next = start;
    let mut sample_at = start + Duration::from_secs(1);
    let mut sequence = 0u64;
    let mut cached = first.map(|frame| {
        if args.no_cursor {
            frame
        } else {
            frame.with_cursor_composited()
        }
    });
    let mut fresh = cached.is_some();
    while start.elapsed() < duration {
        let remaining = next.saturating_duration_since(Instant::now());
        if !remaining.is_zero() {
            thread::sleep(remaining);
        }
        if let Some(session) = capture.as_mut() {
            // Acquire the latest update at the requested cadence. DXGI and XDamage
            // retain updates while the caller waits, avoiding excess readbacks.
            match session.next_frame(Duration::ZERO) {
                Ok(Some(frame)) => {
                    record_capture(&frame, &mut m);
                    cached = Some(if args.no_cursor {
                        frame
                    } else {
                        frame.with_cursor_composited()
                    });
                    fresh = true;
                }
                Ok(None) => {}
                Err(e) => {
                    m.interruptions += 1;
                    if m.interruptions > 30 {
                        return Err(e.into());
                    }
                    eprintln!("Capture interrupted, retrying: {e}");
                    thread::sleep(Duration::from_millis(100));
                    continue;
                }
            }
        }
        let timestamp = MediaTime::from_duration(start.elapsed());
        let mut frame = if let Some(base) = &base {
            let frame = pattern(input_size, sequence, timestamp, base)?;
            record_capture(&frame, &mut m);
            frame
        } else if let Some(frame) = cached.clone() {
            if !fresh {
                m.repeated += 1;
            }
            frame
        } else {
            continue;
        };
        fresh = false;
        if frame.size != encoder.config().input_size {
            let mut config = encoder.config().clone();
            config.input_size = frame.size;
            encoder.reconfigure(config)?;
            eprintln!(
                "Capture size changed to {}x{}",
                frame.size.width, frame.size.height
            );
        }
        frame.sequence = sequence;
        frame.timestamp = timestamp;
        encoder.submit(frame)?;
        sequence += 1;
        while let Some(packet) = encoder.receive(Duration::ZERO)? {
            handle_packet(
                packet,
                &mut writer,
                &mut preview,
                &mut decoder,
                backend,
                &mut m,
            )?;
        }
        if let Some(decoder) = &mut decoder {
            drain_decoder(decoder, &mut m, Duration::ZERO)?;
        }
        if Instant::now() >= sample_at {
            resources.refresh(args.gpu_stats, false);
            sample_at = Instant::now() + Duration::from_secs(1);
        }
        next += interval;
        if Instant::now() > next + interval {
            m.skipped_ticks += 1;
            next = Instant::now() + interval;
        }
    }
    let capture_seconds = start.elapsed().as_secs_f64();
    if let Some(session) = &mut capture {
        session.stop();
    }
    encoder.finish();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(packet) = encoder.receive(Duration::from_millis(100))? {
            handle_packet(
                packet,
                &mut writer,
                &mut preview,
                &mut decoder,
                backend,
                &mut m,
            )?;
        } else if encoder.is_finished() {
            break;
        }
        if Instant::now() > deadline {
            return Err("encoder flush timed out".into());
        }
    }
    if let Some(decoder) = &mut decoder {
        decoder.finish();
        while !decoder.is_finished() {
            drain_decoder(decoder, &mut m, Duration::from_millis(100))?;
            if Instant::now() > deadline {
                return Err("decoder flush timed out".into());
            }
        }
        drain_decoder(decoder, &mut m, Duration::ZERO)?;
    }
    writer.finish()?;
    resources.refresh(args.gpu_stats, false);
    let stats = encoder.stats();
    let ms = |ns: u128, count: u64| {
        if count == 0 {
            0.0
        } else {
            ns as f64 / count as f64 / 1_000_000.0
        }
    };
    println!("Measured capture interval: {capture_seconds:.3}s");
    println!(
        "Captured {} ({:.2} updates/s), repeated {}, skipped ticks {}, interruptions {}",
        m.captured,
        m.captured as f64 / capture_seconds,
        m.repeated,
        m.skipped_ticks,
        m.interruptions
    );
    println!(
        "Encoded {} ({:.2} frames/s), queue/restart drops {}, {:.3} Mbit/s",
        stats.encoded,
        stats.encoded as f64 / capture_seconds,
        stats.dropped,
        stats.bytes as f64 * 8.0 / capture_seconds / 1_000_000.0
    );
    println!(
        "Mean capture surface processing {:.3} ms ({} samples), encode {:.3} ms (submission to packet)",
        ms(m.capture_ns, m.capture_samples),
        m.capture_samples,
        stats.total_encode_latency.as_secs_f64() * 1000.0 / stats.encoded.max(1) as f64
    );
    println!(
        "OS accumulated updates {}, masked samples {}, mean source age {:.3} ms ({} samples)",
        m.source_skipped,
        m.masked,
        ms(m.source_age_ns, m.source_age_samples),
        m.source_age_samples
    );
    println!(
        "Decoded {} frames, mean decode {:.3} ms (submission to BGRA)",
        m.decoded,
        ms(m.decode_ns, m.decoded)
    );
    println!(
        "Process tree CPU {:.1}% of one core per 100%, peak summed RSS {:.1} MiB",
        resources.cpu_integral / resources.sampled_seconds.max(0.001),
        resources.peak_memory as f64 / 1048576.0
    );
    if args.gpu_stats {
        for sample in resources.gpu {
            println!("GPU device-wide name, GPU%, encoder%, MiB: {sample}");
        }
    }
    println!("Wrote {}", args.output.display());
    Ok(())
}

fn main() {
    if let Err(error) = run(Args::parse()) {
        eprintln!("relay-media-demo: {error}");
        std::process::exit(1);
    }
}
