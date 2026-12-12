// SPDX-License-Identifier: BUSL-1.1
// Business Source License 1.1 — see LICENSE-BSL. (c) 2026 UltraLLM Contributors.
//
//! Offline license verification for UltraLLM Enterprise Components.
//!
//! Enterprise features (tamper-evident audit lineage, FIPS) require a valid license
//! token, verified **entirely offline** — no network call, no phone-home (this is
//! also what makes the enterprise edition air-gap deployable). A token is
//! `base64url(payload_json) + "." + base64url(ed25519_signature)`, signed by the
//! vendor key and verified against the public key embedded at build time.

use base64::Engine;
use chrono::{DateTime, Utc};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};

/// Vendor public key (32-byte Ed25519), hex-encoded, embedded at build time.
/// Overridable via the `ULTRALLM_LICENSE_PUBKEY` env var for self-hosted signing.
/// (Placeholder all-zero key until the real vendor key is provisioned — verification
/// will simply fail closed against it.)
const EMBEDDED_LICENSE_PUBKEY_HEX: &str =
    "0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct License {
    /// Licensed organization / subject.
    pub subject: String,
    /// Enabled enterprise capabilities (e.g. "audit", "fips").
    #[serde(default)]
    pub features: Vec<String>,
    pub issued_at: DateTime<Utc>,
    /// Expiry; `None` = perpetual.
    pub expires_at: Option<DateTime<Utc>>,
    /// Free-form tier label for display.
    #[serde(default)]
    pub tier: String,
}

impl License {
    pub fn is_valid_now(&self) -> bool {
        match self.expires_at {
            Some(exp) => Utc::now() <= exp,
            None => true,
        }
    }

    pub fn grants(&self, feature: &str) -> bool {
        self.features.iter().any(|f| f == feature)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LicenseError {
    #[error("license token is malformed")]
    Malformed,
    #[error("license public key is invalid: {0}")]
    BadPubkey(String),
    #[error("license signature verification failed")]
    BadSignature,
    #[error("license has expired")]
    Expired,
}

fn load_pubkey() -> Result<VerifyingKey, LicenseError> {
    let hex_key = std::env::var("ULTRALLM_LICENSE_PUBKEY")
        .unwrap_or_else(|_| EMBEDDED_LICENSE_PUBKEY_HEX.to_string());
    let bytes = hex::decode(hex_key.trim()).map_err(|e| LicenseError::BadPubkey(e.to_string()))?;
    let arr: [u8; 32] = bytes
        .try_into()
        .map_err(|_| LicenseError::BadPubkey("expected 32 bytes".into()))?;
    VerifyingKey::from_bytes(&arr).map_err(|e| LicenseError::BadPubkey(e.to_string()))
}

/// Verify a license token fully offline. Returns the decoded license on success.
pub fn verify_license_token(token: &str) -> Result<License, LicenseError> {
    let (payload_b64, sig_b64) = token.split_once('.').ok_or(LicenseError::Malformed)?;
    let engine = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let payload = engine
        .decode(payload_b64)
        .map_err(|_| LicenseError::Malformed)?;
    let sig_bytes = engine
        .decode(sig_b64)
        .map_err(|_| LicenseError::Malformed)?;
    let sig_arr: [u8; 64] = sig_bytes.try_into().map_err(|_| LicenseError::Malformed)?;
    let signature = Signature::from_bytes(&sig_arr);

    let vk = load_pubkey()?;
    vk.verify(&payload, &signature)
        .map_err(|_| LicenseError::BadSignature)?;

    let license: License = serde_json::from_slice(&payload).map_err(|_| LicenseError::Malformed)?;
    if !license.is_valid_now() {
        return Err(LicenseError::Expired);
    }
    Ok(license)
}

/// Resolve the active license from `ULTRALLM_LICENSE` (token) or
/// `ULTRALLM_LICENSE_FILE` (path). Returns `None` when no license is configured.
pub fn load_active_license() -> Option<Result<License, LicenseError>> {
    if let Ok(token) = std::env::var("ULTRALLM_LICENSE") {
        return Some(verify_license_token(token.trim()));
    }
    if let Ok(path) = std::env::var("ULTRALLM_LICENSE_FILE") {
        return match std::fs::read_to_string(&path) {
            Ok(token) => Some(verify_license_token(token.trim())),
            Err(_) => Some(Err(LicenseError::Malformed)),
        };
    }
    None
}
