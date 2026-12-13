//! `GET /guardrails/list` (LiteLLM): the configured guardrails, without credentials.

use axum::{extract::State, response::Json};
use serde_json::{json, Value};

use crate::proxy::server::AppState;

/// `{"guardrails": [{"guardrail_name", "litellm_params": {guardrail, mode, default_on,
/// action, api_base?}, "guardrail_info"?}]}`
pub async fn list_guardrails(State(state): State<AppState>) -> Json<Value> {
    Json(json!({ "guardrails": state.guardrail_manager.list() }))
}
