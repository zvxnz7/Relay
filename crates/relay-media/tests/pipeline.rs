use relay_media::{
    Decoder, DecoderBackend, EncodedFrame, Encoder, EncoderChoice, EncoderConfig, EncoderKind,
    MediaError, MediaTime, RawFrame, Size, enumerate_displays, open_capture,
};
use std::{
    thread,
    time::{Duration, Instant},
};

fn config(size: Size) -> EncoderConfig {
    EncoderConfig {
        input_size: size,
        output_size: size,
        fps: 30,
        bitrate: 1_000_000,
        choice: EncoderChoice::Explicit(EncoderKind::X264),
    }
}

fn frame(size: Size, sequence: u64) -> RawFrame {
    let mut pixels = vec![0; size.bgra_len().unwrap()];
    for (i, p) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        p.copy_from_slice(&[(i % 251) as u8, (sequence * 13) as u8, 120, 255]);
    }
    RawFrame::new(size, sequence, MediaTime(sequence * 33_333), pixels).unwrap()
}

fn finish_encoder(encoder: &mut Encoder) -> Vec<EncodedFrame> {
    encoder.finish();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut frames = Vec::new();
    loop {
        if let Some(frame) = encoder.receive(Duration::from_millis(100)).unwrap() {
            frames.push(frame);
        } else if encoder.is_finished() {
            break;
        }
        assert!(Instant::now() < deadline, "encoder did not finish");
    }
    frames
}

#[test]
#[ignore = "requires FFmpeg with libx264"]
fn software_roundtrip_and_reconfiguration() {
    let size = Size::new(128, 96).unwrap();
    let mut encoder = Encoder::new(config(size)).unwrap();
    let mut packets = Vec::new();
    for sequence in 0..6 {
        encoder.submit(frame(size, sequence)).unwrap();
        thread::sleep(Duration::from_millis(35));
        while let Some(packet) = encoder.receive(Duration::ZERO).unwrap() {
            packets.push(packet);
        }
    }
    packets.extend(finish_encoder(&mut encoder));
    assert!(packets.len() >= 3);
    assert!(packets[0].keyframe);
    assert!(packets[0].config.is_some());
    assert!(packets.windows(2).all(|p| p[0].timestamp < p[1].timestamp));

    let mut decoder =
        Decoder::new(packets[0].config.clone().unwrap(), DecoderBackend::Software).unwrap();
    let mut decoded = Vec::new();
    for packet in &packets {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match decoder.submit(packet) {
                Ok(()) => break,
                Err(MediaError::Backpressure) => {
                    if let Some(frame) = decoder.receive(Duration::from_millis(20)).unwrap() {
                        decoded.push(frame);
                    }
                    assert!(Instant::now() < deadline);
                }
                Err(e) => panic!("decoder submit failed: {e}"),
            }
        }
        while let Some(frame) = decoder.receive(Duration::ZERO).unwrap() {
            decoded.push(frame);
        }
    }
    decoder.finish();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(frame) = decoder.receive(Duration::from_millis(100)).unwrap() {
            decoded.push(frame);
        } else if decoder.is_finished() {
            break;
        }
        assert!(Instant::now() < deadline);
    }
    assert_eq!(decoded.len(), packets.len());
    for (frame, packet) in decoded.iter().zip(&packets) {
        assert_eq!(frame.frame.size, size);
        assert_eq!(frame.frame.timestamp, packet.timestamp);
    }

    encoder.request_keyframe().unwrap();
    encoder.submit(frame(size, 6)).unwrap();
    let forced = finish_encoder(&mut encoder);
    assert_eq!(forced.len(), 1);
    assert!(forced[0].keyframe);
    encoder.set_bitrate(800_000).unwrap();
    let larger = Size::new(160, 120).unwrap();
    encoder.reconfigure(config(larger)).unwrap();
    encoder.submit(frame(larger, 7)).unwrap();
    let changed = finish_encoder(&mut encoder);
    assert_eq!(changed[0].config.as_ref().unwrap().size, larger);
    decoder.submit(&changed[0]).unwrap();
    decoder.finish();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(frame) = decoder.receive(Duration::from_millis(100)).unwrap() {
            assert_eq!(frame.frame.size, larger);
            break;
        }
        assert!(!decoder.is_finished() && Instant::now() < deadline);
    }
}

