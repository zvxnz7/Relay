//! Platform audio capture and playback. Microphones open only for authorized sessions.
pub(super) use super::audio_codec::PACKET_BYTES;
pub use super::audio_codec::{Options, Quality};
use super::audio_codec::{Receiver, Sender};
use super::*;
#[cfg(target_os = "linux")]
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[cfg(any(windows, test))]
const RATE: u32 = 48_000;

/// Enumerate local output devices without opening a capture stream.
pub async fn outputs() -> Result<Vec<String>> {
    #[cfg(windows)]
    {
        use cpal::traits::{DeviceTrait, HostTrait};
        cpal::default_host()
            .output_devices()?
            .map(|device| device.name().map_err(Into::into))
            .collect()
    }
    #[cfg(target_os = "linux")]
    {
        let output = tokio::time::timeout(
            3 * SECOND,
            tokio::process::Command::new("pactl")
                .args(["list", "short", "sinks"])
                .output(),
        )
        .await??;
        if !output.status.success() {
            return Err("PulseAudio output enumeration failed".into());
        }
        let text = std::str::from_utf8(&output.stdout)?;
        Ok(text
            .lines()
            .filter_map(|line| line.split_whitespace().nth(1))
            .filter(|name| name.len() <= 512)
            .map(str::to_owned)
            .take(128)
            .collect())
    }
}

