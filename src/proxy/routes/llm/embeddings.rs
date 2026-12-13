//! Embeddings endpoint handler

use crate::proxy::observability::{Operation, RequestEvent};
use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json},
};
use chrono::Utc;
use std::collections::HashMap;
use std::time::Instant;
use uuid::Uuid;

use super::types::EmbeddingRequest;
use super::{extract_user_context, infer_status_code_from_error, resolve_requested_model_name};
use crate::proxy::{
    auth::Permission, database::RequestLog, routes::ErrorResponse, server::AppState,
};

/// Embeddings endpoint
#[utoipa::path(
    post,
    path = "/v1/embeddings",
    request_body = EmbeddingRequest,
    responses(
        (status = 200, description = "Embedding successful", body = super::types::EmbeddingResponse),
        (status = 401, description = "Unauthorized", body = ErrorResponse),
        (status = 400, description = "Bad request", body = ErrorResponse)
    ),
    tag = "llm",
    security(
        ("Bearer" = [])
    )
)]
pub async fn embeddings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<EmbeddingRequest>,
) -> impl IntoResponse {
    let start_time = Instant::now();

    // Extract user context from authentication
    let user_context = match extract_user_context(&state, &headers).await {
        Ok(Some(context)) => context,
        Ok(None) => {
            let error =
                ErrorResponse::new("unauthorized", "UNAUTHORIZED", "Authentication required");
            return (StatusCode::UNAUTHORIZED, Json(error)).into_response();
        }
        Err(err) => {
            let error = ErrorResponse::new("auth_error", "UNAUTHORIZED", err.to_string());
            return (StatusCode::UNAUTHORIZED, Json(error)).into_response();
        }
    };

    // Check permissions
    if !user_context.has_permission(&Permission::Embeddings) {
        let error = ErrorResponse::new(
            "insufficient_permissions",
            "FORBIDDEN",
            "Embeddings permission required",
        );
        return (StatusCode::FORBIDDEN, Json(error)).into_response();
    }

    // Get model (with default from config if not specified) and resolve aliases
    let requested_model_name = request.get_model(&state);
    let model_name = match resolve_requested_model_name(&state, &requested_model_name) {
        Some(name) => name,
        None => {
            let error = ErrorResponse::new(
                "model_not_found",
                "BAD_REQUEST",
                format!("Model '{}' not found", requested_model_name),
            );
            return (StatusCode::BAD_REQUEST, Json(error)).into_response();
        }
    };

    // Convert request parameters: every forwardable client key plus the
    // named OpenAI fields.
    let mut params: HashMap<String, serde_json::Value> = request
        .extra
        .iter()
        .filter(|(k, v)| super::types::is_forwardable_param(k, v))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if let Some(user) = &request.user {
        params.insert("user".to_string(), serde_json::Value::from(user.clone()));
    }
    if let Some(encoding_format) = request.encoding_format {
        params.insert(
            "encoding_format".to_string(),
            serde_json::Value::from(encoding_format),
        );
    }
    if let Some(dimensions) = request.dimensions {
        params.insert(
            "dimensions".to_string(),
            serde_json::Value::from(dimensions),
        );
    }

    // Call provider through router to support retries/fallbacks and deployment strategies
    match state
        .router
        .execute_with_retries(&model_name, None, |provider| {
            let input = request.input.clone();
            let params_clone = params.clone();
            let provider_name = provider.get_provider_name().to_string();
            state
                .observability
                .observe_attempt(&model_name, &provider_name, async move {
                    provider.embedding(input, params_clone).await
                })
        })
        .await
    {
        Ok((response, route_result)) => {
            let latency_ms = start_time.elapsed().as_millis() as i32;
            let provider_name = route_result.provider.get_provider_name().to_string();

            // Extract usage information from response
            let total_tokens = response
                .get("usage")
                .and_then(|u| u.get("total_tokens"))
                .and_then(|t| t.as_i64())
                .map(|t| t as i32);

            // For embeddings, we typically count all tokens as input tokens
            let input_tokens = total_tokens;
            let output_tokens = None;

            // Calculate cost
            let cost = if let Some(input_tok) = input_tokens {
                state
                    .cost_service
                    .calculator
                    .calculate_cost(&model_name, &provider_name, input_tok as u32, 0, None)
                    .await
                    .ok()
                    .map(|result| result.total_cost)
            } else {
                None
            };

            // Log request to database
            let request_log = RequestLog {
                id: Uuid::new_v4(),
                user_id: user_context.user_id,
                api_key_id: user_context.api_key_id,
                model: model_name.clone(),
                provider: provider_name,
                endpoint: "/v1/embeddings".to_string(),
                method: "POST".to_string(),
                status_code: 200,
                request_body: serde_json::to_string(&request.input).ok(),
                response_body: serde_json::to_string(&response).ok(),
                error_message: None,
                latency_ms,
                input_tokens,
                output_tokens,
                cost,
                created_at: Utc::now(),
            };

            state
                .observability
                .emit(
                    RequestEvent::from_log(&request_log, Operation::Embeddings)
                        .with_user(Some(&user_context))
                        .with_input(request.input.clone())
                        .with_params(&params)
                        .with_response(&response)
                        .with_deployment(Some(route_result.deployment_id.clone())),
                )
                .await;

            let db = state.database.clone();
            tokio::spawn(async move {
                if let Err(err) = db.request_logs().create(request_log).await {
                    tracing::warn!("Failed to log request: {}", err);
                }
            });

            (StatusCode::OK, Json(response)).into_response()
        }
        Err(err) => {
            let error_message = err.to_string();
            let error_status = crate::providers::error::ProviderError::find(&err)
                .and_then(|pe| StatusCode::from_u16(pe.status_code()).ok())
                .unwrap_or_else(|| infer_status_code_from_error(&error_message));
            let latency_ms = start_time.elapsed().as_millis() as i32;

            // Log failed request to database
            let request_log = RequestLog {
                id: Uuid::new_v4(),
                user_id: user_context.user_id,
                api_key_id: user_context.api_key_id,
                model: model_name.clone(),
                provider: "unknown".to_string(),
                endpoint: "/v1/embeddings".to_string(),
                method: "POST".to_string(),
                status_code: error_status.as_u16() as i32,
                request_body: serde_json::to_string(&request.input).ok(),
                response_body: None,
                error_message: Some(error_message.clone()),
                latency_ms,
                input_tokens: None,
                output_tokens: None,
                cost: None,
                created_at: Utc::now(),
            };

            state
                .observability
                .emit(
                    RequestEvent::from_log(&request_log, Operation::Embeddings)
                        .with_user(Some(&user_context))
                        .with_input(request.input.clone())
                        .with_params(&params),
                )
                .await;

            let db = state.database.clone();
            tokio::spawn(async move {
                if let Err(err) = db.request_logs().create(request_log).await {
                    tracing::warn!("Failed to log request: {}", err);
                }
            });

            if let Some(pe) = crate::providers::error::ProviderError::find(&err) {
                return (error_status, Json(pe.openai_error_body())).into_response();
            }
            let error = ErrorResponse::new("embedding_error", error_status.as_str(), error_message);
            (error_status, Json(error)).into_response()
        }
    }
}
