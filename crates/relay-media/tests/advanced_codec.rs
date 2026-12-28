//! Opt-in software codec round trips using the installed FFmpeg executable.
use relay_media::{
    AdvancedEncoder, Decoder, DecoderBackend, EncoderChoice, EncoderConfig, EncoderKind,
    MediaError, MediaTime, RawFrame, Size, VideoCodec,
};
use std::{
    thread,
    time::{Duration, Instant},
};

fn roundtrip(codec: VideoCodec, backend: DecoderBackend, hardware: bool) {
    let size = if hardware {
        Size::new(640, 360).unwrap()
    } else {
        Size::new(128, 96).unwrap()
    };
    let config = EncoderConfig {
        input_size: size,
        output_size: size,
        fps: 30,
        bitrate: 1_000_000,
        choice: EncoderChoice::Explicit(EncoderKind::X264),
    };
    let mut encoder = if hardware {
        AdvancedEncoder::hardware(config, codec).unwrap()
    } else {
        AdvancedEncoder::software(config, codec).unwrap()
    };
    eprintln!("Using {}", encoder.name());
    let mut packets = Vec::new();
    for sequence in 0..8 {
        let pixels = vec![(sequence * 13 + 50) as u8; size.bgra_len().unwrap()];
        encoder
            .submit(RawFrame::new(size, sequence, MediaTime(sequence * 33333), pixels).unwrap())
            .unwrap();
        thread::sleep(Duration::from_millis(70));
        while let Some(packet) = encoder.receive(Duration::ZERO).unwrap() {
            packets.push(packet);
        }
    }
    encoder.finish();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(packet) = encoder.receive(Duration::from_millis(100)).unwrap() {
            packets.push(packet);
        } else if encoder.is_finished() {
            break;
        }
        assert!(Instant::now() < deadline, "encoder did not finish");
    }
    assert!(packets.len() >= 3, "too few encoded frames");
    assert!(
        packets[0].keyframe
            && !packets[0]
                .config
                .as_ref()
                .unwrap()
                .parameter_sets
                .is_empty()
    );
    assert!(packets.windows(2).all(|p| p[0].timestamp < p[1].timestamp));
    let mut decoder =
        Decoder::new_for_codec(packets[0].config.clone().unwrap(), backend, codec).unwrap();
    let mut decoded = Vec::new();
    for packet in &packets {
        loop {
            match decoder.submit(packet) {
                Ok(()) => break,
                Err(MediaError::Backpressure) => {
                    if let Some(frame) = decoder.receive(Duration::from_millis(20)).unwrap() {
                        decoded.push(frame);
                    }
                    assert!(Instant::now() < deadline);
                }
                Err(error) => panic!("decoder submit failed: {error}"),
            }
        }
        while let Some(frame) = decoder.receive(Duration::ZERO).unwrap() {
            decoded.push(frame);
        }
    }
    decoder.finish();
    loop {
        if let Some(frame) = decoder.receive(Duration::from_millis(100)).unwrap() {
            decoded.push(frame);
        } else if decoder.is_finished() {
            break;
        }
        assert!(Instant::now() < deadline, "decoder did not finish");
    }
    assert_eq!(decoded.len(), packets.len());
    for (frame, packet) in decoded.iter().zip(&packets) {
        assert_eq!(frame.frame.size, size);
        assert_eq!(frame.frame.timestamp, packet.timestamp);
    }
}

#[test]
#[ignore = "requires FFmpeg with libx265"]
fn hevc_roundtrip() {
    roundtrip(VideoCodec::Hevc, DecoderBackend::Software, false);
}

#[test]
#[ignore = "requires FFmpeg with libaom-av1"]
fn av1_roundtrip() {
    roundtrip(VideoCodec::Av1, DecoderBackend::Software, false);
}

#[test]
#[ignore = "requires FFmpeg with libx265 and automatic decoding"]
fn hevc_auto_decoder_roundtrip() {
    roundtrip(VideoCodec::Hevc, DecoderBackend::Auto, false);
}

#[test]
#[ignore = "requires FFmpeg with libaom-av1 and automatic decoding"]
fn av1_auto_decoder_roundtrip() {
    roundtrip(VideoCodec::Av1, DecoderBackend::Auto, false);
}

#[test]
#[ignore = "requires FFmpeg and a supported HEVC hardware encoder"]
fn hevc_hardware_roundtrip() {
    roundtrip(VideoCodec::Hevc, DecoderBackend::Software, true);
}

#[test]
#[ignore = "requires FFmpeg and a supported AV1 hardware encoder"]
fn av1_hardware_roundtrip() {
    roundtrip(VideoCodec::Av1, DecoderBackend::Software, true);
}
