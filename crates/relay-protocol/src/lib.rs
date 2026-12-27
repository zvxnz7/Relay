//! Relay versioned wire protocol.
//!
//! Every message exchanged between a Relay controller and a Relay agent is
//! a [`Message`] encoded as a length-prefixed postcard frame (see [`frame`]).
//! The protocol carries a version so incompatible peers can fail cleanly
//! with a structured error instead of misinterpreting bytes.
//!
//! This crate is deliberately free of I/O and async dependencies: it only
//! defines *what* is exchanged. Stream-level transport lives in
//! `relay-transport`.

pub mod administration;
pub mod error;
pub mod frame;
pub mod management;
pub mod message;

pub use error::{ProtocolError, ProtocolResult};
pub use frame::{LENGTH_PREFIX_BYTES, MAX_FRAME_BYTES, decode_length, decode_payload, encode};
pub use message::{
    Message, PROTOCOL_VERSION, PeerInfo, SUPPORTED_PROTOCOL_VERSIONS, check_version,
    supported_versions,
};
