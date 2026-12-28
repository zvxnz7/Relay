//! Controllerâ†”agent loopback integration tests.
//!
//! Every test runs a real [`relay_agent::AgentRuntime`] and a real
//! [`ControllerRuntime`] over QUIC on 127.0.0.1 with isolated temp
//! identities. Devices are injected straight into the discovery registry so
//! the tests are deterministic (mDNS itself is covered by the discovery
//! crate's own loopback tests). Approval happens through the same
//! `PairingRegistry::set_status` call the `relay-agent pair approve` CLI
//! uses, which is the headless approval path.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use relay_controller::{
    ConnectionState, ControllerConfig, ControllerRuntime, DeviceCommand, DeviceEvent,
};
use relay_discovery::DiscoveredDevice;
use relay_pairing::{
    PairingRegistry, PairingRegistryConfig, PairingStatus, TrustStore, current_time_ms,
};

/// Creates an isolated temp directory for one runtime.
fn temp_directory(tag: &str) -> PathBuf {
    let directory = std::env::temp_dir().join(format!(
        "relay-controller-test-{tag}-{}-{}",
        std::process::id(),
        current_time_ms()
    ));
    fs::create_dir_all(&directory).expect("mkdir");
    directory
}

/// Initializes tracing once per test process (tests run in threads).
fn init_tracing() {
    use tracing_subscriber::EnvFilter;
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        "relay_agent=debug,relay_controller=debug,relay_transport=debug".into()
    });
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
}

fn controller_config(directory: PathBuf) -> ControllerConfig {
    ControllerConfig {
        discovery_enabled: false,
        data_dir: directory,
        heartbeat_interval: Duration::from_millis(500),
        heartbeat_timeout: Duration::from_secs(3),
        reconnect_min: Duration::from_millis(250),
        reconnect_max: Duration::from_secs(2),
        registry_stale_after: Duration::from_secs(900),
    }
}

/// Keep the test agent on loopback. Discovery is injected independently.
fn agent_bind() -> std::net::SocketAddr {
    "127.0.0.1:0".parse().expect("loopback address")
}

/// The loopback dial address of a bound agent.
fn dial_address(agent: &relay_agent::AgentRuntime) -> String {
    format!("127.0.0.1:{}", agent.local_addr().port())
}

/// Injects (or refreshes) a discovered device in the controller registry.
///
/// The fullname is synthetic so a real mDNS goodbye from the agent cannot
/// remove the entry out from under a test.
fn inject_device(runtime: &ControllerRuntime, device_id: &str, name: &str, endpoint: String) {
    runtime.registry().update(DiscoveredDevice {
        device_id: device_id.to_owned(),
        name: name.to_owned(),
        os: "windows".to_owned(),
        arch: "x86_64".to_owned(),
        protocol_version: 1,
        agent_version: "0.1.0".to_owned(),
        endpoint,
        fullname: format!("injected-{device_id}._relay._udp.local."),
        last_seen_ms: current_time_ms(),
    });
}

fn find_device(
    runtime: &ControllerRuntime,
    device_id: &str,
) -> Option<relay_controller::DeviceView> {
    runtime
        .devices()
        .into_iter()
        .find(|device| device.device_id == device_id)
}

#[tokio::test]
async fn invitation_pairs_without_simultaneous_approval_and_is_single_use() {
    let agent_dir = tempfile::tempdir().unwrap();
    let controller_dir = tempfile::tempdir().unwrap();
    let other_dir = tempfile::tempdir().unwrap();
    let agent = relay_agent::AgentRuntime::start(relay_agent::AgentConfig {
        data_dir: agent_dir.path().to_owned(),
        bind_addr: agent_bind(),
        display_name: Some("Invitation host".into()),
        pairing: PairingRegistryConfig::default(),
    })
    .await
    .unwrap();
    let runtime = ControllerRuntime::start(controller_config(controller_dir.path().to_owned()))
        .await
        .unwrap();
    let other = ControllerRuntime::start(controller_config(other_dir.path().to_owned()))
        .await
        .unwrap();
    let store = relay_pairing::invitation::InvitationStore::new(agent_dir.path());
    let (invitation, _) = store.issue(agent.device_id()).unwrap();
    let address = agent.local_addr();
    let wrong_host = invitation.replacen(agent.device_id(), &"0".repeat(64), 1);
    assert!(
        runtime
            .pair_with_invitation(&wrong_host, Some(address))
            .await
            .is_err()
    );
    let id = runtime
        .pair_with_invitation(&invitation, Some(address))
        .await
        .unwrap();
    assert_eq!(id, agent.device_id());
    assert!(agent.trust_store().get(runtime.device_id()).is_some());
    assert!(runtime.trust_store().contains(&id));
    assert!(
        other
            .pair_with_invitation(&invitation, Some(address))
            .await
            .is_err()
    );
    assert!(!agent.trust_store().contains(other.device_id()));
    wait_for(
        Duration::from_secs(15),
        "automatic pinned connection",
        || find_device(&runtime, &id).filter(|device| device.state == ConnectionState::Connected),
    )
    .await;
    runtime.shutdown().await;
    other.shutdown().await;
    agent.shutdown().await;
}

