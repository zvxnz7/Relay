//! Ordered access-unit delivery. A transport adapter implements these traits
//! after authentication. No socket or wire format is defined here.
use crate::{RenderError, Result};
use relay_media::{CodecConfig, Cursor, EncodedFrame, Size};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamConfig {
    pub codec: CodecConfig,
    pub fps: u32,
    pub bitrate: u32,
}

/// One complete H.264 access unit. The local timing field is never serialized.
#[derive(Clone, Debug)]
pub struct StreamPacket {
    pub access_unit: u64,
    pub frame: EncodedFrame,
    pub configuration: Option<StreamConfig>,
    pub cursor: Option<Cursor>,
    pub cursor_space: Size,
    pub capture_latency: Duration,
    pub source_age: Option<Duration>,
    pub captured_at: Option<Instant>,
    /// Set by a local sink immediately before enqueueing. Never serialize it.
    pub produced_at: Option<Instant>,
}

#[derive(Debug)]
pub enum StreamEvent {
    Configuration(StreamConfig),
    Packet(StreamPacket),
    /// Reference pictures were lost. Discard decoder state until the next IDR.
    Discontinuity,
    Failure {
        stage: &'static str,
        detail: String,
    },
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    Accepted,
    /// The packet was discarded and the producer should request an IDR.
    NeedKeyframe,
}

pub trait EncodedSink {
    fn send(&mut self, packet: StreamPacket) -> Result<Delivery>;
    fn finish(&mut self);
    fn fail(&mut self, stage: &'static str, detail: String);
}

pub trait EncodedSource {
    /// None denotes a timeout. End and Failure are explicit events.
    fn receive(&mut self, timeout: Duration) -> Result<Option<StreamEvent>>;
}

#[derive(Default)]
struct Controls {
    cancelled: AtomicBool,
    keyframe: AtomicBool,
    bitrate: AtomicU32,
}

/// A separate control path can be mapped to reliable transport control messages.
#[derive(Clone, Default)]
pub struct StreamControl(Arc<Controls>);

impl StreamControl {
    pub fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::Release);
    }
    pub fn cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Acquire)
    }
    pub fn request_keyframe(&self) {
        self.0.keyframe.store(true, Ordering::Release);
    }
    pub fn take_keyframe_request(&self) -> bool {
        self.0.keyframe.swap(false, Ordering::AcqRel)
    }
    pub fn request_bitrate(&self, bitrate: u32) -> Result<()> {
        if !(100_000..=200_000_000).contains(&bitrate) {
            return Err(RenderError::Invalid(
                "bitrate outside 100000..=200000000".into(),
            ));
        }
        self.0.bitrate.store(bitrate, Ordering::Release);
        Ok(())
    }
    pub fn take_bitrate_request(&self) -> Option<u32> {
        match self.0.bitrate.swap(0, Ordering::AcqRel) {
            0 => None,
            n => Some(n),
        }
    }
}

struct State {
    queue: VecDeque<StreamEvent>,
    packets: usize,
    closed: bool,
    awaiting_idr: bool,
    last_access_unit: Option<u64>,
    configuration: Option<StreamConfig>,
}

struct Shared {
    capacity: usize,
    state: Mutex<State>,
    ready: Condvar,
}

pub struct LocalSink(Arc<Shared>);
pub struct LocalSource(Arc<Shared>);

/// Capacity counts compressed pictures. Control events have a small fixed
/// allowance and are regenerated at the next IDR after an overflow.
pub fn local_channel(capacity: usize) -> Result<(LocalSink, LocalSource)> {
    if !(1..=16).contains(&capacity) {
        return Err(RenderError::Invalid(
            "stream capacity must be 1..=16".into(),
        ));
    }
    let shared = Arc::new(Shared {
        capacity,
        state: Mutex::new(State {
            queue: VecDeque::new(),
            packets: 0,
            closed: false,
            awaiting_idr: true,
            last_access_unit: None,
            configuration: None,
        }),
        ready: Condvar::new(),
    });
    Ok((LocalSink(shared.clone()), LocalSource(shared)))
}

impl EncodedSink for LocalSink {
    fn send(&mut self, mut packet: StreamPacket) -> Result<Delivery> {
        let mut state = self.0.state.lock().expect("stream mutex poisoned");
        if state.closed {
            return Err(RenderError::Closed);
        }
        let gap = state
            .last_access_unit
            .is_some_and(|last| last.checked_add(1) != Some(packet.access_unit));
        state.last_access_unit = Some(packet.access_unit);
        if gap || state.packets >= self.0.capacity {
            state.queue.clear();
            state.packets = 0;
            state.awaiting_idr = true;
            state.configuration = None;
            state.queue.push_back(StreamEvent::Discontinuity);
        }
        let changed = packet
            .configuration
            .as_ref()
            .is_some_and(|c| state.configuration.as_ref() != Some(c));
        if changed && !packet.frame.keyframe {
            return Err(RenderError::Stream {
                stage: "sink",
                detail: "configuration change requires IDR".into(),
            });
        }
        if state.awaiting_idr || changed {
            if !packet.frame.keyframe {
                self.0.ready.notify_one();
                return Ok(Delivery::NeedKeyframe);
            }
            let config = packet
                .configuration
                .clone()
                .ok_or_else(|| RenderError::Stream {
                    stage: "sink",
                    detail: "IDR is missing stream configuration".into(),
                })?;
            if packet.frame.config.as_ref() != Some(&config.codec) {
                return Err(RenderError::Stream {
                    stage: "sink",
                    detail: "codec configuration mismatch".into(),
                });
            }
            state.configuration = Some(config.clone());
            state.queue.push_back(StreamEvent::Configuration(config));
            state.awaiting_idr = false;
        }
        packet.produced_at = Some(Instant::now());
        state.queue.push_back(StreamEvent::Packet(packet));
        state.packets += 1;
        self.0.ready.notify_one();
        Ok(Delivery::Accepted)
    }

