//! Bounded, timestamped Opus packets and adaptive audio playout.
use super::*;
use opus::{Application, Bitrate, Channels, Decoder, Encoder};
use tokio::time::{Instant as TokioInstant, sleep_until};

const RATE: u32 = 48_000;
pub(super) const PACKET_BYTES: usize = RATE as usize / 50 * 2 * 2;
const SAMPLES: usize = PACKET_BYTES / 2;
const MAX_OPUS: usize = 1275;
const PACKET_TIME: Duration = Duration::from_millis(20);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Quality {
    Low,
    #[default]
    Standard,
    High,
}

impl Quality {
    fn bitrate(self) -> u32 {
        match self {
            Self::Low => 64_000,
            Self::Standard => 128_000,
            Self::High => 192_000,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Options {
    pub quality: Quality,
    pub volume: u8,
    pub muted: bool,
    /// An output device name on this machine. None selects the OS default.
    pub device: Option<String>,
    /// Controller-side microphone input device. None selects the OS default.
    pub microphone_device: Option<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            quality: Quality::Standard,
            volume: 100,
            muted: false,
            device: None,
            microphone_device: None,
        }
    }
}

impl Options {
    pub(super) fn validate(&self) -> Result<()> {
        if self.volume > 100
            || [self.device.as_ref(), self.microphone_device.as_ref()]
                .into_iter()
                .flatten()
                .any(|s| s.is_empty() || s.len() > 512 || s.contains(['\n', '\r', '\0']))
        {
            return Err("Invalid audio options".into());
        }
        Ok(())
    }
}

pub(super) struct Sender {
    stream: quinn::SendStream,
    encoder: Encoder,
    sequence: u64,
    timestamp: Option<u64>,
    start: Instant,
    sample: Vec<i16>,
    output: [u8; MAX_OPUS],
    meter: Meter,
    state: Shared,
    broken: bool,
    microphone: bool,
}

struct Meter {
    started: Instant,
    bytes: u64,
}

impl Meter {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            bytes: 0,
        }
    }
    fn record(&mut self, bytes: usize) -> Option<u32> {
        self.bytes = self.bytes.saturating_add(bytes as u64);
        let elapsed = self.started.elapsed();
        if elapsed < SECOND {
            return None;
        }
        let bitrate = (self.bytes as f64 * 8.0 / elapsed.as_secs_f64()).min(u32::MAX as f64) as u32;
        self.started = Instant::now();
        self.bytes = 0;
        Some(bitrate)
    }
}

impl Sender {
    pub(super) fn new(
        stream: quinn::SendStream,
        quality: Quality,
        start: Instant,
        state: &Shared,
        microphone: bool,
    ) -> Result<Self> {
        let mut encoder = Encoder::new(RATE, Channels::Stereo, Application::LowDelay)?;
        encoder.set_bitrate(Bitrate::Bits(quality.bitrate() as i32))?;
        Ok(Self {
            stream,
            encoder,
            sequence: 0,
            timestamp: None,
            start,
            sample: vec![0; SAMPLES],
            output: [0; MAX_OPUS],
            meter: Meter::new(),
            state: state.clone(),
            broken: false,
            microphone,
        })
    }

    pub(super) fn broken(&self) -> bool {
        self.broken
    }

