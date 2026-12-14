# Tamper-Evident Audit Lineage

*Enterprise component: the signer lives in `src/enterprise/` (BSL-1.1). The data model and chain verifier in `src/proxy/audit/` are MIT.*

UltraLLM can record requests as **append-only, hash-chained, Ed25519-signed receipts**, so an auditor can check who called which model, through which endpoint, at what cost, and that the stored record has not been edited.

## The chain

Each event is linked to its predecessor:

```
payload_hash = SHA-256( prev_hash || canonical_json(event) )
```

- `prev_hash` of the first event is the genesis hash (64 zeros); after that it equals the previous row's `payload_hash`.
- The `payload_hash` is signed with an Ed25519 key. The base64 signature and a key id (first 16 hex chars of SHA-256 over the public key) are stored with the row.
- The canonical JSON that was hashed is stored as `event_json`. The verifier parses it back into an event and recomputes the hash.
- Appends go through a **single-writer actor**, so concurrent requests cannot fork the chain.

Inserting, deleting or editing a historical row breaks the chain at that point. Two limits apply. Deleting rows from the *end* of the chain leaves a valid shorter chain. And because the verify endpoint does not check signatures yet (see below), someone with write access to the database could rewrite a row and recompute every hash after it. The Ed25519 signatures are what detect that rewrite, and today you have to check them yourself.

The table (`audit_lineage`, migration `002_audit_lineage`) has **no foreign keys**, so a record outlives the user or API key it references.

## What's recorded

`request_id`, identity (`user_id`, `api_key_id`, `organization_id`, `team_id`), `model`, `provider`, `endpoint`, `status_code`, `input_tokens`, `output_tokens`, `cost`, `guardrail_verdicts` and `occurred_at`, plus the chain fields (`seq`, `prev_hash`, `payload_hash`, `signature`, `signing_key_id`).

## Scope today

- Events are emitted only by the logging stage of the **non-streaming `/v1/chat/completions` pipeline**, after the provider call succeeds. Streaming chat, embeddings, rerank and other endpoints are not recorded. Neither are requests that fail or are blocked before the logging stage.
- `guardrail_verdicts` is always empty: verdicts are not yet passed through to the event.
- The append is fire-and-forget. A failed append is logged as a warning and does not fail the request.

## Enabling it

1. Build with the `enterprise` feature: `cargo build --release --features "full,enterprise"`. This combination was built and run for the capture below; other non-default feature sets may not compile ([#8](https://github.com/goodput-dev/ultrallm/issues/8)).
2. Provide a license that grants the `audit` feature, through `ULTRALLM_LICENSE` (the token) or `ULTRALLM_LICENSE_FILE` (a path to it). A token is `base64url(payload_json) + "." + base64url(ed25519_signature over payload_json)`, with no padding. The payload is `{"subject": "...", "features": ["audit"], "issued_at": "<RFC 3339>", "expires_at": null, "tier": "..."}`. It is verified offline against the public key set in `ULTRALLM_LICENSE_PUBKEY` (32 bytes, hex). The key compiled into the binary is an all-zero placeholder, so in practice you set `ULTRALLM_LICENSE_PUBKEY` to your own key and sign the token with it.
3. Set the signing key with the **environment variable** `ULTRALLM_AUDIT_SIGNING_KEY_FILE`: a file holding a 32-byte Ed25519 seed, hex or base64. Without it, an ephemeral key is generated and a warning is logged. Receipts signed with an ephemeral key cannot be checked after a restart.

When the `enterprise` build finds a valid license that grants `audit`, the sink starts and logs `Audit lineage enabled` with the `signing_key_id`. If the license is missing or invalid, the server logs a warning and runs without audit.

The `security.audit` config block (`enabled`, `signing_key_file`, `retention_days`) is parsed, but only `ultrallm doctor` reads `enabled`. The server does not consult these keys: the license alone switches the sink on, the key path comes from `ULTRALLM_AUDIT_SIGNING_KEY_FILE`, and there is no retention job.

## Verifying

`GET /admin/audit/verify` (admin permission required, for example the master key) reads up to 1,000,000 rows in `seq` order, recomputes every `prev_hash` and `payload_hash` link, and returns:

```json
{ "ok": true, "length": 3, "first_seq": 1, "last_seq": 3, "broken_at": null, "reason": null }
```

It checks **hash-chain integrity only, not the Ed25519 signatures**. The route is registered in every build, so a community build returns `ok: true, length: 0`.

[`scripts/screenshots/audit.sh`](../scripts/screenshots/audit.sh) runs the whole flow (a self-signed licence, three requests, a verify, an altered record and a second verify) and produced this capture:

![GET /admin/audit/verify returns ok true for three records, then ok false with broken_at 2 after one record is altered in SQLite](assets/audit-verify.png)

There is no CLI command for audit verification. Signature checking in the endpoint and an offline verifier for exported chains are on the roadmap (see [../ROADMAP.md](../ROADMAP.md)).

## Example

```bash
cargo build --release --all-features   # see the #8 note above

# Signing seed and a self-signed license (any Ed25519 tool will do)
openssl rand -hex 32 > audit-seed.hex
export ULTRALLM_AUDIT_SIGNING_KEY_FILE=$PWD/audit-seed.hex
export ULTRALLM_LICENSE_PUBKEY=<hex public key>
export ULTRALLM_LICENSE=<payload_b64url>.<signature_b64url>

export MASTER_KEY=$(openssl rand -hex 32)
export JWT_SECRET=$(openssl rand -hex 32)
./target/release/ultrallm server --config config.yaml

# One successful non-streaming chat completion, then:
curl -s http://localhost:4000/admin/audit/verify -H "Authorization: Bearer $MASTER_KEY"
```

Use a file-backed database (for example `database: {db_type: sqlite, url: "sqlite://ultrallm.db?mode=rwc"}` or Postgres) so the chain persists across restarts.

Known bugs in this area are tracked in [#19](https://github.com/goodput-dev/ultrallm/issues/19).
