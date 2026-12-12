// SPDX-License-Identifier: BUSL-1.1
// Business Source License 1.1 — see LICENSE-BSL. (c) 2026 UltraLLM Contributors.
//
//! Signed, hash-chained audit-lineage sink (the enterprise implementation of
//! [`crate::proxy::audit::AuditSink`]).
//!
//! Integrity model: a **single-writer actor** owns the append path. Each event is
//! linked to the chain tip (`prev_hash = previous payload_hash`), hashed
//! (`payload_hash = SHA-256(prev_hash || canonical_json(event))`), and signed with an
//! Ed25519 key. Serializing through one task guarantees the chain cannot be corrupted
//! by concurrent writes — and the chain hashing makes any later insertion, deletion,
//! or mutation detectable by `crate::proxy::audit::verify_chain`.

use std::sync::Arc;

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use base64::Engine;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use sha2::{Digest, Sha256};
use tokio::sync::{mpsc, oneshot};

use crate::proxy::audit::{
    canonical_json, compute_payload_hash, AuditEvent, AuditRecord, AuditSink, Receipt, GENESIS_HASH,
};
use crate::proxy::database::DatabaseAdapter;

fn b64() -> base64::engine::general_purpose::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

/// Short, stable identifier for a signing key: first 16 hex chars of SHA-256 over the
/// public key bytes. Lets verifiers map a receipt to the key that signed it.
pub fn key_id_for(vk: &VerifyingKey) -> String {
    let digest = Sha256::digest(vk.as_bytes());
    hex::encode(&digest[..8])
}

/// Pure, testable core: link `event` to `prev_hash` at `seq`, sign it, and return the
/// chain row plus the canonical JSON that was hashed (stored verbatim by the repo).
pub fn sign_event(
    key: &SigningKey,
    key_id: &str,
    prev_hash: &str,
    seq: i64,
    event: AuditEvent,
) -> Result<(AuditRecord, String)> {
    let json = canonical_json(&event)?;
    let payload_hash = compute_payload_hash(prev_hash, &event)?;
    let signature = key.sign(payload_hash.as_bytes());
    let record = AuditRecord {
        seq,
        prev_hash: prev_hash.to_string(),
        payload_hash,
        signature: b64().encode(signature.to_bytes()),
        signing_key_id: key_id.to_string(),
        event,
    };
    Ok((record, json))
}

/// Verify a record's Ed25519 signature over its `payload_hash`.
pub fn verify_signature(vk: &VerifyingKey, record: &AuditRecord) -> bool {
    let Ok(sig_bytes) = b64().decode(&record.signature) else {
        return false;
    };
    let Ok(arr) = <[u8; 64]>::try_from(sig_bytes) else {
        return false;
    };
    let sig = Signature::from_bytes(&arr);
    vk.verify(record.payload_hash.as_bytes(), &sig).is_ok()
}

type Job = (AuditEvent, oneshot::Sender<Result<Receipt>>);

/// The enterprise [`AuditSink`]: forwards events to a single-writer actor.
#[derive(Clone)]
pub struct SignedAuditSink {
    tx: mpsc::Sender<Job>,
    key_id: String,
}

impl SignedAuditSink {
    /// Start the single-writer actor. `db` is used to read the chain tip and append.
    pub fn start(db: Arc<dyn DatabaseAdapter>, key: SigningKey) -> Self {
        let key_id = key_id_for(&key.verifying_key());
        let (tx, mut rx) = mpsc::channel::<Job>(1024);
        let actor_key_id = key_id.clone();
        tokio::spawn(async move {
            while let Some((event, reply)) = rx.recv().await {
                let res = append_one(db.as_ref(), &key, &actor_key_id, event).await;
                let _ = reply.send(res);
            }
        });
        Self { tx, key_id }
    }

    pub fn key_id(&self) -> &str {
        &self.key_id
    }
}

