//! Tamper-evident audit lineage — core types and seam.
//!
//! This module (MIT, core) defines the data model, the canonical hashing used to
//! build the hash chain, the [`AuditSink`] trait seam, and the chain-verification
//! logic. The *signer* that produces Ed25519 receipts and serializes appends lives
//! in the BSL-licensed `crate::enterprise::audit` module and is wired in only when
//! the `enterprise` feature is enabled and a valid license is present.
//!
//! Design rationale: see `docs/AUDIT_LINEAGE.md`. The chain links each event to its
//! predecessor via `payload_hash = SHA-256(prev_hash || canonical_json(event))`, so
//! any insertion, deletion, or mutation of a historical row breaks verification.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// A single audited request→response event. Identity-attributed: it records *who*
/// (user/key/org/team) asked *what* (model/provider/endpoint), under *which policy*
/// (guardrail verdicts), with the resolved usage/cost/status.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AuditEvent {
    pub request_id: String,
    pub user_id: Option<String>,
    pub api_key_id: Option<String>,
    pub organization_id: Option<String>,
    pub team_id: Option<String>,
    pub model: String,
    pub provider: Option<String>,
    pub endpoint: String,
    pub status_code: u16,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub cost: Option<f64>,
    /// Guardrail outcomes applied to this request (input + output stages).
    #[serde(default)]
    pub guardrail_verdicts: Vec<GuardrailVerdict>,
    pub occurred_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GuardrailVerdict {
    pub guardrail: String,
    pub stage: String,
    pub passed: bool,
    pub blocked_by: Option<String>,
}

/// The receipt returned after an event is durably appended to the chain.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Receipt {
    pub seq: i64,
    pub prev_hash: String,
    pub payload_hash: String,
    /// base64-encoded Ed25519 signature over `payload_hash`.
    pub signature: String,
    pub signing_key_id: String,
}

/// The current tip of a chain — used by the single-writer to link the next event.
#[derive(Debug, Clone)]
pub struct AuditChainTip {
    pub seq: i64,
    pub payload_hash: String,
}

/// Genesis link for the first event in a chain.
pub const GENESIS_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// Canonical JSON serialization of an event (stable field order via the struct
/// definition + serde_json). Used as the hashed payload so verification is
/// reproducible by any third party from the exported rows.
pub fn canonical_json(event: &AuditEvent) -> Result<String, serde_json::Error> {
    serde_json::to_string(event)
}

/// Compute the chain hash linking `event` to `prev_hash`:
/// `SHA-256(prev_hash_bytes || canonical_json(event))`, hex-encoded.
pub fn compute_payload_hash(
    prev_hash: &str,
    event: &AuditEvent,
) -> Result<String, serde_json::Error> {
    let mut hasher = Sha256::new();
    hasher.update(prev_hash.as_bytes());
    hasher.update(canonical_json(event)?.as_bytes());
    Ok(hex::encode(hasher.finalize()))
}

/// A persisted chain row (event + chain metadata), as returned by the repository
/// for verification/export.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditRecord {
    pub seq: i64,
    pub prev_hash: String,
    pub payload_hash: String,
    pub signature: String,
    pub signing_key_id: String,
    pub event: AuditEvent,
}

/// Result of verifying an audit chain.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChainVerification {
    pub ok: bool,
    pub length: usize,
    pub first_seq: Option<i64>,
    pub last_seq: Option<i64>,
    /// Set to the first sequence number where the chain failed, if any.
    pub broken_at: Option<i64>,
    pub reason: Option<String>,
}

