#![cfg(feature = "native-ffmpeg")]

use relay_media::{
    DecoderBackend, EncoderChoice, EncoderConfig, EncoderKind, MediaError, MediaTime,
    NativeDecodedFrame, NativeDecoder, NativeEncoder, RawFrame, Size,
};

fn config(size: Size, kind: EncoderKind) -> EncoderConfig {
    EncoderConfig {
        input_size: size,
        output_size: size,
        fps: 60,
        bitrate: 2_000_000,
        choice: EncoderChoice::Explicit(kind),
    }
}

fn frame(size: Size, sequence: u64) -> RawFrame {
    let mut pixels = vec![0; size.bgra_len().unwrap()];
    for (i, p) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        p.copy_from_slice(&[(i as u64 + sequence * 11) as u8, 70, 180, 255]);
    }
    RawFrame::new(size, sequence, MediaTime(sequence * 16_667), pixels).unwrap()
}

fn encode(encoder: &mut NativeEncoder, input: &RawFrame) -> relay_media::EncodedFrame {
    encoder.submit(input).unwrap();
    encoder
        .receive()
        .unwrap()
        .expect("zero-delay encoder output")
}

fn cpu_frame(frame: NativeDecodedFrame) -> relay_media::DecodedFrame {
    match frame {
        NativeDecodedFrame::Cpu(decoded) => decoded,
        #[cfg(windows)]
        NativeDecodedFrame::D3d11(_) => panic!("software decoder returned a hardware frame"),
    }
}

#[test]
fn persistent_software_roundtrip_keyframes_and_resolution_change() {
    let size = Size::new(320, 180).unwrap();
    let mut encoder = NativeEncoder::new(config(size, EncoderKind::X264)).unwrap();
    let first = encode(&mut encoder, &frame(size, 0));
    assert!(first.keyframe);
    let mut decoder =
        NativeDecoder::new(first.config.clone().unwrap(), DecoderBackend::Software).unwrap();
    decoder.submit(&first).unwrap();
    let decoded = cpu_frame(decoder.receive().unwrap().unwrap());
    assert_eq!(decoded.frame.sequence, 0);
    assert_eq!(decoded.frame.timestamp, MediaTime(0));
    assert_eq!(decoded.frame.size, size);

    let second = encode(&mut encoder, &frame(size, 1));
    decoder.submit(&second).unwrap();
    assert!(decoder.receive().unwrap().is_some());
    encoder.request_keyframe();
    let third = encode(&mut encoder, &frame(size, 2));
    assert!(third.keyframe);
    decoder.discontinuity();
    assert!(matches!(
        decoder.submit(&second),
        Err(MediaError::InvalidConfig(_))
    ));
    decoder.submit(&third).unwrap();
    assert!(decoder.receive().unwrap().is_some());
    assert!(encoder.set_bitrate(1_000_000).is_err());

    let bigger = Size::new(640, 360).unwrap();
    encoder
        .reconfigure(config(bigger, EncoderKind::X264))
        .unwrap();
    let changed = encode(&mut encoder, &frame(bigger, 3));
    assert!(changed.keyframe);
    decoder.submit(&changed).unwrap();
    let decoded = cpu_frame(decoder.receive().unwrap().unwrap());
    assert_eq!(decoded.frame.size, bigger);
    assert_eq!(decoded.frame.timestamp, MediaTime(50_001));
    decoder.finish().unwrap();
    assert!(decoder.receive().unwrap().is_none());
    assert!(matches!(decoder.submit(&changed), Err(MediaError::Closed)));
    encoder.finish().unwrap();
    assert!(matches!(
        encoder.submit(&frame(bigger, 4)),
        Err(MediaError::Closed)
    ));
}

#[test]
fn rejects_duplicate_timestamps_and_bad_access_units() {
    let size = Size::new(160, 90).unwrap();
    let mut encoder = NativeEncoder::new(config(size, EncoderKind::X264)).unwrap();
    let first = encode(&mut encoder, &frame(size, 0));
    assert!(encoder.submit(&frame(size, 0)).is_err());
    let mut decoder =
        NativeDecoder::new(first.config.clone().unwrap(), DecoderBackend::Software).unwrap();
    let mut invalid = first.clone();
    invalid.data = bytes::Bytes::new();
    assert!(decoder.submit(&invalid).is_err());
    decoder.submit(&first).unwrap();
    assert!(decoder.submit(&first).is_err());
    assert!(decoder.receive().unwrap().is_some());
}

#[test]
fn optional_windows_hardware_roundtrip() {
    if std::env::var_os("RELAY_TEST_NVENC").is_none() {
        return;
    }
    let size = Size::new(640, 360).unwrap();
    let mut encoder = NativeEncoder::new(config(size, EncoderKind::Nvenc)).unwrap();
    let first = encode(&mut encoder, &frame(size, 0));
    encoder.request_keyframe();
    encoder.set_bitrate(1_000_000).unwrap();
    let second = encode(&mut encoder, &frame(size, 1));
    assert!(first.keyframe && second.keyframe);
    let backend = if std::env::var_os("RELAY_TEST_D3D11").is_some() {
        DecoderBackend::D3d11va
    } else {
        DecoderBackend::Software
    };
    let mut decoder = NativeDecoder::new(first.config.clone().unwrap(), backend).unwrap();
    decoder.submit(&first).unwrap();
    let decoded = decoder.receive().unwrap().unwrap();
    #[cfg(windows)]
    if backend == DecoderBackend::D3d11va {
        assert!(matches!(decoded, NativeDecodedFrame::D3d11(_)));
    }
    #[cfg(not(windows))]
    assert!(matches!(decoded, NativeDecodedFrame::Cpu(_)));
    decoder.submit(&second).unwrap();
    assert!(decoder.receive().unwrap().is_some());
}
