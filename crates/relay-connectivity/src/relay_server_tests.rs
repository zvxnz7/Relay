//! Opt-in tests against the actual upstream HTTPS relay, using only loopback sockets.

use super::*;
use iroh::{endpoint::RelayStatus, tls::CaTlsConfig};
use iroh_relay::{
    http::ProtocolVersion,
    server::{
        Access, AccessControl, CertConfig, ClientRequest, RelayConfig, RelayUrls, Server,
        ServerConfig, TlsConfig,
    },
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

const TOKEN: &str = "local-test-token";

#[derive(Debug)]
struct TokenAccess;

impl AccessControl for TokenAccess {
    async fn on_connect(&self, request: &ClientRequest) -> Access {
        if request.auth_token().as_deref() == Some(TOKEN) {
            Access::Allow
        } else {
            Access::Deny {
                reason: Some("invalid test token".into()),
            }
        }
    }
}

struct TestTls {
    root: CertificateDer<'static>,
    server: rustls::ServerConfig,
    cert_pem: String,
    key_pem: Zeroizing<String>,
}

fn certificates() -> Result<TestTls> {
    let root_key = rcgen::KeyPair::generate()?;
    let mut root_params = rcgen::CertificateParams::new(Vec::<String>::new())?;
    root_params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    root_params.key_usages = vec![rcgen::KeyUsagePurpose::KeyCertSign];
    let root = root_params.self_signed(&root_key)?;
    let server_key = rcgen::KeyPair::generate()?;
    let mut server_params = rcgen::CertificateParams::new(vec!["127.0.0.1".into()])?;
    server_params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ServerAuth];
    let issuer = rcgen::Issuer::from_params(&root_params, &root_key);
    let server_cert = server_params.signed_by(&server_key, &issuer)?;
    let private_key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(server_key.serialize_der()));
    let config = rustls::ServerConfig::builder_with_provider(iroh_relay::tls::default_provider())
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(vec![server_cert.der().clone()], private_key)?;
    Ok(TestTls {
        root: root.der().clone(),
        server: config,
        cert_pem: server_cert.pem(),
        key_pem: Zeroizing::new(server_key.serialize_pem()),
    })
}

async fn relay_server() -> Result<(Server, RelayUrl, CertificateDer<'static>)> {
    let tls = certificates()?;
    let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let url = relay_url(&format!("https://{}", listener.local_addr()?))?;
    let mut relay = RelayConfig::new((Ipv4Addr::LOCALHOST, 0));
    relay.tls = Some(TlsConfig::from_https_listener(
        listener,
        CertConfig::Manual {
            server_config: tls.server,
        },
    )?);
    relay.access = Arc::new(TokenAccess);
    relay.min_protocol_version = ProtocolVersion::V3;
    relay.relay_urls = Some(RelayUrls::new([url.clone()])?);
    let mut config = ServerConfig::default();
    config.relay = Some(relay);
    Ok((Server::spawn(config).await?, url, tls.root))
}

async fn test_endpoint(
    url: &RelayUrl,
    token: Option<&str>,
    key: Option<SecretKey>,
    root: CertificateDer<'static>,
    relay_only: bool,
) -> Result<Endpoint> {
    let mut builder = endpoint_builder(Some((url.clone(), token.map(str::to_owned))), key)?
        .ca_tls_config(CaTlsConfig::custom_roots([root]))
        .portmapper_config(iroh::endpoint::PortmapperConfig::Disabled)
        .clear_ip_transports();
    let mut report = iroh::endpoint::NetReportConfig::default();
    report.captive_portal_check = false;
    builder = builder.net_report_config(report);
    if !relay_only {
        builder = builder.bind_addr("127.0.0.1:0")?;
    }
    Ok(builder.bind().await?)
}

async fn wait_for_status(
    endpoint: &Endpoint,
    predicate: impl Fn(&RelayStatus) -> bool,
) -> Result<()> {
    let result = tokio::time::timeout(Duration::from_secs(10), async {
        let mut watcher = endpoint.home_relay_status();
        loop {
            if watcher.get().iter().any(&predicate) {
                return Ok::<_, Box<dyn std::error::Error + Send + Sync>>(());
            }
            watcher.updated().await.map_err(|_| "Relay status ended")?;
        }
    })
    .await;
    match result {
        Ok(result) => result,
        Err(_) => Err(format!(
            "Timed out waiting for relay status: {:?}",
            endpoint.home_relay_status().get()
        )
        .into()),
    }
}

