use super::*;
use relay_clipboard::{Activation, Representation, Snapshot, Update};
use relay_media::{
    Decoder, DecoderBackend, Encoder, EncoderChoice, EncoderConfig, EncoderKind, MediaTime,
    RawFrame, Size,
};
use tokio::time::timeout;

#[test]
fn gamepad_preflight_only_runs_after_both_peers_consent() {
    for (version, host, peer) in [
        (DESKTOP_PROTOCOL_VERSION, true, true),
        (GAMEPAD_PROTOCOL_VERSION, false, true),
        (GAMEPAD_PROTOCOL_VERSION, true, false),
    ] {
        assert!(
            preflight_gamepad(version, host, peer, || { Err("driver unavailable".into()) }).is_ok()
        );
    }
    assert!(
        preflight_gamepad(GAMEPAD_PROTOCOL_VERSION, true, true, || {
            Err("driver unavailable".into())
        })
        .is_err()
    );
}

#[test]
fn local_file_selections_are_queued_as_one_bounded_operation() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let paths = vec![temp.path().join("one.txt"), temp.path().join("two.txt")];
    let mut desktop = Desktop::new()?;
    let (tx, mut rx) = mpsc::channel(1);
    desktop.outgoing = Some(tx);
    assert!(desktop.send_files(paths.clone()).is_err());
    {
        let mut state = desktop.state.lock().unwrap();
        state.phase = "connected".into();
        state.files = true;
    }
    assert!(desktop.send_files(Vec::new()).is_err());
    assert!(desktop.send_files(vec!["relative.txt".into()]).is_err());
    assert!(
        desktop
            .send_files(vec![paths[0].clone(); MAX_FILE_SELECTION + 1])
            .is_err()
    );
    desktop.send_files(paths.clone())?;
    assert!(desktop.send_files(paths.clone()).is_err());
    let intent = rx.try_recv()?;
    assert_eq!(intent.paths, paths);
    assert!(!intent.clipboard);
    assert!(rx.try_recv().is_err());
    Ok(())
}

#[test]
fn desktop_session_rejects_peers_without_paste_approval() -> Result<()> {
    let mut offer = Offer {
        version: DESKTOP_PROTOCOL_VERSION,
        host: true,
        control: false,
        clipboard: true,
        files: true,
        clipboard_files: true,
        audio: false,
        microphone: false,
        audio_quality: AudioQuality::Standard,
        width: 1280,
        height: 720,
        display: "test".into(),
        decode_codecs: 1,
    };
    assert!(validate_peer_offer(&offer, false).is_ok());
    assert!(validate_peer_offer(&offer, true).is_err());
    for version in [4, 7, 10] {
        offer.version = version;
        assert!(validate_peer_offer(&offer, false).is_err());
    }
    offer.version = DESKTOP_PROTOCOL_VERSION;
    for codecs in [0, 2, 8, 255] {
        offer.decode_codecs = codecs;
        assert!(validate_peer_offer(&offer, false).is_err());
    }
    for codecs in [1, 3, 5, 7] {
        offer.decode_codecs = codecs;
        assert!(validate_peer_offer(&offer, false).is_ok());
    }
    Ok(())
}

#[test]
fn persistent_desktop_reuses_identity_and_rejects_unpaired_peers() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let mut desktop = Desktop::paired(directory.path().to_owned())?;
    let fingerprint = desktop.status()?.fingerprint;
    let mut reopened = Desktop::paired(directory.path().to_owned())?;
    assert_eq!(fingerprint, reopened.status()?.fingerprint);
    let result = desktop.start(Request {
        keep_available: false,
        host: false,
        address: "127.0.0.1:51821".parse()?,
        peer: "b".repeat(64),
        display: "missing".into(),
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
    });
    assert!(result.unwrap_err().to_string().contains("Pair this device"));
    Ok(())
}

#[tokio::test]
async fn revocation_ends_a_persistent_session_watch() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let store = TrustStore::open(TrustStore::in_directory(directory.path()))?;
    let peer = "b".repeat(64);
    store.add(relay_pairing::TrustedDevice {
        device_id: peer.clone(),
        name: "Controller".into(),
        os: "windows".into(),
        tls_cert_pem: String::new(),
        endpoint_hint: None,
        manual_endpoint: false,
        paired_at_ms: 0,
        protocol_version: relay_protocol::PROTOCOL_VERSION,
    })?;
    let revoke = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        store.remove(&peer)
    };
    let (result, removed) = timeout(5 * SECOND, async {
        tokio::join!(
            watch_trust(Some(directory.path().to_owned()), &peer),
            revoke
        )
    })
    .await?;
    assert!(removed?);
    assert!(result.unwrap_err().to_string().contains("revoked"));
    Ok(())
}

