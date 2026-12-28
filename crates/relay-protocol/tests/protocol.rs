//! Protocol serialisation, framing and version compatibility tests.

use relay_protocol::{
    LENGTH_PREFIX_BYTES, MAX_FRAME_BYTES, Message, PROTOCOL_VERSION, PeerInfo, ProtocolError,
    check_version, decode_length, decode_payload, encode,
};

fn peer_info(id: &str) -> PeerInfo {
    PeerInfo {
        device_id: id.to_owned(),
        name: "test-device".to_owned(),
        os: "linux".to_owned(),
        arch: "x86_64".to_owned(),
        agent_version: "0.1.0".to_owned(),
        uptime_ms: 1234,
    }
}

fn all_messages() -> Vec<Message> {
    vec![
        Message::Hello {
            version: PROTOCOL_VERSION,
            peer: peer_info("abc123"),
        },
        Message::HelloAck {
            version: PROTOCOL_VERSION,
            peer: peer_info("def456"),
        },
        Message::PairingRequest {
            request_id: "req-1".to_owned(),
            nonce: [7; 32],
            peer: peer_info("abc123"),
        },
        Message::PairingOffer {
            request_id: "req-1".to_owned(),
            nonce: [9; 32],
        },
        Message::PairingConfirm {
            request_id: "req-1".to_owned(),
        },
        Message::PairingApproved {
            request_id: "req-1".to_owned(),
            device_id: "def456".to_owned(),
        },
        Message::PairingRejected {
            request_id: "req-1".to_owned(),
            reason: "expired".to_owned(),
        },
        Message::Heartbeat { sent_ms: 42 },
        Message::HeartbeatAck {
            sent_ms: 42,
            uptime_ms: 99,
        },
        Message::DeviceInfoRequest,
        Message::DeviceInfo {
            peer: peer_info("def456"),
            hostname: "host".to_owned(),
        },
        Message::DesktopCatalogRequest,
        Message::DesktopCatalog {
            screens: vec![relay_protocol::message::DesktopScreen {
                label: "Display 1".into(),
                port: 51821,
            }],
        },
        Message::Goodbye {
            reason: "shutdown".to_owned(),
        },
        Message::Error {
            code: "eof".to_owned(),
            message: "connection closed unexpectedly".to_owned(),
        },
    ]
}

#[test]
fn every_message_round_trips_through_framing() {
    for message in all_messages() {
        let frame = encode(&message).expect("encode");
        let length = decode_length(&frame[..LENGTH_PREFIX_BYTES]).expect("length");
        assert_eq!(length, frame.len() - LENGTH_PREFIX_BYTES);
        let decoded = decode_payload(&frame[LENGTH_PREFIX_BYTES..]).expect("decode");
        assert_eq!(decoded, message);
        assert!(!decoded.kind().is_empty());
    }
}

#[test]
fn oversized_payload_is_rejected_on_encode() {
    let big = Message::Goodbye {
        reason: "x".repeat(MAX_FRAME_BYTES),
    };
    let error = encode(&big).expect_err("should be oversized");
    assert_eq!(error.code(), "oversized");
    assert!(matches!(error, ProtocolError::Oversized { .. }));
}

#[test]
fn oversized_announced_length_is_rejected_before_reading() {
    let mut prefix = [0u8; LENGTH_PREFIX_BYTES];
    // Announce u32::MAX bytes; the limit must trigger before allocation.
    prefix[..4].copy_from_slice(&u32::MAX.to_le_bytes());
    let error = decode_length(&prefix).expect_err("should be oversized");
    assert!(matches!(error, ProtocolError::Oversized { .. }));
}

#[test]
fn malformed_length_prefix_is_rejected() {
    let error = decode_length(&[1, 2, 3]).expect_err("short prefix");
    assert!(matches!(error, ProtocolError::Malformed(_)));
}

#[test]
fn malformed_payload_is_rejected() {
    let error = decode_payload(&[0xff, 0xff, 0xff]).expect_err("garbage");
    assert!(matches!(error, ProtocolError::Malformed(_)));

    let empty = decode_payload(&[]).expect_err("empty");
    assert!(matches!(empty, ProtocolError::Malformed(_)));

    let frame = encode(&Message::DeviceInfoRequest).unwrap();
    let mut payload = frame[LENGTH_PREFIX_BYTES..].to_vec();
    payload.push(0);
    assert!(matches!(
        decode_payload(&payload),
        Err(ProtocolError::Malformed(_))
    ));
    assert!(matches!(
        decode_payload(&vec![0; MAX_FRAME_BYTES + 1]),
        Err(ProtocolError::Oversized { .. })
    ));
}

#[test]
fn peer_metadata_is_bounded_and_rejects_control_characters() {
    let mut peer = peer_info(&"a".repeat(64));
    assert!(peer.validate().is_ok());
    peer.name = "a".repeat(257);
    assert!(peer.validate().is_err());
    peer.name = "name\nforged log".into();
    assert!(peer.validate().is_err());
    peer.name = "name".into();
    peer.device_id = "bad".into();
    assert!(peer.validate().is_err());
}

#[test]
fn version_compatibility() {
    assert!(check_version(PROTOCOL_VERSION).is_ok());
    assert!(check_version(0).is_err());
    assert!(check_version(1).is_err());
    assert!(check_version(PROTOCOL_VERSION + 1).is_err());
    assert!(check_version(u16::MAX).is_err());

    let error = check_version(99).expect_err("unsupported");
    assert!(matches!(
        error,
        ProtocolError::VersionMismatch { peer: 99, .. }
    ));
}

#[test]
fn error_messages_carry_stable_codes() {
    let message = Message::from_error(&ProtocolError::Eof);
    assert_eq!(message.kind(), "error");
    match message {
        Message::Error { code, .. } => assert_eq!(code, "eof"),
        other => panic!("expected error message, got {other:?}"),
    }
}
