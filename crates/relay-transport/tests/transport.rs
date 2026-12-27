//! Loopback transport tests: pinned vs changed identities, pairing mode,
//! version and identity cross-checks, disconnect propagation and frame
//! bounds — all over a real QUIC connection on 127.0.0.1.
//!
//! quinn generates the server's TLS flight only once the incoming connection
//! is accepted, and `accept_bi()` resolves only once the client writes to the
//! stream it opened. The two sides therefore have to be driven
//! *concurrently* — exactly what the agent runtime's persistent accept loop
//! does in production. Every test below runs both sides inside `tokio::join!`
//! (or a spawned accept task) so neither side waits on the other.

use std::future::Future;
use std::net::SocketAddr;
use std::time::Duration;

use relay_identity::DeviceIdentity;
use relay_protocol::{Message, PeerInfo, ProtocolError, encode};
use relay_transport::{
    AgentServer, AgentSession, ClientTransport, ConnectMode, RelayConnection, TransportError,
    TransportResult,
};

fn loopback() -> SocketAddr {
    "127.0.0.1:0".parse().expect("valid loopback address")
}

fn peer_info(identity: &DeviceIdentity, name: &str) -> PeerInfo {
    PeerInfo {
        device_id: identity.device_id().to_owned(),
        name: name.to_owned(),
        os: "linux".to_owned(),
        arch: "x86_64".to_owned(),
        agent_version: "0.1.0".to_owned(),
        uptime_ms: 0,
    }
}

/// Fails the test instead of hanging forever on a stalled handshake.
async fn bounded<T>(future: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(15), future)
        .await
        .expect("transport operation timed out")
}

/// Drives the controller side (connect + handshake) and the agent side
/// (accept + handshake) concurrently and returns both endpoints.
///
/// The controller's `handshake` yields the **agent's** `PeerInfo` (it comes
/// back in `HelloAck`); the agent's `handshake` yields the **controller's**
/// `PeerInfo` (it comes back in `Hello`). Both are cross-checked against the
/// certificate the peer presented, so the returned ids are certificate-derived.
async fn paired(
    client: &ClientTransport,
    server: &AgentServer,
    controller: &DeviceIdentity,
    agent: &DeviceIdentity,
    addr: SocketAddr,
    mode: ConnectMode<'_>,
) -> (
    TransportResult<(RelayConnection, PeerInfo)>,
    TransportResult<(AgentSession, PeerInfo)>,
) {
    tokio::join!(
        async {
            let mut connection = bounded(client.connect(controller, addr, mode)).await?;
            let agent_info =
                bounded(connection.handshake(peer_info(controller, "controller"))).await?;
            Ok::<(RelayConnection, PeerInfo), TransportError>((connection, agent_info))
        },
        async {
            let mut session = bounded(server.accept()).await?;
            let controller_info = bounded(session.handshake(peer_info(agent, "agent"))).await?;
            Ok::<(AgentSession, PeerInfo), TransportError>((session, controller_info))
        },
    )
}

