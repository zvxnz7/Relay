//! Relay pairing and trust management.
//!
//! - [`sas`]: short authentication string derivation (HKDF-SHA256).
//! - [`store`]: the persisted trust store of trusted device identities.
//! - [`pending`]: the agent-side pending-pairing registry with expiry and
//!   rate limiting, shared with the local approval CLI through a JSON file.

pub mod invitation;
pub mod pending;
pub mod sas;
pub mod store;

pub use pending::{
    PairingError, PairingRegistry, PairingRegistryConfig, PairingStatus, PendingPairing,
    PendingPairingRequest, current_time_ms,
};
pub use sas::{SAS_DIGITS, derive_sas};
pub use store::{TrustStore, TrustStoreError, TrustedDevice};

/// File name of the persisted trust store.
pub const TRUST_STORE_FILE_NAME: &str = "trusted-devices.json";

/// File name of the pending-pairing registry.
pub const PENDING_FILE_NAME: &str = "pending-pairings.json";

/// Current pairing protocol version baked into SAS derivation.
pub const PAIRING_SAS_VERSION: u16 = 1;
