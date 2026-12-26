//! The persisted trust store of trusted device identities.
//!
//! Non-secret metadata only: device identifiers, names, pinned TLS
//! certificate material and pairing timestamps. Private key material lives
//! in the identity documents managed by `relay-identity`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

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
    /// Pairing time, unix milliseconds.
    pub paired_at_ms: u64,
    /// Protocol version agreed at pairing time.
    pub protocol_version: u16,
}

/// On-disk shape of the trust store.
#[derive(Debug, Default, Serialize, Deserialize)]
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
        let file = if path.exists() {
            let raw = fs::read_to_string(&path)?;
            let parsed: TrustStoreFile = serde_json::from_str(&raw)?;
            if parsed.version != 1 {
                return Err(TrustStoreError::UnsupportedVersion(parsed.version));
            }
            parsed
        } else {
            TrustStoreFile {
                version: 1,
                devices: Vec::new(),
            }
        };
        Ok(Self {
            path,
            inner: Mutex::new(file),
        })
    }

    /// Convenience constructor: trust store inside `directory`.
    #[must_use]
    pub fn in_directory(directory: &Path) -> PathBuf {
        directory.join(TRUST_STORE_FILE_NAME)
    }

    /// Returns a clone of every trusted device.
    #[must_use]
    pub fn list(&self) -> Vec<TrustedDevice> {
        self.lock().devices.clone()
    }

    /// Looks up a trusted device by identifier.
    #[must_use]
    pub fn get(&self, device_id: &str) -> Option<TrustedDevice> {
        self.lock()
            .devices
            .iter()
            .find(|device| device.device_id == device_id)
            .cloned()
    }

    /// Whether the device identifier is trusted.
    #[must_use]
    pub fn contains(&self, device_id: &str) -> bool {
        self.lock()
            .devices
            .iter()
            .any(|device| device.device_id == device_id)
    }

    /// Every trusted device identifier, for transport-layer pinning.
    #[must_use]
    pub fn fingerprints(&self) -> Vec<String> {
        self.lock()
            .devices
            .iter()
            .map(|device| device.device_id.clone())
            .collect()
    }

    /// Adds or replaces a trusted device and persists the change.
    ///
    /// # Errors
    ///
    /// Propagates IO and JSON errors from persisting.
    pub fn add(&self, device: TrustedDevice) -> Result<(), TrustStoreError> {
        let mut file = self.lock();
        file.devices
            .retain(|existing| existing.device_id != device.device_id);
        file.devices.push(device);
        self.persist(&file)
    }

    /// Revokes trust for a device. Returns whether it was trusted.
    ///
    /// # Errors
    ///
    /// Propagates IO and JSON errors from persisting.
    pub fn remove(&self, device_id: &str) -> Result<bool, TrustStoreError> {
        let mut file = self.lock();
        let before = file.devices.len();
        file.devices.retain(|device| device.device_id != device_id);
        let removed = file.devices.len() != before;
        if removed {
            self.persist(&file)?;
        }
        Ok(removed)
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
            paired_at_ms: 1_700_000_000_000,
            protocol_version: 1,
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
}
