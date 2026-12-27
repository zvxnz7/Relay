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
    /// Opens the registry inside the supplied directory.
    pub fn open(directory: &Path, config: PairingRegistryConfig) -> Result<Self, PairingError> {
        let path = directory.join(PENDING_FILE_NAME);
        let requests = Self::read(&path)?;
        Ok(Self {
            path,
            config,
            inner: Mutex::new(requests),
            attempts: Mutex::new(VecDeque::new()),
        })
    }

    /// The registry file path inside a directory.
    #[must_use]
    pub fn path_in(directory: &Path) -> PathBuf {
        directory.join(PENDING_FILE_NAME)
    }

    fn read(path: &Path) -> Result<Vec<PendingPairing>, PairingError> {
        let raw = match fs::read_to_string(path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let file: PendingFile = serde_json::from_str(&raw)?;
        if file.version != 1 {
            return Err(PairingError::InvalidState(format!(
                "unsupported registry version {}",
                file.version
            )));
        }
        Ok(file.requests)
    }

    // All writers hold the same file lock from read through atomic replacement.
    fn file_lock(&self) -> Result<fs::File, PairingError> {
        use fs2::FileExt;
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut path = self.path.as_os_str().to_os_string();
        path.push(".lock");
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(PathBuf::from(path))?;
        file.lock_exclusive()?;
        Ok(file)
    }

    fn change<T>(
        &self,
        action: impl FnOnce(&mut Vec<PendingPairing>) -> Result<(T, bool), PairingError>,
    ) -> Result<T, PairingError> {
        let mut cached = self.lock_inner();
        let _lock = self.file_lock()?;
        let mut requests = Self::read(&self.path)?;
        let (result, changed) = action(&mut requests)?;
        if changed {
            self.persist(&requests)?;
        }
        *cached = requests;
        Ok(result)
    }

    /// Submits a request, enforcing per-peer and global limits.
    pub fn submit(&self, request: PendingPairingRequest) -> Result<PendingPairing, PairingError> {
        let now = now_ms();
        self.change(|requests| {
            requests.retain(|entry| entry.expires_at_ms >= now);
            let per_peer = requests
                .iter()
                .filter(|entry| entry.controller_device_id == request.controller_device_id)
                .count();
            if per_peer >= self.config.max_pending_per_peer || requests.len() >= 64 {
                return Err(PairingError::RateLimited);
            }
            {
                let mut attempts = self.lock_attempts();
                let hour_ago = now.saturating_sub(3_600_000);
                attempts.retain(|(_, timestamp)| *timestamp >= hour_ago);
                let recent = attempts
                    .iter()
                    .filter(|(device, _)| *device == request.controller_device_id)
                    .count();
                if recent >= self.config.max_requests_per_hour || attempts.len() >= 200 {
                    return Err(PairingError::RateLimited);
                }
                attempts.push_back((request.controller_device_id.clone(), now));
            }
            // The agent nonce is freshly generated for each attempt.
            let nonce_id: String = request.agent_nonce[..16]
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            let request_id = format!(
                "{}-{nonce_id}",
                request
                    .controller_device_id
                    .chars()
                    .take(8)
                    .collect::<String>()
            );
            if requests.iter().any(|entry| entry.request_id == request_id) {
                return Err(PairingError::InvalidState(
                    "duplicate request identifier".into(),
                ));
            }
            let pairing = PendingPairing {
                request_id,
                controller_device_id: request.controller_device_id,
                controller_name: request.controller_name,
                controller_nonce: request.controller_nonce,
                agent_nonce: request.agent_nonce,
                short_auth_string: request.short_auth_string,
                created_at_ms: now,
                expires_at_ms: now.saturating_add(
                    self.config
                        .code_ttl
                        .as_millis()
                        .try_into()
                        .unwrap_or(u64::MAX),
                ),
                status: PairingStatus::AwaitingApproval,
                controller_confirmed: false,
            };
            requests.push(pairing.clone());
            Ok((pairing, true))
        })
    }

    /// Refresh the cached requests and report newly observed or changed entries.
    pub fn poll(&self) -> Result<Vec<PendingPairing>, PairingError> {
        let mut cached = self.lock_inner();
        let _lock = self.file_lock()?;
        let requests = Self::read(&self.path)?;
        let changes = requests
            .iter()
            .filter(|remote| !cached.iter().any(|local| local == *remote))
            .cloned()
            .collect();
        *cached = requests;
        Ok(changes)
    }

    /// Record the controller's confirmation of the displayed code.
    pub fn mark_confirmed(&self, request_id: &str) -> Result<(), PairingError> {
        self.change(|requests| {
            let entry = requests
                .iter_mut()
                .find(|entry| entry.request_id == request_id)
                .ok_or_else(|| PairingError::Unknown(request_id.into()))?;
            if entry.expires_at_ms < now_ms() {
                return Err(PairingError::Expired);
            }
            if !matches!(
                entry.status,
                PairingStatus::AwaitingApproval | PairingStatus::Approved
            ) {
                return Err(PairingError::InvalidState(
                    "request already denied or expired".into(),
                ));
            }
            entry.controller_confirmed = true;
            Ok(((), true))
        })
    }

    /// Approve or deny an unexpired request on the agent.
    pub fn set_status(&self, request_id: &str, status: PairingStatus) -> Result<(), PairingError> {
        if !matches!(status, PairingStatus::Approved | PairingStatus::Denied) {
            return Err(PairingError::InvalidState(
                "expected approval or denial".into(),
            ));
        }
        self.change(|requests| {
            let entry = requests
                .iter_mut()
                .find(|entry| entry.request_id == request_id)
                .ok_or_else(|| PairingError::Unknown(request_id.into()))?;
            if entry.status != PairingStatus::AwaitingApproval {
                return Err(PairingError::InvalidState(format!(
                    "request is already {:?}",
                    entry.status
                )));
            }
            if entry.expires_at_ms < now_ms() {
                return Err(PairingError::Expired);
            }
            entry.status = status;
            Ok(((), true))
        })
    }

    /// Whether both sides approved before the code expired.
    #[must_use]
    pub fn is_complete(&self, pairing: &PendingPairing) -> bool {
        pairing.status == PairingStatus::Approved
            && pairing.controller_confirmed
            && pairing.expires_at_ms >= now_ms()
    }

    /// Remove a completed request.
    pub fn complete(&self, request_id: &str) -> Result<(), PairingError> {
        self.change(|requests| {
            let before = requests.len();
            requests.retain(|entry| entry.request_id != request_id);
            Ok(((), before != requests.len()))
        })
    }

    /// Return the cached requests. Call poll first when other processes may have changed them.
    #[must_use]
    pub fn list(&self) -> Vec<PendingPairing> {
        self.lock_inner().clone()
    }

    /// Find a cached request.
    #[must_use]
    pub fn get(&self, request_id: &str) -> Option<PendingPairing> {
        self.lock_inner()
            .iter()
            .find(|entry| entry.request_id == request_id)
            .cloned()
    }

    /// Remove expired requests from the registry.
    pub fn sweep_expired(&self, now: u64) -> Result<(), PairingError> {
        self.change(|requests| {
            let before = requests.len();
            requests.retain(|entry| entry.expires_at_ms > now);
            Ok(((), before != requests.len()))
        })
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

    fn persist(&self, requests: &[PendingPairing]) -> Result<(), PairingError> {
        let file = PendingFile {
            version: 1,
            requests: requests.to_vec(),
        };
        let json = serde_json::to_string_pretty(&file)?;
        let mut temp = self.path.as_os_str().to_os_string();
        temp.push(".tmp");
        let temp = PathBuf::from(temp);
        fs::write(&temp, json)?;
        fs::rename(&temp, &self.path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_approval_and_confirmation_are_preserved() {
        let directory = temp_directory("concurrent");
        let agent = PairingRegistry::open(&directory, config(120)).unwrap();
        let cli = PairingRegistry::open(&directory, config(120)).unwrap();
        let pairing = agent.submit(request(1)).unwrap();
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                barrier.wait();
                agent.mark_confirmed(&pairing.request_id).unwrap();
            });
            scope.spawn(|| {
                barrier.wait();
                cli.set_status(&pairing.request_id, PairingStatus::Approved)
                    .unwrap();
            });
        });
        agent.poll().unwrap();
        assert!(agent.is_complete(&agent.get(&pairing.request_id).unwrap()));
        let _ = fs::remove_dir_all(directory);
    }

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
        registry.sweep_expired(now_ms()).expect("sweep");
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
