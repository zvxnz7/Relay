//! Capability-scoped filesystem operations and bounded, transport-independent transfers.
pub mod drops;
pub mod libraries;
pub mod manager;
pub mod scope;
pub mod transfer;
pub mod transport;

use serde::{Deserialize, Serialize};
use std::{io, path::PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid path or metadata: {0}")]
    Invalid(String),
    #[error("access denied")]
    Denied,
    #[error("destination already exists")]
    Collision,
    #[error("transfer cancelled")]
    Cancelled,
    #[error("integrity verification failed")]
    Integrity,
    #[error("insufficient disk space")]
    DiskFull,
    #[error("resource limit exceeded: {0}")]
    Limit(&'static str),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
}
pub type Result<T> = std::result::Result<T, Error>;

/// A portable path relative to an explicitly authorized share.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RelPath(String);

impl RelPath {
    pub fn new(value: impl Into<String>) -> Result<Self> {
        let value = value.into();
        if value.len() > 4096 || value.split('/').count() > 128 {
            return Err(Error::Invalid("path too long".into()));
        }
        if value.is_empty() {
            return Ok(Self(value));
        }
        for part in value.split('/') {
            let stem = part
                .split('.')
                .next()
                .unwrap_or("")
                .trim_end_matches(' ')
                .to_ascii_uppercase();
            let reserved = matches!(
                stem.as_str(),
                "CON"
                    | "PRN"
                    | "AUX"
                    | "NUL"
                    | "CONIN$"
                    | "CONOUT$"
                    | "CLOCK$"
                    | "COM¹"
                    | "COM²"
                    | "COM³"
                    | "LPT¹"
                    | "LPT²"
                    | "LPT³"
            ) || (stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && matches!(stem.as_bytes()[3], b'1'..=b'9'));
            if part.is_empty()
                || part == "."
                || part == ".."
                || reserved
                || part.ends_with([' ', '.'])
                || part.to_ascii_lowercase().starts_with(".relay-part-")
                || part
                    .chars()
                    .any(|c| c.is_control() || "<>:\\|?*\"".contains(c))
            {
                return Err(Error::Invalid("unsafe path component".into()));
            }
        }
        Ok(Self(value))
    }
    pub fn root() -> Self {
        Self::default()
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }
    pub fn path(&self) -> PathBuf {
        if self.is_root() {
            PathBuf::from(".")
        } else {
            PathBuf::from(&self.0)
        }
    }
    pub fn join(&self, name: &str) -> Result<Self> {
        if name.contains('/') {
            return Err(Error::Invalid("expected a single name".into()));
        }
        Self::new(if self.is_root() {
            name.to_owned()
        } else {
            format!("{}/{name}", self.0)
        })
    }
    pub fn parent(&self) -> Self {
        Self(self.0.rsplit_once('/').map_or("", |(p, _)| p).to_owned())
    }
}
impl TryFrom<String> for RelPath {
    type Error = Error;
    fn try_from(value: String) -> Result<Self> {
        Self::new(value)
    }
}
impl From<RelPath> for String {
    fn from(value: RelPath) -> Self {
        value.0
    }
}
