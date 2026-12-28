//! Verify a trust change while the authenticated handshake is in flight.
use relay_identity::DeviceIdentity;
use relay_mobile_core::controller::{Controller, Route};
use relay_pairing::{TrustStore, TrustedDevice};
use relay_protocol::{Message, PROTOCOL_VERSION, PeerInfo};
use relay_transport::AgentServer;
use std::time::Duration;

fn info(id: &DeviceIdentity) -> PeerInfo {
    PeerInfo {
        device_id: id.device_id().into(),
        name: "Test host".into(),
        os: "linux".into(),
        arch: "x86_64".into(),
        agent_version: "test".into(),
        uptime_ms: 0,
    }
}

async fn check_handshake_trust_change(replace_pin: bool) {
    let dir = tempfile::tempdir().unwrap();
    let mobile = DeviceIdentity::generate().unwrap();
    let host = DeviceIdentity::generate().unwrap();
    let alternate = DeviceIdentity::generate().unwrap();
    let data = dir.path().join("mobile");
    let controller = Controller::new(mobile.key_pem(), mobile.cert_pem(), data.clone()).unwrap();
    let device = TrustedDevice {
        device_id: host.device_id().into(),
        name: "Test host".into(),
        os: "linux".into(),
        tls_cert_pem: host.cert_pem().into(),
        endpoint_hint: None,
        manual_endpoint: false,
        paired_at_ms: 1,
        protocol_version: PROTOCOL_VERSION,
    };
    controller.trust.add(device.clone()).unwrap();
    let external = TrustStore::open(TrustStore::in_directory(&data)).unwrap();
    let server = AgentServer::bind(&host, "127.0.0.1:0".parse().unwrap()).unwrap();
    let address = server.local_addr().unwrap();
    let id = host.device_id().to_owned();
    let (done_tx, done_rx) = tokio::sync::oneshot::channel();
    let task = tokio::spawn(async move {
        let mut session = server.accept().await.unwrap();
        assert!(matches!(
            session.recv().await.unwrap(),
            Message::Hello { .. }
        ));
        if replace_pin {
            let mut changed = device;
            changed.tls_cert_pem = alternate.cert_pem().into();
            external.add(changed).unwrap();
        } else {
            assert!(external.remove(&device.device_id).unwrap());
        }
        session
            .send(&Message::HelloAck {
                version: PROTOCOL_VERSION,
                peer: info(&host),
            })
            .await
            .unwrap();
        let _ = done_rx.await;
    });
    let route = Route {
        address: Some(address),
        internet: None,
    };
    let result = tokio::time::timeout(
        Duration::from_secs(12),
        controller.trusted(&id, Some(route)),
    )
    .await
    .unwrap();
    assert!(
        result.is_err(),
        "a changed trust entry must reject the connection"
    );
    let _ = done_tx.send(());
    task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn revocation_during_handshake_is_rejected() {
    check_handshake_trust_change(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pin_change_during_handshake_is_rejected() {
    check_handshake_trust_change(true).await;
}
