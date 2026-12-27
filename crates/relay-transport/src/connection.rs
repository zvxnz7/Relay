//! QUIC connections carrying Relay protocol messages.
//!
//! A single bidirectional stream per connection carries all control traffic.
//! The controller side ([`ClientTransport`] → [`RelayConnection`]) opens the
//! stream and initiates the handshake; the agent side ([`AgentServer`] →
//! [`AgentSession`]) accepts it.
//!
//! The peer's device identifier is always derived from the certificate the
//! peer presented during the TLS handshake — never from a claim in a message
//! alone. Protocol messages that carry a device identifier are cross-checked
//! against it during [`RelayConnection::handshake`] and
//! [`AgentSession::handshake`].

use std::net::SocketAddr;
use std::sync::Arc;

use quinn::{Connection, Endpoint, RecvStream, SendStream, VarInt};
use relay_identity::{DeviceIdentity, PAIRING_TLS_NAME, device_id_from_cert_der};
use relay_protocol::{
    LENGTH_PREFIX_BYTES, Message, PROTOCOL_VERSION, PeerInfo, ProtocolError, check_version,
    decode_length, decode_payload, encode,
};
use rustls::ClientConfig;

use crate::error::{TransportError, TransportResult};
use crate::tls;

/// How a controller chooses to verify the agent it connects to.
#[derive(Debug, Clone, Copy)]
pub enum ConnectMode<'a> {
    /// Pairing mode: any agent certificate is accepted because the device is
    /// not trusted yet. The connection stays in a pairing-only state until
    /// the application layer completes pairing.
    Pairing,
    /// Pinned mode: the agent certificate must be byte-identical to
    /// `cert_der`, the certificate stored when the device was paired.
    Pinned {
        /// The pinned agent certificate (DER).
        cert_der: &'a [u8],
    },
}

/// A controller-side QUIC endpoint.
///
/// One endpoint (one UDP socket) serves connections to all agents; each
/// connection carries its own TLS configuration derived from the trust state
/// of the target device.
pub struct ClientTransport {
    endpoint: Endpoint,
}

impl ClientTransport {
    /// Binds a client endpoint on `addr` (usually `0.0.0.0:0`).
    ///
    /// # Errors
    ///
    /// Propagates the bind error from the underlying UDP socket.
    pub fn new(addr: SocketAddr) -> TransportResult<Self> {
        Ok(Self {
            endpoint: Endpoint::client(addr)?,
        })
    }

    /// The local address the endpoint is bound to.
    ///
    /// # Errors
    ///
    /// Propagates the socket address error.
    pub fn local_addr(&self) -> TransportResult<SocketAddr> {
        Ok(self.endpoint.local_addr()?)
    }

    /// Connects to an agent at `addr` and completes the TLS handshake.
    ///
    /// # Errors
    ///
    /// - [`TransportError::TlsConfig`] when the TLS configuration cannot be
    ///   built.
    /// - [`TransportError::Connect`] when the QUIC connection cannot start.
    /// - [`TransportError::Connection`] when the handshake fails — including
    ///   a pinned-certificate mismatch.
    /// - [`TransportError::NoPeerCertificate`] or [`TransportError::Identity`]
    ///   when the peer certificate is missing or unparsable.
    pub async fn connect(
        &self,
        identity: &DeviceIdentity,
        addr: SocketAddr,
        mode: ConnectMode<'_>,
    ) -> TransportResult<RelayConnection> {
        let (client_config, server_name) = match mode {
            ConnectMode::Pairing => (
                tls::client_config_pairing(identity)?,
                PAIRING_TLS_NAME.to_owned(),
            ),
            ConnectMode::Pinned { cert_der } => (
                tls::client_config_pinned(identity, cert_der)?,
                pinned_server_name(cert_der)?,
            ),
        };

        let mut endpoint = self.endpoint.clone();
        endpoint.set_default_client_config(to_quinn_client_config(client_config)?);

        tracing::debug!(%addr, server_name, "connecting to agent");
        let connection = endpoint.connect(addr, &server_name)?.await?;

        let peer_cert_der = peer_cert_der(&connection)?;
        let peer_device_id = device_id_from_cert_der(&peer_cert_der)?;
        tracing::debug!(
            %addr,
            device_id = %peer_device_id,
            "agent connection established"
        );

        let (sender, receiver) = connection.open_bi().await?;
        Ok(RelayConnection {
            connection,
            peer_device_id,
            peer_cert_der,
            sender,
            receiver,
            reader: MessageReader::default(),
        })
    }
}