    fn finish(&mut self) {
        let mut state = self.0.state.lock().expect("stream mutex poisoned");
        if !state.closed {
            state.queue.push_back(StreamEvent::End);
            state.closed = true;
            self.0.ready.notify_all();
        }
    }

    fn fail(&mut self, stage: &'static str, detail: String) {
        let mut state = self.0.state.lock().expect("stream mutex poisoned");
        if !state.closed {
            state.queue.clear();
            state.packets = 0;
            state
                .queue
                .push_back(StreamEvent::Failure { stage, detail });
            state.closed = true;
            self.0.ready.notify_all();
        }
    }
}

impl Drop for LocalSink {
    fn drop(&mut self) {
        let mut state = self.0.state.lock().expect("stream mutex poisoned");
        state.closed = true;
        self.0.ready.notify_all();
    }
}

impl EncodedSource for LocalSource {
    fn receive(&mut self, timeout: Duration) -> Result<Option<StreamEvent>> {
        let deadline = Instant::now() + timeout;
        let mut state = self.0.state.lock().expect("stream mutex poisoned");
        loop {
            if let Some(event) = state.queue.pop_front() {
                if matches!(event, StreamEvent::Packet(_)) {
                    state.packets -= 1;
                }
                return Ok(Some(event));
            }
            if state.closed {
                return Err(RenderError::Closed);
            }
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return Ok(None);
            };
            let (next, wait) = self
                .0
                .ready
                .wait_timeout(state, remaining)
                .expect("stream mutex poisoned");
            state = next;
            if wait.timed_out() && state.queue.is_empty() {
                return Ok(None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use relay_media::{EncodedFrame, MediaTime, Size};
    use std::sync::Arc;
    fn packet(n: u64, key: bool) -> StreamPacket {
        let codec = CodecConfig {
            size: Size {
                width: 16,
                height: 16,
            },
            parameter_sets: Arc::from([0, 0, 1, 7, 0, 0, 1, 8]),
        };
        StreamPacket {
            access_unit: n,
            frame: EncodedFrame {
                sequence: n,
                timestamp: MediaTime(n),
                decode_timestamp: MediaTime(n),
                keyframe: key,
                data: vec![1].into(),
                config: key.then_some(codec.clone()),
                encode_latency: Duration::ZERO,
            },
            configuration: key.then_some(StreamConfig {
                codec,
                fps: 60,
                bitrate: 1_000_000,
            }),
            cursor: None,
            cursor_space: Size {
                width: 16,
                height: 16,
            },
            capture_latency: Duration::ZERO,
            source_age: None,
            captured_at: None,
            produced_at: None,
        }
    }
    #[test]
    fn overflow_discards_dependents_and_resumes_with_config_and_idr() {
        let (mut tx, mut rx) = local_channel(1).unwrap();
        tx.send(packet(0, true)).unwrap();
        assert_eq!(tx.send(packet(1, false)).unwrap(), Delivery::NeedKeyframe);
        assert!(matches!(
            rx.receive(Duration::ZERO).unwrap(),
            Some(StreamEvent::Discontinuity)
        ));
        assert_eq!(tx.send(packet(2, false)).unwrap(), Delivery::NeedKeyframe);
        tx.send(packet(3, true)).unwrap();
        assert!(matches!(
            rx.receive(Duration::ZERO).unwrap(),
            Some(StreamEvent::Configuration(_))
        ));
        assert!(matches!(
            rx.receive(Duration::ZERO).unwrap(),
            Some(StreamEvent::Packet(_))
        ));
        tx.finish();
        assert!(matches!(
            rx.receive(Duration::ZERO).unwrap(),
            Some(StreamEvent::End)
        ));
        assert!(rx.receive(Duration::ZERO).is_err());
    }
    #[test]
    fn gap_and_control_are_bounded() {
        assert!(local_channel(0).is_err());
        let (mut tx, mut rx) = local_channel(2).unwrap();
        tx.send(packet(0, true)).unwrap();
        assert_eq!(tx.send(packet(3, false)).unwrap(), Delivery::NeedKeyframe);
        assert!(matches!(
            rx.receive(Duration::ZERO).unwrap(),
            Some(StreamEvent::Discontinuity)
        ));
        let c = StreamControl::default();
        c.request_keyframe();
        assert!(c.take_keyframe_request() && !c.take_keyframe_request());
        assert!(c.request_bitrate(0).is_err());
        c.request_bitrate(2_000_000).unwrap();
        assert_eq!(c.take_bitrate_request(), Some(2_000_000));
        c.cancel();
        assert!(c.cancelled());
    }
}
