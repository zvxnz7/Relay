#![cfg(all(windows, feature = "native-ffmpeg"))]

use relay_media::{
    DecoderBackend, EncoderChoice, EncoderConfig, EncoderKind, GpuCaptureSession, NativeDecoder,
    NativeGpuEncoder, Size, enumerate_displays,
};
use std::time::{Duration, Instant};

#[test]
fn interactive_same_device_capture_encode() {
    let Some(kind) = std::env::var("RELAY_TEST_GPU_ENCODER").ok() else {
        return;
    };
    let kind = kind.parse::<EncoderKind>().unwrap();
    let displays = enumerate_displays().unwrap();
    let monitor = std::env::var("RELAY_TEST_MONITOR")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut capture = GpuCaptureSession::open(&displays[monitor].id).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut first = loop {
        if let Some(frame) = capture.next_frame(Duration::from_millis(100)).unwrap() {
            break frame;
        }
        assert!(Instant::now() < deadline, "desktop did not update");
    };
    let config = EncoderConfig {
        input_size: first.size,
        output_size: Size::new(640, 360).unwrap(),
        fps: 60,
        bitrate: 2_000_000,
        choice: EncoderChoice::Explicit(kind),
    };
    let mut encoder = NativeGpuEncoder::new(config, &first.device().unwrap()).unwrap();
    encoder.submit(&first).unwrap();
    let packet = encoder.receive().unwrap().expect("low latency GPU output");
    assert!(packet.keyframe);
    let backend = if std::env::var_os("RELAY_TEST_SOFTWARE_DECODE").is_some() {
        DecoderBackend::Software
    } else {
        DecoderBackend::D3d11va
    };
    let mut decoder = NativeDecoder::new(packet.config.clone().unwrap(), backend).unwrap();
    decoder.submit(&packet).unwrap();
    assert!(decoder.receive().unwrap().is_some());
    encoder.request_keyframe();
    first.sequence += 1;
    first.timestamp.0 += 16_667;
    encoder.submit(&first).unwrap();
    let forced = encoder.receive().unwrap().expect("forced GPU IDR");
    assert!(forced.keyframe, "keyframe request must produce an IDR");
    decoder.submit(&forced).unwrap();
    assert!(decoder.receive().unwrap().is_some());
    capture.stop();
    assert!(capture.next_frame(Duration::ZERO).is_err());
}
