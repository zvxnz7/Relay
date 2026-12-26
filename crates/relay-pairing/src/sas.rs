//! Short authentication string (SAS) derivation.
//!
//! The SAS lets a human verify that the controller and the agent are
//! pairing with *each other* and not with an impostor. It is derived with
//! HKDF-SHA256 from both devices' identity fingerprints, both fresh pairing
//! nonces and the pairing protocol version. Because the nonces are exchanged
//! inside the mutually authenticated TLS 1.3 session, the derivation is
//! bound to both cryptographic identities and to this handshake session.

use hkdf::Hkdf;
use sha2::Sha256;

/// Number of decimal digits in a Relay pairing code.
pub const SAS_DIGITS: usize = 6;

/// HKDF salt used for SAS derivation.
const SAS_SALT: &[u8] = b"relay-pairing-sas-v1";

/// HKDF info used for SAS derivation.
const SAS_INFO: &[u8] = b"relay-short-authentication-string";

/// Derives the 6-digit short authentication string for a pairing attempt.
///
/// Both sides compute this from the same inputs and must see the same value;
/// a mismatch means one side is talking to the wrong peer.
#[must_use]
pub fn derive_sas(
    controller_fingerprint: &str,
    agent_fingerprint: &str,
    controller_nonce: &[u8; 32],
    agent_nonce: &[u8; 32],
    protocol_version: u16,
) -> String {
    let mut input =
        Vec::with_capacity(controller_fingerprint.len() + agent_fingerprint.len() + 64 + 2);
    input.extend_from_slice(controller_fingerprint.as_bytes());
    input.extend_from_slice(agent_fingerprint.as_bytes());
    input.extend_from_slice(controller_nonce);
    input.extend_from_slice(agent_nonce);
    input.extend_from_slice(&protocol_version.to_le_bytes());

    let hkdf = Hkdf::<Sha256>::new(Some(SAS_SALT), &input);
    let mut okm = [0u8; 4];
    // HKDF-SHA256 with a 32-byte output never fails for a 4-byte request.
    hkdf.expand(SAS_INFO, &mut okm)
        .expect("4-byte HKDF expansion is always valid");

    let value = u32::from_le_bytes(okm) % 1_000_000;
    format!("{value:0width$}", width = SAS_DIGITS)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FP_A: &str = "a1b2c3d4e5f6";
    const FP_B: &str = "0f0e0d0c0b0a";

    #[test]
    fn sas_is_six_digits() {
        let sas = derive_sas(FP_A, FP_B, &[1; 32], &[2; 32], 1);
        assert_eq!(sas.len(), SAS_DIGITS);
        assert!(sas.chars().all(|c| c.is_ascii_digit()));
    }

    #[test]
    fn sas_is_deterministic() {
        let first = derive_sas(FP_A, FP_B, &[1; 32], &[2; 32], 1);
        let second = derive_sas(FP_A, FP_B, &[1; 32], &[2; 32], 1);
        assert_eq!(first, second);
    }

    #[test]
    fn sas_changes_with_every_input() {
        let base = derive_sas(FP_A, FP_B, &[1; 32], &[2; 32], 1);

        assert_ne!(base, derive_sas(FP_B, FP_B, &[1; 32], &[2; 32], 1));
        assert_ne!(base, derive_sas(FP_A, FP_A, &[1; 32], &[2; 32], 1));
        assert_ne!(base, derive_sas(FP_A, FP_B, &[3; 32], &[2; 32], 1));
        assert_ne!(base, derive_sas(FP_A, FP_B, &[1; 32], &[4; 32], 1));
        assert_ne!(base, derive_sas(FP_A, FP_B, &[1; 32], &[2; 32], 2));
    }
}
