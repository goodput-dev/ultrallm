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
    if let Some(cache) = &request.cache {
        ctx.cache_control.apply_body(cache);
    }

    // Execute pipeline
    let pipeline = PipelineBuilder::chat_completions();

    match pipeline.execute(ctx, &state).await {
        Ok(ctx) => {
            if let Some(response) = ctx.response {
                let mut resp = (StatusCode::OK, Json(response)).into_response();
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
        Err(err) => create_error_response(err.status_code, &err.error_code, &err.message),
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

/// Build request parameters from ChatCompletionRequest
fn build_request_params(request: &ChatCompletionRequest) -> HashMap<String, serde_json::Value> {
    let mut params = HashMap::new();

    if let Some(temp) = request.temperature {
        params.insert("temperature".to_string(), serde_json::Value::from(temp));
    }
    if let Some(max_tokens) = request.max_tokens {
        params.insert(
            "max_tokens".to_string(),
            serde_json::Value::from(max_tokens),
        );
    }
    if let Some(top_p) = request.top_p {
        params.insert("top_p".to_string(), serde_json::Value::from(top_p));
    }
    if let Some(freq_penalty) = request.frequency_penalty {
        params.insert(
            "frequency_penalty".to_string(),
            serde_json::Value::from(freq_penalty),
        );
    }
    if let Some(pres_penalty) = request.presence_penalty {
        params.insert(
            "presence_penalty".to_string(),
            serde_json::Value::from(pres_penalty),
        );
    }
    if let Some(ref stop) = request.stop {
        params.insert("stop".to_string(), stop.clone());
    }
    if let Some(stream) = request.stream {
        params.insert("stream".to_string(), serde_json::Value::from(stream));
    }
    if let Some(ref tools) = request.tools {
        params.insert("tools".to_string(), tools.clone());
    }
    if let Some(ref tool_choice) = request.tool_choice {
        params.insert("tool_choice".to_string(), tool_choice.clone());
    }

    params
}
