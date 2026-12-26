//! Relay QUIC/TLS transport.
//!
//! This crate turns `relay-identity` certificates and `relay-protocol`
//! messages into a bounded, mutually authenticated QUIC connection:
//!
//! - [`tls`]: rustls configuration — pairing mode (accept any peer) and
//!   pinned mode (byte-identical certificate), Ed25519 signature
//!   verification via rustls's ring-backed helpers.
//! - [`connection`]: [`ClientTransport`] (controller side) and [`AgentServer`]
//!   (agent side), framed message I/O and the Hello/HelloAck handshake with
//!   version and identity cross-checks.
//!
//! The peer's device identifier is always derived from the certificate the
//! peer presented — message claims are cross-checked against it, never
//! trusted alone.

pub mod connection;
pub mod error;
pub mod tls;

pub use connection::{AgentServer, AgentSession, ClientTransport, ConnectMode, RelayConnection};
pub use error::{TransportError, TransportResult};