/// Enumerate input devices without opening a microphone stream.
pub async fn inputs() -> Result<Vec<String>> {
    #[cfg(windows)]
    {
        use cpal::traits::{DeviceTrait, HostTrait};
        cpal::default_host()
            .input_devices()?
            .map(|device| device.name().map_err(Into::into))
            .collect()
    }
    #[cfg(target_os = "linux")]
    {
        let output = tokio::time::timeout(
            3 * SECOND,
            tokio::process::Command::new("pactl")
                .args(["list", "short", "sources"])
                .output(),
        )
        .await??;
        if !output.status.success() {
            return Err("PulseAudio input enumeration failed".into());
        }
        Ok(std::str::from_utf8(&output.stdout)?
            .lines()
            .filter_map(|line| line.split_whitespace().nth(1))
            .filter(|name| name.len() <= 512 && !name.ends_with(".monitor"))
            .map(str::to_owned)
            .take(128)
            .collect())
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn stream(
    (tx, rx): Pair,
    host: bool,
    enabled: bool,
    options: &Options,
    quality: Quality,
    start: Instant,
    video: tokio::sync::watch::Receiver<Option<(relay_media::MediaTime, Instant)>>,
    state: &Shared,
) -> Result<()> {
    if !enabled {
        return std::future::pending().await;
    }
    let result: Result<()> = async {
        if host {
            let mut sender = Sender::new(tx, quality, start, state, false)?;
            let mut result = publish(&mut sender, options.device.as_deref()).await;
            for delay in [1, 2, 4] {
                if result.is_ok() || sender.broken() {
                    break;
                }
                if let Err(ref error) = result {
                    update(state, |s| s.audio_error = Some(error.to_string()));
                }
                tokio::time::sleep(Duration::from_secs(delay)).await;
                result = publish(&mut sender, options.device.as_deref()).await;
            }
            result
        } else {
            let mut receiver = Receiver::new(rx, video, options.clone(), state, false)?;
            let mut result = play(&mut receiver, options.device.as_deref()).await;
            for delay in [1, 2, 4] {
                if result.is_ok() {
                    break;
                }
                if let Err(ref error) = result {
                    update(state, |s| s.audio_error = Some(error.to_string()));
                }
                tokio::time::sleep(Duration::from_secs(delay)).await;
                result = play(&mut receiver, options.device.as_deref()).await;
            }
            result
        }
    }
    .await;
    if let Err(error) = result {
        tracing::warn!(%error, "System audio stopped");
        update(state, |s| {
            s.audio = false;
            s.audio_error = Some(error.to_string());
        });
    }
    // Audio failures leave video and input usable.
    std::future::pending().await
}

/// Forward a controller microphone only when both endpoints have granted access.
#[allow(clippy::too_many_arguments)]
pub async fn microphone(
    (tx, rx): Pair,
    host: bool,
    enabled: bool,
    options: &Options,
    quality: Quality,
    start: Instant,
    state: &Shared,
) -> Result<()> {
    if !enabled {
        return std::future::pending().await;
    }
    let result: Result<()> = async {
        if host {
            let mut receiver = Receiver::new(
                rx,
                tokio::sync::watch::channel(None).1,
                options.clone(),
                state,
                true,
            )?;
            let mut result = play(&mut receiver, options.device.as_deref()).await;
            for delay in [1, 2, 4] {
                if result.is_ok() {
                    break;
                }
                if let Err(ref error) = result {
                    update(state, |s| s.audio_error = Some(error.to_string()));
                }
                tokio::time::sleep(Duration::from_secs(delay)).await;
                result = play(&mut receiver, options.device.as_deref()).await;
            }
            result
        } else {
            let mut sender = Sender::new(tx, quality, start, state, true)?;
            let mut result =
                microphone_publish(&mut sender, options.microphone_device.as_deref()).await;
            for delay in [1, 2, 4] {
                if result.is_ok() || sender.broken() {
                    break;
                }
                if let Err(ref error) = result {
                    update(state, |s| s.audio_error = Some(error.to_string()));
                }
                tokio::time::sleep(Duration::from_secs(delay)).await;
                result =
                    microphone_publish(&mut sender, options.microphone_device.as_deref()).await;
            }
            result
        }
    }
    .await;
    if let Err(error) = result {
        tracing::warn!(%error, "Microphone forwarding stopped");
        update(state, |s| {
            s.microphone = false;
            s.audio_error = Some(error.to_string());
        });
    }
    std::future::pending().await
}

#[cfg(target_os = "linux")]
async fn microphone_publish(tx: &mut Sender, device: Option<&str>) -> Result<()> {
    use std::process::Stdio;
    let mut command = tokio::process::Command::new("parec");
    command.args([
        "--raw",
        "--format=s16le",
        "--rate=48000",
        "--channels=2",
        "--latency-msec=40",
    ]);
    if let Some(device) = device {
        command.arg(format!("--device={device}"));
    }
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("Microphone capture requires parec and a PulseAudio server: {e}"))?;
    let mut output = child
        .stdout
        .take()
        .ok_or("Missing microphone capture pipe")?;
    let mut packet = vec![0; PACKET_BYTES];
    loop {
        output
            .read_exact(&mut packet)
            .await
            .map_err(|e| format!("Microphone capture stopped: {e}"))?;
        tx.send(&packet).await?;
    }
}

#[cfg(target_os = "linux")]
async fn publish(tx: &mut Sender, device: Option<&str>) -> Result<()> {
    use std::process::Stdio;
    use tokio::process::Command;
    let sink = if let Some(device) = device {
        device.to_owned()
    } else {
        let output = tokio::time::timeout(
            3 * SECOND,
            Command::new("pactl").arg("get-default-sink").output(),
        )
        .await??;
        if !output.status.success() {
            return Err("PulseAudio could not identify the default output device".into());
        }
        std::str::from_utf8(&output.stdout)?.trim().to_owned()
    };
    if sink.is_empty() || sink.len() > 512 || sink.contains(['\n', '\r']) {
        return Err("Invalid PulseAudio output device".into());
    }
    let mut child = Command::new("parec")
        .args([
            "--raw",
            "--format=s16le",
            "--rate=48000",
            "--channels=2",
            "--latency-msec=40",
        ])
        .arg(format!("--device={sink}.monitor"))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("System audio capture requires parec and a PulseAudio server: {e}"))?;
    let mut output = child.stdout.take().ok_or("Missing audio capture pipe")?;
    let mut packet = vec![0; PACKET_BYTES];
    loop {
        output
            .read_exact(&mut packet)
            .await
            .map_err(|e| format!("Audio capture stopped: {e}"))?;
        tx.send(&packet).await?;
    }
}

#[cfg(target_os = "linux")]
async fn play(rx: &mut Receiver, device: Option<&str>) -> Result<()> {
    use std::process::Stdio;
    use tokio::process::Command;
    let mut command = Command::new("paplay");
    command.args([
        "--raw",
        "--format=s16le",
        "--rate=48000",
        "--channels=2",
        "--latency-msec=40",
    ]);
    if let Some(device) = device {
        command.arg(format!("--device={device}"));
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| {
            format!("System audio playback requires paplay and a PulseAudio server: {e}")
        })?;
    let mut input = child.stdin.take().ok_or("Missing audio playback pipe")?;
    loop {
        let packet = rx.next().await?;
        input
            .write_all(&packet)
            .await
            .map_err(|e| format!("Audio playback stopped: {e}"))?;
    }
}

