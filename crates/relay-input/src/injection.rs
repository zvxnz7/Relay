use crate::{Button, InputError, InputEvent, InputKind, KeyCode, Result, State};
use crossbeam_channel::{Receiver, Sender, TryRecvError, TrySendError, bounded};
use std::{
    collections::BTreeSet,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// Native adapters implement one validated input operation at a time.
pub trait InjectionBackend: Send + 'static {
    fn inject(&mut self, kind: InputKind) -> Result<()>;
}

#[derive(Clone, Copy, Debug)]
pub struct InjectionConfig {
    pub lease_timeout: Duration,
    pub max_events_per_second: u32,
}

impl Default for InjectionConfig {
    fn default() -> Self {
        Self {
            lease_timeout: Duration::from_secs(2),
            max_events_per_second: 20_000,
        }
    }
}

impl InjectionConfig {
    fn validate(self) -> Result<()> {
        if self.lease_timeout < Duration::from_millis(100)
            || self.lease_timeout > Duration::from_secs(30)
            || !(1..=100_000).contains(&self.max_events_per_second)
        {
            return Err(InputError::Invalid(
                "invalid injection lease or rate limit".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SessionStats {
    pub injected: u64,
    pub coalesced: u64,
    pub dropped_motion: u64,
    pub released: u64,
    pub rejected: u64,
    pub total_processing: Duration,
}

/// Tracks only inputs injected by this session. Drop attempts to release them.
pub struct InjectionSession<B: InjectionBackend> {
    backend: B,
    config: InjectionConfig,
    keys: BTreeSet<KeyCode>,
    buttons: BTreeSet<Button>,
    last_sequence: Option<u64>,
    last_timestamp: Option<u64>,
    last_activity: Instant,
    rate_start: Instant,
    rate_count: u32,
    closed: bool,
    stats: SessionStats,
}

impl<B: InjectionBackend> InjectionSession<B> {
    pub fn new(backend: B, config: InjectionConfig) -> Result<Self> {
        config.validate()?;
        let now = Instant::now();
        Ok(Self {
            backend,
            config,
            keys: BTreeSet::new(),
            buttons: BTreeSet::new(),
            last_sequence: None,
            last_timestamp: None,
            last_activity: now,
            rate_start: now,
            rate_count: 0,
            closed: false,
            stats: SessionStats::default(),
        })
    }
    pub fn stats(&self) -> SessionStats {
        self.stats
    }
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    fn fail(&mut self, error: InputError) -> InputError {
        self.stats.rejected += 1;
        self.closed = true;
        if let Err(release) = self.release_all() {
            return InputError::Native(format!("{error}; release also failed: {release}"));
        }
        error
    }

    pub fn check_timeout(&mut self) -> Result<()> {
        self.check_at(Instant::now())
    }
    fn check_at(&mut self, now: Instant) -> Result<()> {
        if self.closed {
            return Err(InputError::Closed);
        }
        if now.duration_since(self.last_activity) >= self.config.lease_timeout {
            return Err(self.fail(InputError::Timeout));
        }
        Ok(())
    }

    /// Renew only after the host has verified the authenticated connection is alive.
    pub fn heartbeat(&mut self) -> Result<()> {
        let now = Instant::now();
        self.check_at(now)?;
        self.last_activity = now;
        Ok(())
    }

    pub fn apply(&mut self, event: InputEvent) -> Result<()> {
        self.apply_at(event, Instant::now())
    }
    fn ordered(&self, event: InputEvent) -> bool {
        self.last_sequence.is_none_or(|s| event.sequence > s)
            && self.last_timestamp.is_none_or(|t| event.timestamp_us >= t)
    }
    fn apply_at(&mut self, event: InputEvent, now: Instant) -> Result<()> {
        self.check_at(now)?;
        if let Err(e) = event.kind.validate() {
            return Err(self.fail(e));
        }
        if !self.ordered(event) {
            return Err(self.fail(InputError::Invalid(
                "sequence or timestamp moved backwards".into(),
            )));
        }
        match event.kind {
            InputKind::KeyRepeat(key) if !self.keys.contains(&key) || key.is_modifier() => {
                return Err(self.fail(InputError::Invalid(
                    "repeat without a held non-modifier key".into(),
                )));
            }
            InputKind::Key {
                key,
                state: State::Down,
            } if self.keys.contains(&key) => {
                return Err(self.fail(InputError::Invalid("duplicate key down".into())));
            }
            InputKind::Key {
                key,
                state: State::Up,
            } if !self.keys.contains(&key) => {
                return Err(self.fail(InputError::Invalid("key up without key down".into())));
            }
            InputKind::Button {
                button,
                state: State::Down,
            } if self.buttons.contains(&button) => {
                return Err(self.fail(InputError::Invalid("duplicate button down".into())));
            }
            InputKind::Button {
                button,
                state: State::Up,
            } if !self.buttons.contains(&button) => {
                return Err(self.fail(InputError::Invalid("button up without button down".into())));
            }
            _ => {}
        }
        if now.duration_since(self.rate_start) >= Duration::from_secs(1) {
            self.rate_start = now;
            self.rate_count = 0;
        }
        if self.rate_count >= self.config.max_events_per_second {
            return Err(self.fail(InputError::Invalid("input rate limit exceeded".into())));
        }
        let start = Instant::now();
        if let Err(e) = self.backend.inject(event.kind) {
            return Err(self.fail(e));
        }
        match event.kind {
            InputKind::Key {
                key,
                state: State::Down,
            } => {
                self.keys.insert(key);
            }
            InputKind::Key {
                key,
                state: State::Up,
            } => {
                self.keys.remove(&key);
            }
            InputKind::Button {
                button,
                state: State::Down,
            } => {
                self.buttons.insert(button);
            }
            InputKind::Button {
                button,
                state: State::Up,
            } => {
                self.buttons.remove(&button);
            }
            _ => {}
        }
        self.last_sequence = Some(event.sequence);
        self.last_timestamp = Some(event.timestamp_us);
        self.last_activity = now;
        self.rate_count += 1;
        self.stats.injected += 1;
        self.stats.total_processing += start.elapsed();
        Ok(())
    }

    /// Release non-modifiers first, then modifiers. Failed releases remain tracked.
    pub fn release_all(&mut self) -> Result<()> {
        let mut failure = None;
        for modifier in [false, true] {
            let keys: Vec<_> = self
                .keys
                .iter()
                .copied()
                .filter(|k| k.is_modifier() == modifier)
                .collect();
            for key in keys {
                match self.backend.inject(InputKind::Key {
                    key,
                    state: State::Up,
                }) {
                    Ok(()) => {
                        self.keys.remove(&key);
                        self.stats.released += 1;
                    }
                    Err(e) => {
                        failure = Some(e);
                    }
                }
            }
        }
        let buttons: Vec<_> = self.buttons.iter().copied().collect();
        for button in buttons {
            match self.backend.inject(InputKind::Button {
                button,
                state: State::Up,
            }) {
                Ok(()) => {
                    self.buttons.remove(&button);
                    self.stats.released += 1;
                }
                Err(e) => {
                    failure = Some(e);
                }
            }
        }
        failure.map_or(Ok(()), Err)
    }

    pub fn close(&mut self) -> Result<()> {
        self.closed = true;
        self.release_all()
    }
}

impl<B: InjectionBackend> Drop for InjectionSession<B> {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

enum Command {
    Event(InputEvent),
    Heartbeat,
    Release,
}

/// A bounded worker with an autonomous lease watchdog. Start only after authorization.
pub struct ManagedInjection {
    sender: Sender<Command>,
    abort: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
    stats: Arc<Mutex<SessionStats>>,
    worker: Option<JoinHandle<Result<SessionStats>>>,
}

impl ManagedInjection {
    pub fn start<B: InjectionBackend>(
        backend: B,
        config: InjectionConfig,
        capacity: usize,
    ) -> Result<Self> {
        config.validate()?;
        if !(1..=4096).contains(&capacity) {
            return Err(InputError::Invalid("invalid input queue capacity".into()));
        }
        let (sender, receiver) = bounded(capacity);
        let abort = Arc::new(AtomicBool::new(false));
        let running = Arc::new(AtomicBool::new(true));
        let stats = Arc::new(Mutex::new(SessionStats::default()));
        let (stop, alive, report) = (abort.clone(), running.clone(), stats.clone());
        let worker = thread::Builder::new()
            .name("relay-injection".into())
            .spawn(move || {
                let result = run_worker(backend, config, receiver, &stop, &report);
                alive.store(false, Ordering::Release);
                result
            })
            .map_err(|e| InputError::Native(e.to_string()))?;
        Ok(Self {
            sender,
            abort,
            running,
            stats,
            worker: Some(worker),
        })
    }

    fn enqueue(&self, command: Command) -> Result<bool> {
        if !self.running.load(Ordering::Acquire) || self.abort.load(Ordering::Acquire) {
            return Err(InputError::Closed);
        }
        let motion = matches!(&command, Command::Event(e) if e.kind.is_motion());
        match self.sender.try_send(command) {
            Ok(()) => Ok(true),
            Err(TrySendError::Full(_)) if motion => {
                self.stats.lock().expect("stats poisoned").dropped_motion += 1;
                Ok(false)
            }
            Err(TrySendError::Full(_)) => {
                self.abort.store(true, Ordering::Release);
                Err(InputError::Backpressure)
            }
            Err(TrySendError::Disconnected(_)) => Err(InputError::Closed),
        }
    }
    /// False means an ordinary motion was dropped. Transitions are never silently dropped.
    pub fn submit(&self, event: InputEvent) -> Result<bool> {
        self.enqueue(Command::Event(event))
    }
    pub fn heartbeat(&self) -> Result<()> {
        self.enqueue(Command::Heartbeat).map(|_| ())
    }
    pub fn release_all(&self) -> Result<()> {
        self.enqueue(Command::Release).map(|_| ())
    }
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire) && !self.abort.load(Ordering::Acquire)
    }
    pub fn stats(&self) -> SessionStats {
        *self.stats.lock().expect("stats poisoned")
    }
    /// Stop the worker and wait for releases, including any native error.
    pub fn close(mut self) -> Result<SessionStats> {
        self.join()
    }
    fn join(&mut self) -> Result<SessionStats> {
        self.abort.store(true, Ordering::Release);
        self.worker
            .take()
            .ok_or(InputError::Closed)?
            .join()
            .map_err(|_| InputError::Native("injection worker panicked".into()))?
    }
}

impl Drop for ManagedInjection {
    fn drop(&mut self) {
        if self.worker.is_some() {
            let _ = self.join();
        }
    }
}

fn run_worker<B: InjectionBackend>(
    backend: B,
    config: InjectionConfig,
    receiver: Receiver<Command>,
    abort: &AtomicBool,
    report: &Mutex<SessionStats>,
) -> Result<SessionStats> {
    let mut session = InjectionSession::new(backend, config)?;
    let mut pending = None;
    let mut coalesced = 0;
    let result = (|| {
        while !abort.load(Ordering::Acquire) {
            session.check_timeout()?;
            let command = match pending.take() {
                Some(c) => c,
                None => match receiver.recv_timeout(Duration::from_millis(10)) {
                    Ok(c) => c,
                    Err(crossbeam_channel::RecvTimeoutError::Timeout) => continue,
                    Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
                },
            };
            match command {
                Command::Event(mut event) => {
                    if !session.ordered(event) {
                        session.apply(event)?;
                    }
                    // Coalesce only adjacent absolute motion, preserving transition ordering.
                    if matches!(event.kind, InputKind::Absolute(_)) {
                        for _ in 0..256 {
                            match receiver.try_recv() {
                                Ok(Command::Event(next))
                                    if matches!(next.kind, InputKind::Absolute(_))
                                        && next.sequence > event.sequence
                                        && next.timestamp_us >= event.timestamp_us =>
                                {
                                    event = next;
                                    coalesced += 1;
                                }
                                Ok(next) => {
                                    pending = Some(next);
                                    break;
                                }
                                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
                            }
                        }
                    }
                    session.apply(event)?;
                }
                Command::Heartbeat => session.heartbeat()?,
                Command::Release => session.release_all()?,
            }
            let mut stats = report.lock().expect("stats poisoned");
            let dropped = stats.dropped_motion;
            *stats = session.stats();
            stats.coalesced = coalesced;
            stats.dropped_motion = dropped;
        }
        Ok(())
    })();
    let release = session.close();
    let mut stats = session.stats();
    stats.coalesced = coalesced;
    stats.dropped_motion = report.lock().expect("stats poisoned").dropped_motion;
    *report.lock().expect("stats poisoned") = stats;
    result.and(release).map(|()| stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Clone, Default)]
    struct Mock(Arc<Mutex<Vec<InputKind>>>);
    impl InjectionBackend for Mock {
        fn inject(&mut self, kind: InputKind) -> Result<()> {
            self.0.lock().unwrap().push(kind);
            Ok(())
        }
    }
    fn event(sequence: u64, kind: InputKind) -> InputEvent {
        InputEvent {
            sequence,
            timestamp_us: sequence,
            kind,
        }
    }
    #[test]
    fn disconnect_releases_keys_buttons_and_modifiers() {
        let backend = Mock::default();
        let log = backend.0.clone();
        let mut s = InjectionSession::new(backend, InjectionConfig::default()).unwrap();
        s.apply(event(
            1,
            InputKind::Key {
                key: KeyCode::ControlLeft,
                state: State::Down,
            },
        ))
        .unwrap();
        s.apply(event(
            2,
            InputKind::Key {
                key: KeyCode::A,
                state: State::Down,
            },
        ))
        .unwrap();
        s.apply(event(
            3,
            InputKind::Button {
                button: Button::Left,
                state: State::Down,
            },
        ))
        .unwrap();
        s.close().unwrap();
        let log = log.lock().unwrap();
        assert!(matches!(
            log[3],
            InputKind::Key {
                key: KeyCode::A,
                state: State::Up
            }
        ));
        assert!(matches!(
            log[4],
            InputKind::Key {
                key: KeyCode::ControlLeft,
                state: State::Up
            }
        ));
        assert!(matches!(
            log[5],
            InputKind::Button {
                button: Button::Left,
                state: State::Up
            }
        ));
    }
    #[test]
    fn timeout_and_malformed_input_fail_closed() {
        let backend = Mock::default();
        let log = backend.0.clone();
        let mut s = InjectionSession::new(backend, InjectionConfig::default()).unwrap();
        s.apply(event(
            1,
            InputKind::Key {
                key: KeyCode::AltRight,
                state: State::Down,
            },
        ))
        .unwrap();
        assert!(matches!(
            s.check_at(s.last_activity + Duration::from_secs(3)),
            Err(InputError::Timeout)
        ));
        assert_eq!(log.lock().unwrap().len(), 2);
        let mut s = InjectionSession::new(Mock::default(), InjectionConfig::default()).unwrap();
        assert!(
            s.apply(event(
                1,
                InputKind::Relative {
                    dx: i32::MIN,
                    dy: 0
                }
            ))
            .is_err()
        );
        assert!(s.is_closed());
    }
    #[test]
    fn ordering_and_rate_limit_release() {
        let mut s = InjectionSession::new(
            Mock::default(),
            InjectionConfig {
                max_events_per_second: 1,
                ..InjectionConfig::default()
            },
        )
        .unwrap();
        s.apply(event(
            2,
            InputKind::Key {
                key: KeyCode::A,
                state: State::Down,
            },
        ))
        .unwrap();
        assert!(
            s.apply(event(
                1,
                InputKind::Key {
                    key: KeyCode::A,
                    state: State::Up
                }
            ))
            .is_err()
        );
        assert_eq!(s.stats().released, 1);
        let mut s = InjectionSession::new(
            Mock::default(),
            InjectionConfig {
                max_events_per_second: 1,
                ..InjectionConfig::default()
            },
        )
        .unwrap();
        s.apply(event(1, InputKind::Absolute(Default::default())))
            .unwrap();
        assert!(
            s.apply(event(2, InputKind::Absolute(Default::default())))
                .is_err()
        );
    }
    #[test]
    fn repeats_require_a_held_non_modifier() {
        let backend = Mock::default();
        let log = backend.0.clone();
        let mut session = InjectionSession::new(backend, InjectionConfig::default()).unwrap();
        session
            .apply(event(
                1,
                InputKind::Key {
                    key: KeyCode::A,
                    state: State::Down,
                },
            ))
            .unwrap();
        session
            .apply(event(2, InputKind::KeyRepeat(KeyCode::A)))
            .unwrap();
        assert!(
            session
                .apply(event(3, InputKind::KeyRepeat(KeyCode::ControlLeft)))
                .is_err()
        );
        assert_eq!(
            log.lock().unwrap().as_slice(),
            &[
                InputKind::Key {
                    key: KeyCode::A,
                    state: State::Down
                },
                InputKind::KeyRepeat(KeyCode::A),
                InputKind::Key {
                    key: KeyCode::A,
                    state: State::Up
                },
            ]
        );
    }
    #[test]
    fn worker_watchdog_releases_without_host_tick() {
        let backend = Mock::default();
        let log = backend.0.clone();
        let worker = ManagedInjection::start(
            backend,
            InjectionConfig {
                lease_timeout: Duration::from_millis(100),
                ..InjectionConfig::default()
            },
            8,
        )
        .unwrap();
        worker
            .submit(event(
                1,
                InputKind::Key {
                    key: KeyCode::A,
                    state: State::Down,
                },
            ))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while worker.is_running() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(!worker.is_running());
        assert!(matches!(worker.close(), Err(InputError::Timeout)));
        assert_eq!(log.lock().unwrap().len(), 2);
    }
}
