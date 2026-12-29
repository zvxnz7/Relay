use relay_media::{
    Decoder, DecoderBackend, EncodedFrame, Encoder, EncoderChoice, EncoderConfig, EncoderKind,
    MediaError, MediaTime, RawFrame, Size, enumerate_displays, open_capture,
};
use std::{
    thread,
    time::{Duration, Instant},
};

#[cfg(target_os = "linux")]
fn require_private_xvfb() {
    use std::{
        ffi::OsStr,
        os::{
            fd::AsRawFd,
            linux::net::SocketAddrExt,
            unix::{
                ffi::OsStrExt,
                net::{SocketAddr, UnixStream},
            },
        },
        path::Path,
    };

    fn verify_peer(stream: &UnixStream, authority: &OsStr) -> i32 {
        let mut credentials = std::mem::MaybeUninit::<libc::ucred>::uninit();
        let mut length = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        // SO_PEERCRED is filled by the kernel for the connected Unix socket.
        let result = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                credentials.as_mut_ptr().cast(),
                &mut length,
            )
        };
        assert_eq!(result, 0, "could not verify X11 socket peer");
        assert_eq!(length as usize, std::mem::size_of::<libc::ucred>());
        let credentials = unsafe { credentials.assume_init() };
        assert_eq!(
            credentials.uid,
            unsafe { libc::geteuid() },
            "Xvfb must belong to this user"
        );
        assert!(credentials.pid > 0, "missing X11 server PID");
        let proc = format!("/proc/{}", credentials.pid);
        assert_eq!(
            std::fs::read_to_string(format!("{proc}/comm"))
                .unwrap()
                .trim(),
            "Xvfb"
        );
        let command = std::fs::read(format!("{proc}/cmdline")).unwrap();
        let args: Vec<_> = command
            .split(|&byte| byte == 0)
            .filter(|arg| !arg.is_empty())
            .collect();
        assert!(
            args.windows(2)
                .any(|pair| pair[0] == b"-auth" && pair[1] == authority.as_bytes()),
            "Xvfb must use the private XAUTHORITY"
        );
        assert!(
            args.windows(2)
                .any(|pair| pair == [b"-nolisten".as_slice(), b"tcp".as_slice()]),
            "Xvfb must disable TCP listening"
        );
        assert!(
            !args
                .windows(2)
                .any(|pair| pair == [b"-listen".as_slice(), b"tcp".as_slice()]),
            "Xvfb must not enable TCP listening"
        );
        credentials.pid
    }

    assert_eq!(std::env::var("RELAY_TEST_PRIVATE_XVFB").as_deref(), Ok("1"));
    let display = std::env::var("DISPLAY").unwrap();
    let display = display
        .strip_prefix(':')
        .expect("local X11 display required");
    let (number, screen) = display
        .split_once('.')
        .map_or((display, None), |(n, s)| (n, Some(s)));
    assert!(screen.is_none_or(|screen| screen == "0"));
    let number: u16 = number.parse().unwrap();
    assert!(number >= 250);
    let authority = std::env::var_os("XAUTHORITY").expect("private XAUTHORITY required");
    let path = Path::new(&authority);
    assert!(path.starts_with("/tmp") && path.file_name() == Some(OsStr::new("Xauthority")));
    assert!(authority.as_bytes().starts_with(b"/tmp/xvfb-run."));

    let socket_name = format!("/tmp/.X11-unix/X{number}");
    let filesystem = UnixStream::connect(&socket_name).expect("private X11 socket unavailable");
    let pid = verify_peer(&filesystem, &authority);
    // X11 clients may prefer the abstract socket. Verify it resolves to the same server.
    let abstract_addr = SocketAddr::from_abstract_name(socket_name.as_bytes()).unwrap();
    match UnixStream::connect_addr(&abstract_addr) {
        Ok(stream) => assert_eq!(
            verify_peer(&stream, &authority),
            pid,
            "X11 sockets have different servers"
        ),
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) => {}
        Err(error) => panic!("could not verify abstract X11 socket: {error}"),
    }
}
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
    software_roundtrip(EncoderKind::X264);
}

