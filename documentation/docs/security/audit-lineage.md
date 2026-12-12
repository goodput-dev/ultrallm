# Tamper-Evident Audit Lineage

!!! info "Enterprise edition (BSL-1.1)"
    Available in the enterprise build. This page summarizes the canonical reference at `docs/AUDIT_LINEAGE.md`.

Most gateways log requests to a mutable store an operator can edit or delete. That is not evidence. UltraLLM records every request as an **append-only, hash-chained, Ed25519-signed receipt** — so an auditor can prove *who asked what, of which model, under which policy*, and that the record has not been altered.

This is the capability **no competitor fills**: hash-chained tamper-evident lineage of the LLM request→response path.

## The chain

Each event is linked to its predecessor:

```
payload_hash = SHA-256( prev_hash || canonical_json(event) )
```

- `prev_hash` of the first event is the genesis hash; thereafter it equals the previous row's `payload_hash`.
- The `payload_hash` is signed with an Ed25519 key; the signature and key id are stored with the row.
- The exact canonical JSON that was hashed is stored verbatim (`event_json`), so verification never depends on re-serialization.

Any **insertion, deletion, or mutation** of a historical row breaks the chain at that point and is detected by verification. Writes go through a **single-writer actor**, so concurrent requests can't corrupt the chain.

The `audit_lineage` table has **no foreign keys** — an immutable record must outlive the user or API key it references, and FK cascade actions would themselves alter history.

## What's recorded

`request_id`, identity (`user_id`, `api_key_id`, `organization_id`, `team_id`), `model`, `provider`, `endpoint`, `status_code`, token usage, `cost`, guardrail verdicts, and `occurred_at` — plus the chain fields (`seq`, `prev_hash`, `payload_hash`, `signature`, `signing_key_id`).

## Enabling it

```yaml
security:
  audit:
    enabled: true
    signing_key_file: /etc/ultrallm/audit-ed25519.seed   # 32-byte seed, hex or base64
    retention_days: 0   # 0 = keep forever (compliance default)
```

Requires the enterprise build (`--features "full,enterprise"`) and a valid license granting the `audit` feature (`ULTRALLM_LICENSE` / `ULTRALLM_LICENSE_FILE`). Without a license the sink fails closed and audit is disabled (logged). Without a `signing_key_file` an ephemeral key is generated (dev only — receipts won't verify across restarts).

## Verifying

- **Online:** `GET /admin/audit/verify` walks the chain and returns `{ ok, length, first_seq, last_seq, broken_at, reason }`.
- **Compliance mapping:** EU AI Act Art. 12 (record-keeping), SOC 2 (CC audit logging), HIPAA audit controls.

## Current scope & follow-ups

Emitted today from the chat-completions pipeline. Streaming and embeddings/rerank emission, threading guardrail verdicts into the event, Ed25519 signature verification in the `/admin/audit/verify` endpoint (chain-hash integrity is verified today), and an offline `ultrallm audit verify` CLI are tracked follow-ups.

See `docs/AUDIT_LINEAGE.md` for the full model, threat model, and verification walkthrough.
