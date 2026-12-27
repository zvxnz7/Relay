//! Mobile's bounded, H.264-only view of the desktop session wire format.
//! Changes to the desktop offer or frame header require updating these tests.
use bincode::Options;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub const VERSION: u16 = 8;
pub const MAX_FRAME: usize = 16 * 1024 * 1024;
pub const MAX_PARAMS: usize = 65536;
pub const H264: u8 = 0;
pub const H264_CAP: u8 = 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quality {
    Low,
    #[default]
    Standard,
    High,
}

// Field order is part of the bincode wire contract.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Offer {
    pub version: u16,
    pub host: bool,
    pub control: bool,
    pub clipboard: bool,
    pub files: bool,
    pub clipboard_files: bool,
    pub audio: bool,
    pub microphone: bool,
    pub audio_quality: Quality,
    pub width: u32,
    pub height: u32,
    pub display: String,
    pub decode_codecs: u8,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum State {
    Down,
    Up,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum Button {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct NormalizedPoint {
    pub x: u16,
    pub y: u16,
}

// The key is a USB HID usage, serialized as u16 by the desktop KeyCode.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum InputKind {
    Key { key: u16, state: State },
    KeyRepeat(u16),
    Button { button: Button, state: State },
    Absolute(NormalizedPoint),
    Relative { dx: i32, dy: i32 },
    Scroll { vertical: i32, horizontal: i32 },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct InputEvent {
    pub sequence: u64,
    pub timestamp_us: u64,
    pub kind: InputKind,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum Control {
    Pulse,
    Event(InputEvent),
    Release,
}

impl InputKind {
    pub fn valid(self) -> bool {
        fn key(k: u16) -> bool {
            matches!(k, 0x04..=0x31 | 0x33..=0x65 | 0x68..=0x73 | 0xe0..=0xe7)
        }
        match self {
            Self::Key { key: k, .. } | Self::KeyRepeat(k) => key(k),
            Self::Relative { dx, dy } => dx.unsigned_abs() <= 32767 && dy.unsigned_abs() <= 32767,
            Self::Scroll {
                vertical,
                horizontal,
            } => vertical.unsigned_abs() <= 12000 && horizontal.unsigned_abs() <= 12000,
            _ => true,
        }
    }
}

pub async fn send<T: Serialize>(
    stream: &mut quinn::SendStream,
    value: &T,
    limit: u64,
) -> Result<()> {
    let bytes = bincode::options().with_limit(limit).serialize(value)?;
    let len = u32::try_from(bytes.len())?;
    stream.write_all(&len.to_be_bytes()).await?;
    stream.write_all(&bytes).await?;
    Ok(())
}

pub async fn recv<T: DeserializeOwned>(stream: &mut quinn::RecvStream, limit: u64) -> Result<T> {
    let mut prefix = [0; 4];
    stream.read_exact(&mut prefix).await?;
    let len = u32::from_be_bytes(prefix) as usize;
    if len == 0 || len as u64 > limit {
        return Err("Invalid desktop message length".into());
    }
    let mut bytes = vec![0; len];
    stream.read_exact(&mut bytes).await?;
    Ok(bincode::options()
        .with_limit(limit)
        .reject_trailing_bytes()
        .deserialize(&bytes)?)
}

pub async fn channel(
    connection: &quinn::Connection,
    tag: u8,
) -> Result<(quinn::SendStream, quinn::RecvStream)> {
    let (mut tx, rx) = connection.open_bi().await?;
    send(&mut tx, &tag, 8).await?;
    tx.set_priority(match tag {
        1 => 2,
        2 => 1,
        _ => 0,
    })?;
    Ok((tx, rx))
}

/// Pack a single validated H.264 frame for the native decoder.
/// The 17-byte prefix is timestamp, keyframe flag, parameter length, data length.
pub async fn frame(stream: &mut quinn::RecvStream) -> Result<Vec<u8>> {
    let (codec, _sequence, timestamp, keyframe, params, len): (u8, u64, u64, bool, u32, u32) =
        recv(stream, 64).await?;
    if codec != H264
        || len == 0
        || len as usize > MAX_FRAME
        || params as usize > MAX_PARAMS
        || keyframe != (params > 0)
    {
        return Err("Unsupported codec or invalid video header".into());
    }
    let mut frame = vec![0; 17 + params as usize + len as usize];
    frame[..8].copy_from_slice(&timestamp.to_be_bytes());
    frame[8] = u8::from(keyframe);
    frame[9..13].copy_from_slice(&params.to_be_bytes());
    frame[13..17].copy_from_slice(&len.to_be_bytes());
    stream.read_exact(&mut frame[17..]).await?;
    Ok(frame)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Bytes captured from the Task 015 desktop host's v8 Offer and Control types.
    /// Keeping host-generated fixtures here catches accidental bincode layout changes.
    #[test]
    fn host_v8_wire_fixtures_remain_compatible() {
        const HOST_OFFER: &[u8] = &[
            8, 1, 1, 0, 0, 0, 0, 0, 0, 251, 0, 5, 251, 208, 2, 4, 116, 101, 115, 116, 1,
        ];
        const HOST_KEY_DOWN: &[u8] = &[1, 1, 2, 0, 4, 0];
        let offer: Offer = bincode::options()
            .reject_trailing_bytes()
            .deserialize(HOST_OFFER)
            .unwrap();
        assert_eq!(offer.version, VERSION);
        assert!(offer.host && offer.control);
        assert_eq!(
            (offer.width, offer.height, offer.decode_codecs),
            (1280, 720, H264_CAP)
        );
        assert_eq!(offer.display, "test");
        assert_eq!(bincode::options().serialize(&offer).unwrap(), HOST_OFFER);
        let event = Control::Event(InputEvent {
            sequence: 1,
            timestamp_us: 2,
            kind: InputKind::Key {
                key: 4,
                state: State::Down,
            },
        });
        assert_eq!(bincode::options().serialize(&event).unwrap(), HOST_KEY_DOWN);
        // A v9 gamepad extension must never be accepted as a v8 offer.
        let mut extended = HOST_OFFER.to_vec();
        extended[0] = 9;
        extended.push(1);
        assert!(
            bincode::options()
                .reject_trailing_bytes()
                .deserialize::<Offer>(&extended)
                .is_err()
        );
    }

    #[test]
    fn input_limits_and_wire_discriminants() {
        assert!(
            InputKind::Key {
                key: 0x04,
                state: State::Down
            }
            .valid()
        );
        assert!(
            !InputKind::Key {
                key: 0xffff,
                state: State::Down
            }
            .valid()
        );
        assert!(
            !InputKind::Relative {
                dx: i32::MIN,
                dy: 0
            }
            .valid()
        );
        assert!(
            !InputKind::Scroll {
                vertical: 12001,
                horizontal: 0
            }
            .valid()
        );
        let bytes = bincode::options()
            .serialize(&Control::Event(InputEvent {
                sequence: 1,
                timestamp_us: 2,
                kind: InputKind::Key {
                    key: 4,
                    state: State::Down,
                },
            }))
            .unwrap();
        let round: Control = bincode::options().deserialize(&bytes).unwrap();
        assert!(matches!(
            round,
            Control::Event(InputEvent {
                kind: InputKind::Key {
                    key: 4,
                    state: State::Down
                },
                ..
            })
        ));
    }
}
