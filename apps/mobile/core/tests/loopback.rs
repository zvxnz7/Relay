//! Exercises real loopback QUIC/TLS, invitation pairing, pinning and desktop channels.
//! The host sends synthetic video bytes, so this does not validate native decoding.
use relay_clipboard::{
    Activation, Config, Direction, Format, Peer, Representation, Snapshot, SyncEngine, Update,
};
use relay_identity::DeviceIdentity;
use relay_mobile_core::{
    controller::{Controller, Route},
    session::{Options, Session},
    wire::{self, Control, InputKind, State},
};
use relay_pairing::invitation::InvitationStore;
use relay_protocol::{Message, PeerInfo};
use relay_transport::AgentServer;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Serialize, Deserialize)]
enum HostQuality {
    Low,
    Standard,
    High,
}
#[derive(Serialize, Deserialize)]
struct HostOffer {
    version: u16,
    host: bool,
    control: bool,
    clipboard: bool,
    files: bool,
    clipboard_files: bool,
    audio: bool,
    microphone: bool,
    audio_quality: HostQuality,
    width: u32,
    height: u32,
    display: String,
    decode_codecs: u8,
}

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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn invitation_pins_identity_and_desktop_channels_work() {
    let directory = tempfile::tempdir().unwrap();
    let host = DeviceIdentity::generate().unwrap();
    let mobile = DeviceIdentity::generate().unwrap();
    let controller = std::sync::Arc::new(
        Controller::new(
            mobile.key_pem(),
            mobile.cert_pem(),
            directory.path().join("mobile"),
        )
        .unwrap(),
    );
    let invitations = InvitationStore::new(&directory.path().join("host"));
    let (invitation, _) = invitations.issue(host.device_id()).unwrap();
    let server = AgentServer::bind(&host, "127.0.0.1:0".parse().unwrap()).unwrap();
    let address = server.local_addr().unwrap();
    let route = Route {
        address: Some(address),
        internet: None,
    };
    let expected_mobile = mobile.device_id().to_owned();
    let host_id = host.device_id().to_owned();
    let (complete_tx, complete_rx) = tokio::sync::oneshot::channel();
    let host_task = tokio::spawn(async move {
        let mut pairing = server.accept().await.unwrap();
        assert_eq!(pairing.peer_device_id(), expected_mobile);
        pairing.handshake(info(&host)).await.unwrap();
        let (request_id, token) = match pairing.recv().await.unwrap() {
            Message::PairingInvitation { request_id, token } => (request_id, token),
            _ => panic!("Expected invitation"),
        };
        assert!(invitations.consume(&token).unwrap());
        pairing
            .send(&Message::PairingApproved {
                request_id,
                device_id: host.device_id().into(),
            })
            .await
            .unwrap();
        // Keep the connection alive until the controller has received the approval.
        let mut desktop = server.accept().await.unwrap();
        assert_eq!(desktop.peer_device_id(), expected_mobile);
        desktop.handshake(info(&host)).await.unwrap();
        let (conn, mut control_tx, mut control_rx) = desktop.into_streams();
        let mut pairs = Vec::new();
        for tag in 1..=7 {
            let (tx, mut rx) = conn.accept_bi().await.unwrap();
            assert_eq!(wire::recv::<u8>(&mut rx, 8).await.unwrap(), tag);
            pairs.push((tx, rx));
        }
        let offer: HostOffer = wire::recv(&mut control_rx, 4096).await.unwrap();
        assert!(!offer.host && offer.version == 8 && offer.decode_codecs == 1);
        wire::send(
            &mut control_tx,
            &HostOffer {
                version: 8,
                host: true,
                control: true,
                clipboard: true,
                files: false,
                clipboard_files: false,
                audio: false,
                microphone: false,
                audio_quality: HostQuality::Standard,
                width: 1280,
                height: 720,
                display: "test".into(),
                decode_codecs: 1,
            },
            4096,
        )
        .await
        .unwrap();
        let (mut video, _) = pairs.remove(0);
        wire::send(&mut video, &(0u8, 1u64, 10u64, true, 2u32, 3u32), 64)
            .await
            .unwrap();
        video.write_all(&[0, 1, 2, 3, 4]).await.unwrap();
        let (mut clip_tx, mut clip_rx) = pairs.remove(0);
        let mut clip = SyncEngine::new(
            host.device_id().into(),
            Config {
                direction: Direction::Both,
                formats: vec![Format::Text, Format::Image],
                max_bytes: 4 * 1024 * 1024,
                compression: true,
            },
        )
        .unwrap();
        clip.set_peer(
            expected_mobile.clone(),
            Peer::from_capabilities(Direction::Both, clip.capabilities()),
        )
        .unwrap();
        clip.activate(Activation::RemoteSession).unwrap();
        let updates = clip
            .local_change(&Snapshot {
                representations: vec![Representation::Text("from host".into())],
            })
            .unwrap();
        wire::send(&mut clip_tx, &updates[0].1, 4 * 1024 * 1024 + 4096)
            .await
            .unwrap();
        let mut event = false;
        loop {
            match wire::recv::<Control>(&mut control_rx, 256).await.unwrap() {
                Control::Pulse => {
                    wire::send(&mut control_tx, &Control::Pulse, 256)
                        .await
                        .unwrap();
                }
                Control::Event(e) => {
                    assert!(matches!(
                        e.kind,
                        InputKind::Key {
                            key: 4,
                            state: State::Down
                        }
                    ));
                    event = true;
                }
                Control::Release => {
                    assert!(event);
                    break;
                }
            }
        }
        let update: Update = wire::recv(&mut clip_rx, 4 * 1024 * 1024 + 4096)
            .await
            .unwrap();
        let snapshot = clip.receive(&expected_mobile, &update).unwrap().unwrap();
        assert!(
            matches!(&snapshot.representations[..],[Representation::Text(text)] if text=="from mobile")
        );
        let _ = complete_tx.send(());
        // Keep all stream handles alive until the client closes.
        conn.closed().await;
    });
    let paired = tokio::time::timeout(
        Duration::from_secs(10),
        controller.pair_invitation(&invitation, route.clone()),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(paired, host_id);
    assert!(controller.trust.contains(&host_id));
    let session = Session::start(
        controller.clone(),
        host_id.clone(),
        Some(route),
        Options {
            control: true,
            clipboard: true,
            files: false,
            audio: false,
        },
        directory.path().join("mobile"),
    )
    .await
    .unwrap();
    assert!(session.check_id(session.id()).is_ok());
    assert!(session.check_id(uuid::Uuid::nil()).is_err());
    let frame = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(frame) = session.frame() {
                break frame;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(&frame[17..], &[0, 1, 2, 3, 4]);
    let event = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(event) = session.next_event() {
                break event;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(event["text"], "from host");
    session
        .input(InputKind::Key {
            key: 4,
            state: State::Down,
        })
        .unwrap();
    session.release_input().unwrap();
    session
        .clipboard(Snapshot {
            representations: vec![Representation::Text("from mobile".into())],
        })
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), complete_rx)
        .await
        .unwrap()
        .unwrap();
    session.stop();
    tokio::time::timeout(Duration::from_secs(5), host_task)
        .await
        .unwrap()
        .unwrap();
    controller.trust.remove(&host_id).unwrap();
    assert!(controller.trusted(&host_id, None).await.is_err());
}
