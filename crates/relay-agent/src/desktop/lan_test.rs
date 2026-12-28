//! Opt-in interoperability test for an explicitly authorized disposable Xvfb host.
//! No capture, hooks, injection or clipboard access on the controller.
use super::*;
use input::Control;
use relay_clipboard::{Activation, Representation, Snapshot, Update};
use relay_input::{InputEvent, InputKind, KeyCode, NormalizedPoint, State};
use tokio::time::{sleep, timeout};

/// Run only inside an explicitly created private Xvfb display.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires an isolated Xvfb display and FFmpeg"]
async fn isolated_reconnect() -> Result<()> {
    if std::env::var_os("RELAY_TEST_PRIVATE_XVFB").is_none()
        || std::env::var_os("XAUTHORITY").is_none()
    {
        return Err("Run this test only inside a private Xvfb session".into());
    }
    let controller = DeviceIdentity::generate()?;
    let mut host = Desktop::new()?;
    let host_id = host.status()?.fingerprint;
    let display = relay_media::enumerate_displays()?
        .pop()
        .ok_or("Missing private display")?;
    let socket = std::net::UdpSocket::bind("127.0.0.1:0")?;
    let address = socket.local_addr()?;
    drop(socket);
    host.start(Request {
        keep_available: true,
        host: true,
        address,
        peer: controller.device_id().into(),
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
    })?;

    let connect_and_read = || async {
        let mut channels =
            wire::connect(&controller, &host_id, address, false, None, |_| {}).await?;
        send(
            &mut channels.control.0,
            &Offer {
                version: DESKTOP_PROTOCOL_VERSION,
                host: false,
                control: false,
                clipboard: false,
                clipboard_files: false,
                files: false,
                audio: false,
                microphone: false,
                audio_quality: AudioQuality::Standard,
                width: display.size.width,
                height: display.size.height,
                display: "test".into(),
                decode_codecs: 1,
            },
            4096,
        )
        .await?;
        let offer: Offer = recv(&mut channels.control.1, 4096).await?;
        assert!(offer.host && offer.version == DESKTOP_PROTOCOL_VERSION);
        let size = relay_media::Size::new(offer.width, offer.height)?;
        {
            let frame = video::read_frame(&mut channels.video.1, video::coded(size)?);
            tokio::pin!(frame);
            let mut pulse = tokio::time::interval(Duration::from_millis(250));
            loop {
                tokio::select! {
                    frame = &mut frame => {
                        assert!(frame?.1.keyframe);
                        break;
                    }
                    _ = pulse.tick() => send(&mut channels.control.0, &Control::Pulse, 256).await?,
                }
            }
        }
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(channels)
    };
    let first = timeout(20 * SECOND, connect_and_read()).await??;
    first
        .connection
        .close(2u32.into(), b"Connection interrupted");
    drop(first);
    let second = timeout(45 * SECOND, async {
        loop {
            let status = host.status()?;
            if status.phase == "error" {
                return Err(status.detail.into());
            }
            match timeout(3 * SECOND, connect_and_read()).await {
                Ok(Ok(channels)) => {
                    break Ok::<_, Box<dyn std::error::Error + Send + Sync>>(channels);
                }
                _ => sleep(Duration::from_millis(250)).await,
            }
        }
    })
    .await??;
    second.connection.close(0u32.into(), b"Session ended");
    drop(second);
    let third = timeout(45 * SECOND, async {
        loop {
            let status = host.status()?;
            if status.phase == "error" {
                return Err(status.detail.into());
            }
            match timeout(3 * SECOND, connect_and_read()).await {
                Ok(Ok(channels)) => {
                    break Ok::<_, Box<dyn std::error::Error + Send + Sync>>(channels);
                }
                _ => sleep(Duration::from_millis(250)).await,
            }
        }
    })
    .await??;
    host.stop()?;
    let reason = timeout(5 * SECOND, third.connection.closed()).await?;
    assert!(matches!(
        reason,
        quinn::ConnectionError::ApplicationClosed(ref close) if close.error_code == 0u32.into()
    ));
    println!("Private Xvfb session recovered and stopped cleanly");
    Ok(())
}