#[test]
fn stopping_a_finished_session_is_safe() -> Result<()> {
    let mut desktop = Desktop::new()?;
    let (tx, rx) = oneshot::channel();
    drop(rx);
    desktop.stop = Some(tx);
    desktop.stop()?;
    desktop.stop()?;
    Ok(())
}

pub(super) async fn peers() -> Result<(wire::Channels, wire::Channels, String, String)> {
    let a = DeviceIdentity::generate()?;
    let b = DeviceIdentity::generate()?;
    let (tx, rx) = oneshot::channel();
    let host = wire::connect(
        &a,
        b.device_id(),
        "127.0.0.1:0".parse()?,
        true,
        Some(b.cert_der()),
        |addr| tx.send(addr).unwrap(),
    );
    let client = async {
        wire::connect(
            &b,
            a.device_id(),
            rx.await?,
            false,
            Some(a.cert_der()),
            |_| {},
        )
        .await
    };
    let (h, c) = timeout(5 * SECOND, async { tokio::try_join!(host, client) }).await??;
    Ok((h, c, a.device_id().into(), b.device_id().into()))
}

#[tokio::test]
async fn interruption_reconnects_to_the_same_pinned_peer() -> Result<()> {
    let host_id = DeviceIdentity::generate()?;
    let client_id = DeviceIdentity::generate()?;
    let mut address: SocketAddr = "127.0.0.1:0".parse()?;
    let mut first_address = None;
    for _ in 0..2 {
        let (ready, mut bound) = mpsc::channel(1);
        let host = async {
            loop {
                let ready = ready.clone();
                let attempt = wire::connect(
                    &host_id,
                    client_id.device_id(),
                    address,
                    true,
                    Some(client_id.cert_der()),
                    move |addr| {
                        let _ = ready.try_send(addr);
                    },
                )
                .await;
                let busy = attempt.as_ref().err().is_some_and(|error| {
                    matches!(
                        error.downcast_ref::<relay_transport::TransportError>(),
                        Some(relay_transport::TransportError::Endpoint(io))
                            if io.kind() == std::io::ErrorKind::AddrInUse
                    )
                });
                if !busy {
                    break attempt;
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        };
        let client = async {
            let addr = bound.recv().await.ok_or("Host did not bind")?;
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>((
                addr,
                wire::connect(
                    &client_id,
                    host_id.device_id(),
                    addr,
                    false,
                    Some(host_id.cert_der()),
                    |_| {},
                )
                .await?,
            ))
        };
        let (host, (addr, client)) =
            timeout(10 * SECOND, async { tokio::try_join!(host, client) }).await??;
        if let Some(first) = first_address {
            assert_eq!(addr, first);
        } else {
            first_address = Some(addr);
        }
        address = addr;
        host.connection
            .close(2u32.into(), b"Connection interrupted");
        let reason = timeout(5 * SECOND, client.connection.closed()).await?;
        assert!(retryable(Some(&reason), &Interrupted));
        assert!(!retryable(
            Some(&reason),
            &InputStopped("Emergency release".into())
        ));
        drop((host, client));
    }
    Ok(())
}

#[test]
fn only_recoverable_interruptions_are_retried() {
    assert!(retryable(None, &Interrupted));
    assert!(retryable(None, &DisplayChanged));
    assert!(!retryable(
        Some(&quinn::ConnectionError::LocallyClosed),
        &DisplayChanged
    ));
    assert!(retryable(
        Some(&quinn::ConnectionError::TimedOut),
        &Interrupted
    ));
    assert!(retryable(
        Some(&quinn::ConnectionError::Reset),
        &Interrupted
    ));
    assert!(!retryable(None, &InputStopped("Emergency release".into())));
    assert!(!retryable(
        Some(&quinn::ConnectionError::TimedOut),
        &InputStopped("Emergency release".into())
    ));
    assert!(!retryable(
        Some(&quinn::ConnectionError::LocallyClosed),
        &Interrupted
    ));
}

#[tokio::test]
async fn stopping_a_session_does_not_trigger_reconnection() -> Result<()> {
    let (host, client, _, _) = peers().await?;
    drop(SessionGuard(host.connection.clone()));
    let reason = timeout(5 * SECOND, client.connection.closed()).await?;
    assert!(matches!(
        reason,
        quinn::ConnectionError::ApplicationClosed(ref close) if close.error_code == 0u32.into()
    ));
    assert!(!retryable(Some(&reason), &Interrupted));
    Ok(())
}

#[tokio::test]
async fn pair_and_exchange() -> Result<()> {
    let (mut h, mut c, a, b) = peers().await?;
    let payload = vec![42u8; 300_000];
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("sample.bin");
    std::fs::write(&path, &payload)?;
    let mut budget = 400_000;
    let (sent, (received, name)) = timeout(10 * SECOND, async {
        tokio::try_join!(
            exchange::upload(&mut h.files.0, path, &a, &b),
            exchange::download(&mut c.files.1, dir.path(), &a, &mut budget)
        )
    })
    .await??;
    assert_eq!(sent, received);
    assert_eq!(std::fs::read(dir.path().join(name))?, payload);
    assert_eq!(budget, 100_000);
    let mut writer = exchange::engine(&b, &a)?;
    let mut reader = exchange::engine(&a, &b)?;
    writer.activate(Activation::RemoteSession)?;
    reader.activate(Activation::RemoteSession)?;
    let clip = Snapshot {
        representations: vec![Representation::Text("Relay ✓".into())],
    };
    let (_, change) = writer.local_change(&clip)?.pop().unwrap();
    send(&mut c.clipboard.0, &change, 8192).await?;
    let received: Update = recv(&mut h.clipboard.1, 8192).await?;
    assert_eq!(
        reader.receive(&b, &received)?.unwrap().hash(8192)?,
        clip.hash(8192)?
    );
    assert!(reader.receive(&b, &received)?.is_none());
    send(&mut c.control.0, &input::Control::Release, 256).await?;
    let release = recv(&mut h.control.1, 256).await?;
    assert!(input::authorize(true, false, false, &release).is_err());
    assert!(input::authorize(false, true, false, &release).is_err());
    input::authorize(true, true, false, &release)?;
    Ok(())
}

#[tokio::test]
async fn audio_channel_carries_decoded_opus_packets() -> Result<()> {
    let (host, controller, _, _) = peers().await?;
    let state: Shared = Arc::new(Mutex::new(Status::default()));
    let (_, clock) = tokio::sync::watch::channel(None);
    let mut sender = audio_codec::Sender::new(
        host.audio.0,
        AudioQuality::Standard,
        Instant::now(),
        &state,
        false,
    )?;
    let mut receiver =
        audio_codec::Receiver::new(controller.audio.1, clock, Default::default(), &state, false)?;
    let packet = vec![0x42; audio::PACKET_BYTES];
    sender.send(&packet).await?;
    let received = timeout(SECOND, receiver.next()).await??;
    assert_eq!(received.len(), packet.len());
    Ok(())
}

#[tokio::test]
async fn rejects_unapproved_controller() -> Result<()> {
    let a = DeviceIdentity::generate()?;
    let b = DeviceIdentity::generate()?;
    let wrong = DeviceIdentity::generate()?;
    let (tx, rx) = oneshot::channel();
    let host = wire::connect(
        &a,
        wrong.device_id(),
        "127.0.0.1:0".parse()?,
        true,
        Some(wrong.cert_der()),
        |addr| tx.send(addr).unwrap(),
    );
    let client = async {
        wire::connect(
            &b,
            a.device_id(),
            rx.await?,
            false,
            Some(a.cert_der()),
            |_| {},
        )
        .await
    };
    timeout(5*SECOND,async{
        tokio::select!{_=host=>panic!("host accepted unauthorized key"),r=client=>assert!(r.is_err())}
    }).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires FFmpeg"]
async fn h264_over_quic() -> Result<()> {
    let (mut h, mut c, _, _) = peers().await?;
    let size = Size::new(320, 180)?;
    let mut enc = Encoder::new(EncoderConfig {
        input_size: size,
        output_size: size,
        fps: 30,
        bitrate: 1_000_000,
        choice: EncoderChoice::Explicit(EncoderKind::X264),
    })?;
    let mut decoder: Option<Decoder> = None;
    for i in 1..=90 {
        enc.submit(RawFrame::new(
            size,
            i,
            MediaTime(i * 33333),
            vec![i as u8; size.bgra_len()?],
        )?)?;
        tokio::time::sleep(Duration::from_millis(32)).await;
        while let Some(packet) = enc.receive(Duration::ZERO)? {
            video::write_frame(&mut h.video.0, relay_media::VideoCodec::H264, &packet).await?;
            let (codec, frame) = timeout(SECOND, video::read_frame(&mut c.video.1, size)).await??;
            assert_eq!(codec, relay_media::VideoCodec::H264);
            if decoder.is_none() {
                decoder = Some(Decoder::new(
                    frame.config.clone().unwrap(),
                    DecoderBackend::Auto,
                )?)
            }
            let d = decoder.as_mut().unwrap();
            d.submit(&frame)?;
            if let Some(decoded) = d.receive(Duration::from_millis(10))? {
                assert_eq!(decoded.frame.size, size);
                return Ok(());
            }
        }
    }
    Err("No frame decoded before flush".into())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires two physical displays, capture permission and FFmpeg"]
async fn physical_loopback() -> Result<()> {
    let displays = relay_media::enumerate_displays()?;
    let (h, c, _, _) = peers().await?;
    let (active, mut ready) = tokio::sync::watch::channel(false);
    let host = Shared::default();
    let viewer = Shared::default();
    let budget = BandwidthBudget::default();
    let result = timeout(45 * SECOND, async {
        tokio::select! {
            r=video::publish(h.video.0,video::Publish {
                display:&displays[0], state:&host, network:None, start:Instant::now(),
                supported:1, profile:VideoProfile::Automatic, budget:&budget, connection:&h.connection,
            })=>r,
            r=video::view(c.video.1,&displays[1],displays[0].size,active,&viewer,None,video::Viewer{supported:1,windowed:false,input:None})=>r,
            r=ready.changed()=>{r?;tokio::task::yield_now().await;Ok(())}
        }
    })
    .await?;
    result?;
    assert!(viewer.lock().unwrap().frames > 0);
    println!(
        "{} → {}",
        host.lock().unwrap().detail,
        viewer.lock().unwrap().detail
    );
    Ok(())
}

#[tokio::test]
async fn video_wire_roundtrips_and_rejects_bad_headers() -> Result<()> {
    let (mut host, mut client, _, _) = peers().await?;
    let size = Size::new(128, 96)?;
    for codec in [
        relay_media::VideoCodec::H264,
        relay_media::VideoCodec::Hevc,
        relay_media::VideoCodec::Av1,
    ] {
        let packet = relay_media::EncodedFrame {
            sequence: 42,
            timestamp: MediaTime(1234),
            decode_timestamp: MediaTime(1234),
            keyframe: true,
            data: vec![1, 2, 3].into(),
            config: Some(relay_media::CodecConfig {
                size,
                parameter_sets: vec![4, 5].into(),
            }),
            encode_latency: Duration::ZERO,
        };
        video::write_frame(&mut host.video.0, codec, &packet).await?;
        let (actual, decoded) =
            timeout(SECOND, video::read_frame(&mut client.video.1, size)).await??;
        assert_eq!(actual, codec);
        assert_eq!(decoded.sequence, 42);
        assert_eq!(decoded.data.as_ref(), &[1, 2, 3]);
        assert_eq!(decoded.config.unwrap().parameter_sets.as_ref(), &[4, 5]);
    }
    for header in [
        (9u8, 0u64, 0u64, false, 0u32, 1u32),
        (0, 0, 0, true, 0, 1),
        (0, 0, 0, false, 1, 1),
        (0, 0, 0, false, 0, 0),
        (0, 0, 0, false, 0, 16 * 1024 * 1024 + 1),
        (0, 0, 0, true, 65537, 1),
    ] {
        send(&mut host.video.0, &header, 64).await?;
        assert!(
            timeout(SECOND, video::read_frame(&mut client.video.1, size))
                .await?
                .is_err()
        );
    }
    Ok(())
}

async fn advanced_over_quic(codec: relay_media::VideoCodec) -> Result<()> {
    let (mut host, mut client, _, _) = peers().await?;
    let size = Size::new(320, 180)?;
    let mut encoder = relay_media::AdvancedEncoder::software(
        EncoderConfig {
            input_size: size,
            output_size: size,
            fps: 30,
            bitrate: 1_000_000,
            choice: EncoderChoice::Explicit(EncoderKind::X264),
        },
        codec,
    )?;
    let mut decoder: Option<Decoder> = None;
    for sequence in 1..=90 {
        encoder.submit(RawFrame::new(
            size,
            sequence,
            MediaTime(sequence * 33333),
            vec![sequence as u8; size.bgra_len()?],
        )?)?;
        tokio::time::sleep(Duration::from_millis(32)).await;
        while let Some(packet) = encoder.receive(Duration::ZERO)? {
            video::write_frame(&mut host.video.0, codec, &packet).await?;
            let (actual, frame) =
                timeout(SECOND, video::read_frame(&mut client.video.1, size)).await??;
            assert_eq!(actual, codec);
            if decoder.is_none() {
                decoder = Some(Decoder::new_for_codec(
                    frame.config.clone().ok_or("missing configuration")?,
                    DecoderBackend::Auto,
                    codec,
                )?);
            }
            let decoder = decoder.as_mut().ok_or("missing decoder")?;
            decoder.submit(&frame)?;
            if let Some(decoded) = decoder.receive(Duration::from_millis(10))? {
                assert_eq!(decoded.frame.size, size);
                return Ok(());
            }
        }
    }
    Err("No advanced frame decoded before flush".into())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires FFmpeg with libx265"]
async fn hevc_over_quic() -> Result<()> {
    advanced_over_quic(relay_media::VideoCodec::Hevc).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires FFmpeg with libaom-av1"]
async fn av1_over_quic() -> Result<()> {
    advanced_over_quic(relay_media::VideoCodec::Av1).await
}

#[test]
fn gamepad_offers_preserve_legacy_framing_and_reject_malformed_extensions() -> Result<()> {
    use bincode::Options;
    let mut offer = Offer {
        version: DESKTOP_PROTOCOL_VERSION,
        host: false,
        control: false,
        clipboard: false,
        files: false,
        clipboard_files: false,
        audio: false,
        microphone: false,
        audio_quality: AudioQuality::Standard,
        width: 1280,
        height: 720,
        display: "screen".into(),
        decode_codecs: 1,
    };
    let legacy = bincode::options().serialize(&offer)?;
    let (decoded, gamepad) = decode_offer(&legacy)?;
    assert_eq!(decoded.version, DESKTOP_PROTOCOL_VERSION);
    assert!(!gamepad);
    let mut trailing = legacy.clone();
    trailing.push(1);
    assert!(decode_offer(&trailing).is_err());

    offer.version = GAMEPAD_PROTOCOL_VERSION;
    let base = bincode::options().serialize(&offer)?;
    assert!(decode_offer(&base).is_err());
    let extended = bincode::options().serialize(&GamepadOffer {
        offer: offer.clone(),
        gamepad: true,
    })?;
    assert_eq!(&extended[..base.len()], base.as_slice());
    assert_eq!(&extended[base.len()..], &[1]);
    let (decoded, gamepad) = decode_offer(&extended)?;
    assert_eq!(decoded.version, GAMEPAD_PROTOCOL_VERSION);
    assert!(gamepad);
    let mut invalid = extended.clone();
    *invalid.last_mut().unwrap() = 2;
    assert!(decode_offer(&invalid).is_err());
    let disabled = bincode::options().serialize(&GamepadOffer {
        offer: offer.clone(),
        gamepad: false,
    })?;
    assert!(!decode_offer(&disabled)?.1);
    offer.version = GAMEPAD_PROTOCOL_VERSION + 1;
    assert!(decode_offer(&bincode::options().serialize(&offer)?).is_err());
    Ok(())
}

#[test]
fn gamepad_authorization_is_independent_and_requires_host_consent() -> Result<()> {
    let pad = input::Control::Gamepad(Some(relay_input::GamepadState::default()));
    assert!(input::authorize(true, false, true, &pad).is_ok());
    assert!(input::authorize(true, true, false, &pad).is_err());
    assert!(input::authorize(false, true, true, &pad).is_err());
    let release = input::Control::Release;
    assert!(input::authorize(true, false, true, &release).is_err());
    assert!(input::authorize(true, true, false, &release).is_ok());
    assert!(input::authorize(true, false, false, &input::Control::Pulse).is_ok());
    let encoded = bincode::serialize(&pad)?;
    let decoded: input::Control = bincode::deserialize(&encoded)?;
    assert!(matches!(decoded, input::Control::Gamepad(Some(_))));
    Ok(())
}

/// Local clock covers raw frame submission, encode, pinned QUIC, decode and
/// presentation submission. No desktop capture, input hooks or scanout timing.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires NVENC, bundled FFmpeg and a temporary synthetic D3D11 window"]
async fn synthetic_interactive_latency() -> Result<()> {
    use relay_render::{NativeRenderer, RenderConfig, WindowMode};
    let (mut host, mut viewer, _, _) = peers().await?;
    let display = relay_media::enumerate_displays()?
        .into_iter()
        .next()
        .ok_or("no display")?;
    let mut config = RenderConfig::new(display);
    config.title = "Relay synthetic latency test".into();
    config.mode = WindowMode::Windowed;
    config.window_size = Some(Size::new(960, 540)?);
    config.vsync = false;
    let mut renderer = NativeRenderer::open(config)?;
    let bounds = renderer.client_bounds()?;
    let size = Size::new(bounds.width, bounds.height)?;
    let mut encoder = Encoder::new(EncoderConfig {
        input_size: size,
        output_size: size,
        fps: 120,
        bitrate: 8_000_000,
        choice: EncoderChoice::Explicit(EncoderKind::Nvenc),
    })?;
    let mut decoder: Option<Decoder> = None;
    let mut tick = tokio::time::interval(Duration::from_secs_f64(1. / 120.));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let _timer = session_timer::SessionTimer::request();
    let mut samples = Vec::new();
    let mut sequence = 0;
    let start = Instant::now();
    while start.elapsed() < 4 * SECOND {
        let encoded = encoder.output_ready()?;
        let decoded = decoder.as_ref().map(Decoder::output_ready).transpose()?;
        tokio::select! {
            _=tick.tick()=>{
                if !renderer.poll()? {return Err("test window closed".into())}
                sequence+=1;
                let mut pixels=vec![48;size.bgra_len()?];
                let x=(sequence as usize*4)%(size.width as usize-32);
                for row in pixels.chunks_exact_mut(size.width as usize*4){row[x*4..(x+32)*4].fill(138);}
                encoder.submit(RawFrame::new(size,sequence,MediaTime::from_duration(start.elapsed()),pixels)?)?;
            }
            _=encoded.notified()=>{}
            _=async { if let Some(signal)=decoded {signal.notified().await} else {std::future::pending().await} }=>{}
        }
        while let Some(packet) = encoder.receive(Duration::ZERO)? {
            let send =
                video::write_frame(&mut host.video.0, relay_media::VideoCodec::H264, &packet);
            let receive = video::read_frame(&mut viewer.video.1, size);
            let (_, (_, frame)) =
                timeout(SECOND, async { tokio::try_join!(send, receive) }).await??;
            if decoder.is_none() {
                decoder = Some(Decoder::new(
                    frame.config.clone().ok_or("missing configuration")?,
                    DecoderBackend::Auto,
                )?);
            }
            let decoder = decoder.as_mut().unwrap();
            timeout(SECOND, async {
                loop {
                    match decoder.submit(&frame) {
                        Ok(()) => return Ok::<_, relay_media::MediaError>(()),
                        Err(relay_media::MediaError::Backpressure) => {
                            tokio::time::sleep(Duration::from_millis(1)).await
                        }
                        Err(err) => return Err(err),
                    }
                }
            })
            .await??;
        }
        if let Some(decoder) = decoder.as_mut() {
            while let Some(frame) = decoder.receive(Duration::ZERO)? {
                renderer.present(&frame.frame, None)?;
                if frame.frame.timestamp.as_duration() >= SECOND {
                    samples.push(
                        start
                            .elapsed()
                            .saturating_sub(frame.frame.timestamp.as_duration()),
                    );
                }
            }
        }
    }
    assert!(samples.len() > 30, "too few steady-state presentations");
    samples.sort_unstable();
    println!(
        "{}x{} synthetic, {} steady-state frames in 3 s, raw to present submission p50 {:?}, p95 {:?}",
        size.width,
        size.height,
        samples.len(),
        samples[samples.len() / 2],
        samples[samples.len() * 95 / 100]
    );
    Ok(())
}
