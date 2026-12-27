//! Length-prefixed postcard framing.
//!
//! Every message travels as: `u32 little-endian length` followed by the
//! postcard-encoded payload. The length is validated against
//! [`MAX_FRAME_BYTES`] before the payload is read, so a peer cannot force
//! unbounded allocation.

use crate::error::{ProtocolError, ProtocolResult};
use crate::message::Message;

/// Maximum accepted payload size for a single frame (256 KiB).
pub const MAX_FRAME_BYTES: usize = 256 * 1024;

/// Size of the length prefix in bytes.
pub const LENGTH_PREFIX_BYTES: usize = 4;

/// Encodes a message into a complete frame (length prefix + payload).
///
/// # Errors
///
/// Returns [`ProtocolError::Oversized`] if the encoded payload exceeds
/// [`MAX_FRAME_BYTES`], or [`ProtocolError::Codec`] if serialisation fails.
pub fn encode(message: &Message) -> ProtocolResult<Vec<u8>> {
    let payload = postcard::to_allocvec(message)?;
    if payload.len() > MAX_FRAME_BYTES {
        return Err(ProtocolError::Oversized {
            len: payload.len(),
            max: MAX_FRAME_BYTES,
        });
    }
    let mut frame = Vec::with_capacity(LENGTH_PREFIX_BYTES + payload.len());
    frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    frame.extend_from_slice(&payload);
    Ok(frame)
}

/// Decodes the length prefix of a frame.
///
/// # Errors
///
/// Returns [`ProtocolError::Malformed`] if `prefix` is not exactly
/// [`LENGTH_PREFIX_BYTES`] bytes, or [`ProtocolError::Oversized`] if the
/// announced length exceeds [`MAX_FRAME_BYTES`].
pub fn decode_length(prefix: &[u8]) -> ProtocolResult<usize> {
    if prefix.len() != LENGTH_PREFIX_BYTES {
        return Err(ProtocolError::Malformed(format!(
            "expected {LENGTH_PREFIX_BYTES} length-prefix bytes, got {}",
            prefix.len()
        )));
    }
    let length = u32::from_le_bytes([prefix[0], prefix[1], prefix[2], prefix[3]]);
    let length = length as usize;
    if length > MAX_FRAME_BYTES {
        return Err(ProtocolError::Oversized {
            len: length,
            max: MAX_FRAME_BYTES,
        });
    }
    Ok(length)
}

/// Decodes a frame payload (without the length prefix) into a message.
///
/// # Errors
///
/// Returns [`ProtocolError::Codec`] when the bytes are not a valid message.
pub fn decode_payload(payload: &[u8]) -> ProtocolResult<Message> {
    if payload.is_empty() {
        return Err(ProtocolError::Malformed("empty payload".into()));
    }
    if payload.len() > MAX_FRAME_BYTES {
        return Err(ProtocolError::Oversized {
            len: payload.len(),
            max: MAX_FRAME_BYTES,
        });
    }
    let (message, remaining) = postcard::take_from_bytes(payload)
        .map_err(|error| ProtocolError::Malformed(format!("invalid message payload: {error}")))?;
    if !remaining.is_empty() {
        return Err(ProtocolError::Malformed("trailing message bytes".into()));
    }
    Ok(message)
}