#[test]
fn example_config_requires_a_real_token() -> Result<()> {
    // Match the externally tagged access enum used by iroh-relay 1.7.0.
    #[derive(Deserialize)]
    struct Example {
        access: Access,
    }
    #[derive(Deserialize)]
    enum Access {
        #[serde(rename = "shared_token")]
        SharedToken(Vec<String>),
    }
    let example: Example =
        toml::from_str(include_str!("../../../deploy/relay/config.example.toml"))?;
    let Access::SharedToken(tokens) = example.access;
    // The upstream CLI substitutes IROH_RELAY_ACCESS_TOKEN only in this mode.
    // Without an override, an empty list is rejected during startup.
    assert!(tokens.is_empty());
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn authenticated_https_relay_survives_host_restart() -> Result<()> {
    use relay_identity::DeviceIdentity;
    use relay_protocol::{Message, PeerInfo};
    use relay_transport::{AgentServer, ClientTransport, ConnectMode};

    fn info(id: &DeviceIdentity) -> PeerInfo {
        PeerInfo {
            device_id: id.device_id().into(),
            name: "test".into(),
            os: "test".into(),
            arch: "test".into(),
            agent_version: "test".into(),
            uptime_ms: 0,
        }
    }

    tokio::time::timeout(Duration::from_secs(90), async {
        let (relay, url, root) = relay_server().await?;
        // A different CA must fail the TLS handshake before relay authentication.
        let untrusted_root = certificates()?.root;
        let tls = CaTlsConfig::custom_roots([untrusted_root])
            .client_config(iroh_relay::tls::default_provider())?;
        let result = iroh_relay::client::ClientBuilder::new(
            url.clone(),
            SecretKey::generate(),
            iroh::dns::DnsResolver::new(),
        )
        .tls_client_config(tls)
        .auth_token(TOKEN)
        .min_protocol_version(ProtocolVersion::V3)
        .connect()
        .await;
        match result {
            Err(iroh_relay::client::ConnectError::Tls { source, .. }) => {
                assert!(source.to_string().contains("certificate"), "{source}");
            }
            Err(error) => panic!("Expected a TLS certificate error, got {error:?}"),
            Ok(_) => panic!("Untrusted CA was accepted"),
        }

        for token in [None, Some("wrong-token")] {
            let denied = test_endpoint(&url, token, None, root.clone(), false).await?;
            wait_for_status(&denied, |s| s.auth_denied_reason().is_some()).await?;
            assert!(
                !denied
                    .home_relay_status()
                    .get()
                    .iter()
                    .any(|s| s.is_connected())
            );
            denied.close().await;
        }

        let directory = tempfile::tempdir()?;
        let host_id = DeviceIdentity::generate()?;
        let controller_id = DeviceIdentity::generate()?;
        let server = AgentServer::bind(&host_id, "127.0.0.1:0".parse()?)?;
        let local = server.local_addr()?;
        let original = test_endpoint(
            &url,
            Some(TOKEN),
            Some(route_key(directory.path(), local.port())?),
            root.clone(),
            true,
        )
        .await?;
        tokio::time::timeout(Duration::from_secs(10), original.online()).await?;
        let ticket = ticket_for(original.addr())?;
        let original_id = original.id();
        original.close().await;
        drop(original);

        let restarted = test_endpoint(
            &url,
            Some(TOKEN),
            Some(route_key(directory.path(), local.port())?),
            root.clone(),
            true,
        )
        .await?;
        tokio::time::timeout(Duration::from_secs(10), restarted.online()).await?;
        assert_eq!(restarted.id(), original_id);
        let hosted = Hosted::serve(restarted, local, ticket.clone());

        // Supply an unreachable direct address. The host has no IP transport,
        // so the connection can succeed only through the HTTPS relay.
        let saved = parse_ticket(&ticket, &url)?.with_ip_addr("127.0.0.1:9".parse()?);
        let client_endpoint = test_endpoint(&url, Some(TOKEN), None, root, false).await?;
        let connection = tokio::time::timeout(
            Duration::from_secs(15),
            client_endpoint.connect(saved, ALPN),
        )
        .await??;
        assert!(
            connection
                .paths()
                .iter()
                .any(|p| p.is_selected() && p.is_relay())
        );
        let client = ClientTransport::new("127.0.0.1:0".parse()?)?;
        let tunnel =
            Tunnel::from_connection(client_endpoint, connection, Some(client.local_addr()?))
                .await?;

        let (controller, agent) = tokio::join!(
            async {
                let mut session = client
                    .connect(
                        &controller_id,
                        tunnel.address(),
                        ConnectMode::Pinned {
                            cert_der: host_id.cert_der(),
                        },
                    )
                    .await?;
                session.handshake(info(&controller_id)).await?;
                session.send(&Message::Heartbeat { sent_ms: 7 }).await?;
                assert!(matches!(
                    session.recv().await?,
                    Message::HeartbeatAck { sent_ms: 7, .. }
                ));
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
            },
            async {
                let mut session = server.accept().await?;
                assert_eq!(session.peer_device_id(), controller_id.device_id());
                session.handshake(info(&host_id)).await?;
                assert!(matches!(
                    session.recv().await?,
                    Message::Heartbeat { sent_ms: 7 }
                ));
                session
                    .send(&Message::HeartbeatAck {
                        sent_ms: 7,
                        uptime_ms: 0,
                    })
                    .await?;
                session.connection().closed().await;
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
            },
        );
        controller?;
        agent?;
        drop((tunnel, hosted));
        relay.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    })
    .await??;
    Ok(())
}

/// Runs the deployment example through the unmodified upstream CLI. Supply a
/// locally built iroh-relay 1.7.0 binary in IROH_RELAY_TEST_BINARY.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires IROH_RELAY_TEST_BINARY pointing to iroh-relay 1.7.0"]
async fn upstream_cli_enforces_example_access() -> Result<()> {
    use std::process::{Child, Command, Stdio};

    struct ChildGuard(Child);
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn start(binary: &std::ffi::OsStr, config: &Path, token: Option<&str>) -> Result<ChildGuard> {
        let mut command = Command::new(binary);
        command
            .arg("--config-path")
            .arg(config)
            .env_remove("IROH_RELAY_ACCESS_TOKEN")
            .env("RUST_LOG", "error")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        if let Some(token) = token {
            command.env("IROH_RELAY_ACCESS_TOKEN", token);
        }
        Ok(ChildGuard(command.spawn()?))
    }

    let binary = std::env::var_os("IROH_RELAY_TEST_BINARY")
        .ok_or("Set IROH_RELAY_TEST_BINARY to a local iroh-relay 1.7.0 executable")?;
    let directory = tempfile::tempdir()?;
    let tls = certificates()?;
    let cert_path = directory.path().join("cert.pem");
    let key_path = directory.path().join("key.pem");
    let config_path = directory.path().join("config.toml");
    fs::write(&cert_path, tls.cert_pem)?;
    let mut key_file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&key_path)?;
    relay_identity::restrict_private_file(&key_path)?;
    key_file.write_all(tls.key_pem.as_bytes())?;
    drop(key_file);

    let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let address = listener.local_addr()?;
    let url = relay_url(&format!("https://{address}"))?;
    drop(listener);
    let mut config: toml::Value =
        toml::from_str(include_str!("../../../deploy/relay/config.example.toml"))?;
    config["relay_urls"] = toml::Value::Array(vec![toml::Value::String(url.to_string())]);
    config["http_bind_addr"] = toml::Value::String("127.0.0.1:0".into());
    config["enable_quic_addr_discovery"] = toml::Value::Boolean(false);
    config["enable_metrics"] = toml::Value::Boolean(false);
    config["tls"]["https_bind_addr"] = toml::Value::String(address.to_string());
    config["tls"]["manual_cert_path"] = toml::Value::String(cert_path.to_string_lossy().into());
    config["tls"]["manual_key_path"] = toml::Value::String(key_path.to_string_lossy().into());
    fs::write(&config_path, toml::to_string(&config)?)?;

    tokio::time::timeout(Duration::from_secs(60), async {
        for token in [None, Some("")] {
            let mut child = start(&binary, &config_path, token)?;
            let status = loop {
                if let Some(status) = child.0.try_wait()? {
                    break status;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            };
            let mut stderr = String::new();
            child
                .0
                .stderr
                .take()
                .ok_or("Missing CLI stderr")?
                .read_to_string(&mut stderr)?;
            assert!(!status.success());
            assert!(
                stderr.contains("access.shared_token must not be empty"),
                "{stderr}"
            );
        }

        let _server = start(&binary, &config_path, Some(TOKEN))?;
        let good = test_endpoint(&url, Some(TOKEN), None, tls.root.clone(), false).await?;
        tokio::time::timeout(Duration::from_secs(20), good.online()).await?;
        let denied = test_endpoint(&url, Some("wrong-token"), None, tls.root, false).await?;
        wait_for_status(&denied, |s| s.auth_denied_reason().is_some()).await?;
        assert!(
            !denied
                .home_relay_status()
                .get()
                .iter()
                .any(|s| s.is_connected())
        );
        denied.close().await;
        good.close().await;
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    })
    .await??;
    Ok(())
}