#[test]
#[ignore = "requires FFmpeg and an accessible NVENC encoder"]
fn nvenc_synthetic_roundtrip() {
    let size = Size::new(640, 360).unwrap();
    let mut config = config(size);
    config.choice = EncoderChoice::Explicit(EncoderKind::Nvenc);
    let mut encoder = Encoder::new(config).unwrap();
    assert_eq!(encoder.kind(), EncoderKind::Nvenc);
    encoder.submit(frame(size, 0)).unwrap();
    let packets = finish_encoder(&mut encoder);
    assert_eq!(packets.len(), 1);
    assert!(packets[0].keyframe);
    let mut decoder =
        Decoder::new(packets[0].config.clone().unwrap(), DecoderBackend::Software).unwrap();
    decoder.submit(&packets[0]).unwrap();
    decoder.finish();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(decoded) = decoder.receive(Duration::from_millis(100)).unwrap() {
            assert_eq!(decoded.frame.size, size);
            assert_eq!(decoded.frame.timestamp, packets[0].timestamp);
            break;
        }
        assert!(!decoder.is_finished() && Instant::now() < deadline);
    }
}

#[test]
#[ignore = "requires an interactive desktop and a native display"]
fn native_capture_lifecycle() {
    let displays = enumerate_displays().unwrap();
    let mut capture = open_capture(&displays[0].id).unwrap();
    // Keep a second output open when available to exercise concurrent sessions.
    let mut second = displays.get(1).map(|d| open_capture(&d.id).unwrap());
    let deadline = Instant::now() + Duration::from_secs(5);
    let frame = loop {
        if let Some(frame) = capture.next_frame(Duration::from_millis(100)).unwrap() {
            break frame;
        }
        assert!(Instant::now() < deadline, "no desktop frame");
    };
    assert_eq!(frame.pixels.len(), frame.size.bgra_len().unwrap());
    if let Some(session) = &mut second {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(frame) = session.next_frame(Duration::from_millis(100)).unwrap() {
                assert_eq!(frame.pixels.len(), frame.size.bgra_len().unwrap());
                break;
            }
            assert!(Instant::now() < deadline, "no frame from second display");
        }
        session.stop();
    }
    capture.stop();
    capture.stop();
    assert!(matches!(
        capture.next_frame(Duration::ZERO),
        Err(MediaError::Closed)
    ));
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires an isolated X11 server and RELAY_TEST_X11_DAMAGE=1"]
fn x11_damage_tracks_window_updates() {
    use x11rb::{
        connection::Connection,
        protocol::xproto::{
            ChangeWindowAttributesAux, ConnectionExt as _, CreateWindowAux, WindowClass,
        },
    };

    if std::env::var("RELAY_TEST_X11_DAMAGE").as_deref() != Ok("1") {
        return;
    }
    let displays = enumerate_displays().unwrap();
    let mut capture = open_capture(&displays[0].id).unwrap();
    capture
        .next_frame(Duration::from_secs(2))
        .unwrap()
        .expect("initial image");
    let (conn, screen) = x11rb::connect(None).unwrap();
    let root = conn.setup().roots[screen].root;
    let window = conn.generate_id().unwrap();
    conn.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        window,
        root,
        10,
        10,
        80,
        80,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new()
            .background_pixel(0x00ff0000)
            .override_redirect(1),
    )
    .unwrap()
    .check()
    .unwrap();
    conn.map_window(window).unwrap().check().unwrap();
    conn.flush().unwrap();
    let check_pixel = |capture: &mut dyn relay_media::CaptureSession, expected: [u8; 3]| {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if let Some(frame) = capture.next_frame(Duration::from_millis(100)).unwrap() {
                let offset = (20 * frame.size.width as usize + 20) * 4;
                if frame.pixels[offset..offset + 3] == expected {
                    break;
                }
            }
            assert!(Instant::now() < deadline, "XDamage update was not captured");
        }
    };
    check_pixel(&mut *capture, [0, 0, 255]);
    conn.change_window_attributes(
        window,
        &ChangeWindowAttributesAux::new().background_pixel(0x0000ff00),
    )
    .unwrap()
    .check()
    .unwrap();
    conn.clear_area(false, window, 0, 0, 0, 0)
        .unwrap()
        .check()
        .unwrap();
    conn.flush().unwrap();
    check_pixel(&mut *capture, [0, 255, 0]);
    conn.destroy_window(window).unwrap().check().unwrap();
    capture.stop();
}
