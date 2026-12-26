//! Agent-side pending-pairing registry.
//!
//! When an untrusted controller connects, the agent records a pending
//! pairing request here. The request expires after [`PairingRegistryConfig::code_ttl`]
//! and per-peer request rates are bounded. Approval happens out of band:
//! the local CLI (`relay-agent pair approve <request-id>`) edits the same
//! JSON file, and the running agent polls for status changes. The file is
//! the single source of truth for request status.

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::PENDING_FILE_NAME;

/// Errors from the pending-pairing registry.
#[derive(Debug, thiserror::Error)]
pub enum PairingError {
    /// Too many pending requests from this controller (or in total).
    #[error("rate limited: too many pairing requests")]
    RateLimited,
    /// The pairing code has expired.
    #[error("pairing code expired")]
    Expired,
    /// No pending request with that identifier.
    #[error("unknown pairing request: {0}")]
    Unknown(String),
    /// The request is not in a state that allows this operation.
    #[error("invalid pairing state: {0}")]
    InvalidState(String),
    /// Filesystem or IO failure.
    #[error("pairing registry IO error: {0}")]
    Io(#[from] std::io::Error),
    /// JSON (de)serialisation failure.
    #[error("pairing registry JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

/// Tunable limits for the pairing registry.
#[derive(Debug, Clone)]
pub struct PairingRegistryConfig {
    /// How long a pairing code stays valid.
    pub code_ttl: std::time::Duration,
    /// Maximum pending requests per controller.
    pub max_pending_per_peer: usize,
    /// Maximum requests accepted from one controller per hour.
    pub max_requests_per_hour: usize,
}

impl Default for PairingRegistryConfig {
    fn default() -> Self {
        Self {
            code_ttl: std::time::Duration::from_secs(120),
            max_pending_per_peer: 3,
            max_requests_per_hour: 10,
        }
    }
}

/// Lifecycle state of a pending pairing request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PairingStatus {
    /// Waiting for approval on the agent.
    AwaitingApproval,
    /// Approved on the agent side.
    Approved,
    /// Denied on the agent side.
    Denied,
    /// The code expired.
    Expired,
}

/// A pending pairing request, persisted to disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingPairing {
    /// Unique request identifier.
    pub request_id: String,
    /// Controller device identifier.
    pub controller_device_id: String,
    /// Controller display name.
    pub controller_name: String,
    /// Controller pairing nonce.
    pub controller_nonce: [u8; 32],
    /// Agent pairing nonce.
    pub agent_nonce: [u8; 32],
    /// The short authentication string both sides must display.
    pub short_auth_string: String,
    /// Creation time, unix milliseconds.
    pub created_at_ms: u64,
    /// Expiry time, unix milliseconds.
    pub expires_at_ms: u64,
    /// Current lifecycle state.
    pub status: PairingStatus,
    /// Whether the controller confirmed the SAS match.
    pub controller_confirmed: bool,
}

/// A new pairing request submitted to the registry.
#[derive(Debug, Clone)]
pub struct PendingPairingRequest {
    /// Controller device identifier.
    pub controller_device_id: String,
    /// Controller display name.
    pub controller_name: String,
    /// Controller pairing nonce.
    pub controller_nonce: [u8; 32],
    /// Agent pairing nonce.
    pub agent_nonce: [u8; 32],
    /// Precomputed short authentication string.
    pub short_auth_string: String,
}

/// On-disk shape of the registry.
#[derive(Debug, Default, Serialize, Deserialize)]
struct PendingFile {
    version: u16,
    requests: Vec<PendingPairing>,
}

/// Current unix time in milliseconds.
pub fn current_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock before unix epoch")
        .as_millis() as u64
}

fn now_ms() -> u64 {
    current_time_ms()
}