    pub(super) async fn send(&mut self, pcm: &[u8]) -> Result<()> {
        if pcm.len() != PACKET_BYTES {
            return Err("Invalid audio frame size".into());
        }
        for (sample, bytes) in self.sample.iter_mut().zip(pcm.as_chunks::<2>().0) {
            *sample = i16::from_le_bytes([bytes[0], bytes[1]]);
        }
        let len = self.encoder.encode(&self.sample, &mut self.output)?;
        let wall = (self.start.elapsed().as_micros().min(u128::from(u64::MAX)) as u64)
            .saturating_sub(20_000);
        let timestamp = match self.timestamp {
            Some(previous) if wall <= previous.saturating_add(250_000) => {
                previous.saturating_add(20_000)
            }
            _ => wall,
        };
        self.timestamp = Some(timestamp);
        let mut header = [0u8; 18];
        header[..8].copy_from_slice(&self.sequence.to_be_bytes());
        header[8..16].copy_from_slice(&timestamp.to_be_bytes());
        header[16..].copy_from_slice(&(len as u16).to_be_bytes());
        self.broken = true;
        tokio::time::timeout(SECOND, async {
            self.stream.write_all(&header).await?;
            self.stream.write_all(&self.output[..len]).await?;
            Ok::<_, quinn::WriteError>(())
        })
        .await??;
        self.broken = false;
        self.sequence = self
            .sequence
            .checked_add(1)
            .ok_or("Audio sequence exhausted")?;
        if let Some(rate) = self.meter.record(len + header.len()) {
            update(&self.state, |s| {
                if self.microphone {
                    s.microphone_bitrate = Some(rate);
                } else {
                    s.audio_bitrate = Some(rate);
                }
                s.audio_error = None;
            });
        }
        Ok(())
    }
}

struct Packet {
    sequence: u64,
    timestamp: u64,
    bytes: Vec<u8>,
    arrival: Instant,
}

async fn read_packet(stream: &mut quinn::RecvStream) -> Result<Packet> {
    let mut header = [0u8; 18];
    stream.read_exact(&mut header).await?;
    let sequence = u64::from_be_bytes(header[..8].try_into()?);
    let timestamp = u64::from_be_bytes(header[8..16].try_into()?);
    let len = u16::from_be_bytes(header[16..].try_into()?) as usize;
    if len == 0 || len > MAX_OPUS {
        return Err("Invalid Opus packet length".into());
    }
    let mut bytes = vec![0; len];
    stream.read_exact(&mut bytes).await?;
    Ok(Packet {
        sequence,
        timestamp,
        bytes,
        arrival: Instant::now(),
    })
}

/// Estimate variation in arrival time relative to the sender's clock.
#[derive(Default)]
struct Jitter {
    previous: Option<(u64, Instant)>,
    variation_ms: f64,
}

impl Jitter {
    fn observe(&mut self, timestamp: u64, arrival: Instant) -> Duration {
        if let Some((previous, at)) = self.previous {
            let actual = arrival.saturating_duration_since(at).as_secs_f64() * 1000.0;
            let expected = timestamp.saturating_sub(previous) as f64 / 1000.0;
            self.variation_ms += ((actual - expected).abs().min(250.0) - self.variation_ms) / 16.0;
        }
        self.previous = Some((timestamp, arrival));
        Duration::from_millis((40.0 + 4.0 * self.variation_ms).clamp(40.0, 120.0) as u64)
    }
}

pub(super) struct Receiver {
    packets: mpsc::Receiver<std::result::Result<Packet, String>>,
    reader: tokio::task::JoinHandle<()>,
    decoder: Decoder,
    jitter: Jitter,
    due: Option<Instant>,
    previous: Option<(u64, u64)>,
    video: tokio::sync::watch::Receiver<Option<(relay_media::MediaTime, Instant)>>,
    options: Options,
    meter: Meter,
    state: Shared,
    microphone: bool,
}

impl Drop for Receiver {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

impl Receiver {
    pub(super) fn new(
        mut stream: quinn::RecvStream,
        video: tokio::sync::watch::Receiver<Option<(relay_media::MediaTime, Instant)>>,
        options: Options,
        state: &Shared,
        microphone: bool,
    ) -> Result<Self> {
        let decoder = Decoder::new(RATE, Channels::Stereo)?;
        let (tx, packets) = mpsc::channel(12);
        // A single task owns partial reads so timer cancellation cannot corrupt framing.
        let reader = tokio::spawn(async move {
            loop {
                let packet = read_packet(&mut stream).await.map_err(|e| e.to_string());
                let failed = packet.is_err();
                if tx.send(packet).await.is_err() || failed {
                    break;
                }
            }
        });
        Ok(Self {
            packets,
            reader,
            decoder,
            jitter: Jitter::default(),
            due: None,
            previous: None,
            video,
            options,
            meter: Meter::new(),
            state: state.clone(),
            microphone,
        })
    }