/// An established, mutually authenticated controller↔agent connection.
///
/// All control traffic flows over a single bidirectional stream.
#[derive(Debug)]
pub struct RelayConnection {
    connection: Connection,
    peer_device_id: String,
    peer_cert_der: Vec<u8>,
    sender: SendStream,
    receiver: RecvStream,
    reader: MessageReader,
}

impl RelayConnection {
    /// The RFC 9266 TLS exporter channel binding for this connection.
    ///
    /// # Errors
    /// Returns an error when the TLS exporter is unavailable.
    pub fn channel_binding(&self) -> TransportResult<[u8; 32]> {
        channel_binding(&self.connection)
    }

    /// The peer's device identifier, derived from its TLS certificate.
    #[must_use]
    pub fn peer_device_id(&self) -> &str {
        &self.peer_device_id
    }

    /// The peer's end-entity certificate (DER).
    #[must_use]
    pub fn peer_cert_der(&self) -> &[u8] {
        &self.peer_cert_der
    }

    /// The peer's network address.
    #[must_use]
    pub fn remote_address(&self) -> SocketAddr {
        self.connection.remote_address()
    }

    /// The underlying QUIC connection, for connection-level operations.
    #[must_use]
    pub fn connection(&self) -> &Connection {
        &self.connection
    }

    /// Hand off the control stream after application authentication and Hello.
    pub fn into_streams(self) -> (Connection, SendStream, RecvStream) {
        (self.connection, self.sender, self.receiver)
    }

    /// Sends one protocol message.
    ///
    /// # Errors
    ///
    /// [`TransportError::Protocol`] when the message exceeds the frame limit,
    /// stream errors otherwise.
    pub async fn send(&mut self, message: &Message) -> TransportResult<()> {
        send_message(&mut self.sender, message).await
    }

    /// Receives the next protocol message.
    ///
    /// # Errors
    ///
    /// [`TransportError::Eof`] when the peer closed the stream,
    /// [`TransportError::Connection`] when the connection was lost,
    /// [`TransportError::Protocol`] on malformed or oversized frames.
    pub async fn recv(&mut self) -> TransportResult<Message> {
        self.reader.recv(&mut self.receiver).await
    }

    /// Completes the controller side of the Relay handshake.
    ///
    /// Sends [`Message::Hello`] carrying `peer` and waits for the agent's
    /// [`Message::HelloAck`]. The announced protocol version must be
    /// supported, and the device identifier the agent claims must match the
    /// one derived from its certificate.
    ///
    /// # Errors
    ///
    /// [`TransportError::Protocol`] on version or identity mismatch,
    /// [`TransportError::PeerError`] when the agent reports an error instead
    /// of acknowledging, stream errors otherwise.
    pub async fn handshake(&mut self, peer: PeerInfo) -> TransportResult<PeerInfo> {
        self.send(&Message::Hello {
            version: PROTOCOL_VERSION,
            peer: peer.clone(),
        })
        .await?;

        match self.recv().await? {
            Message::HelloAck { version, peer } => {
                check_version(version)?;
                if peer.device_id != self.peer_device_id {
                    return Err(ProtocolError::IdentityChanged {
                        expected: self.peer_device_id.clone(),
                        presented: peer.device_id,
                    }
                    .into());
                }
                peer.validate()?;
                Ok(peer)
            }
            Message::Error { code, message } => Err(TransportError::PeerError { code, message }),
            other => Err(ProtocolError::Unexpected(format!(
                "expected hello_ack, got {}",
                other.kind()
            ))
            .into()),
        }
    }

