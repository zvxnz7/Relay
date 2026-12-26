//! Structured discovery errors.

/// Result alias used across the discovery layer.
pub type DiscoveryResult<T> = Result<T, DiscoveryError>;

/// Errors that can occur while advertising or browsing for Relay agents.
#[derive(Debug, thiserror::Error)]
pub enum DiscoveryError {
    /// The mDNS daemon failed (socket, interface or channel error).
    #[error("mDNS daemon error: {0}")]
    Daemon(#[from] mdns_sd::Error),
    /// A discovered service did not carry the required TXT properties.
    #[error("invalid discovery advertisement: {0}")]
    Invalid(String),
    /// The mDNS service could not be unregistered cleanly.
    #[error("mDNS unregister failed: {0}")]
    Unregister(String),
}