#[tokio::test]
async fn pinned_connection_succeeds_and_exchanges_messages() {
    let agent = DeviceIdentity::generate().expect("agent identity");
    let controller = DeviceIdentity::generate().expect("controller identity");

    let server = AgentServer::bind(&agent, loopback()).expect("bind agent");
    let addr = server.local_addr().expect("local addr");
    let client = ClientTransport::new(loopback()).expect("bind client");

    let (client_side, server_side) = paired(
        &client,
        &server,
        &controller,
        &agent,
        addr,
        ConnectMode::Pinned {
            cert_der: agent.cert_der(),
        },
    )
    .await;
    let (mut connection, agent_info) = client_side.expect("pinned connect + handshake");
    let (mut session, controller_info) = server_side.expect("accept + handshake");

    // Peer identities come from the certificates, not from the claims.
    assert_eq!(connection.peer_device_id(), agent.device_id());
    assert_eq!(session.peer_device_id(), controller.device_id());
    assert_eq!(agent_info.device_id, agent.device_id());
    assert_eq!(controller_info.device_id, controller.device_id());
    assert_eq!(
        connection.channel_binding().expect("controller binding"),
        session.channel_binding().expect("agent binding")
    );

    // A second TLS connection between the same identities has a new binding.
    let (second_client, second_agent) = paired(
        &client,
        &server,
        &controller,
        &agent,
        addr,
        ConnectMode::Pinned {
            cert_der: agent.cert_der(),
        },
    )
    .await;
    let (second_connection, _) = second_client.expect("second controller");
    let (second_session, _) = second_agent.expect("second agent");
    assert_ne!(
        connection.channel_binding().expect("first binding"),
        second_connection.channel_binding().expect("second binding")
    );
    second_connection.close("test done");
    second_session.close("test done");

    // A heartbeat round trip over the control stream.
    connection
        .send(&Message::Heartbeat { sent_ms: 42 })
        .await
        .expect("send heartbeat");
    match session.recv().await.expect("agent recv") {
        Message::Heartbeat { sent_ms: 42 } => {}
        other => panic!("expected heartbeat, got {other:?}"),
    }
    session
        .send(&Message::HeartbeatAck {
            sent_ms: 42,
            uptime_ms: 7,
        })
        .await
        .expect("send heartbeat ack");
    match connection.recv().await.expect("controller recv") {
        Message::HeartbeatAck {
            sent_ms: 42,
            uptime_ms: 7,
        } => {}
        other => panic!("expected heartbeat ack, got {other:?}"),
    }

    connection.close("test done");
    session.close("test done");
}

#[tokio::test]
async fn partial_frames_survive_cancelled_receives_on_both_sides() {
    let agent = DeviceIdentity::generate().unwrap();
    let controller = DeviceIdentity::generate().unwrap();
    let server = AgentServer::bind(&agent, loopback()).unwrap();
    let client = ClientTransport::new(loopback()).unwrap();
    let (client_side, server_side) = paired(
        &client,
        &server,
        &controller,
        &agent,
        server.local_addr().unwrap(),
        ConnectMode::Pinned {
            cert_der: agent.cert_der(),
        },
    )
    .await;
    let (connection, _) = client_side.unwrap();
    let (mut session, _) = server_side.unwrap();
    let (_connection, mut sender, _receiver) = connection.into_streams();
    let message = Message::Goodbye {
        reason: "a fragmented frame".repeat(4),
    };
    let frame = encode(&message).unwrap();
    sender.write_all(&frame[..2]).await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(50), session.recv())
            .await
            .is_err()
    );
    sender.write_all(&frame[2..6]).await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(50), session.recv())
            .await
            .is_err()
    );
    sender.write_all(&frame[6..]).await.unwrap();
    assert_eq!(bounded(session.recv()).await.unwrap(), message);

    let (client_side, server_side) = paired(
        &client,
        &server,
        &controller,
        &agent,
        server.local_addr().unwrap(),
        ConnectMode::Pinned {
            cert_der: agent.cert_der(),
        },
    )
    .await;
    let (mut connection, _) = client_side.unwrap();
    let (session, _) = server_side.unwrap();
    let (_connection, mut sender, _receiver) = session.into_streams();
    sender.write_all(&frame[..6]).await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(50), connection.recv())
            .await
            .is_err()
    );
    sender.write_all(&frame[6..]).await.unwrap();
    assert_eq!(bounded(connection.recv()).await.unwrap(), message);
}

