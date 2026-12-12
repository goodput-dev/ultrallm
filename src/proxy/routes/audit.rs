//! Audit-lineage verification endpoint (ROADMAP W1 / docs/AUDIT_LINEAGE.md).
//!
//! `GET /admin/audit/verify` walks the append-only chain and recomputes every link's
//! hash, proving no row has been inserted, deleted, or mutated. Any auditor can run the
//! same check offline against an exported chain.

use axum::{extract::State, http::StatusCode, response::IntoResponse, Json};
use serde_json::json;

use crate::proxy::audit::verify_chain;
use crate::proxy::server::AppState;

/// Upper bound on rows verified in a single call. Chains larger than this should use the
/// offline `ultrallm audit verify` tool (batched). TODO(W1): stream/batch in-handler.
const MAX_VERIFY_ROWS: i64 = 1_000_000;

/// Verify the integrity of the tamper-evident audit chain.
pub async fn verify_chain_handler(State(state): State<AppState>) -> impl IntoResponse {
    match state
        .database
        .audit_lineage()
        .list_ordered(0, MAX_VERIFY_ROWS)
        .await
    {
        Ok(records) => {
            // Hash-chain integrity (insertion/deletion/mutation detection). Signature
            // verification against the key registry is a separate, follow-up check.
            let result = verify_chain(&records, None);
            (StatusCode::OK, Json(result)).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("failed to read audit chain: {e}") })),
        )
            .into_response(),
    }
}
