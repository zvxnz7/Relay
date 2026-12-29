use super::*;
use relay_media::{
    AdvancedEncoder, CodecConfig, Decoder, DecoderBackend, EncodedFrame, Encoder, EncoderChoice,
    EncoderConfig, MediaTime, Size, VideoCodec,
};
use relay_render::{NativeRenderer, RenderConfig, WindowMode};
use tokio::time::{MissedTickBehavior, interval};
const MAX_PACKET: usize = 16 * 1024 * 1024;
const ZERO: Duration = Duration::ZERO;

pub(super) fn coded(size: Size) -> Result<Size> {
    Ok(Size::new(size.width & !1, size.height & !1)?)
}

pub(super) async fn write_frame(
    tx: &mut quinn::SendStream,
    codec: VideoCodec,
    frame: &EncodedFrame,
) -> Result<()> {
    let params = frame
        .config
        .as_ref()
        .map_or(&[][..], |c| c.parameter_sets.as_ref());
    if frame.data.is_empty()
        || frame.data.len() > MAX_PACKET
        || params.len() > 65536
        || frame.keyframe == params.is_empty()
    {
        return Err("Invalid encoded frame".into());
    }
    send(
        tx,
        &(
            codec.wire_id(),
            frame.sequence,
            frame.timestamp.0,
            frame.keyframe,
            params.len() as u32,
            frame.data.len() as u32,
        ),
        64,
    )
    .await?;
    tx.write_all(params).await?;
    tx.write_all(&frame.data).await?;
    Ok(())
}
pub(super) async fn read_frame(
    rx: &mut quinn::RecvStream,
    size: Size,
) -> Result<(VideoCodec, EncodedFrame)> {
    let (codec, sequence, t, keyframe, plen, len): (u8, u64, u64, bool, u32, u32) =
        recv(rx, 64).await?;
    let codec = VideoCodec::from_wire(codec).ok_or("Unknown video codec")?;
    if len == 0 || len as usize > MAX_PACKET || plen > 65536 || keyframe != (plen > 0) {
        return Err("Invalid video header".into());
    }
    let mut params = vec![0; plen as usize];
    let mut data = vec![0; len as usize];
    rx.read_exact(&mut params).await?;
    rx.read_exact(&mut data).await?;
    Ok((
        codec,
        EncodedFrame {
            sequence,
            timestamp: MediaTime(t),
            decode_timestamp: MediaTime(t),
            keyframe,
            data: data.into(),
            config: keyframe.then(|| CodecConfig {
                size,
                parameter_sets: params.into(),
            }),
            encode_latency: ZERO,
        },
    ))
}

enum VideoEncoder {
    H264(Encoder),
    Advanced(VideoCodec, AdvancedEncoder),
}
impl VideoEncoder {
    fn select(config: EncoderConfig, supported: u8, interactive: bool) -> Result<Self> {
        // Prefer low-delay hardware H.264 locally. Do not trade hardware
        // acceleration for a software encoder when newer hardware is available.
        let mut fallback = None;
        if interactive {
            match Encoder::new(config.clone()) {
                Ok(enc) if enc.kind().is_hardware() => return Ok(Self::H264(enc)),
                Ok(enc) => fallback = Some(enc),
                Err(error) => {
                    tracing::debug!(%error,"H.264 unavailable, checking other hardware codecs")
                }
            }
        }
        for codec in [VideoCodec::Av1, VideoCodec::Hevc] {
            if supported & codec.bit() != 0
                && let Ok(encoder) = AdvancedEncoder::hardware(config.clone(), codec)
            {
                return Ok(Self::Advanced(codec, encoder));
            }
        }
        Ok(Self::H264(match fallback {
            Some(enc) => enc,
            None => Encoder::new(config)?,
        }))
    }
    fn output_ready(&self) -> Result<Arc<tokio::sync::Notify>> {
        Ok(match self {
            Self::H264(e) => e.output_ready()?,
            Self::Advanced(_, e) => e.output_ready()?,
        })
    }
    fn codec(&self) -> VideoCodec {
        match self {
            Self::H264(_) => VideoCodec::H264,
            Self::Advanced(codec, _) => *codec,
        }
    }
    fn name(&self) -> &'static str {
        match self {
            Self::H264(e) => e.kind().name(),
            Self::Advanced(_, e) => e.name(),
        }
    }
    fn submit(&mut self, frame: relay_media::RawFrame) -> Result<()> {
        match self {
            Self::H264(e) => e.submit(frame)?,
            Self::Advanced(_, e) => e.submit(frame)?,
        };
        Ok(())
    }
    fn receive(&mut self) -> Result<Option<EncodedFrame>> {
        Ok(match self {
            Self::H264(e) => e.receive(ZERO)?,
            Self::Advanced(_, e) => e.receive(ZERO)?,
        })
    }
    fn set_bitrate(&mut self, rate: u32) -> Result<()> {
        match self {
            Self::H264(e) => e.set_bitrate(rate)?,
            Self::Advanced(_, e) => e.set_bitrate(rate)?,
        };
        Ok(())
    }
}