#[tokio::test]
async fn changed_identity_is_rejected_in_pinned_mode() {
    let original_agent = DeviceIdentity::generate().expect("original identity");
    let reissued_agent = DeviceIdentity::generate().expect("reissued identity");
    let controller = DeviceIdentity::generate().expect("controller identity");

    // The agent comes back with a brand new identity (new key, new cert).
    let server = AgentServer::bind(&reissued_agent, loopback()).expect("bind agent");
    let addr = server.local_addr().expect("local addr");
    let client = ClientTransport::new(loopback()).expect("bind client");

    // Pinned to the *original* certificate: the reissued agent must be
    // rejected. Both sides are driven concurrently so the server actually
    // presents its (new) certificate.
    let (connect_result, _accept_result) = tokio::join!(
        bounded(client.connect(
            &controller,
            addr,
            ConnectMode::Pinned {
                cert_der: original_agent.cert_der(),
            },
        )),
        bounded(server.accept()),
    );

    let error = connect_result.expect_err("pinned connect must reject a changed identity");
    assert!(
        matches!(
            error,
            TransportError::Connection(_) | TransportError::Connect(_)
        ),
        "unexpected error shape: {error}"
    );

    // The same agent accepts the controller when pinning is skipped
    // (pairing mode), proving the rejection came from the pin, not the peer.
    let (client_side, server_side) = paired(
        &client,
        &server,
        &controller,
        &reissued_agent,
        addr,
        ConnectMode::Pairing,
    )
    .await;
    let (connection, _agent_info) = client_side.expect("pairing connect");
    let (_session, controller_info) = server_side.expect("accept + handshake");

    assert_eq!(controller_info.device_id, controller.device_id());
    assert_eq!(connection.peer_device_id(), reissued_agent.device_id());
}

#[tokio::test]
async fn pairing_mode_accepts_an_untrusted_agent() {
    let agent = DeviceIdentity::generate().expect("agent identity");
    let controller = DeviceIdentity::generate().expect("controller identity");

    let server = AgentServer::bind(&agent, loopback()).expect("bind agent");
    let addr = server.local_addr().expect("local addr");
    let client = ClientTransport::new(loopback()).expect("bind client");

    let (client_side, server_side) = paired(
        &client,
        &server,
        &controller,
        &agent,
        addr,
        ConnectMode::Pairing,
    )
    .await;
    let (connection, agent_info) = client_side.expect("pairing connect");
    let (_session, controller_info) = server_side.expect("accept + handshake");

    assert_eq!(agent_info.device_id, agent.device_id());
    assert_eq!(controller_info.device_id, controller.device_id());
    assert_eq!(connection.peer_device_id(), agent.device_id());
}

#[tokio::test]
async fn version_mismatch_is_reported_to_the_controller() {
    let agent = DeviceIdentity::generate().expect("agent identity");
    let controller = DeviceIdentity::generate().expect("controller identity");

    let server = AgentServer::bind(&agent, loopback()).expect("bind agent");
    let addr = server.local_addr().expect("local addr");
    let client = ClientTransport::new(loopback()).expect("bind client");

    // The controller announces a version the agent does not support. The
    // agent's handshake rejects it and reports the error back over the same
    // connection; both sides run concurrently. The agent's session is
    // *returned* (not dropped) so the connection stays open long enough for
    // the controller to read the error frame — dropping the session would
    // implicitly close the connection first and lose the frame.
    let (agent_side, controller_recv) = tokio::join!(
        async {
            let mut session = bounded(server.accept()).await.expect("accept");
            let result = bounded(session.handshake(peer_info(&agent, "agent"))).await;
            (session, result)
        },
        async {
            let mut connection = bounded(client.connect(&controller, addr, ConnectMode::Pairing))
                .await
                .expect("pairing connect");
            bounded(connection.send(&Message::Hello {
                version: 99,
                peer: peer_info(&controller, "controller"),
            }))
            .await
            .expect("send hello");
            bounded(connection.recv()).await
        },
    );

    let (_agent_session, agent_result) = agent_side;
    assert!(
        matches!(
            agent_result,
            Err(TransportError::Protocol(ProtocolError::VersionMismatch {
                peer: 99,
                ..
            }))
        ),
        "unexpected agent result: {agent_result:?}"
    );

    // The controller learns about the mismatch from the agent's error frame.
    match controller_recv {
        Ok(Message::Error { code, .. }) => assert_eq!(code, "version_mismatch"),
        other => panic!("expected error message, got {other:?}"),
    }
}

