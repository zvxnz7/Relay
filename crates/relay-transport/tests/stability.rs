//! Opt-in loopback load test for concurrent control and bulk QUIC streams.
use std::{net::SocketAddr, sync::Arc, time::Instant};

use relay_identity::DeviceIdentity;
use relay_protocol::{Message, PeerInfo};
use relay_transport::{
    AgentServer, ClientTransport, ConnectMode,
    connection::{recv_message, send_message},
};
use tokio::task::JoinSet;

type TestResult<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const CLIENTS: usize = 4;
const PINGS: usize = 50;
const BULK_BYTES: usize = 2 * 1024 * 1024;

fn peer(identity: &DeviceIdentity) -> PeerInfo {
    PeerInfo {
        device_id: identity.device_id().into(),
        name: "load test".into(),
        os: "test".into(),
        arch: "test".into(),
        agent_version: "test".into(),
        uptime_ms: 0,
    }
}

async fn serve(server: Arc<AgentServer>, identity: DeviceIdentity) -> TestResult<()> {
    let mut tasks = JoinSet::new();
    for _ in 0..CLIENTS {
        let session = server.accept().await?;
        let identity = identity.clone();
        tasks.spawn(async move {
            let mut session = session;
            session.handshake(peer(&identity)).await?;
            let (connection, mut tx, mut rx) = session.into_streams();
            tx.set_priority(3)?;
            let control = async {
                for _ in 0..PINGS {
                    let Message::Heartbeat { sent_ms } = recv_message(&mut rx).await? else {
                        return Err("Unexpected control message".into());
                    };
                    send_message(
                        &mut tx,
                        &Message::HeartbeatAck {
                            sent_ms,
                            uptime_ms: 0,
                        },
                    )
                    .await?;
                }
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
            };
            let bulk = async {
                let (mut output, mut input) = connection.accept_bi().await?;
                let mut buffer = [0; 65536];
                let mut count = 0;
                while count < BULK_BYTES {
                    let length = buffer.len().min(BULK_BYTES - count);
                    input.read_exact(&mut buffer[..length]).await?;
                    count += length;
                }
                output.write_all(b"ok").await?;
                output.finish()?;
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
            };
            tokio::try_join!(control, bulk)?;
            // Keep the connection alive until the client has received the
            // final acknowledgements and closes it.
            connection.closed().await;
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
        });
    }
    while let Some(task) = tasks.join_next().await {
        task??;
    }
    Ok(())
}

async fn run_client(address: SocketAddr, agent: DeviceIdentity) -> TestResult<Vec<u128>> {
    let identity = DeviceIdentity::generate()?;
    let client = ClientTransport::new("127.0.0.1:0".parse()?)?;
    let mut session = client
        .connect(
            &identity,
            address,
            ConnectMode::Pinned {
                cert_der: agent.cert_der(),
            },
        )
        .await?;
    session.handshake(peer(&identity)).await?;
    let (connection, mut tx, mut rx) = session.into_streams();
    tx.set_priority(3)?;
    let control = async {
        let mut times = Vec::new();
        for index in 0..PINGS {
            let start = Instant::now();
            send_message(
                &mut tx,
                &Message::Heartbeat {
                    sent_ms: index as u64,
                },
            )
            .await?;
            if !matches!(recv_message(&mut rx).await?, Message::HeartbeatAck { sent_ms, .. } if sent_ms == index as u64)
            {
                return Err("Unexpected heartbeat acknowledgement".into());
            }
            times.push(start.elapsed().as_micros());
        }
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(times)
    };
    let bulk = async {
        let (mut output, mut input) = connection.open_bi().await?;
        let block = [0u8; 65536];
        for _ in 0..BULK_BYTES / block.len() {
            output.write_all(&block).await?;
        }
        output.finish()?;
        let mut ack = [0; 2];
        input.read_exact(&mut ack).await?;
        if &ack != b"ok" {
            return Err("Invalid bulk acknowledgement".into());
        }
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    };
    let (times, ()) = tokio::try_join!(control, bulk)?;
    connection.close(0u32.into(), b"test complete");
    Ok(times)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "opt-in load measurement on private loopback sockets"]
async fn concurrent_control_and_bulk() -> TestResult<()> {
    tokio::time::timeout(std::time::Duration::from_secs(60), async {
        let agent = DeviceIdentity::generate()?;
        let server = Arc::new(AgentServer::bind(&agent, "127.0.0.1:0".parse()?)?);
        let address = server.local_addr()?;
        let serving = tokio::spawn(serve(server, agent.clone()));
        let mut clients = JoinSet::new();
        for _ in 0..CLIENTS {
            clients.spawn(run_client(address, agent.clone()));
        }
        let mut samples = Vec::new();
        while let Some(client) = clients.join_next().await {
            samples.extend(client??);
        }
        serving.await??;
        samples.sort_unstable();
        assert_eq!(samples.len(), CLIENTS * PINGS);
        println!("clients={CLIENTS} bulk_bytes_per_client={BULK_BYTES} control_rtt_us_p50={} p95={} max={}",
            samples[samples.len()/2], samples[samples.len()*95/100], samples[samples.len()-1]);
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    }).await??;
    Ok(())
}