#[test]
#[ignore = "requires FFmpeg with libopenh264"]
fn openh264_roundtrip_and_reconfiguration() {
    software_roundtrip(EncoderKind::OpenH264);
}

fn software_roundtrip(kind: EncoderKind) {
    let size = Size::new(128, 96).unwrap();
    let mut initial = config(size);
    initial.choice = EncoderChoice::Explicit(kind);
    let mut encoder = Encoder::new(initial).unwrap();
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
    // The low-latency decoder can evict stale output when it is not drained
    // promptly. Every delivered frame must still map to its source, and the
    // final frame must survive the flush.
    assert!(decoded.len() >= 2 && decoded.len() <= packets.len());
    assert!(
        decoded
            .windows(2)
            .all(|pair| pair[0].frame.sequence < pair[1].frame.sequence)
    );
    assert_eq!(
        decoded.last().unwrap().frame.sequence,
        packets.last().unwrap().sequence
    );
    for frame in &decoded {
        let packet = packets
            .iter()
            .find(|packet| packet.sequence == frame.frame.sequence)
            .expect("decoded frame must correspond to an encoded packet");
        assert_eq!(frame.frame.size, size);
        assert_eq!(frame.frame.timestamp, packet.timestamp);
    }

    encoder.request_keyframe().unwrap();
    encoder.submit(frame(size, 6)).unwrap();
    let encoded = encoder.output_ready().unwrap();
    let forced = finish_encoder(&mut encoder);
    assert_signalled(&encoded);
    assert_eq!(forced.len(), 1);
    assert!(forced[0].keyframe);
    encoder.set_bitrate(800_000).unwrap();
    let larger = Size::new(160, 120).unwrap();
    let mut changed_config = config(larger);
    changed_config.choice = EncoderChoice::Explicit(kind);
    encoder.reconfigure(changed_config).unwrap();
    encoder.submit(frame(larger, 7)).unwrap();
    let changed = finish_encoder(&mut encoder);
    assert_eq!(changed[0].config.as_ref().unwrap().size, larger);
    // Finishing closes the decoder. Reset it before testing a new configuration.
    decoder.reset(packets[0].config.clone().unwrap()).unwrap();
    decoder.submit(&changed[0]).unwrap();
    let decoded = decoder.output_ready().unwrap();
    decoder.finish();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(frame) = decoder.receive(Duration::from_millis(100)).unwrap() {
            assert_eq!(frame.frame.size, larger);
            assert_signalled(&decoded);
            break;
        }
        assert!(!decoder.is_finished() && Instant::now() < deadline);
    }
}

