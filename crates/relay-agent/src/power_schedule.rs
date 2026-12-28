//! Bounded, host-local power schedules that recheck authorization at execution.
use crate::management::{GrantStore, power};
use relay_pairing::TrustStore;
use relay_protocol::management::{PowerAction, ScheduleStatus, ScheduledOperation};
use std::{
    collections::BTreeMap,
    future::Future,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::watch;

struct Entry {
    peer: String,
    operation: ScheduledOperation,
    cancel: watch::Sender<bool>,
}

#[derive(Default)]
struct Inner {
    next: AtomicU64,
    entries: Mutex<BTreeMap<u64, Entry>>,
}

#[derive(Clone, Default)]
pub(crate) struct PowerScheduler(Arc<Inner>);

pub(crate) struct Authorization {
    pub directory: PathBuf,
    pub peer: String,
    pub certificate: Vec<u8>,
    pub trust: Arc<TrustStore>,
    pub shutdown: watch::Receiver<bool>,
}

impl PowerScheduler {
    pub(crate) fn schedule(
        &self,
        action: PowerAction,
        delay: u32,
        auth: Authorization,
    ) -> Result<ScheduledOperation, String> {
        self.schedule_with(
            action,
            delay,
            auth,
            async move { tokio::time::sleep(Duration::from_secs(u64::from(delay))).await },
            |action| async move { power(action).await.map_err(|error| error.to_string()) },
        )
    }

    fn schedule_with<W, F, Fut>(
        &self,
        action: PowerAction,
        delay: u32,
        auth: Authorization,
        wait: W,
        execute: F,
    ) -> Result<ScheduledOperation, String>
    where
        W: Future<Output = ()> + Send + 'static,
        F: FnOnce(PowerAction) -> Fut + Send + 'static,
        Fut: Future<Output = Result<(), String>> + Send + 'static,
    {
        if *auth.shutdown.borrow() {
            return Err("The agent is stopping".into());
        }
        if !(10..=86_400).contains(&delay) {
            return Err("Power delay must be between 10 seconds and 24 hours".into());
        }
        let execute_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_secs()
            .checked_add(u64::from(delay))
            .ok_or("Invalid power schedule time")?;
        let mut entries = self
            .0
            .entries
            .lock()
            .map_err(|_| "Power schedule lock failed")?;
        if entries
            .values()
            .filter(|e| {
                matches!(
                    e.operation.status,
                    ScheduleStatus::Pending | ScheduleStatus::Executing
                )
            })
            .count()
            >= 8
        {
            return Err("At most eight power operations may be scheduled".into());
        }
        while entries.len() >= 32 {
            let Some(id) = entries
                .iter()
                .find(|(_, e)| {
                    !matches!(
                        e.operation.status,
                        ScheduleStatus::Pending | ScheduleStatus::Executing
                    )
                })
                .map(|(id, _)| *id)
            else {
                return Err("Power schedule history is full".into());
            };
            entries.remove(&id);
        }
        let id = self.0.next.fetch_add(1, Ordering::Relaxed) + 1;
        let operation = ScheduledOperation {
            id,
            action,
            execute_at,
            status: ScheduleStatus::Pending,
            detail: None,
        };
        let (cancel, mut cancelled) = watch::channel(false);
        entries.insert(
            id,
            Entry {
                peer: auth.peer.clone(),
                operation: operation.clone(),
                cancel,
            },
        );
        drop(entries);
        let scheduler = self.clone();
        tokio::spawn(async move {
            let mut shutdown = auth.shutdown;
            let outcome = tokio::select! {
                biased;
                _ = cancelled.changed() => None,
                _ = shutdown.changed() => None,
                _ = wait => Some(()),
            };
            let claimed = if outcome.is_some() && !*cancelled.borrow() && !*shutdown.borrow() {
                scheduler
                    .0
                    .entries
                    .lock()
                    .ok()
                    .and_then(|mut entries| {
                        let entry = entries.get_mut(&id)?;
                        if entry.operation.status != ScheduleStatus::Pending {
                            return None;
                        }
                        entry.operation.status = ScheduleStatus::Executing;
                        Some(())
                    })
                    .is_some()
            } else {
                false
            };
            let (status, detail) = if !claimed {
                (ScheduleStatus::Cancelled, None)
            } else {
                let authorized = auth.trust.refresh().is_ok()
                    && crate::trusted_certificate(&auth.trust, &auth.peer, &auth.certificate)
                        .unwrap_or(false)
                    && GrantStore::new(&auth.directory)
                        .get(&auth.peer)
                        .is_ok_and(|g| g.power);
                if !authorized {
                    (
                        ScheduleStatus::Revoked,
                        Some("Power authorization was revoked".into()),
                    )
                } else if *shutdown.borrow() || *cancelled.borrow() {
                    (ScheduleStatus::Cancelled, None)
                } else {
                    match execute(action).await {
                        Ok(()) => (ScheduleStatus::Completed, None),
                        Err(error) => (
                            ScheduleStatus::Failed,
                            Some(error.to_string().chars().take(256).collect()),
                        ),
                    }
                }
            };
            if let Ok(mut entries) = scheduler.0.entries.lock()
                && let Some(entry) = entries.get_mut(&id)
                && matches!(
                    entry.operation.status,
                    ScheduleStatus::Pending | ScheduleStatus::Executing
                )
            {
                entry.operation.status = status;
                entry.operation.detail = detail;
            }
        });
        Ok(operation)
    }

    pub(crate) fn list(&self, peer: &str) -> Result<Vec<ScheduledOperation>, String> {
        let entries = self
            .0
            .entries
            .lock()
            .map_err(|_| "Power schedule lock failed")?;
        Ok(entries
            .values()
            .filter(|e| e.peer == peer)
            .map(|e| e.operation.clone())
            .collect())
    }

    pub(crate) fn cancel(&self, peer: &str, id: u64) -> Result<(), String> {
        let mut entries = self
            .0
            .entries
            .lock()
            .map_err(|_| "Power schedule lock failed")?;
        let entry = entries
            .get_mut(&id)
            .filter(|e| e.peer == peer)
            .ok_or("Power schedule was not found")?;
        if entry.operation.status != ScheduleStatus::Pending {
            return Err("Power schedule is no longer pending".into());
        }
        entry
            .cancel
            .send(true)
            .map_err(|_| "Power schedule already ended")?;
        entry.operation.status = ScheduleStatus::Cancelled;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use relay_identity::DeviceIdentity;
    use relay_pairing::TrustedDevice;
    use relay_protocol::{PROTOCOL_VERSION, management::Grants};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::oneshot;

    struct Fixture {
        directory: tempfile::TempDir,
        trust: Arc<TrustStore>,
        identity: DeviceIdentity,
        shutdown: watch::Sender<bool>,
    }

    impl Fixture {
        fn new() -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
            let directory = tempfile::tempdir()?;
            let trust = Arc::new(TrustStore::open(TrustStore::in_directory(
                directory.path(),
            ))?);
            let identity = DeviceIdentity::generate()?;
            trust.add(TrustedDevice {
                device_id: identity.device_id().into(),
                name: "Test controller".into(),
                os: "test".into(),
                tls_cert_pem: identity.cert_pem().into(),
                endpoint_hint: None,
                manual_endpoint: false,
                paired_at_ms: 0,
                protocol_version: PROTOCOL_VERSION,
            })?;
            GrantStore::new(directory.path()).set(
                &trust,
                identity.device_id(),
                Grants {
                    power: true,
                    ..Default::default()
                },
            )?;
            let (shutdown, _) = watch::channel(false);
            Ok(Self {
                directory,
                trust,
                identity,
                shutdown,
            })
        }

        fn auth(&self) -> Authorization {
            Authorization {
                directory: self.directory.path().to_owned(),
                peer: self.identity.device_id().into(),
                certificate: self.identity.cert_der().to_vec(),
                trust: Arc::clone(&self.trust),
                shutdown: self.shutdown.subscribe(),
            }
        }
    }

    fn pending_schedule(
        scheduler: &PowerScheduler,
        auth: Authorization,
        delay: u32,
    ) -> Result<ScheduledOperation, String> {
        scheduler.schedule_with(
            PowerAction::Sleep,
            delay,
            auth,
            std::future::pending(),
            |_| async { Err("Unexpected test execution".into()) },
        )
    }

    #[tokio::test]
    async fn schedules_are_bounded_and_only_the_owner_can_cancel()
    -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let fixture = Fixture::new()?;
        let owner = fixture.identity.device_id();
        let scheduler = PowerScheduler::default();
        assert!(pending_schedule(&scheduler, fixture.auth(), 9).is_err());
        assert!(pending_schedule(&scheduler, fixture.auth(), 86_401).is_err());
        let mut ids = Vec::new();
        for _ in 0..8 {
            ids.push(pending_schedule(&scheduler, fixture.auth(), 10)?.id);
        }
        assert!(pending_schedule(&scheduler, fixture.auth(), 10).is_err());
        assert!(scheduler.cancel("other", ids[0]).is_err());
        assert!(scheduler.list("other")?.is_empty());
        for id in ids {
            scheduler.cancel(owner, id)?;
        }
        assert!(
            scheduler
                .list(owner)?
                .iter()
                .all(|op| op.status == ScheduleStatus::Cancelled)
        );
        fixture.shutdown.send(true)?;
        assert!(pending_schedule(&scheduler, fixture.auth(), 10).is_err());
        Ok(())
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Change {
        None,
        Failure,
        Grant,
        Trust,
        Certificate,
        Cancel,
        Shutdown,
    }

    #[tokio::test]
    async fn execution_rechecks_pin_grant_and_shutdown_with_fake_executor()
    -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        for change in [
            Change::None,
            Change::Failure,
            Change::Grant,
            Change::Trust,
            Change::Certificate,
            Change::Cancel,
            Change::Shutdown,
        ] {
            let fixture = Fixture::new()?;
            let owner = fixture.identity.device_id();
            let scheduler = PowerScheduler::default();
            let (gate, start) = oneshot::channel::<()>();
            let calls = Arc::new(AtomicUsize::new(0));
            let executor_calls = Arc::clone(&calls);
            let operation = scheduler.schedule_with(
                PowerAction::Sleep,
                10,
                fixture.auth(),
                async move {
                    let _ = start.await;
                },
                move |action| async move {
                    assert_eq!(action, PowerAction::Sleep);
                    executor_calls.fetch_add(1, Ordering::SeqCst);
                    if change == Change::Failure {
                        Err("simulated failure".into())
                    } else {
                        Ok(())
                    }
                },
            )?;
            match change {
                Change::Grant => {
                    GrantStore::new(fixture.directory.path()).set(
                        &fixture.trust,
                        owner,
                        Grants::default(),
                    )?;
                }
                Change::Trust => {
                    fixture.trust.remove(owner)?;
                }
                Change::Certificate => {
                    let mut record = fixture.trust.get(owner).ok_or("Missing test peer")?;
                    record.tls_cert_pem = DeviceIdentity::generate()?.cert_pem().into();
                    fixture.trust.add(record)?;
                }
                Change::Cancel => scheduler.cancel(owner, operation.id)?,
                Change::Shutdown => {
                    fixture.shutdown.send(true)?;
                }
                _ => {}
            }
            let _ = gate.send(());
            let status = tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    let status = scheduler.list(owner).unwrap()[0].status;
                    if !matches!(status, ScheduleStatus::Pending | ScheduleStatus::Executing) {
                        break status;
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await?;
            let expected = match change {
                Change::None => ScheduleStatus::Completed,
                Change::Failure => ScheduleStatus::Failed,
                Change::Grant | Change::Trust | Change::Certificate => ScheduleStatus::Revoked,
                Change::Cancel | Change::Shutdown => ScheduleStatus::Cancelled,
            };
            assert_eq!(status, expected);
            assert_eq!(
                calls.load(Ordering::SeqCst),
                usize::from(matches!(change, Change::None | Change::Failure))
            );
        }
        Ok(())
    }
}