    /// Closes the connection gracefully.
    pub fn close(&self, reason: &str) {
        self.connection
            .close(VarInt::from_u32(0), reason.as_bytes());
    }
}

/// An agent-side QUIC endpoint accepting controller connections.
pub struct AgentServer {
    endpoint: Endpoint,
}

impl AgentServer {
    /// Binds an agent endpoint on `addr` using `identity`.
    ///
    /// The server presents the agent's certificate and accepts any client
    /// certificate; the application layer enforces trust after the handshake.
    ///
    /// # Errors
    ///
    /// Propagates TLS configuration and bind errors.
    pub fn bind(identity: &DeviceIdentity, addr: SocketAddr) -> TransportResult<Self> {
        let tls_config = tls::server_config(identity)?;
        let crypto = quinn::crypto::rustls::QuicServerConfig::try_from(tls_config)
            .map_err(|error| TransportError::TlsConfig(error.to_string()))?;

        let mut server_config = quinn::ServerConfig::with_crypto(Arc::new(crypto));
        // Fail dead agents promptly when heartbeats stop; the application
        // layer reconnects with bounded backoff.
        let mut transport = quinn::TransportConfig::default();
        transport
            .max_idle_timeout(Some(quinn::IdleTimeout::from(VarInt::from_u32(30_000))))
            // Desktop uses control, video, clipboard, files, audio and libraries.
            // Desktop control plus seven bounded media and data channels.
            .max_concurrent_bidi_streams(VarInt::from_u32(8))
            .max_concurrent_uni_streams(VarInt::from_u32(0));
        server_config.transport = Arc::new(transport);

        tracing::debug!(%addr, "binding agent endpoint");
        let endpoint = Endpoint::server(server_config, addr)?;
        Ok(Self { endpoint })
    }

    /// The local address the endpoint is bound to.
    ///
    /// # Errors
    ///
    /// Propagates the socket address error.
    pub fn local_addr(&self) -> TransportResult<SocketAddr> {
        Ok(self.endpoint.local_addr()?)
    }

    /// Waits for the next controller connection and completes its TLS
    /// handshake.
    ///
    /// # Errors
    ///
    /// [`TransportError::EndpointClosed`] when the endpoint was shut down,
    /// [`TransportError::Connection`] when the handshake fails,
    /// [`TransportError::NoPeerCertificate`] or [`TransportError::Identity`]
    /// when the controller certificate is missing or unparsable.
    pub async fn accept(&self) -> TransportResult<AgentSession> {
        Self::accept_session(self.incoming().await?).await
    }

    /// Wait for a new connection without blocking acceptance on its handshake.
    pub async fn incoming(&self) -> TransportResult<quinn::Incoming> {
        self.endpoint
            .accept()
            .await
            .ok_or(TransportError::EndpointClosed)
    }

    /// Complete TLS and open the control stream for an incoming connection.
    pub async fn accept_session(incoming: quinn::Incoming) -> TransportResult<AgentSession> {
        let connection = incoming.await?;

        let peer_cert_der = peer_cert_der(&connection)?;
        let peer_device_id = device_id_from_cert_der(&peer_cert_der)?;
        tracing::debug!(
            device_id = %peer_device_id,
            addr = %connection.remote_address(),
            "controller connection accepted"
        );

        let (sender, receiver) = connection.accept_bi().await?;
        Ok(AgentSession {
            connection,
            peer_device_id,
            peer_cert_der,
            sender,
            receiver,
            reader: MessageReader::default(),
        })
    }

    /// Shuts the endpoint down, closing all connections.
    pub fn shutdown(&self) {
        self.endpoint
            .close(VarInt::from_u32(0), b"relay-agent-shutdown");
    }
}

