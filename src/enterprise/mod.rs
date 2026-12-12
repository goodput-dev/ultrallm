// SPDX-License-Identifier: BUSL-1.1
// Business Source License 1.1 — see LICENSE-BSL. (c) 2026 UltraLLM Contributors.
//
//! # UltraLLM Enterprise Components (BSL-1.1)
//!
//! This module is the open-core boundary. Everything here is **source-available** under
//! the Business Source License 1.1 (`LICENSE-BSL`, converts to Apache-2.0 after four
//! years) rather than the MIT core — see `LICENSING.md`. It is compiled only with the
//! `enterprise` Cargo feature and gated at runtime by a valid offline license.
//!
//! Contents:
//! - [`license`] — offline Ed25519 license verification.
//! - `audit` — hash-chained, signed audit-lineage sink (added in the audit-lineage
//!   workstream; implements `crate::proxy::audit::AuditSink`).

#![allow(dead_code)]

pub mod audit;
pub mod license;

pub use license::{load_active_license, verify_license_token, License, LicenseError};

/// Whether a valid license is present that grants `feature`. Fails closed (returns
/// `false`) when no license is configured or verification fails — enterprise features
/// must never silently activate without a license.
pub fn licensed_for(feature: &str) -> bool {
    match license::load_active_license() {
        Some(Ok(lic)) => lic.is_valid_now() && lic.grants(feature),
        _ => false,
    }
}