/// The pending-pairing registry, shared between the agent runtime and the
/// approval CLI through a JSON file.
pub struct PairingRegistry {
    path: PathBuf,
    config: PairingRegistryConfig,
    inner: Mutex<Vec<PendingPairing>>,
    /// Per-controller request timestamps for rate limiting.
    attempts: Mutex<VecDeque<(String, u64)>>,
}

impl PairingRegistry {
    /// Opens the registry inside `directory`, loading existing requests.
    ///
    /// # Errors
    ///
    /// Propagates IO and JSON errors from loading.
    pub fn open(directory: &Path, config: PairingRegistryConfig) -> Result<Self, PairingError> {
        let path = directory.join(PENDING_FILE_NAME);
        let requests = if path.exists() {
            let raw = fs::read_to_string(&path)?;
            let parsed: PendingFile = serde_json::from_str(&raw)?;
            parsed.requests
        } else {
            Vec::new()
        };
        Ok(Self {
            path,
            config,
            inner: Mutex::new(requests),
            attempts: Mutex::new(VecDeque::new()),
        })
    }

    /// Convenience: registry file path inside `directory`.
    #[must_use]
    pub fn path_in(directory: &Path) -> PathBuf {
        directory.join(PENDING_FILE_NAME)
    }

    /// Submits a new pairing request, enforcing expiry and rate limits.
    ///
    /// # Errors
    ///
    /// [`PairingError::RateLimited`] when the per-peer pending or hourly
    /// budget is exhausted; IO/JSON errors otherwise.
    pub fn submit(&self, request: PendingPairingRequest) -> Result<PendingPairing, PairingError> {
        let now = now_ms();
        // Never clobber out-of-band changes (CLI approvals) with a stale
        // in-memory snapshot.
        self.merge_from_disk()?;
        self.sweep_expired(now);

        {
            let inner = self.lock_inner();
            let pending_for_peer = inner
                .iter()
                .filter(|entry| entry.controller_device_id == request.controller_device_id)
                .count();
            if pending_for_peer >= self.config.max_pending_per_peer {
                return Err(PairingError::RateLimited);
            }
        }

        {
            let mut attempts = self.lock_attempts();
            let hour_ago = now.saturating_sub(3_600_000);
            attempts.retain(|(_, timestamp)| *timestamp >= hour_ago);
            let recent = attempts
                .iter()
                .filter(|(device, _)| *device == request.controller_device_id)
                .count();
            if recent >= self.config.max_requests_per_hour {
                return Err(PairingError::RateLimited);
            }
            attempts.push_back((request.controller_device_id.clone(), now));
        }

        let request_id = format!(
            "{}-{:x}",
            request
                .controller_device_id
                .chars()
                .take(8)
                .collect::<String>(),
            now
        );
        let pairing = PendingPairing {
            request_id,
            controller_device_id: request.controller_device_id,
            controller_name: request.controller_name,
            controller_nonce: request.controller_nonce,
            agent_nonce: request.agent_nonce,
            short_auth_string: request.short_auth_string,
            created_at_ms: now,
            expires_at_ms: now
                + self
                    .config
                    .code_ttl
                    .as_millis()
                    .try_into()
                    .unwrap_or(u64::MAX),
            status: PairingStatus::AwaitingApproval,
            controller_confirmed: false,
        };

        self.lock_inner().push(pairing.clone());
        self.persist()?;
        Ok(pairing)
    }

    /// Reloads the registry file and merges status changes made out of band
    /// (for example by `relay-agent pair approve`). Returns the requests
    /// whose status changed to [`PairingStatus::Approved`] or
    /// [`PairingStatus::Denied`] since the previous poll.
    ///
    /// # Errors
    ///
    /// Propagates IO and JSON errors.
    pub fn poll(&self) -> Result<Vec<PendingPairing>, PairingError> {
        self.merge_from_disk()
    }