#[tokio::test]
async fn identity_claim_mismatch_is_rejected_by_the_agent() {
    let agent = DeviceIdentity::generate().expect("agent identity");
    let controller = DeviceIdentity::generate().expect("controller identity");

    let server = AgentServer::bind(&agent, loopback()).expect("bind agent");
    let addr = server.local_addr().expect("local addr");
    let client = ClientTransport::new(loopback()).expect("bind client");

    // Claim a device identifier that does not match the presented certificate.
    let mut lying_peer = peer_info(&controller, "controller");
    lying_peer.device_id = "f".repeat(64);

    // As above, the agent's session is returned (not dropped) so the
    // connection stays open long enough for the controller to read the error
    // frame that the agent sends in rejection.
    let (agent_side, controller_recv) = tokio::join!(
        async {
            let mut session = bounded(server.accept()).await.expect("accept");
            let result = bounded(session.handshake(peer_info(&agent, "agent"))).await;
            (session, result)
        },
        async {
            let mut connection = bounded(client.connect(&controller, addr, ConnectMode::Pairing))
                .await
                .expect("pairing connect");
            bounded(connection.send(&Message::Hello {
                version: relay_protocol::PROTOCOL_VERSION,
                peer: lying_peer,
            }))
            .await
            .expect("send hello");
            bounded(connection.recv()).await
        },
    );

    let (_agent_session, agent_result) = agent_side;
    assert!(
        matches!(
            agent_result,
            Err(TransportError::Protocol(
                ProtocolError::IdentityChanged { .. }
            ))
        ),
        "unexpected agent result: {agent_result:?}"
    );

    match controller_recv {
        Ok(Message::Error { code, .. }) => assert_eq!(code, "identity_changed"),
        other => panic!("expected error message, got {other:?}"),
    }
}

#[tokio::test]
async fn agent_disconnect_is_observed_by_the_controller() {
    let agent = DeviceIdentity::generate().expect("agent identity");
    let controller = DeviceIdentity::generate().expect("controller identity");

    let server = AgentServer::bind(&agent, loopback()).expect("bind agent");
    let addr = server.local_addr().expect("local addr");
    let client = ClientTransport::new(loopback()).expect("bind client");

    let (client_side, server_side) = paired(
        &client,
        &server,
        &controller,
        &agent,
        addr,
        ConnectMode::Pairing,
    )
    .await;
    let (mut connection, _agent_info) = client_side.expect("client connect + handshake");
    let (session, _controller_info) = server_side.expect("accept + handshake");

    // The agent hangs up; the controller must observe the disconnect instead
    // of blocking forever.
    session.close("agent going away");
    let error = bounded(connection.recv())
        .await
        .expect_err("controller must see the disconnect");
    assert!(
        matches!(
            error,
            TransportError::Connection(_) | TransportError::Eof | TransportError::Read(_)
        ),
        "unexpected disconnect error: {error}"
    );
}

#[tokio::test]
async fn oversized_message_is_rejected_on_send() {
    let agent = DeviceIdentity::generate().expect("agent identity");
    let controller = DeviceIdentity::generate().expect("controller identity");

    let server = AgentServer::bind(&agent, loopback()).expect("bind agent");
    let addr = server.local_addr().expect("local addr");
    let client = ClientTransport::new(loopback()).expect("bind client");

    // The agent's accept loop must be running for the server's TLS flight to
    // be generated, so spawn it; it will park on `accept_bi` because the
    // oversized frame is rejected before any bytes are written.
    let accept_task = tokio::spawn(async move { server.accept().await });

    let mut connection = bounded(client.connect(&controller, addr, ConnectMode::Pairing))
        .await
        .expect("pairing connect");

    let huge = Message::Goodbye {
        reason: "x".repeat(relay_protocol::MAX_FRAME_BYTES),
    };
    let error = connection.send(&huge).await.expect_err("oversized send");
    assert!(
        matches!(
            error,
            TransportError::Protocol(ProtocolError::Oversized { .. })
        ),
        "unexpected error: {error}"
    );

    connection.close("test done");
    accept_task.abort();
}