/// Polls `probe` every 100 ms until it returns `Some`, failing after
/// `timeout`.
async fn wait_for<T>(
    timeout: Duration,
    description: &str,
    mut probe: impl FnMut() -> Option<T>,
) -> T {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(value) = probe() {
            return value;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {description}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Runs the full pairing handshake against a freshly discovered agent and
/// returns the agent's registry request id and the shared SAS.
async fn pair_agent(
    runtime: &ControllerRuntime,
    agent_directory: &Path,
    device_id: &str,
) -> (String, String) {
    // The device appears as discovered.
    let discovered = wait_for(Duration::from_secs(10), "device discovery", || {
        find_device(runtime, device_id)
    })
    .await;
    assert_eq!(discovered.state, ConnectionState::Discovered);
    assert!(!discovered.trusted);

    // Start pairing; the SAS must surface on the controller side.
    assert!(runtime.send(device_id, DeviceCommand::Pair));
    let pairing = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let Some(view) = find_device(runtime, device_id).filter(|view| {
                view.state == ConnectionState::Pairing && view.pairing_code.is_some()
            }) {
                break view;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("pairing timed out: {:?}", runtime.devices()));
    let controller_sas = pairing.pairing_code.clone().expect("pairing code");

    // The agent-side registry holds the same request and SAS; approving it
    // is exactly what `relay-agent pair approve` does.
    let registry = PairingRegistry::open(agent_directory, PairingRegistryConfig::default())
        .expect("agent registry");
    let requests = registry.list();
    assert_eq!(requests.len(), 1, "exactly one pending pairing request");
    let request = &requests[0];
    assert_eq!(
        request.controller_device_id,
        runtime.device_id(),
        "the pending request belongs to this controller"
    );
    assert_eq!(
        request.short_auth_string, controller_sas,
        "the SAS derived on both sides must match"
    );
    registry
        .set_status(&request.request_id, PairingStatus::Approved)
        .expect("approve on the agent");

    // The user confirms the SAS match; pairing completes.
    assert!(runtime.send(device_id, DeviceCommand::ConfirmPairing));
    let connected = wait_for(Duration::from_secs(30), "paired connection", || {
        find_device(runtime, device_id)
            .filter(|view| view.state == ConnectionState::Connected && view.trusted)
    })
    .await;
    assert!(connected.pairing_code.is_none());

    (request.request_id.clone(), controller_sas)
}

#[tokio::test]
async fn pairs_survives_agent_restart_and_reconnects_pinned() {
    init_tracing();
    let controller_dir = temp_directory("main-controller");
    let agent_dir = temp_directory("main-agent");

    let agent = relay_agent::AgentRuntime::start(relay_agent::AgentConfig {
        data_dir: agent_dir.clone(),
        bind_addr: agent_bind(),
        display_name: Some("Loopback Agent".to_owned()),
        pairing: PairingRegistryConfig::default(),
    })
    .await
    .expect("agent start");
    let agent_device_id = agent.device_id().to_owned();
    let agent_endpoint = dial_address(&agent);

    let runtime = ControllerRuntime::start(controller_config(controller_dir.clone()))
        .await
        .expect("controller start");
    let controller_device_id = runtime.device_id().to_owned();
    let mut events = runtime.subscribe();

    inject_device(
        &runtime,
        &agent_device_id,
        "Loopback Agent",
        agent_endpoint.clone(),
    );
    pair_agent(&runtime, &agent_dir, &agent_device_id).await;

    // Both sides now trust each other.
    let agent_trust = TrustStore::open(TrustStore::in_directory(&agent_dir)).expect("agent trust");
    assert!(agent_trust.contains(&controller_device_id));
    let controller_trust =
        TrustStore::open(TrustStore::in_directory(&controller_dir)).expect("controller trust");
    assert!(controller_trust.contains(&agent_device_id));

    // The connection survives several heartbeat cycles.
    tokio::time::sleep(Duration::from_millis(2500)).await;
    let stable = find_device(&runtime, &agent_device_id).expect("device still listed");
    assert_eq!(stable.state, ConnectionState::Connected);

    // Events were broadcast for the lifecycle.
    let mut saw_pairing_code = false;
    let mut saw_connected = false;
    while let Ok(event) = events.try_recv() {
        match event {
            DeviceEvent::Updated { device } => {
                if device.pairing_code.is_some() {
                    saw_pairing_code = true;
                }
                if device.state == ConnectionState::Connected {
                    saw_connected = true;
                }
            }
            DeviceEvent::Added { .. } | DeviceEvent::Removed { .. } => {}
        }
    }
    assert!(saw_pairing_code, "a pairing-code event was broadcast");
    assert!(saw_connected, "a connected event was broadcast");

    // The agent goes away; the controller must notice and start reconnecting.
    agent.shutdown().await;
    inject_device(
        &runtime,
        &agent_device_id,
        "Loopback Agent",
        agent_endpoint.clone(),
    );
    let reconnecting = wait_for(Duration::from_secs(15), "reconnect backoff", || {
        find_device(&runtime, &agent_device_id)
            .filter(|view| view.state == ConnectionState::Reconnecting)
    })
    .await;
    assert!(reconnecting.detail.is_some());

    // A new agent process with the *same* identity file reconnects pinned.
    let agent2 = relay_agent::AgentRuntime::start(relay_agent::AgentConfig {
        data_dir: agent_dir.clone(),
        bind_addr: agent_bind(),
        display_name: Some("Loopback Agent".to_owned()),
        pairing: PairingRegistryConfig::default(),
    })
    .await
    .expect("agent restart");
    let endpoint2 = dial_address(&agent2);
    inject_device(&runtime, &agent_device_id, "Loopback Agent", endpoint2);

    let reconnected = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            if let Some(view) = find_device(&runtime, &agent_device_id)
                .filter(|view| view.state == ConnectionState::Connected)
            {
                break view;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("pinned reconnect timed out: {:?}", runtime.devices()));
    assert!(reconnected.trusted);

    // Forgetting the device revokes trust on the controller side.
    assert!(runtime.send(&agent_device_id, DeviceCommand::Forget));
    let forgotten = wait_for(Duration::from_secs(10), "forget", || {
        find_device(&runtime, &agent_device_id)
            .filter(|view| !view.trusted && view.state == ConnectionState::Discovered)
    })
    .await;
    assert!(!forgotten.trusted);

    runtime.shutdown().await;
    agent2.shutdown().await;

    let _ = fs::remove_dir_all(&controller_dir);
    let _ = fs::remove_dir_all(&agent_dir);
}

#[tokio::test]
async fn changed_identity_is_rejected_and_requires_repair() {
    init_tracing();
    let controller_dir = temp_directory("change-controller");
    let agent_dir = temp_directory("change-agent");
    let new_agent_dir = temp_directory("change-agent-reissued");

    let agent = relay_agent::AgentRuntime::start(relay_agent::AgentConfig {
        data_dir: agent_dir.clone(),
        bind_addr: agent_bind(),
        display_name: Some("Rekey Agent".to_owned()),
        pairing: PairingRegistryConfig::default(),
    })
    .await
    .expect("agent start");
    let agent_device_id = agent.device_id().to_owned();
    let endpoint = dial_address(&agent);

    let runtime = ControllerRuntime::start(controller_config(controller_dir.clone()))
        .await
        .expect("controller start");
    inject_device(&runtime, &agent_device_id, "Rekey Agent", endpoint);
    pair_agent(&runtime, &agent_dir, &agent_device_id).await;

    // The agent is re-issued with a brand new identity (new key, new cert).
    agent.shutdown().await;
    let rekeyed = relay_agent::AgentRuntime::start(relay_agent::AgentConfig {
        data_dir: new_agent_dir.clone(),
        bind_addr: agent_bind(),
        display_name: Some("Rekey Agent".to_owned()),
        pairing: PairingRegistryConfig::default(),
    })
    .await
    .expect("rekeyed agent start");
    assert_ne!(rekeyed.device_id(), agent_device_id);
    let rekeyed_endpoint = dial_address(&rekeyed);

    // The controller still knows the device under its *old* identifier; the
    // pinned handshake must now fail and the device must require repair.
    inject_device(
        &runtime,
        &agent_device_id,
        "Rekey Agent",
        rekeyed_endpoint.clone(),
    );
    let failed = wait_for(Duration::from_secs(20), "identity-change rejection", || {
        let view = find_device(&runtime, &agent_device_id)?;
        if view.state == ConnectionState::Failed {
            Some(view)
        } else {
            // Keep the injected entry fresh while waiting.
            inject_device(
                &runtime,
                &agent_device_id,
                "Rekey Agent",
                rekeyed_endpoint.clone(),
            );
            None
        }
    })
    .await;
    let detail = failed.detail.unwrap_or_default();
    assert!(
        detail.contains("identity changed"),
        "failure must explain the identity change, got: {detail}"
    );

    runtime.shutdown().await;
    rekeyed.shutdown().await;

    let _ = fs::remove_dir_all(&controller_dir);
    let _ = fs::remove_dir_all(&agent_dir);
    let _ = fs::remove_dir_all(&new_agent_dir);
}

#[tokio::test]
async fn pairing_can_be_cancelled() {
    init_tracing();
    let controller_dir = temp_directory("cancel-controller");
    let agent_dir = temp_directory("cancel-agent");

    let agent = relay_agent::AgentRuntime::start(relay_agent::AgentConfig {
        data_dir: agent_dir.clone(),
        bind_addr: agent_bind(),
        display_name: Some("Cancel Agent".to_owned()),
        pairing: PairingRegistryConfig::default(),
    })
    .await
    .expect("agent start");
    let agent_device_id = agent.device_id().to_owned();
    let endpoint = dial_address(&agent);

    let runtime = ControllerRuntime::start(controller_config(controller_dir.clone()))
        .await
        .expect("controller start");
    inject_device(&runtime, &agent_device_id, "Cancel Agent", endpoint);

    wait_for(Duration::from_secs(10), "device discovery", || {
        find_device(&runtime, &agent_device_id)
    })
    .await;

    assert!(runtime.send(&agent_device_id, DeviceCommand::Pair));
    wait_for(Duration::from_secs(20), "pairing code", || {
        find_device(&runtime, &agent_device_id).filter(|view| view.pairing_code.is_some())
    })
    .await;

    assert!(runtime.send(&agent_device_id, DeviceCommand::CancelPairing));
    let cancelled = wait_for(Duration::from_secs(10), "cancellation", || {
        find_device(&runtime, &agent_device_id)
            .filter(|view| view.state == ConnectionState::Discovered && view.pairing_code.is_none())
    })
    .await;
    assert!(!cancelled.trusted);

    // The agent's pending request is left for expiry; nothing is trusted.
    let agent_trust = TrustStore::open(TrustStore::in_directory(&agent_dir)).expect("agent trust");
    assert!(agent_trust.list().is_empty());

    runtime.shutdown().await;
    agent.shutdown().await;

    let _ = fs::remove_dir_all(&controller_dir);
    let _ = fs::remove_dir_all(&agent_dir);
}

#[tokio::test]
async fn manual_address_pairing_survives_controller_restart_and_forget() {
    init_tracing();
    let controller_dir = temp_directory("manual-controller");
    let agent_dir = temp_directory("manual-agent");
    let agent = relay_agent::AgentRuntime::start(relay_agent::AgentConfig {
        data_dir: agent_dir.clone(),
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        display_name: Some("Manual Agent".into()),
        pairing: PairingRegistryConfig::default(),
    })
    .await
    .unwrap();
    let agent_id = agent.device_id().to_owned();
    let endpoint: std::net::SocketAddr = dial_address(&agent).parse().unwrap();
    let runtime = ControllerRuntime::start(controller_config(controller_dir.clone()))
        .await
        .unwrap();
    let controller_id = runtime.device_id().to_owned();
    assert_eq!(runtime.add_endpoint(endpoint).await.unwrap(), agent_id);
    pair_agent(&runtime, &agent_dir, &agent_id).await;
    runtime.shutdown().await;

    let restarted = ControllerRuntime::start(controller_config(controller_dir.clone()))
        .await
        .unwrap();
    assert_eq!(restarted.device_id(), controller_id);
    wait_for(Duration::from_secs(20), "saved endpoint reconnect", || {
        find_device(&restarted, &agent_id)
            .filter(|view| view.trusted && view.state == ConnectionState::Connected)
    })
    .await;
    assert!(restarted.forget(&agent_id).unwrap());
    wait_for(Duration::from_secs(10), "trust revoked", || {
        let view = find_device(&restarted, &agent_id);
        if view.is_none_or(|view| !view.trusted && view.state == ConnectionState::Discovered) {
            Some(())
        } else {
            None
        }
    })
    .await;
    restarted.shutdown().await;
    assert!(
        !TrustStore::open(TrustStore::in_directory(&controller_dir))
            .unwrap()
            .contains(&agent_id)
    );
    agent.shutdown().await;
    let _ = fs::remove_dir_all(controller_dir);
    let _ = fs::remove_dir_all(agent_dir);
}

#[tokio::test]
async fn device_id_pairing_checks_the_host_and_persists_trust() {
    let agent_dir = tempfile::tempdir().unwrap();
    let controller_dir = tempfile::tempdir().unwrap();
    let agent = relay_agent::AgentRuntime::start(relay_agent::AgentConfig {
        data_dir: agent_dir.path().to_owned(),
        bind_addr: agent_bind(),
        ..Default::default()
    })
    .await
    .unwrap();
    let runtime = ControllerRuntime::start(controller_config(controller_dir.path().to_owned()))
        .await
        .unwrap();
    let id = agent.device_id().to_owned();
    let mut wrong_id = id.clone();
    wrong_id.replace_range(..1, if id.starts_with('0') { "1" } else { "0" });
    assert!(
        runtime
            .pair_by_id("invalid", Some(agent.local_addr()))
            .await
            .is_err()
    );
    assert!(
        runtime
            .pair_by_id(&wrong_id, Some(agent.local_addr()))
            .await
            .is_err()
    );
    assert!(!runtime.trust_store().contains(&wrong_id));
    assert_eq!(
        runtime
            .pair_by_id(&id.to_uppercase(), Some(agent.local_addr()))
            .await
            .unwrap(),
        id
    );
    let pairing = wait_for(Duration::from_secs(20), "pairing code", || {
        find_device(&runtime, &id).filter(|view| view.pairing_code.is_some())
    })
    .await;
    let mut completions = agent.subscribe_pairings();
    let requests = agent.pairing_registry().list();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        Some(&requests[0].short_auth_string),
        pairing.pairing_code.as_ref()
    );
    agent
        .pairing_registry()
        .set_status(&requests[0].request_id, PairingStatus::Approved)
        .unwrap();
    assert!(matches!(
        completions.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    ));
    assert!(runtime.send(&id, DeviceCommand::ConfirmPairing));
    wait_for(Duration::from_secs(30), "trusted connection", || {
        find_device(&runtime, &id)
            .filter(|view| view.trusted && view.state == ConnectionState::Connected)
    })
    .await;
    assert!(agent.trust_store().contains(runtime.device_id()));
    assert_eq!(
        completions.try_recv().unwrap(),
        (
            requests[0].request_id.clone(),
            runtime.device_id().to_owned()
        )
    );
    assert!(runtime.pair_by_id(&id, None).await.is_err());
    let controller_id = runtime.device_id().to_owned();
    runtime.shutdown().await;
    let restarted = ControllerRuntime::start(controller_config(controller_dir.path().to_owned()))
        .await
        .unwrap();
    assert_eq!(restarted.device_id(), controller_id);
    wait_for(
        Duration::from_secs(20),
        "reconnection without pairing",
        || {
            find_device(&restarted, &id)
                .filter(|view| view.trusted && view.state == ConnectionState::Connected)
        },
    )
    .await;
    restarted.shutdown().await;
    agent.shutdown().await;
    assert!(
        TrustStore::open(TrustStore::in_directory(controller_dir.path()))
            .unwrap()
            .contains(&id)
    );
    assert!(
        TrustStore::open(TrustStore::in_directory(agent_dir.path()))
            .unwrap()
            .contains(&controller_id)
    );
}

#[tokio::test]
async fn advertised_identity_must_match_tls_before_pairing() {
    let controller_dir = temp_directory("spoof-controller");
    let agent_dir = temp_directory("spoof-agent");
    let agent = relay_agent::AgentRuntime::start(relay_agent::AgentConfig {
        data_dir: agent_dir.clone(),
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        ..Default::default()
    })
    .await
    .unwrap();
    let runtime = ControllerRuntime::start(controller_config(controller_dir.clone()))
        .await
        .unwrap();
    let spoofed = "a".repeat(64);
    inject_device(&runtime, &spoofed, "Spoofed", dial_address(&agent));
    wait_for(Duration::from_secs(10), "spoofed discovery", || {
        find_device(&runtime, &spoofed)
    })
    .await;
    assert!(runtime.send(&spoofed, DeviceCommand::Pair));
    let failed = wait_for(Duration::from_secs(15), "identity mismatch", || {
        find_device(&runtime, &spoofed).filter(|view| {
            view.detail
                .as_deref()
                .is_some_and(|detail| detail.contains("does not match"))
        })
    })
    .await;
    assert!(failed.detail.unwrap().contains("does not match"));
    assert!(agent.pairing_registry().list().is_empty());
    assert!(!runtime.trust_store().contains(&spoofed));
    runtime.shutdown().await;
    agent.shutdown().await;
    let _ = fs::remove_dir_all(controller_dir);
    let _ = fs::remove_dir_all(agent_dir);
}