    /// Re-reads the registry file and merges it into memory: out-of-band
    /// status changes are adopted, requests completed elsewhere are dropped.
    ///
    /// Every writer calls this before mutating so concurrent writers (the
    /// running agent and the approval CLI) never clobber each other's
    /// changes with stale snapshots.
    fn merge_from_disk(&self) -> Result<Vec<PendingPairing>, PairingError> {
        let path = &self.path;
        if !path.exists() {
            return Ok(Vec::new());
        }
        let raw = fs::read_to_string(path)?;
        let parsed: PendingFile = serde_json::from_str(&raw)?;
        if parsed.version != 1 {
            return Err(PairingError::InvalidState(format!(
                "unsupported registry version {}",
                parsed.version
            )));
        }
        let requests = parsed.requests;

        let mut inner = self.lock_inner();
        let mut changes = Vec::new();
        for remote in &requests {
            if let Some(local) = inner
                .iter_mut()
                .find(|entry| entry.request_id == remote.request_id)
            {
                if local.status != remote.status {
                    local.status = remote.status;
                    changes.push(local.clone());
                }
                if remote.controller_confirmed && !local.controller_confirmed {
                    local.controller_confirmed = true;
                }
            } else {
                // The CLI added a request out of band; adopt it.
                inner.push(remote.clone());
                changes.push(remote.clone());
            }
        }
        // Drop requests the file no longer contains (completed elsewhere).
        inner.retain(|entry| {
            requests
                .iter()
                .any(|remote| remote.request_id == entry.request_id)
        });
        Ok(changes)
    }

    /// Marks a request as confirmed by the controller.
    ///
    /// # Errors
    ///
    /// [`PairingError::Unknown`] when the request is not pending.
    pub fn mark_confirmed(&self, request_id: &str) -> Result<(), PairingError> {
        self.merge_from_disk()?;
        let now = now_ms();
        let mut inner = self.lock_inner();
        let entry = inner
            .iter_mut()
            .find(|entry| entry.request_id == request_id)
            .ok_or_else(|| PairingError::Unknown(request_id.to_owned()))?;
        if entry.expires_at_ms < now {
            entry.status = PairingStatus::Expired;
            return Err(PairingError::Expired);
        }
        entry.controller_confirmed = true;
        self.persist_locked(&inner)
    }

    /// Sets a request's lifecycle status out of band (the local approval CLI
    /// uses this to approve or deny a request while the agent runs).
    ///
    /// Only requests still [`PairingStatus::AwaitingApproval`] can be
    /// changed; expired codes are marked expired first.
    ///
    /// # Errors
    ///
    /// [`PairingError::Unknown`] when the request does not exist,
    /// [`PairingError::InvalidState`] when it is already decided, IO/JSON
    /// errors otherwise.
    pub fn set_status(&self, request_id: &str, status: PairingStatus) -> Result<(), PairingError> {
        self.merge_from_disk()?;
        let now = now_ms();
        let mut inner = self.lock_inner();
        let entry = inner
            .iter_mut()
            .find(|entry| entry.request_id == request_id)
            .ok_or_else(|| PairingError::Unknown(request_id.to_owned()))?;
        if entry.status != PairingStatus::AwaitingApproval {
            return Err(PairingError::InvalidState(format!(
                "request {:?} is already {:?}",
                request_id, entry.status
            )));
        }
        if entry.expires_at_ms < now {
            entry.status = PairingStatus::Expired;
            return Err(PairingError::Expired);
        }
        entry.status = status;
        self.persist_locked(&inner)
    }

    /// Whether a request is fully approved: agent-approved, controller-
    /// confirmed and not expired.
    #[must_use]
    pub fn is_complete(&self, pairing: &PendingPairing) -> bool {
        let now = now_ms();
        pairing.status == PairingStatus::Approved
            && pairing.controller_confirmed
            && pairing.expires_at_ms >= now
    }

    /// Removes a completed request from the registry and the file.
    ///
    /// # Errors
    ///
    /// IO/JSON errors from persisting.
    pub fn complete(&self, request_id: &str) -> Result<(), PairingError> {
        self.merge_from_disk()?;
        let mut inner = self.lock_inner();
        inner.retain(|entry| entry.request_id != request_id);
        self.persist_locked(&inner)
    }

