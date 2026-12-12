//! Security / trust configuration (ROADMAP W1/W3/W4).
//!
//! Groups the Day-2 trust controls: air-gapped (`offline`) operation, FIPS mode, and
//! tamper-evident audit lineage. All default off so the community build is unchanged.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SecurityConfig {
    /// Air-gapped mode: assert zero outbound egress. Startup fails closed if the config
    /// references anything that reaches an external network (cloud callbacks, bucket
    /// logging, external secret managers, cloud embedding providers). See `enforce_airgap`.
    #[serde(default)]
    pub offline: bool,

    /// Require the FIPS-validated crypto build. Asserts the binary was compiled with the
    /// `fips` Cargo feature; startup fails closed otherwise.
    #[serde(default)]
    pub fips: bool,

    /// Tamper-evident audit-lineage settings (enterprise).
    #[serde(default)]
    pub audit: AuditConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AuditConfig {
    /// Enable tamper-evident audit lineage (requires the enterprise build + a valid
    /// license granting the "audit" feature).
    #[serde(default)]
    pub enabled: bool,

    /// Path to a 32-byte Ed25519 signing-key seed (hex or base64). If unset, an
    /// ephemeral key is generated (dev only — receipts won't verify across restarts).
    pub signing_key_file: Option<String>,

    /// Retention in days; 0 means keep forever (the compliance default).
    #[serde(default)]
    pub retention_days: u32,
}
