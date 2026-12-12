-- Tamper-evident audit lineage (ROADMAP W1 / docs/AUDIT_LINEAGE.md).
--
-- Append-only, hash-chained, Ed25519-signed receipts of every request. Intentionally
-- has NO foreign keys: an immutable audit record must survive deletion of the user or
-- API key it references, and FK cascade actions would themselves mutate audit history.
-- `seq` is an explicit monotonic sequence assigned by the single-writer (not
-- AUTOINCREMENT) so the chain order is deterministic. `event_json` stores the exact
-- canonical JSON that was hashed and signed, so verification never depends on
-- re-serialization.
CREATE TABLE audit_lineage (
    seq            INTEGER PRIMARY KEY,
    request_id     TEXT NOT NULL,
    prev_hash      TEXT NOT NULL,
    payload_hash   TEXT NOT NULL UNIQUE,
    signature      TEXT NOT NULL,
    signing_key_id TEXT NOT NULL,
    event_json     TEXT NOT NULL,
    -- denormalized columns for querying/reporting (not used for hashing)
    user_id         TEXT,
    api_key_id      TEXT,
    organization_id TEXT,
    team_id         TEXT,
    model           TEXT NOT NULL,
    provider        TEXT,
    endpoint        TEXT NOT NULL,
    status_code     INTEGER NOT NULL,
    input_tokens    INTEGER,
    output_tokens   INTEGER,
    cost            REAL,
    created_at      DATETIME NOT NULL
);

CREATE INDEX idx_audit_lineage_created_at ON audit_lineage(created_at);
CREATE INDEX idx_audit_lineage_user_id ON audit_lineage(user_id);
CREATE INDEX idx_audit_lineage_org_id ON audit_lineage(organization_id);