fn smooth_ms(previous: Option<f64>, elapsed: Duration) -> Option<f64> {
    let sample = elapsed.as_secs_f64() * 1000.;
    Some(previous.map_or(sample, |old| old + (sample - old) * 0.125))
}

struct FrameRate {
    since: Instant,
    count: u32,
}

impl FrameRate {
    fn new() -> Self {
        Self {
            since: Instant::now(),
            count: 0,
        }
    }

    fn sample(&mut self, now: Instant) -> Option<u32> {
        self.count += 1;
        let elapsed = now.duration_since(self.since);
        if elapsed < SECOND {
            return None;
        }
        let fps = (f64::from(self.count) / elapsed.as_secs_f64()).round() as u32;
        self.count = 0;
        self.since = now;
        Some(fps)
    }
}

pub(super) struct Publish<'a> {
    pub display: &'a Display,
    pub state: &'a Shared,
    pub network: Option<&'a super::wire::Network>,
    pub start: Instant,
    pub supported: u8,
    pub profile: super::VideoProfile,
    pub budget: &'a super::BandwidthBudget,
    pub connection: &'a quinn::Connection,
}

pub async fn publish(mut tx: quinn::SendStream, context: Publish<'_>) -> Result<()> {
    let Publish {
        display,
        state,
        network,
        start,
        supported,
        profile,
        budget,
        connection,
    } = context;
    let direct = network.is_none();
    let (fps, target, weight) = profile.capture_settings(display.size, display.refresh_hz, direct);
    let lease = budget.reserve(target, weight)?;
    let mut bitrate = lease.limit()?;
    let config = EncoderConfig {
        input_size: display.size,
        output_size: coded(display.size)?,
        fps,
        bitrate,
        choice: EncoderChoice::Auto,
    };
    let mut encoder = tokio::task::spawn_blocking(move || {
        VideoEncoder::select(
            config,
            supported,
            direct && (fps > 60 || profile == super::VideoProfile::Automatic),
        )
    })
    .await??;
    let fps = if matches!(&encoder,VideoEncoder::H264(enc) if !enc.kind().is_hardware()) {
        fps.min(60)
    } else {
        fps
    };
    let mut capture = relay_media::open_capture(&display.id)?;
    // The interval owns pacing. A second DXGI limiter can defer fresh frames by a tick.
    let mut adaptive = super::adaptive::AdaptiveRate::new(target);
    let mut cadence = adaptive.cadence(fps, bitrate);
    let mut tick = interval(Duration::from_secs_f64(1.0 / f64::from(cadence)));
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut latest = None;
    let mut seq = 0;
    let mut last_packet = Instant::now();
    let mut tail = 0;
    let mut last_submit = Instant::now();
    let mut last_sample = Instant::now();
    let mut rate = FrameRate::new();
    update(state, |s| {
        s.video_bitrate = Some(bitrate);
        s.capture_target_fps = Some(cadence);
        s.video_fps = None;
    });
    loop {
        // Send completed frames immediately, without advancing the capture clock.
        let signal = encoder.output_ready()?;
        let capture_due = tokio::select! {
            _ = tick.tick() => true,
            _ = signal.notified() => false,
        };
        if capture_due {
            if last_sample.elapsed() >= 2 * SECOND {
                last_sample = Instant::now();
                let (path, rtt) = network
                    .map(|network| {
                        let path = network.stats();
                        (path.kind, path.rtt_ms)
                    })
                    .unwrap_or_else(|| {
                        ("direct".into(), Some(connection.rtt().as_millis() as u64))
                    });
                adaptive.observe(&path, rtt);
                let next_rate = adaptive.target().min(lease.limit()?);
                let next_cadence = adaptive.cadence(fps, next_rate);
                if next_cadence != cadence {
                    cadence = next_cadence;
                    let period = Duration::from_secs_f64(1.0 / f64::from(cadence));
                    tick = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
                    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
                    update(state, |s| s.capture_target_fps = Some(cadence));
                }
                if next_rate != bitrate {
                    encoder.set_bitrate(next_rate)?;
                    bitrate = next_rate;
                    update(state, |s| s.video_bitrate = Some(bitrate));
                }
            }
            let changed = if let Some(frame) = capture.next_frame(Duration::from_millis(1))? {
                if frame.size != display.size {
                    return Err(super::DisplayChanged.into());
                }
                latest = Some(frame.with_cursor_composited());
                true
            } else {
                false
            };
            if should_submit(changed, &mut tail, last_submit.elapsed())
                && let Some(frame) = &mut latest
            {
                seq += 1;
                frame.sequence = seq;
                frame.timestamp = MediaTime::from_duration(start.elapsed());
                encoder.submit(frame.clone())?;
                last_submit = Instant::now();
            }
        }
        while let Some(frame) = encoder.receive()? {
            tokio::time::timeout(2 * SECOND, write_frame(&mut tx, encoder.codec(), &frame))
                .await
                .map_err(|_| super::Interrupted)??;
            last_packet = Instant::now();
            update(state, |s| {
                s.frames += 1;
                s.encode_ms = smooth_ms(s.encode_ms, frame.encode_latency);
                if let Some(fps) = rate.sample(last_packet) {
                    s.video_fps = Some(fps);
                }
                if s.frames == 1 {
                    s.detail = format!("Sharing · {} · {}", encoder.codec().name(), encoder.name());
                }
            });
        }
        if last_packet.elapsed() > 10 * SECOND {
            return Err("No encoded video. Check display capture and FFmpeg.".into());
        }
    }
}
pub(super) struct Viewer {
    pub supported: u8,
    pub windowed: bool,
    pub input: Option<mpsc::Sender<Option<relay_input::InputKind>>>,
}
pub(super) async fn view(
    mut rx: quinn::RecvStream,
    display: &Display,
    size: Size,
    active: tokio::sync::watch::Sender<bool>,
    state: &Shared,
    clock: Option<tokio::sync::watch::Sender<Option<(MediaTime, Instant)>>>,
    viewer: Viewer,
) -> Result<()> {
    let Viewer {
        supported,
        windowed,
        input,
    } = viewer;
    let size = coded(size)?;
    let mut config = RenderConfig::new(display.clone());
    config.mode = if windowed {
        WindowMode::Windowed
    } else {
        WindowMode::Borderless
    };
    if windowed {
        let scale = (display.bounds.width as f64 * 0.8 / size.width as f64)
            .min(display.bounds.height as f64 * 0.8 / size.height as f64)
            .min(1.0);
        config.window_size = Some(Size::new(
            (size.width as f64 * scale).max(1.) as u32,
            (size.height as f64 * scale).max(1.) as u32,
        )?);
    }
    #[cfg(windows)]
    let mut events = relay_render::WindowInput::default();
    config.vsync = false;
    let mut renderer = NativeRenderer::open(config)?;
    let mut decoder: Option<Decoder> = None;
    let mut rate = FrameRate::new();
    update(state, |s| s.video_fps = None);
    let mut selected = None;
    let mut tick = interval(Duration::from_millis(if input.is_some() { 2 } else { 8 }));
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut last = Instant::now();
    let mut pending = None;
    let mut newest = None;
    loop {
        let next = read_frame(&mut rx, size);
        tokio::pin!(next);
        loop {
            let signal = decoder.as_ref().map(Decoder::output_ready).transpose()?;
            // Keep the read future pinned across wakeups. Dropping a partial
            // QUIC read would lose the frame boundary.
            tokio::select! {
                packet = &mut next, if pending.is_none() => {
                    let (codec, frame) = packet?;
                    accept_codec(&mut selected, supported, codec)?;
                    if decoder.is_none() {
                        let config = frame.config.clone().ok_or("Missing video configuration")?;
                        decoder = Some(Decoder::new_for_codec(config, DecoderBackend::Auto, codec)?);
                    }
                    pending = Some(frame);
                }
                _ = async {
                    if let Some(signal) = signal {
                        signal.notified().await;
                    } else {
                        std::future::pending::<()>().await;
                    }
                } => {}
                _ = tokio::time::sleep(Duration::from_millis(1)), if newest.is_some() => {}
                _ = tick.tick() => {
                    #[cfg(windows)]
                    if let Some(sender)=input.as_ref().filter(|_| *active.borrow()) {
                        if !renderer.poll_window(&mut events,size)? {return Ok(())}
                        for event in events.drain(){sender.try_send(event).map_err(|_|InputStopped("Window input queue unavailable".into()))?;}
                    } else if !renderer.poll()? {return Ok(())}
                    #[cfg(not(windows))]
                    if !renderer.poll()? {return Ok(())}
                    if !windowed && renderer.client_bounds()? != display.bounds {return Err(super::DisplayChanged.into())}
                    if last.elapsed() > if *active.borrow(){2*SECOND}else{30*SECOND}{return Err(super::Interrupted.into())}
                }
            }
            let Some(decoder) = &mut decoder else {
                continue;
            };
            while let Some(decoded) = decoder.receive(ZERO)? {
                newest = Some(decoded)
            }
            if newest.is_some() && windowed {
                let bounds = renderer.client_bounds()?;
                if bounds.width == 0 || bounds.height == 0 {
                    last = Instant::now();
                    newest = None;
                }
            }
            // Only raw frames may be replaced. Keep reading the ordered
            // stream and servicing controls when the compositor is busy.
            if let Some(decoded) = newest.as_ref()
                && let Some(presentation) = renderer.try_present(&decoded.frame)?
            {
                let frame = &decoded.frame;
                last = Instant::now();
                if let Some(clock) = &clock {
                    clock.send_replace(Some((frame.timestamp, last)));
                }
                if !*active.borrow() {
                    active.send(true)?;
                }
                update(state, |s| {
                    s.frames += 1;
                    s.decode_ms = smooth_ms(s.decode_ms, decoded.decode_latency);
                    s.present_ms = smooth_ms(s.present_ms, presentation.submit_latency);
                    if let Some(fps) = rate.sample(last) {
                        s.video_fps = Some(fps);
                    }
                    if s.frames == 1 {
                        s.detail = format!("Viewing · {}", selected.map_or("video", |c| c.name()));
                    }
                });
                newest = None;
            }
            // Only advance to the next read once this packet has been
            // accepted, preserving dependencies under decoder backpressure.
            if let Some(frame) = pending.as_ref() {
                match decoder.submit(frame) {
                    Ok(()) => {
                        pending = None;
                        break;
                    }
                    Err(relay_media::MediaError::Backpressure) => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
    }
}

fn accept_codec(selected: &mut Option<VideoCodec>, supported: u8, codec: VideoCodec) -> Result<()> {
    if supported & codec.bit() == 0 || selected.is_some_and(|previous| previous != codec) {
        return Err("Host selected an unsupported or changing video codec".into());
    }
    *selected = Some(codec);
    Ok(())
}

// Flush the last interaction through both codec parsers before going idle.
fn should_submit(changed: bool, tail: &mut u8, elapsed: Duration) -> bool {
    if changed {
        *tail = 2;
    } else if *tail > 0 {
        *tail -= 1;
    } else {
        return elapsed >= Duration::from_millis(125);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flushes_bursts_then_returns_to_idle() {
        let mut tail = 0;
        for changed in [true, false, true, false, false] {
            assert!(super::should_submit(
                changed,
                &mut tail,
                std::time::Duration::ZERO
            ));
        }
        assert!(!super::should_submit(
            false,
            &mut tail,
            std::time::Duration::from_millis(124)
        ));
        assert!(super::should_submit(
            false,
            &mut tail,
            std::time::Duration::from_millis(125)
        ));
    }

    #[test]
    fn frame_rate_uses_elapsed_time_and_resets() {
        let mut rate = FrameRate::new();
        let start = rate.since;
        for _ in 0..59 {
            assert_eq!(rate.sample(start), None);
        }
        assert_eq!(rate.sample(start + SECOND), Some(60));
        assert_eq!(rate.sample(start + SECOND * 2), Some(1));
    }
    #[test]
    fn rejects_unadvertised_and_changing_codecs() {
        let mut selected = None;
        assert!(accept_codec(&mut selected, 1, VideoCodec::Hevc).is_err());
        assert_eq!(selected, None);
        accept_codec(&mut selected, 3, VideoCodec::Hevc).unwrap();
        accept_codec(&mut selected, 3, VideoCodec::Hevc).unwrap();
        assert!(accept_codec(&mut selected, 3, VideoCodec::H264).is_err());
    }
}