#[test]
#[ignore = "requires FFmpeg with NVENC and video-only FLV support"]
fn nvenc_emits_a_single_frame_without_finishing() {
    let size = Size::new(640, 360).unwrap();
    let mut config = config(size);
    config.choice = EncoderChoice::Explicit(EncoderKind::Nvenc);
    let mut encoder = Encoder::new(config).unwrap();
    encoder.submit(frame(size, 1)).unwrap();
    let packet = encoder
        .receive(Duration::from_secs(5))
        .unwrap()
        .expect("encoder held the only frame until a second submission");
    assert_eq!(packet.sequence, 1);
    assert!(packet.keyframe);
    assert!(packet.config.is_some());
    assert!(finish_encoder(&mut encoder).is_empty());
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
    require_private_xvfb();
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

/// Private Xvfb regression for cursor-only updates and subsequent screen damage.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires an isolated xvfb-run display and RELAY_TEST_PRIVATE_XVFB=1"]
fn x11_cursor_moves_without_leaving_ghosts_after_damage() {
    use relay_media::{CaptureSession, Cursor};
    use x11rb::{
        connection::Connection,
        protocol::xproto::{
            ChangeWindowAttributesAux, ConnectionExt as _, CreateWindowAux, WindowClass,
        },
    };

    require_private_xvfb();

    fn wait_frame(
        capture: &mut dyn CaptureSession,
        color: [u8; 3],
        pointer: (i32, i32),
    ) -> RawFrame {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if let Some(frame) = capture.next_frame(Duration::from_millis(100)).unwrap()
                && frame.pixels[..3] == color
                && frame.cursor.as_ref().is_some_and(|cursor| {
                    cursor.visible
                        && cursor.shape.as_ref().is_some_and(|shape| {
                            (
                                cursor.x + shape.hotspot.0 as i32,
                                cursor.y + shape.hotspot.1 as i32,
                            ) == pointer
                        })
                })
            {
                return frame;
            }
            assert!(
                Instant::now() < deadline,
                "expected screen or cursor update"
            );
        }
    }

    fn assert_no_ghost(frame: &RawFrame, old: &Cursor) {
        let shape = old.shape.as_ref().unwrap();
        let composed = frame.clone().with_cursor_composited();
        assert_ne!(composed.pixels, frame.pixels, "cursor was not composited");
        for y in old.y.max(0)..(old.y + shape.size.height as i32).min(frame.size.height as i32) {
            for x in old.x.max(0)..(old.x + shape.size.width as i32).min(frame.size.width as i32) {
                let offset = (y as usize * frame.size.width as usize + x as usize) * 4;
                assert_eq!(
                    &composed.pixels[offset..offset + 4],
                    &frame.pixels[offset..offset + 4],
                    "old cursor remained at {x},{y}"
                );
            }
        }
    }

    let (conn, screen) = x11rb::connect(None).unwrap();
    let root = conn.setup().roots[screen].root;
    let displays = enumerate_displays().unwrap();
    let display = &displays[0];
    assert!(display.size.width >= 500 && display.size.height >= 300);
    let window = conn.generate_id().unwrap();
    conn.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        window,
        root,
        0,
        0,
        display.size.width as u16,
        display.size.height as u16,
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
    let warp = |x, y| {
        conn.warp_pointer(x11rb::NONE, root, 0, 0, 0, 0, x, y)
            .unwrap()
            .check()
            .unwrap();
    };
    warp(100, 100);
    let mut capture = open_capture(&display.id).unwrap();
    let red = [0, 0, 255];
    let green = [0, 255, 0];
    let first = wait_frame(&mut *capture, red, (100, 100));
    let first_cursor = first.cursor.clone().unwrap();
    warp(240, 160);
    let moved = wait_frame(&mut *capture, red, (240, 160));
    assert_eq!(
        first.pixels, moved.pixels,
        "cursor movement changed the pristine image"
    );
    assert_no_ghost(&moved, &first_cursor);
    let moved_cursor = moved.cursor.clone().unwrap();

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
    let damaged = wait_frame(&mut *capture, green, (240, 160));
    assert!(
        damaged
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [0, 255, 0, 255]),
        "screen damage was not fully refreshed"
    );
    assert_no_ghost(&damaged, &first_cursor);

    warp(400, 220);
    let moved_again = wait_frame(&mut *capture, green, (400, 220));
    assert_eq!(
        damaged.pixels, moved_again.pixels,
        "cursor cache did not refresh after damage"
    );
    assert_no_ghost(&moved_again, &moved_cursor);
    capture.stop();
    conn.destroy_window(window).unwrap().check().unwrap();
}

// A completed frame must wake even a consumer that starts waiting late.
fn assert_signalled(signal: &tokio::sync::Notify) {
    use std::task::{Context, Waker};
    let mut ready = std::pin::pin!(signal.notified());
    let until = Instant::now() + Duration::from_secs(1);
    while ready
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
        .is_pending()
    {
        assert!(Instant::now() < until, "missing codec output notification");
        thread::sleep(Duration::from_millis(1));
    }
}
