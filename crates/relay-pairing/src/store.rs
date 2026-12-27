//! The persisted trust store of trusted device identities.
//!
//! Non-secret metadata only: device identifiers, names, pinned TLS
//! certificate material and pairing timestamps. Private key material lives
//! in the identity documents managed by `relay-identity`.

use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use fs2::FileExt;
use serde::{Deserialize, Serialize};

use crate::TRUST_STORE_FILE_NAME;

/// Errors that can occur while using the trust store.
#[derive(Debug, thiserror::Error)]
pub enum TrustStoreError {
    /// Filesystem or IO failure.
    #[error("trust store IO error: {0}")]
    Io(#[from] std::io::Error),
    /// JSON (de)serialisation failure.
    #[error("trust store JSON error: {0}")]
    Json(#[from] serde_json::Error),
    /// The document has an unsupported version.
    #[error("unsupported trust store version {0}")]
    UnsupportedVersion(u16),
}

/// A device the local side explicitly trusts after pairing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustedDevice {
    /// Stable device identifier (hex SHA-256 of the SPKI DER).
    pub device_id: String,
    /// Human-readable device name at pairing time.
    pub name: String,
    /// Operating system family at pairing time.
    pub os: String,
    /// PEM of the peer's pinned self-signed certificate.
    pub tls_cert_pem: String,
    /// Last known endpoint (`host:port`), informational only.
    pub endpoint_hint: Option<String>,
    /// The user explicitly supplied this address, so discovery must not replace it.
    #[serde(default)]
    pub manual_endpoint: bool,
    /// Pairing time, unix milliseconds.
    pub paired_at_ms: u64,
    /// Protocol version agreed at pairing time.
    pub protocol_version: u16,
}

impl TrustedDevice {
    // Older pairings did not bind the comparison code to the TLS session.
    fn is_current(&self) -> bool {
        (2..=relay_protocol::PROTOCOL_VERSION).contains(&self.protocol_version)
    }
}

/// On-disk shape of the trust store.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct TrustStoreFile {
    version: u16,
    devices: Vec<TrustedDevice>,
}

/// A thread-safe, persisted collection of trusted devices.
pub struct TrustStore {
    path: PathBuf,
    inner: Mutex<TrustStoreFile>,
}