/// An agent-side accepted controller connection.
#[derive(Debug)]
pub struct AgentSession {
    connection: Connection,
    peer_device_id: String,
    peer_cert_der: Vec<u8>,
    sender: SendStream,
    receiver: RecvStream,
    reader: MessageReader,
}

impl AgentSession {
    /// The RFC 9266 TLS exporter channel binding for this connection.
    ///
    /// # Errors
    /// Returns an error when the TLS exporter is unavailable.
    pub fn channel_binding(&self) -> TransportResult<[u8; 32]> {
        channel_binding(&self.connection)
    }

    /// The controller's device identifier, derived from its TLS certificate.
    #[must_use]
    pub fn peer_device_id(&self) -> &str {
        &self.peer_device_id
    }

    /// The controller's end-entity certificate (DER).
    #[must_use]
    pub fn peer_cert_der(&self) -> &[u8] {
        &self.peer_cert_der
    }

    /// The controller's network address.
    #[must_use]
    pub fn remote_address(&self) -> SocketAddr {
        self.connection.remote_address()
    }

    /// The underlying QUIC connection, for connection-level operations.
    #[must_use]
    pub fn connection(&self) -> &Connection {
        &self.connection
    }

    /// Hand off the control stream after application authentication and Hello.
    pub fn into_streams(self) -> (Connection, SendStream, RecvStream) {
        (self.connection, self.sender, self.receiver)
    }

    /// Sends one protocol message.
    ///
    /// # Errors
    ///
    /// [`TransportError::Protocol`] when the message exceeds the frame limit,
    /// stream errors otherwise.
    pub async fn send(&mut self, message: &Message) -> TransportResult<()> {
        send_message(&mut self.sender, message).await
    }

    /// Receives the next protocol message.
    ///
    /// # Errors
    ///
    /// [`TransportError::Eof`] when the peer closed the stream,
    /// [`TransportError::Connection`] when the connection was lost,
    /// [`TransportError::Protocol`] on malformed or oversized frames.
    pub async fn recv(&mut self) -> TransportResult<Message> {
        self.reader.recv(&mut self.receiver).await
    }

    /// Completes the agent side of the Relay handshake.
    ///
    /// Waits for the controller's [`Message::Hello`], validates the announced
    /// protocol version and the claimed device identifier, and answers with
    /// [`Message::HelloAck`] carrying `peer`.
    ///
    /// On failure a [`Message::Error`] is sent to the controller before the
    /// error is returned.
    ///
    /// # Errors
    ///
    /// [`TransportError::Protocol`] on version or identity mismatch, stream
    /// errors otherwise.
    pub async fn handshake(&mut self, peer: PeerInfo) -> TransportResult<PeerInfo> {
        let hello = match self.recv().await {
            Ok(Message::Hello { version, peer }) => (version, peer),
            Ok(other) => {
                let error =
                    ProtocolError::Unexpected(format!("expected hello, got {}", other.kind()));
                self.notify_error(&error).await;
                return Err(error.into());
            }
            Err(error) => return Err(error),
        };
        let (version, claimed) = hello;

        if let Err(error) = check_version(version) {
            self.notify_error(&error).await;
            return Err(error.into());
        }
        if claimed.device_id != self.peer_device_id {
            let error = ProtocolError::IdentityChanged {
                expected: self.peer_device_id.clone(),
                presented: claimed.device_id.clone(),
            };
            self.notify_error(&error).await;
            return Err(error.into());
        }
        if let Err(error) = claimed.validate() {
            self.notify_error(&error).await;
            return Err(error.into());
        }

        self.send(&Message::HelloAck { version, peer }).await?;
        Ok(claimed)
    }

    /// Closes the connection gracefully.
    pub fn close(&self, reason: &str) {
        self.connection
            .close(VarInt::from_u32(0), reason.as_bytes());
    }