    /// All pending requests currently held.
    #[must_use]
    pub fn list(&self) -> Vec<PendingPairing> {
        self.lock_inner().clone()
    }

    /// Finds one pending request.
    #[must_use]
    pub fn get(&self, request_id: &str) -> Option<PendingPairing> {
        self.lock_inner()
            .iter()
            .find(|entry| entry.request_id == request_id)
            .cloned()
    }

    /// Removes expired requests from memory and file.
    pub fn sweep_expired(&self, now: u64) {
        let mut inner = self.lock_inner();
        let before = inner.len();
        inner.retain_mut(|entry| {
            if entry.expires_at_ms < now {
                if entry.status == PairingStatus::AwaitingApproval {
                    entry.status = PairingStatus::Expired;
                }
                false
            } else {
                true
            }
        });
        if inner.len() != before {
            let _ = self.persist_locked(&inner);
        }
    }

    fn lock_inner(&self) -> std::sync::MutexGuard<'_, Vec<PendingPairing>> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn lock_attempts(&self) -> std::sync::MutexGuard<'_, VecDeque<(String, u64)>> {
        self.attempts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn persist(&self) -> Result<(), PairingError> {
        let inner = self.lock_inner();
        self.persist_locked(&inner)
    }

    fn persist_locked(&self, requests: &[PendingPairing]) -> Result<(), PairingError> {
        let file = PendingFile {
            version: 1,
            requests: requests.to_vec(),
        };
        let json = serde_json::to_string_pretty(&file)?;
        let temp = {
            let mut name = self.path.as_os_str().to_os_string();
            name.push(".tmp");
            PathBuf::from(name)
        };
        fs::write(&temp, json)?;
        fs::rename(&temp, &self.path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(ttl_secs: u64) -> PairingRegistryConfig {
        PairingRegistryConfig {
            code_ttl: std::time::Duration::from_secs(ttl_secs),
            max_pending_per_peer: 2,
            max_requests_per_hour: 4,
        }
    }

    fn request(nonce: u8) -> PendingPairingRequest {
        PendingPairingRequest {
            controller_device_id: "controller-device".to_owned(),
            controller_name: "controller".to_owned(),
            controller_nonce: [nonce; 32],
            agent_nonce: [nonce.wrapping_add(1); 32],
            short_auth_string: "123456".to_owned(),
        }
    }

    fn temp_directory(tag: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "relay-pairing-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        fs::create_dir_all(&directory).expect("mkdir");
        directory
    }

    #[test]
    fn submit_and_list() {
        let directory = temp_directory("submit");
        let registry = PairingRegistry::open(&directory, config(120)).expect("open");

        let pairing = registry.submit(request(1)).expect("submit");
        assert_eq!(pairing.status, PairingStatus::AwaitingApproval);
        assert_eq!(registry.list().len(), 1);
        assert!(registry.get(&pairing.request_id).is_some());

        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn per_peer_pending_limit_is_enforced() {
        let directory = temp_directory("limit");
        let registry = PairingRegistry::open(&directory, config(120)).expect("open");

        registry.submit(request(1)).expect("first");
        registry.submit(request(2)).expect("second");
        assert!(matches!(
            registry.submit(request(3)),
            Err(PairingError::RateLimited)
        ));

        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn hourly_rate_limit_is_enforced() {
        let directory = temp_directory("hourly");
        let registry = PairingRegistry::open(&directory, config(120)).expect("open");

        for nonce in 1..=4u8 {
            registry.submit(request(nonce)).expect("within budget");
            // Complete each request so the pending cap does not trigger first.
            let list = registry.list();
            if let Some(entry) = list.last() {
                registry.complete(&entry.request_id).expect("complete");
            }
        }
        assert!(matches!(
            registry.submit(request(5)),
            Err(PairingError::RateLimited)
        ));

        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn codes_expire() {
        let directory = temp_directory("expire");
        let registry = PairingRegistry::open(&directory, config(0)).expect("open");

        let pairing = registry.submit(request(1)).expect("submit");
        // TTL of zero seconds: the code is already expired.
        registry.sweep_expired(now_ms());
        assert!(registry.get(&pairing.request_id).is_none());
        assert!(matches!(
            registry.mark_confirmed(&pairing.request_id),
            Err(PairingError::Unknown(_))
        ));

        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn completion_requires_agent_approval_and_controller_confirmation() {
        let directory = temp_directory("complete");
        let registry = PairingRegistry::open(&directory, config(120)).expect("open");

        let pairing = registry.submit(request(1)).expect("submit");

        // Neither side has acted yet.
        assert!(!registry.is_complete(&pairing));

        // Controller confirms only: still incomplete.
        registry
            .mark_confirmed(&pairing.request_id)
            .expect("confirm");
        let confirmed = registry.get(&pairing.request_id).expect("get");
        assert!(confirmed.controller_confirmed);
        assert!(!registry.is_complete(&confirmed));

        // Simulate the CLI approving out of band by editing the file.
        let raw = fs::read_to_string(PairingRegistry::path_in(&directory)).expect("read file");
        let mut parsed: PendingFile = serde_json::from_str(&raw).expect("parse");
        parsed.requests[0].status = PairingStatus::Approved;
        fs::write(
            PairingRegistry::path_in(&directory),
            serde_json::to_string(&parsed).expect("serialize"),
        )
        .expect("write file");

        let changes = registry.poll().expect("poll");
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].status, PairingStatus::Approved);

        let approved = registry.get(&pairing.request_id).expect("get");
        assert!(registry.is_complete(&approved));

        registry.complete(&pairing.request_id).expect("complete");
        assert!(registry.get(&pairing.request_id).is_none());

        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn set_status_approves_and_denies_pending_requests() {
        let directory = temp_directory("set-status");
        let registry = PairingRegistry::open(&directory, config(120)).expect("open");

        let first = registry.submit(request(1)).expect("submit");
        registry
            .set_status(&first.request_id, PairingStatus::Approved)
            .expect("approve");
        assert_eq!(
            registry.get(&first.request_id).expect("get").status,
            PairingStatus::Approved
        );

        let second = registry.submit(request(2)).expect("submit");
        registry
            .set_status(&second.request_id, PairingStatus::Denied)
            .expect("deny");
        assert_eq!(
            registry.get(&second.request_id).expect("get").status,
            PairingStatus::Denied
        );

        // Decided requests cannot be changed again.
        assert!(matches!(
            registry.set_status(&first.request_id, PairingStatus::Denied),
            Err(PairingError::InvalidState(_))
        ));
        // Unknown requests are rejected.
        assert!(matches!(
            registry.set_status("nope", PairingStatus::Approved),
            Err(PairingError::Unknown(_))
        ));

        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn confirmation_of_expired_code_is_rejected() {
        let directory = temp_directory("expired-confirm");
        let registry = PairingRegistry::open(&directory, config(0)).expect("open");

        let pairing = registry.submit(request(1)).expect("submit");
        // Expire it without sweeping so the entry stays visible.
        let raw = fs::read_to_string(PairingRegistry::path_in(&directory)).expect("read");
        let mut parsed: PendingFile = serde_json::from_str(&raw).expect("parse");
        parsed.requests[0].expires_at_ms = 1;
        fs::write(
            PairingRegistry::path_in(&directory),
            serde_json::to_string(&parsed).expect("serialize"),
        )
        .expect("write");
        registry.poll().expect("poll");

        assert!(matches!(
            registry.mark_confirmed(&pairing.request_id),
            Err(PairingError::Expired)
        ));

        let _ = fs::remove_dir_all(&directory);
    }
}
