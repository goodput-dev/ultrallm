//! Pipeline-based LLM routes
//!
//! Uses the modular pipeline architecture for cleaner request processing.
//! This is designed for non-streaming requests; streaming continues to use
//! the existing handler.

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json},
};
use std::collections::HashMap;

use crate::proxy::pipeline::{PipelineBuilder, RequestContext};
use crate::proxy::routes::{ChatCompletionRequest, ErrorResponse};
use crate::proxy::server::AppState;

/// Pipeline-based chat completions endpoint
///
/// This handler uses the modular pipeline architecture for processing requests.
/// For streaming requests, it falls back to the integrated handler.
pub async fn chat_completions_pipeline(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<ChatCompletionRequest>,
) -> impl IntoResponse {
    let is_streaming = request.stream.unwrap_or(false);

    // For streaming requests, use the existing handler
    if is_streaming {
        return super::llm_integrated::chat_completions_integrated(
            State(state),
            headers,
            Json(request),
        )
        .await
        .into_response();
    }

    // Get model (with default from config if not specified)
    let model_name = request.get_model(&state);

    // Build request context
    let params = build_request_params(&request);
    let mut ctx = RequestContext::new(model_name, request.messages.clone(), params, false, headers);
    ctx.requested_guardrails = crate::proxy::guardrails::manager::requested_guardrails(
        &serde_json::json!({"guardrails": request.guardrails, "metadata": request.metadata}),
    );
    ctx.route_options.tags = crate::proxy::router::tags::request_tags(
        &ctx.headers,
        &serde_json::json!({"tags": request.extra.get("tags"), "metadata": request.metadata}),
    );
    ctx.metadata = request.metadata.clone().unwrap_or_default();
    if let Some(cache) = &request.cache {
        ctx.cache_control.apply_body(cache);
    }
    // Pre-request cost estimate from the cost map, priced by the group's deployments.
    ctx.estimated_cost = state.cost_service.estimate_request_cost(
        state.router.models(),
        &ctx.model_name,
        ctx.estimated_input_tokens as u64,
        crate::proxy::cost::model_map::requested_max_output_tokens(&ctx.params),
    );

    // Execute pipeline
    let pipeline = PipelineBuilder::chat_completions();

    match pipeline.execute(ctx, &state).await {
        Ok(ctx) => {
            if let Some(response) = ctx.response {
                let mut resp = (StatusCode::OK, Json(response)).into_response();
                crate::proxy::pipeline::stages::add_route_headers(
                    &mut resp,
                    ctx.route_match.as_ref(),
                    &ctx.route_options,
                );
                if let Some(value) = ctx
                    .cache_key
                    .as_deref()
                    .and_then(|k| axum::http::HeaderValue::from_str(k).ok())
                {
                    resp.headers_mut().insert("x-litellm-cache-key", value);
                }
                resp
            } else if let Some(error) = ctx.error {
                create_error_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "completion_error",
                    &error,
                )
            } else {
                create_error_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "no_response",
                    "No response generated",
                )
            }
        }
        Err(err) => match err.body {
            Some(body) => (err.status_code, Json(body)).into_response(),
            None => create_error_response(err.status_code, &err.error_code, &err.message),
        },
    }
}

/// Create an error response
fn create_error_response(
    status: StatusCode,
    error_code: &str,
    message: &str,
) -> axum::response::Response {
    let error = ErrorResponse::new(error_code, error_code.to_uppercase(), message);
    (status, Json(error)).into_response()
}

/// Build the provider parameters from a ChatCompletionRequest: every
/// OpenAI parameter the client sent (named or not), minus proxy-only keys.
fn build_request_params(request: &ChatCompletionRequest) -> HashMap<String, serde_json::Value> {
    request.provider_params()
}