    /// Sends a structured error to the peer, best-effort.
    async fn notify_error(&mut self, error: &ProtocolError) {
        let _ = self.send(&Message::from_error(error)).await;
    }
}

/// Sends one length-prefixed frame.
pub async fn send_message(sender: &mut SendStream, message: &Message) -> TransportResult<()> {
    let frame = encode(message)?;
    sender.write_all(&frame).await?;
    Ok(())
}

/// Retains partial frames when a receive is interrupted by a select branch.
#[derive(Debug, Default)]
struct MessageReader {
    prefix: [u8; LENGTH_PREFIX_BYTES],
    prefix_read: usize,
    payload: Option<Vec<u8>>,
    payload_read: usize,
}

impl MessageReader {
    async fn recv(&mut self, receiver: &mut RecvStream) -> TransportResult<Message> {
        while self.prefix_read < LENGTH_PREFIX_BYTES {
            let count = receiver
                .read(&mut self.prefix[self.prefix_read..])
                .await
                .map_err(map_stream_error)?
                .ok_or(TransportError::Eof)?;
            self.prefix_read += count;
        }
        if self.payload.is_none() {
            self.payload = Some(vec![0; decode_length(&self.prefix)?]);
        }
        let payload = self.payload.as_mut().expect("payload initialized");
        while self.payload_read < payload.len() {
            let count = receiver
                .read(&mut payload[self.payload_read..])
                .await
                .map_err(map_stream_error)?
                .ok_or(TransportError::Eof)?;
            self.payload_read += count;
        }
        let payload = self.payload.take().expect("payload initialized");
        self.prefix_read = 0;
        self.payload_read = 0;
        Ok(decode_payload(&payload)?)
    }
}

/// Reads one length-prefixed frame and decodes it.
///
/// The caller must complete this future or discard the stream. Session methods
/// retain partial frames and are suitable for use in `select!` loops.
pub async fn recv_message(receiver: &mut RecvStream) -> TransportResult<Message> {
    MessageReader::default().recv(receiver).await
}

fn map_stream_error(error: quinn::ReadError) -> TransportError {
    match error {
        quinn::ReadError::ConnectionLost(error) => TransportError::Connection(error),
        other => TransportError::Read(other),
    }
}

/// Extracts the peer's end-entity certificate DER from a completed
/// connection.
fn channel_binding(connection: &Connection) -> TransportResult<[u8; 32]> {
    let mut binding = [0u8; 32];
    connection
        .export_keying_material(&mut binding, b"EXPORTER-Channel-Binding", b"")
        .map_err(|_| TransportError::ChannelBinding)?;
    Ok(binding)
}

fn peer_cert_der(connection: &Connection) -> TransportResult<Vec<u8>> {
    let identity = connection
        .peer_identity()
        .ok_or(TransportError::NoPeerCertificate)?;
    let chain = identity
        .downcast_ref::<Vec<rustls::pki_types::CertificateDer<'static>>>()
        .ok_or(TransportError::NoPeerCertificate)?;
    let end_entity = chain.first().ok_or(TransportError::NoPeerCertificate)?;
    Ok(end_entity.as_ref().to_vec())
}

/// The TLS server name for a pinned connection: derived from the pinned
/// certificate so the SNI matches the agent's identity certificate.
fn pinned_server_name(cert_der: &[u8]) -> TransportResult<String> {
    let device_id = device_id_from_cert_der(cert_der)?;
    let fingerprint: String = device_id.chars().take(12).collect();
    Ok(format!("relay-{fingerprint}.local"))
}

/// Wraps a rustls client configuration for quinn.
fn to_quinn_client_config(config: ClientConfig) -> TransportResult<quinn::ClientConfig> {
    let quic = quinn::crypto::rustls::QuicClientConfig::try_from(config)
        .map_err(|error| TransportError::TlsConfig(error.to_string()))?;
    Ok(quinn::ClientConfig::new(Arc::new(quic)))
}