impl TrustStore {
    /// Opens (or initialises) the trust store at `path`.
    ///
    /// # Errors
    ///
    /// Propagates IO and JSON errors from loading an existing document.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, TrustStoreError> {
        let path = path.into();
        let file = Self::read(&path)?;
        Ok(Self {
            path,
            inner: Mutex::new(file),
        })
    }

    fn read(path: &Path) -> Result<TrustStoreFile, TrustStoreError> {
        let raw = match fs::read_to_string(path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(TrustStoreFile {
                    version: 1,
                    devices: Vec::new(),
                });
            }
            Err(error) => return Err(error.into()),
        };
        let parsed: TrustStoreFile = serde_json::from_str(&raw)?;
        if parsed.version != 1 {
            return Err(TrustStoreError::UnsupportedVersion(parsed.version));
        }
        Ok(parsed)
    }

    /// Reload changes made by another Relay process before an authorization check.
    pub fn refresh(&self) -> Result<(), TrustStoreError> {
        let mut inner = self.lock();
        match Self::read(&self.path) {
            Ok(file) => {
                *inner = file;
                Ok(())
            }
            Err(error) => {
                // A failed reload must not leave stale authorizations active.
                inner.devices.clear();
                Err(error)
            }
        }
    }

    // Serialize read-modify-write transactions across both processes and threads.
    fn change<T>(
        &self,
        update: impl FnOnce(&mut TrustStoreFile) -> (T, bool),
    ) -> Result<T, TrustStoreError> {
        let mut inner = self.lock();
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut lock_path = self.path.as_os_str().to_os_string();
        lock_path.push(".lock");
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(PathBuf::from(lock_path))?;
        file.lock_exclusive()?;
        let mut current = Self::read(&self.path)?;
        let (result, changed) = update(&mut current);
        if changed {
            self.persist(&current)?;
        }
        *inner = current;
        Ok(result)
    }

    /// Convenience constructor: trust store inside `directory`.
    #[must_use]
    pub fn in_directory(directory: &Path) -> PathBuf {
        directory.join(TRUST_STORE_FILE_NAME)
    }

    /// Returns a clone of every trusted device.
    #[must_use]
    pub fn list(&self) -> Vec<TrustedDevice> {
        self.lock()
            .devices
            .iter()
            .filter(|device| device.is_current())
            .cloned()
            .collect()
    }

    /// Looks up a trusted device by identifier.
    #[must_use]
    pub fn get(&self, device_id: &str) -> Option<TrustedDevice> {
        self.lock()
            .devices
            .iter()
            .find(|device| device.device_id == device_id && device.is_current())
            .cloned()
    }

    /// Whether the device identifier is trusted.
    #[must_use]
    pub fn contains(&self, device_id: &str) -> bool {
        self.lock()
            .devices
            .iter()
            .any(|device| device.device_id == device_id && device.is_current())
    }

    /// Every trusted device identifier, for transport-layer pinning.
    #[must_use]
    pub fn fingerprints(&self) -> Vec<String> {
        self.lock()
            .devices
            .iter()
            .filter(|device| device.is_current())
            .map(|device| device.device_id.clone())
            .collect()
    }

    /// Adds or replaces a trusted device and persists the change.
    ///
    /// # Errors
    ///
    /// Propagates IO and JSON errors from persisting.
    pub fn add(&self, device: TrustedDevice) -> Result<(), TrustStoreError> {
        self.change(|file| {
            file.devices
                .retain(|existing| existing.device_id != device.device_id);
            file.devices.push(device);
            ((), true)
        })
    }

    /// Update an existing peer's manually selected address without granting trust.
    pub fn set_manual_endpoint(
        &self,
        device_id: &str,
        endpoint: String,
    ) -> Result<bool, TrustStoreError> {
        self.change(|file| {
            if let Some(device) = file
                .devices
                .iter_mut()
                .find(|device| device.device_id == device_id)
            {
                device.endpoint_hint = Some(endpoint);
                device.manual_endpoint = true;
                (true, true)
            } else {
                (false, false)
            }
        })
    }

    /// Revokes trust for a device. Returns whether it was trusted.
    ///
    /// # Errors
    ///
    /// Propagates IO and JSON errors from persisting.
    pub fn remove(&self, device_id: &str) -> Result<bool, TrustStoreError> {
        self.change(|file| {
            let before = file.devices.len();
            file.devices.retain(|device| device.device_id != device_id);
            let removed = file.devices.len() != before;
            (removed, removed)
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, TrustStoreFile> {
        // The mutex is only ever poisoned by a panic while holding it; the
        // data structure itself is plain JSON, so recovery is safe.
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn persist(&self, file: &TrustStoreFile) -> Result<(), TrustStoreError> {
        let json = serde_json::to_string_pretty(file)?;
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

    fn device(id: &str) -> TrustedDevice {
        TrustedDevice {
            device_id: id.to_owned(),
            name: format!("device-{id}"),
            os: "linux".to_owned(),
            tls_cert_pem: "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----\n"
                .to_owned(),
            endpoint_hint: Some("127.0.0.1:4242".to_owned()),
            manual_endpoint: false,
            paired_at_ms: 1_700_000_000_000,
            protocol_version: relay_protocol::PROTOCOL_VERSION,
        }
    }

    fn temp_path(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "relay-trust-{tag}-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ))
    }

    #[test]
    fn add_list_and_contains() {
        let path = temp_path("basic");
        let store = TrustStore::open(&path).expect("open");

        assert!(store.list().is_empty());
        store.add(device("aaa")).expect("add");
        assert!(store.contains("aaa"));
        assert_eq!(store.list().len(), 1);
        assert_eq!(store.fingerprints(), vec!["aaa".to_owned()]);

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn trust_persists_across_reopen() {
        let path = temp_path("persist");
        {
            let store = TrustStore::open(&path).expect("open");
            store.add(device("bbb")).expect("add");
        }
        let reopened = TrustStore::open(&path).expect("reopen");
        assert!(reopened.contains("bbb"));
        assert_eq!(reopened.get("bbb").expect("get").name, "device-bbb");

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn legacy_pairings_require_a_new_confirmation() {
        let path = temp_path("legacy");
        let store = TrustStore::open(&path).expect("open");
        let mut legacy = device("aaa");
        legacy.protocol_version = 1;
        store.add(legacy).expect("write legacy record");
        let reopened = TrustStore::open(&path).expect("reopen");
        assert!(!reopened.contains("aaa"));
        assert!(reopened.get("aaa").is_none());
        assert!(reopened.list().is_empty());
        assert!(reopened.fingerprints().is_empty());
        reopened.add(device("aaa")).expect("replace after pairing");
        assert!(reopened.contains("aaa"));
        let _ = fs::remove_file(&path);
        let mut lock = path.as_os_str().to_os_string();
        lock.push(".lock");
        let _ = fs::remove_file(PathBuf::from(lock));
    }

    #[test]
    fn tls_bound_v2_pairings_survive_protocol_upgrades() {
        let path = temp_path("upgrade");
        let store = TrustStore::open(&path).unwrap();
        let mut previous = device("previous");
        previous.protocol_version = 2;
        store.add(previous).unwrap();
        let reopened = TrustStore::open(&path).unwrap();
        assert!(reopened.contains("previous"));
        let mut future = device("future");
        future.protocol_version = relay_protocol::PROTOCOL_VERSION + 1;
        reopened.add(future).unwrap();
        assert!(!reopened.contains("future"));
        let _ = fs::remove_file(&path);
        let mut lock = path.as_os_str().to_os_string();
        lock.push(".lock");
        let _ = fs::remove_file(PathBuf::from(lock));
    }

    #[test]
    fn revocation_removes_trust_and_persists() {
        let path = temp_path("revoke");
        {
            let store = TrustStore::open(&path).expect("open");
            store.add(device("ccc")).expect("add");
            assert!(store.remove("ccc").expect("remove"));
            assert!(!store.contains("ccc"));
            // Removing an unknown device is a no-op, not an error.
            assert!(!store.remove("ccc").expect("remove missing"));
        }
        let reopened = TrustStore::open(&path).expect("reopen");
        assert!(!reopened.contains("ccc"));

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn re_adding_replaces_the_previous_record() {
        let path = temp_path("replace");
        let store = TrustStore::open(&path).expect("open");
        store.add(device("ddd")).expect("add");
        let mut updated = device("ddd");
        updated.name = "renamed".to_owned();
        store.add(updated).expect("replace");
        assert_eq!(store.list().len(), 1);
        assert_eq!(store.get("ddd").expect("get").name, "renamed");

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn corrupted_store_is_rejected() {
        let path = temp_path("corrupt");
        fs::write(&path, "{ broken").expect("write");
        assert!(TrustStore::open(&path).is_err());
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn independent_handles_preserve_updates_and_revocations() {
        let path = temp_path("shared");
        let first = TrustStore::open(&path).unwrap();
        let second = TrustStore::open(&path).unwrap();
        first.add(device("aaa")).unwrap();
        second.add(device("bbb")).unwrap();
        first.refresh().unwrap();
        assert!(first.contains("aaa") && first.contains("bbb"));
        assert!(second.remove("aaa").unwrap());
        first.refresh().unwrap();
        assert!(!first.contains("aaa") && first.contains("bbb"));
        let _ = fs::remove_file(&path);
        let mut lock = path.as_os_str().to_os_string();
        lock.push(".lock");
        let _ = fs::remove_file(PathBuf::from(lock));
    }

    #[test]
    fn failed_write_never_grants_in_memory_trust() {
        let path = temp_path("failed");
        let store = TrustStore::open(&path).unwrap();
        fs::write(&path, "invalid JSON").unwrap();
        assert!(store.add(device("aaa")).is_err());
        assert!(!store.contains("aaa"));
        let _ = fs::remove_file(&path);
        let mut lock = path.as_os_str().to_os_string();
        lock.push(".lock");
        let _ = fs::remove_file(PathBuf::from(lock));
    }

    #[test]
    fn failed_refresh_clears_cached_authorizations() {
        let path = temp_path("refresh-failed");
        let store = TrustStore::open(&path).expect("open");
        store.add(device("aaa")).expect("add");
        fs::write(&path, "invalid JSON").expect("corrupt store");
        assert!(store.refresh().is_err());
        assert!(!store.contains("aaa"));
        let _ = fs::remove_file(&path);
        let mut lock = path.as_os_str().to_os_string();
        lock.push(".lock");
        let _ = fs::remove_file(PathBuf::from(lock));
    }
}
