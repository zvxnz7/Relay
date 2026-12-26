//! Relay mDNS discovery.
//!
//! - [`service`]: advertising (agent side) and browsing (controller side)
//!   of the `_relay._udp.local.` service.
//! - [`registry`]: the de-duplicated, staleness-expiring registry of
//!   discovered devices that the controller reads.
//!
//! Discovery carries **untrusted claims only**: names, OS and endpoints are
//! confirmed by the agent only after an authenticated relay connection.

pub mod error;
pub mod registry;
pub mod service;

pub use error::{DiscoveryError, DiscoveryResult};
pub use registry::{DiscoveredDevice, DiscoveryRegistry, RegistryConfig};
pub use service::{AdvertisedInfo, DiscoveryService, SERVICE_TYPE};
