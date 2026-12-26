use clap::{Parser, ValueEnum};
use relay_input::{
    CaptureEvent, KeyCode, Point, RemoteTarget, RouteAction, State,
    platform::{CaptureMode, CaptureNotice, CaptureOptions, NativeCapture},
};
use relay_media::{
    DecoderBackend, Display, EncoderChoice, EncoderKind, Size, enumerate_displays,
    native_encoder_capabilities,
};
use relay_render::{
    NativeRenderer, RenderConfig, RenderError, Result, ScaleMode, ViewInputRouter, Viewport,
    WindowMode, map_routing,
    pipeline::{
        CapturePath, CaptureSource, Consumer, Latencies, ProducerConfig, calibrate, run_producer,
    },
    stream::{StreamControl, local_channel},
};
use std::{
    fmt::Write as _,
    process::Command,
    sync::mpsc,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

#[derive(Clone, Copy, ValueEnum)]
enum Path {
    Auto,
    Gpu,
    Cpu,
}
#[derive(Clone, Copy, ValueEnum)]
enum Decoder {
    Auto,
    Software,
    D3d11va,
    Vaapi,
}
#[derive(Clone, Copy, ValueEnum, PartialEq, Eq)]
enum Mode {
    Windowed,
    Fullscreen,
}
#[derive(Clone, Copy, ValueEnum)]
enum Scaling {
    Fit,
    Fill,
    Stretch,
    OneToOne,
}
#[derive(Clone, Copy, ValueEnum, PartialEq, Eq)]
enum Input {
    None,
    Simulate,
    Observe,
}

#[derive(Parser)]
#[command(about = "Native Relay capture, H.264, decode and presentation demo")]
struct Args {
    /// Print physical monitors and their identifiers.
    #[arg(long)]
    list_monitors: bool,
    /// Print encoders compiled into the linked FFmpeg libraries.
    #[arg(long)]
    list_encoders: bool,
    /// Source monitor index or synthetic.
    #[arg(long, default_value = "synthetic")]
    source: String,
    /// Physical monitor on which to display the remote view.
    #[arg(long, default_value_t = 0)]
    destination: usize,
    #[arg(long, requires = "height")]
    width: Option<u32>,
    #[arg(long, requires = "width")]
    height: Option<u32>,
    #[arg(long, default_value_t = 60)]
    fps: u32,
    /// Target H.264 bits per second.
    #[arg(long, default_value_t = 12_000_000)]
    bitrate: u32,
    /// auto, h264_nvenc, h264_amf, h264_mf, h264_qsv, h264_vaapi, or libx264.
    #[arg(long, default_value = "auto")]
    encoder: String,
    #[arg(long, value_enum, default_value = "auto")]
    decoder: Decoder,
    #[arg(long, value_enum, default_value = "auto")]
    path: Path,
    /// Measure candidate capture and encoder paths before starting the stream.
    #[arg(long)]
    calibrate: bool,
    /// Duration of each calibration candidate in seconds, from 0.25 to 3.
    #[arg(long, default_value_t = 1.0)]
    calibration_seconds: f64,
    #[arg(long, value_enum, default_value = "windowed")]
    mode: Mode,
    #[arg(long, value_enum, default_value = "fit")]
    scaling: Scaling,
    #[arg(long, default_value_t = 3.0)]
    duration: f64,
    /// Show measured FPS and local latency in the video view.
    #[arg(long)]
    overlay: bool,
    /// Demonstrate routing to a simulated target. Observe opens read-only hooks.
    #[arg(long, value_enum, default_value = "none")]
    input: Input,
    /// Draw a deterministic moving GPU pattern on the source monitor.
    /// This temporarily covers that monitor until the run ends.
    #[arg(long)]
    animate_source: bool,
    /// Decode without creating a presentation window.
    #[arg(long)]
    headless: bool,
    /// Submit without waiting for vertical synchronization.
    #[arg(long)]
    no_vsync: bool,
    /// Sample NVIDIA device-wide utilization and memory with nvidia-smi.
    #[arg(long)]
    gpu_stats: bool,
    /// Write the same final report to this file.
    #[arg(long)]
    report: Option<std::path::PathBuf>,
    /// Request a bitrate change halfway through the run.
    #[arg(long)]
    change_bitrate: Option<u32>,
}

fn resolve_display(displays: &[Display], index: &str) -> Result<Display> {
    let display = index
        .parse::<usize>()
        .ok()
        .and_then(|i| displays.get(i))
        .or_else(|| displays.iter().find(|d| d.id.0 == index));
    display
        .cloned()
        .ok_or_else(|| RenderError::Invalid(format!("unknown monitor {index}")))
}

fn scaling(mode: Scaling) -> ScaleMode {
    match mode {
        Scaling::Fit => ScaleMode::Fit,
        Scaling::Fill => ScaleMode::Fill,
        Scaling::Stretch => ScaleMode::Stretch,
        Scaling::OneToOne => ScaleMode::OneToOne,
    }
}
fn decoder(mode: Decoder) -> DecoderBackend {
    match mode {
        Decoder::Auto => DecoderBackend::Auto,
        Decoder::Software => DecoderBackend::Software,
        Decoder::D3d11va => DecoderBackend::D3d11va,
        Decoder::Vaapi => DecoderBackend::Vaapi,
    }
}
fn encoder(name: &str) -> Result<EncoderChoice> {
    if name == "auto" {
        return Ok(EncoderChoice::Auto);
    }
    name.parse::<EncoderKind>()
        .map(EncoderChoice::Explicit)
        .map_err(Into::into)
}

struct Resources {
    stop: mpsc::Sender<()>,
    worker: JoinHandle<ResourceStats>,
}
#[derive(Default)]
struct ResourceStats {
    cpu_sum: f64,
    samples: u64,
    peak_memory: u64,
    gpu_samples: Vec<(f64, u64, u64)>,
    gpu_error: Option<String>,
}
impl Resources {
    fn start(gpu: bool) -> Self {
        let (stop, rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            let mut stats = ResourceStats::default();
            let mut system = System::new();
            let pid = Pid::from_u32(std::process::id());
            let ids = [pid];
            let mut sample = |stats: &mut ResourceStats, warmup: bool| {
                system.refresh_processes_specifics(
                    ProcessesToUpdate::Some(&ids),
                    true,
                    ProcessRefreshKind::nothing().with_cpu().with_memory(),
                );
                if let Some(p) = system.process(pid) {
                    if !warmup {
                        stats.cpu_sum += f64::from(p.cpu_usage());
                        stats.samples += 1;
                    }
                    stats.peak_memory = stats.peak_memory.max(p.memory());
                }
                if gpu && !warmup && stats.gpu_error.is_none() {
                    let result = Command::new("nvidia-smi")
                        .args([
                            "--query-gpu=utilization.gpu,memory.used,memory.total",
                            "--format=csv,noheader,nounits",
                        ])
                        .output()
                        .map_err(|e| e.to_string())
                        .and_then(|out| {
                            if !out.status.success() {
                                return Err(String::from_utf8_lossy(&out.stderr).into_owned());
                            }
                            let text = String::from_utf8_lossy(&out.stdout);
                            let mut rows = Vec::new();
                            for line in text.lines() {
                                let v: Vec<_> = line.split(',').map(str::trim).collect();
                                if v.len() != 3 {
                                    return Err("invalid nvidia-smi output".into());
                                }
                                rows.push((
                                    v[0].parse::<f64>().map_err(|e| e.to_string())?,
                                    v[1].parse::<u64>().map_err(|e| e.to_string())?,
                                    v[2].parse::<u64>().map_err(|e| e.to_string())?,
                                ));
                            }
                            Ok(rows)
                        });
                    match result {
                        Ok(rows) => stats.gpu_samples.extend(rows),
                        Err(e) => stats.gpu_error = Some(e),
                    }
                }
            };
            sample(&mut stats, true);
            while rx.recv_timeout(Duration::from_millis(750)).is_err() {
                sample(&mut stats, false);
            }
            sample(&mut stats, false);
            stats
        });
        Self { stop, worker }
    }
    fn stop(self) -> ResourceStats {
        let _ = self.stop.send(());
        self.worker.join().unwrap_or_default()
    }
}