    pub(super) async fn next(&mut self) -> Result<Vec<u8>> {
        loop {
            let packet = self
                .packets
                .recv()
                .await
                .ok_or("Audio stream ended")?
                .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
            if self.previous.is_some_and(|(sequence, timestamp)| {
                packet.sequence <= sequence || packet.timestamp <= timestamp
            }) {
                return Err("Audio timestamps or sequence went backwards".into());
            }
            self.previous = Some((packet.sequence, packet.timestamp));
            let target = self.jitter.observe(packet.timestamp, packet.arrival);
            let rate = self.meter.record(packet.bytes.len() + 18);
            let mut due = packet.arrival + target;
            if let Some(previous) = self.due {
                due = due.max(previous + PACKET_TIME);
            }
            let now = Instant::now();
            if due.saturating_duration_since(now) > Duration::from_millis(180) {
                self.due = None;
                continue;
            }
            if let Some((video_time, presented)) = *self.video.borrow() {
                let playhead = video_time.0.saturating_add(
                    presented.elapsed().as_micros().min(u128::from(u64::MAX)) as u64,
                );
                if packet.timestamp.saturating_add(120_000) < playhead {
                    continue;
                }
                let ahead = packet.timestamp.saturating_sub(playhead).min(120_000);
                due = due.max(now + Duration::from_micros(ahead));
            }
            self.due = Some(due);
            sleep_until(TokioInstant::from_std(due)).await;
            if let Some(rate) = rate {
                let playout_ms = packet
                    .arrival
                    .elapsed()
                    .as_millis()
                    .min(u128::from(u64::MAX)) as u64;
                update(&self.state, |s| {
                    if self.microphone {
                        s.microphone_bitrate = Some(rate);
                    } else {
                        s.audio_bitrate = Some(rate);
                    }
                    s.audio_buffer_ms = Some(target.as_millis() as u64);
                    s.audio_playout_ms = Some(playout_ms);
                    s.audio_error = None;
                });
            }
            let mut samples = vec![0i16; SAMPLES];
            let frames = self.decoder.decode(&packet.bytes, &mut samples, false)?;
            if frames * 2 != SAMPLES {
                return Err("Unexpected Opus frame duration".into());
            }
            let gain = if self.options.muted {
                0
            } else {
                i32::from(self.options.volume)
            };
            let mut pcm = Vec::with_capacity(PACKET_BYTES);
            for sample in samples {
                pcm.extend_from_slice(&((i32::from(sample) * gain / 100) as i16).to_le_bytes());
            }
            return Ok(pcm);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opus_round_trip_and_bounds() {
        let mut encoder = Encoder::new(RATE, Channels::Stereo, Application::LowDelay).unwrap();
        let mut decoder = Decoder::new(RATE, Channels::Stereo).unwrap();
        let samples: Vec<i16> = (0..SAMPLES)
            .map(|i| ((i as f32 * 0.04).sin() * 8000.0) as i16)
            .collect();
        let mut packet = [0; MAX_OPUS];
        let len = encoder.encode(&samples, &mut packet).unwrap();
        assert!(len > 0 && len < PACKET_BYTES);
        let mut decoded = vec![0; SAMPLES];
        assert_eq!(
            decoder.decode(&packet[..len], &mut decoded, false).unwrap(),
            RATE as usize / 50
        );
        assert!(decoded.iter().any(|sample| *sample != 0));
    }

    #[test]
    fn jitter_is_bounded_and_options_are_validated() {
        let mut jitter = Jitter::default();
        let start = Instant::now();
        assert_eq!(jitter.observe(0, start), Duration::from_millis(40));
        for i in 1..100 {
            let target = jitter.observe(i * 20_000, start + Duration::from_millis(i * 100));
            assert!((Duration::from_millis(40)..=Duration::from_millis(120)).contains(&target));
        }
        assert!(
            Options {
                volume: 101,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            Options {
                device: Some("bad\nname".into()),
                ..Default::default()
            }
            .validate()
            .is_err()
        );
    }
}