/// Streaming linear sample-rate conversion for device formats. The network
/// format stays fixed even when the local output is 44.1 kHz or multichannel.
#[cfg(any(windows, test))]
struct RateConverter {
    step: f64,
    phase: f64,
    previous: Option<[f32; 2]>,
}

#[cfg(any(windows, test))]
impl RateConverter {
    fn new(source: u32, destination: u32) -> Result<Self> {
        if !(8_000..=192_000).contains(&source) || !(8_000..=192_000).contains(&destination) {
            return Err("Unsupported audio sample rate".into());
        }
        Ok(Self {
            step: f64::from(source) / f64::from(destination),
            phase: 0.0,
            previous: None,
        })
    }
    fn push(&mut self, frame: [f32; 2], mut emit: impl FnMut([f32; 2])) {
        let Some(previous) = self.previous.replace(frame) else {
            return;
        };
        while self.phase < 1.0 {
            let t = self.phase as f32;
            emit([
                previous[0] + (frame[0] - previous[0]) * t,
                previous[1] + (frame[1] - previous[1]) * t,
            ]);
            self.phase += self.step;
        }
        self.phase -= 1.0;
    }
}

#[cfg(windows)]
mod windows_audio {
    use super::*;
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{FromSample, Sample, SizedSample};
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc as sync_channel;

    fn output_device(name: Option<&str>) -> Result<cpal::Device> {
        let host = cpal::default_host();
        if let Some(name) = name {
            for device in host.output_devices()? {
                if device.name()? == name {
                    return Ok(device);
                }
            }
            return Err("The selected audio output is unavailable".into());
        }
        host.default_output_device()
            .ok_or_else(|| "No default audio output".into())
    }

    fn capture<T>(
        device: &cpal::Device,
        config: &cpal::StreamConfig,
        packets: mpsc::Sender<Vec<u8>>,
        failed: Arc<AtomicBool>,
    ) -> Result<cpal::Stream>
    where
        T: SizedSample,
        f32: FromSample<T>,
    {
        let channels = usize::from(config.channels);
        if channels == 0 || channels > 32 {
            return Err("Unsupported output channel count".into());
        }
        let mut rate = RateConverter::new(config.sample_rate.0, RATE)?;
        let mut packet = Vec::with_capacity(PACKET_BYTES);
        Ok(device.build_input_stream(
            config,
            move |data: &[T], _| {
                for frame in data.chunks_exact(channels) {
                    let left = f32::from_sample(frame[0]);
                    let right = if channels > 1 {
                        f32::from_sample(frame[1])
                    } else {
                        left
                    };
                    rate.push([left, right], |stereo| {
                        for sample in stereo {
                            let value = (sample.clamp(-1.0, 1.0) * 32767.0) as i16;
                            packet.extend_from_slice(&value.to_le_bytes());
                        }
                        if packet.len() == PACKET_BYTES {
                            let full =
                                std::mem::replace(&mut packet, Vec::with_capacity(PACKET_BYTES));
                            let _ = packets.try_send(full);
                        }
                    });
                }
            },
            move |error| {
                tracing::warn!(%error, "System audio capture failed");
                failed.store(true, Ordering::Release);
            },
            None,
        )?)
    }

    fn output<T>(
        device: &cpal::Device,
        config: &cpal::StreamConfig,
        packets: sync_channel::Receiver<Vec<u8>>,
        failed: Arc<AtomicBool>,
    ) -> Result<cpal::Stream>
    where
        T: SizedSample + FromSample<f32>,
    {
        let channels = usize::from(config.channels);
        if channels == 0 || channels > 32 {
            return Err("Unsupported playback channel count".into());
        }
        let mut rate = RateConverter::new(RATE, config.sample_rate.0)?;
        let mut frames = VecDeque::<[f32; 2]>::new();
        Ok(device.build_output_stream(
            config,
            move |data: &mut [T], _| {
                for frame in data.chunks_exact_mut(channels) {
                    if frames.is_empty()
                        && let Ok(packet) = packets.try_recv()
                    {
                        for bytes in packet.as_chunks::<4>().0 {
                            let left =
                                f32::from(i16::from_le_bytes([bytes[0], bytes[1]])) / 32768.0;
                            let right =
                                f32::from(i16::from_le_bytes([bytes[2], bytes[3]])) / 32768.0;
                            rate.push([left, right], |sample| frames.push_back(sample));
                        }
                    }
                    let stereo = frames.pop_front().unwrap_or([0.0, 0.0]);
                    for (i, sample) in frame.iter_mut().enumerate() {
                        *sample = T::from_sample(if channels == 1 {
                            (stereo[0] + stereo[1]) * 0.5
                        } else if i < 2 {
                            stereo[i]
                        } else {
                            0.0
                        });
                    }
                }
            },
            move |error| {
                tracing::warn!(%error, "System audio playback failed");
                failed.store(true, Ordering::Release);
            },
            None,
        )?)
    }

