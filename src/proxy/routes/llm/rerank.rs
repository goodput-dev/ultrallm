//! Rerank endpoint handler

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

use super::types::RerankRequest;
use super::{extract_user_context, infer_status_code_from_error, resolve_requested_model_name};
use crate::proxy::{
    auth::Permission, database::RequestLog, routes::ErrorResponse, server::AppState,
};

/// Rerank endpoint (LiteLLM/Cohere compatible)
///
/// Reranks documents based on their relevance to a query.
/// Commonly used in RAG pipelines to improve retrieval quality.
#[utoipa::path(
    post,
    path = "/v1/rerank",
    request_body = RerankRequest,
    responses(
        (status = 200, description = "Rerank successful", body = super::types::RerankResponse),
        (status = 401, description = "Unauthorized", body = ErrorResponse),
        (status = 400, description = "Bad request", body = ErrorResponse)
    ),
    tag = "llm",
    security(
        ("Bearer" = [])
    )
)]
pub async fn rerank(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<RerankRequest>,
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

    // Check permissions (use Embeddings permission since reranking is similar)
    if !user_context.has_permission(&Permission::Embeddings) {
        let error = ErrorResponse::new(
            "insufficient_permissions",
            "FORBIDDEN",
            "Rerank permission required (embeddings scope)",
        );
        return (StatusCode::FORBIDDEN, Json(error)).into_response();
    }

    // Get model (with default from config if not specified) and resolve aliases
    let requested_model_name = request.get_model(&state);
    let model_name = match resolve_requested_model_name(&state, &requested_model_name) {
        Some(name) => name,
        None => {
            // If model not found in config, use the requested model directly
            // This allows using rerank models even without config entries
            requested_model_name.clone()
        }
    };

    // Build parameters: every forwardable client key plus the named fields.
    let mut params: HashMap<String, serde_json::Value> = request
        .extra
        .iter()
        .filter(|(k, v)| super::types::is_forwardable_param(k, v))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if let Some(top_n) = request.top_n {
        params.insert("top_n".to_string(), serde_json::Value::from(top_n));
    }
    if let Some(return_documents) = request.return_documents {
        params.insert(
            "return_documents".to_string(),
            serde_json::Value::from(return_documents),
        );
    }
    if let Some(max_chunks) = request.max_chunks_per_doc {
        params.insert(
            "max_chunks_per_doc".to_string(),
            serde_json::Value::from(max_chunks),
        );
    }

    // Call provider through router
    match state
        .router
        .execute_with_retries(&model_name, None, |provider| {
            let query = request.query.clone();
            let documents = request.documents.clone();
            let params_clone = params.clone();
            let provider_name = provider.get_provider_name().to_string();
            state
                .observability
                .observe_attempt(&model_name, &provider_name, async move {
                    provider.rerank(query, documents, params_clone).await
                })
        })
        .await
    {
        Ok((response, route_result)) => {
            let latency_ms = start_time.elapsed().as_millis() as i32;
            let provider_name = route_result.provider.get_provider_name().to_string();

            // Log request to database
            let request_log = RequestLog {
                id: Uuid::new_v4(),
                user_id: user_context.user_id,
                api_key_id: user_context.api_key_id,
                model: model_name.clone(),
                provider: provider_name,
                endpoint: "/v1/rerank".to_string(),
                method: "POST".to_string(),
                status_code: 200,
                request_body: serde_json::to_string(&serde_json::json!({
                    "query": request.query,
                    "documents_count": request.documents.len()
                }))
                .ok(),
                response_body: serde_json::to_string(&response).ok(),
                error_message: None,
                latency_ms,
                input_tokens: None,
                output_tokens: None,
                cost: None, // Reranking cost tracking could be added later
                created_at: Utc::now(),
            };

            state
                .observability
                .emit(
                    RequestEvent::from_log(&request_log, Operation::Rerank)
                        .with_user(Some(&user_context))
                        .with_input(serde_json::json!({ "query": request.query }))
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
                endpoint: "/v1/rerank".to_string(),
                method: "POST".to_string(),
                status_code: error_status.as_u16() as i32,
                request_body: serde_json::to_string(&serde_json::json!({
                    "query": request.query,
                    "documents_count": request.documents.len()
                }))
                .ok(),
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
                    RequestEvent::from_log(&request_log, Operation::Rerank)
                        .with_user(Some(&user_context))
                        .with_input(serde_json::json!({ "query": request.query }))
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
            let error = ErrorResponse::new("rerank_error", error_status.as_str(), error_message);
            (error_status, Json(error)).into_response()
        }
    }
}
