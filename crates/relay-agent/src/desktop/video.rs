use super::*;
use relay_media::{
    CodecConfig, Decoder, DecoderBackend, EncodedFrame, Encoder, EncoderChoice, EncoderConfig,
    MediaTime, Size,
};
use relay_render::{NativeRenderer, RenderConfig, WindowMode};
use tokio::time::{MissedTickBehavior, interval};
const MAX_PACKET: usize = 16 * 1024 * 1024;
const FRAME: Duration = Duration::from_micros(16667);
const ZERO: Duration = Duration::ZERO;

pub(super) fn coded(size: Size) -> Result<Size> {
    Ok(Size::new(size.width & !1, size.height & !1)?)
}

pub(super) async fn write_frame(tx: &mut quinn::SendStream, frame: &EncodedFrame) -> Result<()> {
    let params = frame
        .config
        .as_ref()
        .map_or(&[][..], |c| c.parameter_sets.as_ref());
    if frame.data.len() > MAX_PACKET || params.len() > 65536 {
        return Err("Encoded frame too large".into());
    }
    send(
        tx,
        &(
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
pub(super) async fn read_frame(rx: &mut quinn::RecvStream, size: Size) -> Result<EncodedFrame> {
    let (sequence, t, keyframe, plen, len): (u64, u64, bool, u32, u32) = recv(rx, 64).await?;
    if len == 0 || len as usize > MAX_PACKET || plen > 65536 || keyframe != (plen > 0) {
        return Err("Invalid video header".into());
    }
    let mut params = vec![0; plen as usize];
    let mut data = vec![0; len as usize];
    rx.read_exact(&mut params).await?;
    rx.read_exact(&mut data).await?;
    Ok(EncodedFrame {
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
    })
}
pub async fn publish(
    mut tx: quinn::SendStream,
    display: &Display,
    state: &Shared,
    network: Option<&super::wire::Network>,
    start: Instant,
) -> Result<()> {
    let config = EncoderConfig {
        input_size: display.size,
        output_size: coded(display.size)?,
        fps: 60,
        bitrate: 12_000_000,
        choice: EncoderChoice::Auto,
    };
    let mut encoder = tokio::task::spawn_blocking(move || Encoder::new(config)).await??;
    let mut capture = relay_media::open_capture(&display.id)?;
    capture.set_frame_rate_limit(60)?;
    let mut tick = interval(FRAME);
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut latest = None;
    let mut seq = 0;
    let mut last_packet = Instant::now();
    let mut adaptive = super::adaptive::AdaptiveRate::default();
    let mut last_sample = Instant::now();
    update(state, |s| s.video_bitrate = Some(12_000_000));
    loop {
        tick.tick().await;
        if last_sample.elapsed() >= 2 * SECOND {
            last_sample = Instant::now();
            if let Some(network) = network {
                let path = network.stats();
                if let Some(bitrate) = adaptive.observe(&path.kind, path.rtt_ms) {
                    encoder.set_bitrate(bitrate)?;
                    update(state, |s| s.video_bitrate = Some(bitrate));
                }
            }
        }
        if let Some(frame) = capture.next_frame(Duration::from_millis(1))? {
            latest = Some(frame.with_cursor_composited());
        }
        // Repeat static frames to flush the H.264 parser and preserve liveness.
        if let Some(frame) = &mut latest {
            seq += 1;
            frame.sequence = seq;
            frame.timestamp = MediaTime::from_duration(start.elapsed());
            encoder.submit(frame.clone())?;
        }
        while let Some(frame) = encoder.receive(ZERO)? {
            tokio::time::timeout(2 * SECOND, write_frame(&mut tx, &frame))
                .await
                .map_err(|_| super::Interrupted)??;
            last_packet = Instant::now();
            update(state, |s| {
                s.frames += 1;
                if s.frames == 1 {
                    s.detail = format!("Sharing · H.264 · {}", encoder.kind().name());
                }
            });
        }
        if last_packet.elapsed() > 10 * SECOND {
            return Err("No encoded video. Check display capture and FFmpeg.".into());
        }
    }
}
pub async fn view(
    mut rx: quinn::RecvStream,
    display: &Display,
    size: Size,
    active: tokio::sync::watch::Sender<bool>,
    state: &Shared,
    clock: Option<tokio::sync::watch::Sender<Option<(MediaTime, Instant)>>>,
) -> Result<()> {
    let size = coded(size)?;
    let mut config = RenderConfig::new(display.clone());
    config.mode = WindowMode::Borderless;
    config.vsync = false;
    let mut renderer = NativeRenderer::open(config)?;
    let mut decoder = None;
    let mut tick = interval(Duration::from_millis(8));
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut last = Instant::now();
    let mut pending = None;
    loop {
        let next = read_frame(&mut rx, size);
        tokio::pin!(next);
        loop {
            tokio::select! {
                packet=&mut next, if pending.is_none()=>{pending=Some(packet?);break}
                _=tick.tick()=>{
                    if !renderer.poll()? {return Ok(())}
                    if renderer.client_bounds()?!=display.bounds{return Err("Display layout changed".into())}
                    if last.elapsed()>if *active.borrow(){2*SECOND}else{30*SECOND}{return Err(super::Interrupted.into())}
                    if let Some(decoder)=&mut decoder {
                        let decoder:&mut Decoder=decoder;
                        let mut newest=None;
                        while let Some(decoded)=decoder.receive(ZERO)?{newest=Some(decoded.frame)}
                        if let Some(frame)=newest {
                            renderer.present(&frame,None)?;
                            if let Some(clock)=&clock {
                                clock.send_replace(Some((frame.timestamp, Instant::now())));
                            }
                            last=Instant::now();
                            if !*active.borrow(){active.send(true)?;}
                            update(state,|s|{s.frames+=1;if s.frames==1{s.detail="Viewing · H.264".into();}});
                        }
                        if let Some(frame)=pending.as_ref(){
                            match decoder.submit(frame){
                                Ok(())=>pending=None,
                                Err(relay_media::MediaError::Backpressure)=>{},
                                Err(e)=>return Err(e.into())
                            }
                        }
                    }
                }
            }
        }
        if decoder.is_none() {
            let config = pending
                .as_ref()
                .and_then(|f| f.config.clone())
                .ok_or("Missing video configuration")?;
            decoder = Some(Decoder::new(config, DecoderBackend::Auto)?);
        }
    }
}