async fn append_one(
    db: &dyn DatabaseAdapter,
    key: &SigningKey,
    key_id: &str,
    event: AuditEvent,
) -> Result<Receipt> {
    let repo = db.audit_lineage();
    let (prev_hash, seq) = match repo.tip().await? {
        Some(tip) => (tip.payload_hash, tip.seq + 1),
        None => (GENESIS_HASH.to_string(), 1),
    };
    let (record, json) = sign_event(key, key_id, &prev_hash, seq, event)?;
    repo.append(&record, &json).await?;
    Ok(Receipt {
        seq: record.seq,
        prev_hash: record.prev_hash,
        payload_hash: record.payload_hash,
        signature: record.signature,
        signing_key_id: record.signing_key_id,
    })
}

#[async_trait]
impl AuditSink for SignedAuditSink {
    async fn record(&self, event: AuditEvent) -> Result<Receipt> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.tx
            .send((event, reply_tx))
            .await
            .map_err(|_| anyhow!("audit writer stopped"))?;
        reply_rx
            .await
            .map_err(|_| anyhow!("audit writer dropped reply"))?
    }
}

/// Load an Ed25519 signing key from a 32-byte seed file (hex or base64), or generate an
/// ephemeral key (dev only — chain continuity is lost across restarts; logs a warning).
pub fn load_or_generate_key(seed_path: Option<&str>) -> Result<SigningKey> {
    if let Some(path) = seed_path {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| anyhow!("reading audit signing key {path}: {e}"))?;
        let trimmed = raw.trim();
        let bytes = hex::decode(trimmed)
            .or_else(|_| base64::engine::general_purpose::STANDARD.decode(trimmed))
            .map_err(|_| anyhow!("audit signing key must be hex or base64"))?;
        let seed: [u8; 32] = bytes
            .try_into()
            .map_err(|_| anyhow!("audit signing key must be 32 bytes"))?;
        return Ok(SigningKey::from_bytes(&seed));
    }
    tracing::warn!(
        "No audit signing key configured — generating an EPHEMERAL key. Receipts will not \
         verify across restarts. Set security.audit.signing_key_file for production."
    );
    let seed: [u8; 32] = rand::random();
    Ok(SigningKey::from_bytes(&seed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxy::audit::{verify_chain, GuardrailVerdict};
    use chrono::DateTime;

    fn event(id: &str) -> AuditEvent {
        AuditEvent {
            request_id: id.into(),
            user_id: Some("u1".into()),
            api_key_id: Some("k1".into()),
            organization_id: None,
            team_id: None,
            model: "gpt-4".into(),
            provider: Some("openai".into()),
            endpoint: "/v1/chat/completions".into(),
            status_code: 200,
            input_tokens: Some(12),
            output_tokens: Some(34),
            cost: Some(0.0021),
            guardrail_verdicts: vec![GuardrailVerdict {
                guardrail: "pii".into(),
                stage: "input".into(),
                passed: true,
                blocked_by: None,
            }],
            occurred_at: DateTime::from_timestamp(1_700_000_100, 0).unwrap(),
        }
    }

    #[test]
    fn signs_and_verifies_a_chain() {
        let key = SigningKey::from_bytes(&[7u8; 32]);
        let vk = key.verifying_key();
        let kid = key_id_for(&vk);

        // Build a 3-event chain exactly as the actor would.
        let mut prev = GENESIS_HASH.to_string();
        let mut records = Vec::new();
        for (i, e) in [event("a"), event("b"), event("c")].into_iter().enumerate() {
            let (rec, _json) = sign_event(&key, &kid, &prev, i as i64 + 1, e).unwrap();
            prev = rec.payload_hash.clone();
            records.push(rec);
        }

        let mut check = |r: &AuditRecord| verify_signature(&vk, r);
        let v = verify_chain(&records, Some(&mut check));
        assert!(v.ok, "chain+signatures should verify: {v:?}");

        // A wrong key must fail signature verification.
        let other = SigningKey::from_bytes(&[9u8; 32]).verifying_key();
        let mut bad = |r: &AuditRecord| verify_signature(&other, r);
        assert!(!verify_chain(&records, Some(&mut bad)).ok);
    }
}