fn animation(display: Display, fps: u32, control: StreamControl) -> Result<JoinHandle<Result<()>>> {
    let (ready, wait) = mpsc::channel();
    let handle = thread::spawn(move || {
        let mut config = RenderConfig::new(display);
        config.mode = WindowMode::Borderless;
        config.title = "Relay moving test source".into();
        config.vsync = false;
        let mut view = match NativeRenderer::open(config) {
            Ok(view) => {
                let _ = ready.send(Ok(()));
                view
            }
            Err(e) => {
                let message = e.to_string();
                let _ = ready.send(Err(message));
                return Err(e);
            }
        };
        let period = Duration::from_secs_f64(1.0 / f64::from(fps));
        let mut next = Instant::now();
        let mut tick = 0;
        while !control.cancelled() && view.poll()? {
            view.present_test_pattern(tick)?;
            tick += 1;
            next += period;
            if let Some(wait) = next.checked_duration_since(Instant::now()) {
                thread::sleep(wait);
            } else {
                next = Instant::now();
            }
        }
        if !control.cancelled() {
            control.cancel();
        }
        Ok(())
    });
    wait.recv()
        .map_err(|e| RenderError::Native(e.to_string()))?
        .map_err(RenderError::Native)?;
    Ok(handle)
}

fn report_latency(out: &mut String, name: &str, values: &Latencies) {
    let s = values.summary();
    if s.count == 0 {
        let _ = writeln!(out, "{name}: unavailable");
        return;
    }
    let _ = writeln!(
        out,
        "{name}: n={} mean={:.3}ms p50={:.3}ms p95={:.3}ms p99={:.3}ms",
        s.count, s.mean_ms, s.p50_ms, s.p95_ms, s.p99_ms
    );
}

