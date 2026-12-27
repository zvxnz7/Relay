//! One-use, host-issued pairing invitations. Only a token hash is stored on disk.
//! Invitations must be shared over a trusted channel and kept private.

use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use rand::Rng as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::current_time_ms;

const PREFIX: &str = "relay-invite1";
const LIFETIME: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_FILE_BYTES: u64 = 4096;

/// An invitation contains the expected host identity and a one-use secret.
/// Deliberately does not implement Debug to avoid accidental disclosure.
pub struct Invitation {
    host_id: String,
    token: [u8; 32],
}

impl Invitation {
    /// Parse an invitation without including its contents in errors.
    pub fn parse(value: &str) -> Result<Self, std::io::Error> {
        let invalid = || std::io::Error::other("Invalid Relay pairing invitation");
        let mut parts = value.trim().split('.');
        if parts.next() != Some(PREFIX) {
            return Err(invalid());
        }
        let host_id = parts.next().ok_or_else(invalid)?;
        let token = parts.next().ok_or_else(invalid)?;
        if parts.next().is_some()
            || !valid_id(host_id)
            || token.len() != 64
            || !token.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(invalid());
        }
        let mut bytes = [0; 32];
        for (index, byte) in bytes.iter_mut().enumerate() {
            *byte =
                u8::from_str_radix(&token[index * 2..index * 2 + 2], 16).map_err(|_| invalid())?;
        }
        Ok(Self {
            host_id: host_id.to_ascii_lowercase(),
            token: bytes,
        })
    }

    /// Expected TLS public-key fingerprint of the issuing host.
    #[must_use]
    pub fn host_id(&self) -> &str {
        &self.host_id
    }

    /// Secret sent only after verifying the host's TLS identity.
    #[must_use]
    pub fn token(&self) -> [u8; 32] {
        self.token
    }

    fn encode(&self) -> String {
        use std::fmt::Write as _;
        let mut result = format!("{PREFIX}.{}.", self.host_id);
        for byte in self.token {
            write!(&mut result, "{byte:02x}").expect("writing to a string");
        }
        result
    }
}

fn valid_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[derive(Serialize, Deserialize)]
struct Record {
    hash: [u8; 32],
    expires_at_ms: u64,
}

/// A single active invitation, shared by the host UI and agent process.
pub struct InvitationStore(PathBuf);

impl InvitationStore {
    #[must_use]
    pub fn new(directory: &Path) -> Self {
        Self(directory.to_owned())
    }

    fn lock(&self) -> Result<std::fs::File, std::io::Error> {
        fs::create_dir_all(&self.0)?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.0.join(".invitation.lock"))?;
        fs2::FileExt::lock_exclusive(&file)?;
        Ok(file)
    }

    fn write(&self, record: Option<&Record>) -> Result<(), std::io::Error> {
        let mut file = tempfile::NamedTempFile::new_in(&self.0)?;
        serde_json::to_writer(&mut file, &record).map_err(std::io::Error::other)?;
        file.flush()?;
        file.as_file().sync_all()?;
        file.persist(self.0.join("pairing-invitation.json"))
            .map_err(|error| error.error)?;
        Ok(())
    }

    /// Replace the previous invitation and return the secret and its expiry.
    pub fn issue(&self, host_id: &str) -> Result<(String, u64), std::io::Error> {
        if !valid_id(host_id) {
            return Err(std::io::Error::other("Invalid host fingerprint"));
        }
        let mut token = [0; 32];
        rand::rng().fill_bytes(&mut token);
        let expires_at_ms = current_time_ms().saturating_add(LIFETIME.as_millis() as u64);
        let _lock = self.lock()?;
        self.write(Some(&Record {
            hash: Sha256::digest(token).into(),
            expires_at_ms,
        }))?;
        let invitation = Invitation {
            host_id: host_id.to_ascii_lowercase(),
            token,
        };
        Ok((invitation.encode(), expires_at_ms))
    }

    /// Consume a matching, unexpired token exactly once, including across processes.
    pub fn consume(&self, token: &[u8; 32]) -> Result<bool, std::io::Error> {
        let _lock = self.lock()?;
        let file = match fs::File::open(self.0.join("pairing-invitation.json")) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error),
        };
        let mut bytes = Vec::new();
        file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_FILE_BYTES {
            return Err(std::io::Error::other("Invitation record is too large"));
        }
        let Some(record): Option<Record> =
            serde_json::from_slice(&bytes).map_err(std::io::Error::other)?
        else {
            return Ok(false);
        };
        let hash: [u8; 32] = Sha256::digest(token).into();
        if record.expires_at_ms <= current_time_ms() || !bool::from(record.hash.ct_eq(&hash)) {
            return Ok(false);
        }
        self.write(None)?;
        Ok(true)
    }

    /// Invalidate the current invitation.
    pub fn revoke(&self) -> Result<(), std::io::Error> {
        let _lock = self.lock()?;
        self.write(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invitation_is_one_use_and_replacement_revokes_previous() {
        let directory = tempfile::tempdir().unwrap();
        let store = InvitationStore::new(directory.path());
        let (first, _) = store.issue(&"a".repeat(64)).unwrap();
        let first = Invitation::parse(&first).unwrap();
        let (second, _) = store.issue(&"a".repeat(64)).unwrap();
        let second = Invitation::parse(&second).unwrap();
        assert_eq!(second.host_id(), "a".repeat(64));
        assert!(!store.consume(&first.token()).unwrap());
        assert!(store.consume(&second.token()).unwrap());
        assert!(!store.consume(&second.token()).unwrap());
    }

    #[test]
    fn invalid_and_revoked_invitations_are_rejected() {
        for value in ["", "relay-invite1.a.b", "relay-invite1.🦀.0"] {
            assert!(Invitation::parse(value).is_err());
        }
        let directory = tempfile::tempdir().unwrap();
        let store = InvitationStore::new(directory.path());
        let (value, _) = store.issue(&"b".repeat(64)).unwrap();
        let invitation = Invitation::parse(&value).unwrap();
        store.revoke().unwrap();
        assert!(!store.consume(&invitation.token()).unwrap());
    }
}