/// Verify hash-chain integrity over an ordered slice of records. Optionally verifies
/// Ed25519 signatures when a verifier is supplied (the verifier is provided by the
/// enterprise module / a standalone auditor tool, keeping core dependency-light).
pub fn verify_chain(
    records: &[AuditRecord],
    mut signature_ok: Option<&mut dyn FnMut(&AuditRecord) -> bool>,
) -> ChainVerification {
    let mut prev = GENESIS_HASH.to_string();
    for (i, rec) in records.iter().enumerate() {
        if rec.prev_hash != prev {
            return ChainVerification {
                ok: false,
                length: records.len(),
                first_seq: records.first().map(|r| r.seq),
                last_seq: records.last().map(|r| r.seq),
                broken_at: Some(rec.seq),
                reason: Some(format!("prev_hash mismatch at index {i}")),
            };
        }
        match compute_payload_hash(&rec.prev_hash, &rec.event) {
            Ok(h) if h == rec.payload_hash => {}
            Ok(_) => {
                return ChainVerification {
                    ok: false,
                    length: records.len(),
                    first_seq: records.first().map(|r| r.seq),
                    last_seq: records.last().map(|r| r.seq),
                    broken_at: Some(rec.seq),
                    reason: Some(format!("payload_hash mismatch at index {i}")),
                };
            }
            Err(e) => {
                return ChainVerification {
                    ok: false,
                    length: records.len(),
                    first_seq: records.first().map(|r| r.seq),
                    last_seq: records.last().map(|r| r.seq),
                    broken_at: Some(rec.seq),
                    reason: Some(format!("serialization error at index {i}: {e}")),
                };
            }
        }
        if let Some(verify) = signature_ok.as_deref_mut() {
            if !verify(rec) {
                return ChainVerification {
                    ok: false,
                    length: records.len(),
                    first_seq: records.first().map(|r| r.seq),
                    last_seq: records.last().map(|r| r.seq),
                    broken_at: Some(rec.seq),
                    reason: Some(format!("invalid signature at index {i}")),
                };
            }
        }
        prev = rec.payload_hash.clone();
    }
    ChainVerification {
        ok: true,
        length: records.len(),
        first_seq: records.first().map(|r| r.seq),
        last_seq: records.last().map(|r| r.seq),
        broken_at: None,
        reason: None,
    }
}

/// The seam core calls to durably record an audit event. The default build leaves
/// this unset (`Option::None` on `AppState`); the enterprise build installs a
/// hash-chained Ed25519 signer.
#[async_trait::async_trait]
pub trait AuditSink: Send + Sync {
    /// Durably append `event` to the tamper-evident chain and return its receipt.
    async fn record(&self, event: AuditEvent) -> anyhow::Result<Receipt>;
}

/// Fire-and-forget emit if a sink is installed. The sink serializes writes internally
/// (single-writer), so this only keeps the response path from blocking on the append.
pub fn spawn_record(sink: &Option<std::sync::Arc<dyn AuditSink>>, event: AuditEvent) {
    if let Some(sink) = sink.clone() {
        tokio::spawn(async move {
            if let Err(e) = sink.record(event).await {
                tracing::warn!("audit lineage record failed: {e}");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(id: &str) -> AuditEvent {
        AuditEvent {
            request_id: id.to_string(),
            user_id: Some("u1".into()),
            api_key_id: None,
            organization_id: None,
            team_id: None,
            model: "gpt-4".into(),
            provider: Some("openai".into()),
            endpoint: "/v1/chat/completions".into(),
            status_code: 200,
            input_tokens: Some(10),
            output_tokens: Some(20),
            cost: Some(0.001),
            guardrail_verdicts: vec![],
            occurred_at: DateTime::from_timestamp(1_700_000_000, 0).unwrap(),
        }
    }

    fn build_chain(events: &[AuditEvent]) -> Vec<AuditRecord> {
        let mut prev = GENESIS_HASH.to_string();
        let mut out = Vec::new();
        for (i, e) in events.iter().enumerate() {
            let payload_hash = compute_payload_hash(&prev, e).unwrap();
            out.push(AuditRecord {
                seq: i as i64 + 1,
                prev_hash: prev.clone(),
                payload_hash: payload_hash.clone(),
                signature: String::new(),
                signing_key_id: "test".into(),
                event: e.clone(),
            });
            prev = payload_hash;
        }
        out
    }

    #[test]
    fn intact_chain_verifies() {
        let recs = build_chain(&[ev("a"), ev("b"), ev("c")]);
        assert!(verify_chain(&recs, None).ok);
    }

    #[test]
    fn mutated_event_breaks_chain() {
        let mut recs = build_chain(&[ev("a"), ev("b"), ev("c")]);
        recs[1].event.cost = Some(999.0); // tamper
        let v = verify_chain(&recs, None);
        assert!(!v.ok);
        assert_eq!(v.broken_at, Some(2));
    }

    #[test]
    fn deleted_row_breaks_chain() {
        let mut recs = build_chain(&[ev("a"), ev("b"), ev("c")]);
        recs.remove(1); // drop the middle row
        let v = verify_chain(&recs, None);
        assert!(!v.ok);
    }
}