fn simulate_input(
    displays: &[Display],
    destination: &Display,
    view: &NativeRenderer,
    size: Size,
    scale: ScaleMode,
) -> Result<()> {
    let bounds = view.client_bounds()?;
    let viewport = Viewport::new(size, Size::new(bounds.width, bounds.height)?, scale)?;
    let local = displays
        .iter()
        .find(|d| d.id != destination.id)
        .ok_or_else(|| {
            RenderError::Invalid("input demonstration requires two physical monitors".into())
        })?;
    let initial = Point {
        x: local.bounds.x + (local.bounds.width / 2) as i32,
        y: local.bounds.y + (local.bounds.height / 2) as i32,
    };
    let target = RemoteTarget {
        device_id: "simulated".into(),
        display_id: "view".into(),
        size,
    };
    let mut router = ViewInputRouter::new(displays.to_vec(), &destination.id.0, target, initial)?;
    router.set_viewport(bounds, viewport)?;
    let center = Point {
        x: bounds.x + (bounds.width / 2) as i32,
        y: bounds.y + (bounds.height / 2) as i32,
    };
    let mut actions = 0;
    for event in [
        CaptureEvent::Move(center),
        CaptureEvent::Move(Point {
            x: center.x + 2,
            y: center.y + 2,
        }),
        CaptureEvent::Key {
            key: KeyCode::ShiftLeft,
            state: State::Down,
        },
        CaptureEvent::Move(initial),
        CaptureEvent::Key {
            key: KeyCode::ShiftLeft,
            state: State::Up,
        },
    ] {
        let routed = router.handle(event, bounds, viewport)?;
        actions += routed.actions.len();
    }
    let releases = router.stop().actions.len();
    println!(
        "Simulated input routing | {actions} actions | {releases} shutdown releases | no OS input sent"
    );
    Ok(())
}

