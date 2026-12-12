//! PKCE (RFC 7636) verifier/challenge generation and OAuth `state` values.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use rand::RngCore as _;
use sha2::{Digest, Sha256};

/// A PKCE code verifier and its S256 challenge.
#[derive(Clone)]
pub struct Pkce {
    /// High-entropy secret kept by the client and sent with the code exchange.
    pub verifier: String,
    /// `BASE64URL(SHA256(verifier))`, sent on the authorize URL.
    pub challenge: String,
}

impl std::fmt::Debug for Pkce {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pkce")
            .field("verifier", &"<redacted>")
            .field("challenge", &self.challenge)
            .finish()
    }
}

impl Pkce {
    /// Fresh verifier from 64 random bytes (86 base64url characters, within the
    /// RFC's 43..=128 range) and its S256 challenge.
    pub fn generate() -> Self {
        let verifier = random_urlsafe(64);
        let challenge = challenge_s256(&verifier);
        Self {
            verifier,
            challenge,
        }
    }

    /// The `code_challenge_method` this crate always uses.
    pub const METHOD: &'static str = "S256";
}

/// `BASE64URL-ENCODE(SHA256(ASCII(verifier)))` without padding.
pub fn challenge_s256(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

/// An unguessable OAuth `state` (32 random bytes, base64url).
pub fn random_state() -> String {
    random_urlsafe(32)
}

fn random_urlsafe(len: usize) -> String {
    let mut bytes = vec![0u8; len];
    rand::thread_rng().fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc7636_appendix_b_vector() {
        assert_eq!(
            challenge_s256("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn generated_verifier_is_valid() {
        let p = Pkce::generate();
        assert!((43..=128).contains(&p.verifier.len()));
        assert!(p
            .verifier
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
        assert_eq!(p.challenge, challenge_s256(&p.verifier));
        assert_ne!(Pkce::generate().verifier, p.verifier);
        assert!(!format!("{p:?}").contains(&p.verifier));
    }

    #[test]
    fn state_is_random() {
        let a = random_state();
        assert_eq!(a.len(), 43);
        assert_ne!(a, random_state());
    }
}
