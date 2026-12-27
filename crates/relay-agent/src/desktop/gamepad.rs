//! A coalesced gamepad output lease. The native device lives only on the worker.
use super::{Result, SECOND};
use relay_input::{GamepadOutput, GamepadState};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const LEASE: Duration = Duration::from_millis(750);
const MAX_UPDATES_PER_SECOND: u16 = 200;

struct RateLimit {
    start: Instant,
    count: u16,
}

impl RateLimit {
    fn new(now: Instant) -> Self {
        Self {
            start: now,
            count: 0,
        }
    }

    fn accept(&mut self, now: Instant) -> bool {
        if now.duration_since(self.start) >= SECOND {
            self.start = now;
            self.count = 0;
        }
        if self.count >= MAX_UPDATES_PER_SECOND {
            return false;
        }
        self.count += 1;
        true
    }
}

#[derive(Default)]
struct Mailbox {
    latest: Option<(Option<GamepadState>, Instant)>,
    stopped: bool,
    failure: Option<String>,
}

type Shared = Arc<(Mutex<Mailbox>, Condvar)>;

pub(super) struct Host {
    shared: Shared,
    worker: Option<std::thread::JoinHandle<()>>,
    rate: RateLimit,
}

impl Host {
    pub fn new() -> Result<Self> {
        let shared: Shared = Arc::new((Mutex::new(Mailbox::default()), Condvar::new()));
        let mailbox = Arc::clone(&shared);
        let worker = std::thread::Builder::new()
            .name("relay-gamepad-output".into())
            .spawn(move || {
                let mut output: Option<GamepadOutput> = None;
                let mut expires: Option<Instant> = None;
                loop {
                    let Ok(mail) = mailbox.0.lock() else { break };
                    let wait = expires
                        .map(|deadline| deadline.saturating_duration_since(Instant::now()))
                        .unwrap_or(LEASE);
                    let Ok((mut mail, _)) = mailbox.1.wait_timeout_while(mail, wait, |mail| {
                        !mail.stopped && mail.latest.is_none()
                    }) else {
                        break;
                    };
                    if mail.stopped {
                        break;
                    }
                    let message = mail.latest.take();
                    drop(mail);
                    match message {
                        Some((Some(state), received)) if received.elapsed() < LEASE => {
                            let result = (|| {
                                if output.is_none() {
                                    output = Some(GamepadOutput::open()?);
                                }
                                // Opening the native device can take time. Never apply
                                // an old snapshot after a newer one or after shutdown.
                                let obsolete = mailbox
                                    .0
                                    .lock()
                                    .map_or(true, |mail| mail.stopped || mail.latest.is_some());
                                if obsolete || received.elapsed() >= LEASE {
                                    if received.elapsed() >= LEASE {
                                        output.take();
                                        expires = None;
                                    }
                                    return Ok(());
                                }
                                output
                                    .as_mut()
                                    .expect("gamepad output initialized")
                                    .update(state)?;
                                expires = Some(received + LEASE);
                                Ok::<(), relay_input::InputError>(())
                            })();
                            if let Err(error) = result {
                                if let Ok(mut mail) = mailbox.0.lock() {
                                    mail.failure = Some(error.to_string());
                                }
                                break;
                            }
                        }
                        _ => {
                            // Dropping sends a neutral report and removes the virtual device.
                            output.take();
                            expires = None;
                        }
                    }
                }
            })?;
        Ok(Self {
            shared,
            worker: Some(worker),
            rate: RateLimit::new(Instant::now()),
        })
    }

    pub fn submit(&mut self, state: Option<GamepadState>) -> Result<()> {
        if let Some(state) = state {
            state.validate()?;
        }
        if !self.rate.accept(Instant::now()) {
            return Err("Gamepad update rate exceeded".into());
        }
        let mut mail = self
            .shared
            .0
            .lock()
            .map_err(|_| "Gamepad worker unavailable")?;
        if let Some(error) = &mail.failure {
            return Err(error.clone().into());
        }
        if mail.stopped {
            return Err("Gamepad worker stopped".into());
        }
        // A complete snapshot supersedes older snapshots without growing a queue.
        mail.latest = Some((state, Instant::now()));
        self.shared.1.notify_one();
        Ok(())
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let mut mail = self
            .shared
            .0
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        mail.stopped = true;
        self.shared.1.notify_one();
        drop(mail);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_limit_is_bounded_and_recovers() {
        let now = Instant::now();
        let mut rate = RateLimit::new(now);
        for _ in 0..MAX_UPDATES_PER_SECOND {
            assert!(rate.accept(now));
        }
        assert!(!rate.accept(now));
        assert!(rate.accept(now + SECOND));
    }

    #[test]
    fn rejects_invalid_snapshots_without_opening_a_device() -> Result<()> {
        let mut host = Host::new()?;
        assert!(
            host.submit(Some(GamepadState {
                buttons: 0x0800,
                ..Default::default()
            }))
            .is_err()
        );
        host.submit(None)?;
        Ok(())
    }
}