fn run(args: Args) -> Result<()> {
    if args.list_encoders {
        for info in native_encoder_capabilities() {
            println!("{} compiled={}", info.kind, info.compiled);
        }
        if !args.list_monitors {
            return Ok(());
        }
    }
    let need_displays = args.list_monitors || args.source != "synthetic" || !args.headless;
    let displays = if need_displays {
        enumerate_displays()?
    } else {
        Vec::new()
    };
    if args.list_monitors {
        for (i, d) in displays.iter().enumerate() {
            println!(
                "{i} {} {} {}x{} at {},{} {:.1}Hz | {}",
                d.id.0,
                d.name,
                d.size.width,
                d.size.height,
                d.bounds.x,
                d.bounds.y,
                d.refresh_hz.unwrap_or(0.0),
                d.adapter
            );
        }
        return Ok(());
    }
    if !args.duration.is_finite()
        || !(0.1..=86400.0).contains(&args.duration)
        || !(1..=240).contains(&args.fps)
    {
        return Err(RenderError::Invalid(
            "duration must be 0.1..=86400 seconds and fps 1..=240".into(),
        ));
    }
    if args.headless && (args.input != Input::None || args.overlay) {
        return Err(RenderError::Invalid(
            "input and overlay require a window".into(),
        ));
    }
    let requested = match (args.width, args.height) {
        (Some(w), Some(h)) => Some(Size::new(w, h)?),
        _ => None,
    };
    let source_display = if args.source == "synthetic" {
        None
    } else {
        Some(resolve_display(&displays, &args.source)?)
    };
    let destination = if args.headless {
        None
    } else {
        Some(
            displays
                .get(args.destination)
                .cloned()
                .ok_or_else(|| RenderError::Invalid("unknown destination monitor".into()))?,
        )
    };
    if let (Some(source), Some(dest)) = (&source_display, &destination)
        && (source.id == dest.id || source.bounds == dest.bounds)
    {
        return Err(RenderError::Invalid(
            "source and destination must be different physical monitors".into(),
        ));
    }
    if args.animate_source && source_display.is_none() {
        return Err(RenderError::Invalid(
            "--animate-source requires a physical source monitor".into(),
        ));
    }
    let source = match &source_display {
        Some(d) => CaptureSource::Monitor(d.id.clone()),
        None => CaptureSource::Synthetic(requested.unwrap_or(Size::new(1920, 1080)?)),
    };
    let mut config = ProducerConfig {
        source,
        output_size: requested,
        fps: args.fps,
        bitrate: args.bitrate,
        encoder: encoder(&args.encoder)?,
        path: match args.path {
            Path::Auto => CapturePath::Auto,
            Path::Gpu => CapturePath::Gpu,
            Path::Cpu => CapturePath::Cpu,
        },
        duration: Some(Duration::from_secs_f64(args.duration)),
    };
    config.validate()?;
    if args.calibrate {
        if args.encoder != "auto" || !matches!(args.path, Path::Auto) {
            return Err(RenderError::Invalid(
                "--calibrate requires automatic encoder and path selection".into(),
            ));
        }
        if !args.calibration_seconds.is_finite()
            || !(0.25..=3.0).contains(&args.calibration_seconds)
        {
            return Err(RenderError::Invalid(
                "calibration duration must be 0.25..=3 seconds".into(),
            ));
        }
        let calibration_control = StreamControl::default();
        let animator = if args.animate_source {
            Some(animation(
                source_display.clone().unwrap(),
                args.fps,
                calibration_control.clone(),
            )?)
        } else {
            None
        };
        let measurement = calibrate(
            &config,
            Duration::from_secs_f64(args.calibration_seconds),
            &calibration_control,
        );
        calibration_control.cancel();
        if let Some(worker) = animator {
            worker
                .join()
                .map_err(|_| RenderError::Native("source animation panicked".into()))??;
        }
        let measurement = measurement?;
        for sample in &measurement.samples {
            println!(
                "Calibration {:?} {}: {:.2} FPS, {:.3} ms capture and encode, error {:?}",
                sample.path,
                sample.encoder,
                sample.encoded_fps,
                sample.processing_ms,
                sample.failure
            );
        }
        config = measurement.config;
        println!("Selected {:?} {:?}", config.path, config.encoder);
    }
    let control = StreamControl::default();
    let mut renderer = if let Some(dest) = destination.clone() {
        let mut rc = RenderConfig::new(dest);
        rc.mode = if args.mode == Mode::Fullscreen {
            WindowMode::Borderless
        } else {
            WindowMode::Windowed
        };
        rc.scaling = scaling(args.scaling);
        rc.vsync = !args.no_vsync;
        Some(NativeRenderer::open(rc)?)
    } else {
        None
    };
    if args.input == Input::Simulate {
        let size = requested
            .or_else(|| source_display.as_ref().map(|d| d.size))
            .unwrap_or(Size {
                width: 1920,
                height: 1080,
            });
        let size = Size::new(size.width & !1, size.height & !1)?;
        simulate_input(
            &displays,
            destination.as_ref().unwrap(),
            renderer.as_ref().unwrap(),
            size,
            scaling(args.scaling),
        )?;
    }
    let mut observed_geometry = None;
    let mut capture = if args.input == Input::Observe {
        let dest = destination.as_ref().unwrap();
        let size = requested
            .or_else(|| source_display.as_ref().map(|d| d.size))
            .unwrap_or(Size {
                width: 1920,
                height: 1080,
            });
        let size = Size::new(size.width & !1, size.height & !1)?;
        let local = displays.iter().find(|d| d.id != dest.id).ok_or_else(|| {
            RenderError::Invalid("input observation requires two monitors".into())
        })?;
        let initial = Point {
            x: local.bounds.x + (local.bounds.width / 2) as i32,
            y: local.bounds.y + (local.bounds.height / 2) as i32,
        };
        let mut router = ViewInputRouter::new(
            displays.clone(),
            &dest.id.0,
            RemoteTarget {
                device_id: "simulated".into(),
                display_id: "view".into(),
                size,
            },
            initial,
        )?;
        let bounds = renderer.as_ref().unwrap().client_bounds()?;
        let viewport = Viewport::new(
            size,
            Size::new(bounds.width, bounds.height)?,
            scaling(args.scaling),
        )?;
        router.set_viewport(bounds, viewport)?;
        observed_geometry = Some((bounds, size));
        Some(NativeCapture::start(
            router.into_native(),
            CaptureOptions {
                mode: CaptureMode::Observe,
                ..Default::default()
            },
        )?)
    } else {
        None
    };
    let control_for_cleanup = control.clone();
    let result = (|| {
        let animator = if args.animate_source {
            Some(animation(
                source_display.clone().unwrap(),
                args.fps,
                control.clone(),
            )?)
        } else {
            None
        };
        let (mut sink, mut source) = local_channel(2)?;
        let producer_control = control.clone();
        let worker = thread::spawn(move || run_producer(config, &mut sink, producer_control));
        let resources = Resources::start(args.gpu_stats);
        let mut consumer = Consumer::new(decoder(args.decoder), control.clone());
        let started = Instant::now();
        let mut next_overlay = started;
        let mut changed_bitrate = false;
        let mut input_actions = 0_u64;
        let consume_result = (|| -> Result<()> {
            loop {
                if let Some(view) = &mut renderer
                    && !view.poll()?
                {
                    control.cancel();
                    break;
                }
                if let Some((bounds, size)) = observed_geometry
                    && (renderer.as_ref().unwrap().client_bounds()? != bounds
                        || consumer.frame_size().is_some_and(|current| current != size))
                {
                    eprintln!("View geometry changed, stopping input observation");
                    control.cancel();
                    break;
                }
                if let Some(hooks) = &mut capture {
                    hooks.heartbeat()?;
                    while let Some(notice) = hooks.receive(Duration::ZERO) {
                        match notice {
                            CaptureNotice::Routing(routing) => {
                                let view = renderer.as_ref().unwrap();
                                let bounds = view.client_bounds()?;
                                if let Some(size) = consumer.frame_size()
                                    && let Ok(client) = Size::new(bounds.width, bounds.height)
                                {
                                    let viewport =
                                        Viewport::new(size, client, scaling(args.scaling))?;
                                    let routed = map_routing(
                                        routing,
                                        destination.as_ref().unwrap().bounds,
                                        bounds,
                                        viewport,
                                    )?;
                                    input_actions += routed.actions.len() as u64;
                                    for action in routed.actions {
                                        if matches!(action, RouteAction::Emergency) {
                                            control.cancel();
                                        }
                                    }
                                }
                            }
                            CaptureNotice::Ended { reason, .. } => {
                                eprintln!("Input observation ended {reason:?}");
                                control.cancel();
                            }
                        }
                    }
                }
                if !changed_bitrate && started.elapsed().as_secs_f64() >= args.duration / 2.0 {
                    if let Some(bitrate) = args.change_bitrate {
                        control.request_bitrate(bitrate)?;
                    }
                    changed_bitrate = true;
                }
                if args.overlay && Instant::now() >= next_overlay {
                    let stats = consumer.stats();
                    let seconds = started.elapsed().as_secs_f64().max(0.001);
                    let text = format!(
                        "FPS {:.1} E2E {:.1} MS",
                        stats.presented as f64 / seconds,
                        stats.end_to_end.summary().mean_ms
                    );
                    if let Some(view) = &mut renderer {
                        view.set_overlay(Some(&text));
                    }
                    next_overlay = Instant::now() + Duration::from_millis(500);
                }
                let visible = renderer
                    .as_ref()
                    .is_some_and(|v| v.client_bounds().is_ok_and(|r| r.width > 0 && r.height > 0));
                let view = if visible { renderer.as_mut() } else { None };
                if !consumer.step(&mut source, Duration::from_millis(10), view)? {
                    break;
                }
            }
            Ok(())
        })();
        control.cancel();
        let producer = worker.join().map_err(|_| RenderError::Stream {
            stage: "producer",
            detail: "thread panicked".into(),
        })?;
        let animation_result = animator
            .map(|h| {
                h.join()
                    .map_err(|_| RenderError::Native("animation thread panicked".into()))
                    .and_then(|r| r)
            })
            .transpose();
        let resources = resources.stop();
        consume_result?;
        animation_result?;
        let p = producer?;
        let c = consumer.stats();
        let seconds = p.elapsed.as_secs_f64().max(0.000001);
        let mut out = String::new();
        let _ = writeln!(
            out,
            "Relay native media report | {:.3}s | path={} encoder={}",
            seconds, p.path, p.encoder
        );
        if let Some(reason) = &p.fallback {
            let _ = writeln!(out, "Fallback: {reason}");
        }
        let _ = writeln!(
            out,
            "Capture {} ({:.2} fps), encode {} ({:.2} fps), decode {} ({:.2} fps), present {} ({:.2} fps)",
            p.captured,
            p.captured as f64 / seconds,
            p.encoded,
            p.encoded as f64 / seconds,
            c.decoded,
            c.decoded as f64 / seconds,
            c.presented,
            c.presented as f64 / seconds
        );
        let _ = writeln!(
            out,
            "Source updates {} | drops capture-rate={} pool={} paced={} codec={} stream={} decoder={} source_skipped={} capture_errors={} discontinuities={}",
            p.source_updates,
            p.capture_rate_drops,
            p.pool_drops,
            p.paced_drops,
            p.codec_drops,
            p.stream_drops,
            c.dropped,
            p.source_skipped,
            p.capture_errors,
            c.discontinuities
        );
        let _ = writeln!(
            out,
            "Bitrate {:.3} Mbit/s | input actions {}",
            p.bytes as f64 * 8.0 / seconds / 1_000_000.0,
            input_actions
        );
        report_latency(&mut out, "Capture processing", &p.capture);
        report_latency(&mut out, "OS source age", &p.source_age);
        report_latency(&mut out, "Encode including conversion", &p.encode);
        report_latency(&mut out, "Stream queue wait", &c.queue);
        report_latency(&mut out, "Decode processing", &c.decode);
        report_latency(&mut out, "Presentation submission", &c.present);
        report_latency(&mut out, "Local capture-ready to submission", &c.end_to_end);
        let _ = writeln!(
            out,
            "Process CPU {:.1}% of one core | peak RSS {:.1} MiB",
            resources.cpu_sum / resources.samples.max(1) as f64,
            resources.peak_memory as f64 / 1_048_576.0
        );
        if !resources.gpu_samples.is_empty() {
            let mean = resources.gpu_samples.iter().map(|s| s.0).sum::<f64>()
                / resources.gpu_samples.len() as f64;
            let peak = resources.gpu_samples.iter().map(|s| s.1).max().unwrap_or(0);
            let total = resources.gpu_samples[0].2;
            let _ = writeln!(
                out,
                "NVIDIA device-wide mean {mean:.1}% | peak {peak} / {total} MiB"
            );
        } else if let Some(e) = resources.gpu_error {
            let _ = writeln!(out, "NVIDIA stats unavailable: {e}");
        }
        if let Some(path) = &args.report {
            std::fs::write(path, &out)?;
        }
        print!("{out}");
        Ok(())
    })();
    control_for_cleanup.cancel();
    if let Some(hooks) = &mut capture {
        let _ = hooks.stop();
    }
    result
}

fn main() {
    if let Err(e) = run(Args::parse()) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
