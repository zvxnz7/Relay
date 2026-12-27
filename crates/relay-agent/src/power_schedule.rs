//! Bounded, host-local power schedules that recheck authorization at execution.
use crate::management::{GrantStore, power};
use relay_pairing::TrustStore;
use relay_protocol::management::{PowerAction, ScheduleStatus, ScheduledOperation};
use std::{
    collections::BTreeMap,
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
                _ = tokio::time::sleep(Duration::from_secs(u64::from(delay))) => Some(()),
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
                    && auth.trust.contains(&auth.peer)
                    && GrantStore::new(auth.directory)
                        .get(&auth.peer)
                        .is_ok_and(|g| g.power);
                if !authorized {
                    (
                        ScheduleStatus::Revoked,
                        Some("Power authorization was revoked".into()),
                    )
                } else {
                    match power(action).await {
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

    #[tokio::test]
    async fn schedules_are_bounded_and_only_the_owner_can_cancel()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let trust = Arc::new(TrustStore::open(TrustStore::in_directory(
            directory.path(),
        ))?);
        let (shutdown, rx) = watch::channel(false);
        let auth = || Authorization {
            directory: directory.path().to_owned(),
            peer: "owner".into(),
            trust: Arc::clone(&trust),
            shutdown: rx.clone(),
        };
        let scheduler = PowerScheduler::default();
        assert!(scheduler.schedule(PowerAction::Sleep, 9, auth()).is_err());
        assert!(
            scheduler
                .schedule(PowerAction::Sleep, 86_401, auth())
                .is_err()
        );
        let mut ids = Vec::new();
        for _ in 0..8 {
            ids.push(scheduler.schedule(PowerAction::Sleep, 10, auth())?.id);
        }
        assert!(scheduler.schedule(PowerAction::Sleep, 10, auth()).is_err());
        assert!(scheduler.cancel("other", ids[0]).is_err());
        assert!(scheduler.list("other")?.is_empty());
        for id in ids {
            scheduler.cancel("owner", id)?;
        }
        assert!(
            scheduler
                .list("owner")?
                .iter()
                .all(|op| op.status == ScheduleStatus::Cancelled)
        );
        shutdown.send(true)?;
        Ok(())
    }
}