    pub async fn publish(tx: &mut Sender, name: Option<&str>) -> Result<()> {
        let device = output_device(name)?;
        let supported = device.default_output_config()?;
        // WASAPI opens a loopback capture when an output device is used as input.
        publish_device(tx, device, supported).await
    }

    pub async fn microphone_publish(tx: &mut Sender, name: Option<&str>) -> Result<()> {
        let host = cpal::default_host();
        let device = if let Some(name) = name {
            let mut selected = None;
            for device in host.input_devices()? {
                if device.name()? == name {
                    selected = Some(device);
                    break;
                }
            }
            selected.ok_or("The selected microphone is unavailable")?
        } else {
            host.default_input_device().ok_or("No default microphone")?
        };
        let supported = device.default_input_config()?;
        publish_device(tx, device, supported).await
    }

    async fn publish_device(
        tx: &mut Sender,
        device: cpal::Device,
        supported: cpal::SupportedStreamConfig,
    ) -> Result<()> {
        let config = supported.config();
        let (packets, mut received) = mpsc::channel(8);
        let failed = Arc::new(AtomicBool::new(false));
        let stream = match supported.sample_format() {
            cpal::SampleFormat::F32 => capture::<f32>(&device, &config, packets, failed.clone()),
            cpal::SampleFormat::I16 => capture::<i16>(&device, &config, packets, failed.clone()),
            cpal::SampleFormat::U16 => capture::<u16>(&device, &config, packets, failed.clone()),
            _ => Err("Unsupported audio sample format".into()),
        }?;
        stream.play()?;
        let mut tick = tokio::time::interval(Duration::from_millis(250));
        loop {
            tokio::select! {
                packet = received.recv() => {
                    let packet = packet.ok_or("Audio capture stopped")?;
                    tx.send(&packet).await?;
                }
                _ = tick.tick() => if failed.load(Ordering::Acquire) {
                    return Err("Audio capture device failed".into());
                },
            }
        }
    }

    pub async fn play(rx: &mut Receiver, name: Option<&str>) -> Result<()> {
        let device = output_device(name)?;
        let supported = device.default_output_config()?;
        let config = supported.config();
        let (packets, received) = sync_channel::sync_channel(8);
        let failed = Arc::new(AtomicBool::new(false));
        let stream = match supported.sample_format() {
            cpal::SampleFormat::F32 => output::<f32>(&device, &config, received, failed.clone()),
            cpal::SampleFormat::I16 => output::<i16>(&device, &config, received, failed.clone()),
            cpal::SampleFormat::U16 => output::<u16>(&device, &config, received, failed.clone()),
            _ => Err("Unsupported audio sample format".into()),
        }?;
        stream.play()?;
        loop {
            let packet = rx.next().await?;
            if failed.load(Ordering::Acquire) {
                return Err("Audio playback device failed".into());
            }
            match packets.try_send(packet) {
                Ok(()) | Err(sync_channel::TrySendError::Full(_)) => {}
                Err(sync_channel::TrySendError::Disconnected(_)) => {
                    return Err("Audio playback stopped".into());
                }
            }
        }
    }
}

#[cfg(windows)]
use windows_audio::{microphone_publish, play, publish};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_conversion_keeps_time_across_chunks() {
        for (source, destination) in [(44_100, 48_000), (48_000, 44_100), (48_000, 48_000)] {
            let mut converter = RateConverter::new(source, destination).unwrap();
            let mut count = 0;
            for _ in 0..source {
                converter.push([0.25, -0.5], |frame| {
                    assert_eq!(frame, [0.25, -0.5]);
                    count += 1;
                });
            }
            assert!((count - destination as i32).abs() <= 2);
        }
        assert!(RateConverter::new(0, RATE).is_err());
        assert_eq!(PACKET_BYTES, 3840);
    }
}