async fn paired_identity() -> Result<DeviceIdentity> {
    use relay_controller::{ControllerConfig, ControllerRuntime, DeviceCommand};

    let directory = PathBuf::from(std::env::var("RELAY_TEST_CONTROLLER_DIR")?);
    let address = std::env::var("RELAY_TEST_PAIRING_ADDR")?.parse()?;
    let runtime = ControllerRuntime::start(ControllerConfig {
        data_dir: directory.clone(),
        ..Default::default()
    })
    .await?;
    let host = runtime.add_endpoint(address).await?;
    let code = timeout(20 * SECOND, async {
        loop {
            if runtime.send(&host, DeviceCommand::Pair) {
                break;
            }
            sleep(Duration::from_millis(100)).await;
        }
        loop {
            if let Some(code) = runtime
                .devices()
                .into_iter()
                .find(|device| device.device_id == host)
                .and_then(|device| device.pairing_code)
            {
                break code;
            }
            sleep(Duration::from_millis(100)).await;
        }
    })
    .await?;
    println!("Controller pairing code {code}");
    let mut confirmation = String::new();
    std::io::stdin().read_line(&mut confirmation)?;
    if confirmation.trim() != "match" || !runtime.send(&host, DeviceCommand::ConfirmPairing) {
        return Err("Pairing was not confirmed".into());
    }
    timeout(30 * SECOND, async {
        loop {
            if runtime.trust_store().contains(&host) {
                break;
            }
            sleep(Duration::from_millis(100)).await;
        }
    })
    .await?;
    runtime.shutdown().await;
    Ok(DeviceIdentity::load(&directory)?)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires a dedicated Xvfb session and trusted channel for fingerprint exchange"]
async fn isolated_host() -> Result<()> {
    let addr = std::env::var("RELAY_TEST_XVFB_HOST")?.parse()?;
    let paired = std::env::var_os("RELAY_TEST_PAIRED").is_some();
    let id = if paired {
        paired_identity().await?
    } else {
        DeviceIdentity::generate()?
    };
    println!("Test controller {}", id.device_id());
    let mut key = String::new();
    if paired {
        key = std::env::var("RELAY_TEST_HOST_ID")?;
    } else {
        std::io::stdin().read_line(&mut key)?;
    }
    let peer = key.trim();
    if peer.len() != 64 {
        return Err("Missing trusted host key".into());
    }
    let mut c = timeout(
        12 * SECOND,
        wire::connect(&id, peer, addr, false, None, |_| {}),
    )
    .await??;
    let offer = Offer {
        version: DESKTOP_PROTOCOL_VERSION,
        host: false,
        control: true,
        clipboard: true,
        clipboard_files: false,
        files: true,
        audio: false,
        microphone: false,
        audio_quality: AudioQuality::Standard,
        width: 1280,
        height: 720,
        display: "test".into(),
        decode_codecs: 1,
    };
    send(&mut c.control.0, &offer, 4096).await?;
    let host: Offer = recv(&mut c.control.1, 4096).await?;
    assert!(
        host.control
            && host.host
            && host.files
            && host.clipboard
            && host.version == DESKTOP_PROTOCOL_VERSION
    );
    let size = relay_media::Size::new(host.width, host.height)?;
    let screen = relay_media::enumerate_displays()?
        .pop()
        .ok_or("Missing controller display")?;
    let (active, mut ready) = tokio::sync::watch::channel(false);
    let state = Shared::default();
    let mut writer = exchange::engine(id.device_id(), peer)?;
    writer.activate(Activation::RemoteSession)?;
    let exercise = async {
        loop {
            tokio::select! {
                r=ready.changed()=>{r?;break;}
                _=sleep(Duration::from_millis(250))=>send(&mut c.control.0,&Control::Pulse,256).await?,
            }
        }
        println!("Video presented");
        for (i, kind) in [
            InputKind::Absolute(NormalizedPoint { x: 16384, y: 16384 }),
            InputKind::Key {
                key: KeyCode::A,
                state: State::Down,
            },
            InputKind::Key {
                key: KeyCode::A,
                state: State::Up,
            },
        ]
        .into_iter()
        .enumerate()
        {
            send(
                &mut c.control.0,
                &Control::Event(InputEvent {
                    sequence: i as u64 + 1,
                    timestamp_us: i as u64,
                    kind,
                }),
                256,
            )
            .await?;
        }
        send(&mut c.control.0, &Control::Release, 256).await?;
        let clip = Snapshot {
            representations: vec![Representation::Text("relay-xvfb-check".into())],
        };
        let (_, change) = writer.local_change(&clip)?.pop().unwrap();
        send(&mut c.clipboard.0, &change, 8192).await?;
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("relay-check.bin");
        std::fs::write(&path, vec![42u8; 500_000])?;
        let me = id.device_id().to_owned();
        let target = peer.to_owned();
        let offer =
            tokio::task::spawn_blocking(move || exchange::prepare(path, me, target)).await??;
        resumable::send_one(&mut c.files.0, &mut c.receipts.1, offer, None, &state).await?;
        println!("File verified");
        for _ in 0..36 {
            send(&mut c.control.0, &Control::Pulse, 256).await?;
            tokio::select! {
                _=sleep(Duration::from_millis(250))=>{},
                r=recv::<Update>(&mut c.clipboard.1,8192)=>{
                    let r=r?;
                    if let Some(snapshot)=writer.receive(peer,&r)? {
                        let expected=Snapshot{representations:vec![Representation::Text("relay-xvfb-response".into())]};
                        assert_eq!(snapshot.hash(8192)?,expected.hash(8192)?);
                        println!("Clipboard response verified");return Ok(());
                    }
                }
            }
        }
        Err("Missing clipboard response".into())
    };
    let status = async {
        loop {
            if !matches!(
                recv::<Control>(&mut c.control.1, 256).await?,
                Control::Pulse
            ) {
                return Err("Unexpected control".into());
            }
        }
    };
    let result = timeout(30 * SECOND, async {
        tokio::select! {
            r=video::view(c.video.1,&screen,size,active,&state,None,video::Viewer{supported:1,windowed:false,input:None})=>r,
            r=exercise=>r,
            r=status=>r,
        }
    })
    .await?;
    println!("Frames presented {}", state.lock().unwrap().frames);
    result
}
