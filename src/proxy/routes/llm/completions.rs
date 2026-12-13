//! Chat completions and legacy text completions handlers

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

use super::types::{ChatCompletionRequest, CompletionRequest};
use super::{extract_user_context, infer_status_code_from_error, resolve_requested_model_name};
use crate::{
    providers::registry::ProviderRegistry,
    proxy::{auth::Permission, database::RequestLog, routes::ErrorResponse, server::AppState},
};

/// Chat completions endpoint
#[utoipa::path(
    post,
    path = "/v1/chat/completions",
    request_body = ChatCompletionRequest,
    responses(
        (status = 200, description = "Chat completion successful", body = super::types::ChatCompletionResponse),
        (status = 401, description = "Unauthorized", body = ErrorResponse),
        (status = 400, description = "Bad request", body = ErrorResponse),
        (status = 429, description = "Rate limit exceeded", body = ErrorResponse)
    ),
    tag = "llm",
    security(
        ("Bearer" = [])
    )
)]
pub async fn chat_completions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<ChatCompletionRequest>,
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
    if !user_context.has_permission(&Permission::ChatCompletions) {
        let error = ErrorResponse::new(
            "insufficient_permissions",
            "FORBIDDEN",
            "Chat completions permission required",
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

    // Find model configuration
    let model_config = state
        .config
        .model_list
        .iter()
        .find(|m| m.model_name == model_name)
        .expect("resolved model must exist");

    // Create provider configuration
    let provider_config = crate::proxy::router::ModelRouter::provider_config_for(model_config);

    // Create provider instance
    let registry = ProviderRegistry::with_defaults();
    let provider = match registry.create_provider(&provider_config) {
        Ok(provider) => provider,
        Err(err) => {
            let error =
                ErrorResponse::new("provider_error", "INTERNAL_SERVER_ERROR", err.to_string());
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response();
        }
    };

    // Convert request parameters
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
    if let Some(stop) = request.stop {
        params.insert("stop".to_string(), stop);
    }
    let is_streaming = request.stream.unwrap_or(false);

    if let Some(stream) = request.stream {
        params.insert("stream".to_string(), serde_json::Value::from(stream));
    }
    if let Some(tools) = request.tools {
        params.insert("tools".to_string(), tools);
    }
    if let Some(tool_choice) = request.tool_choice {
        params.insert("tool_choice".to_string(), tool_choice);
    }

    // Handle streaming requests
    if is_streaming && provider.supports_streaming() {
        match provider
            .chat_completion_stream(request.messages.clone(), params.clone())
            .await
        {
            Ok(Some(response)) => {
                // Create streaming handler
                use crate::streaming::StreamingChatHandler;
                let handler = StreamingChatHandler::new(provider.get_provider_name().to_string());

                match handler
                    .create_streaming_response(
                        response,
                        model_name.clone(),
                        uuid::Uuid::new_v4().to_string(),
                    )
                    .await
                {
                    Ok(sse_response) => {
                        return sse_response;
                    }
                    Err(err) => {
                        tracing::error!("Failed to create streaming response: {}", err);
                        let error_message = format!("Streaming error: {}", err);
                        let status = infer_status_code_from_error(&error_message);
                        let error =
                            ErrorResponse::new("streaming_error", status.as_str(), error_message);
                        return (status, Json(error)).into_response();
                    }
                }
            }
            Ok(None) => {
                // Provider doesn't support streaming, fall back to non-streaming
                tracing::warn!(
                    "Provider {} doesn't support streaming, falling back to non-streaming",
                    provider.get_provider_name()
                );
            }
            Err(err) => {
                tracing::error!("Streaming request failed: {}", err);
                let error_message = format!("Streaming error: {}", err);
                let status = infer_status_code_from_error(&error_message);
                let error = ErrorResponse::new("streaming_error", status.as_str(), error_message);
                return (status, Json(error)).into_response();
            }
        }
    }

    // Call provider (non-streaming or fallback)
    match provider
        .chat_completion(request.messages.clone(), params)
        .await
    {
        Ok(response) => {
            let latency_ms = start_time.elapsed().as_millis() as i32;

            // Extract usage information from response
            let input_tokens = response
                .get("usage")
                .and_then(|u| u.get("prompt_tokens"))
                .and_then(|t| t.as_i64())
                .map(|t| t as i32);
            let output_tokens = response
                .get("usage")
                .and_then(|u| u.get("completion_tokens"))
                .and_then(|t| t.as_i64())
                .map(|t| t as i32);

            // Calculate cost using cost service
            let cost = if let (Some(input_tok), Some(output_tok)) = (input_tokens, output_tokens) {
                state
                    .cost_service
                    .calculator
                    .calculate_cost(
                        &model_name,
                        provider.get_provider_name(),
                        input_tok as u32,
                        output_tok as u32,
                        None,
                    )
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
                provider: provider.get_provider_name().to_string(),
                endpoint: "/v1/chat/completions".to_string(),
                method: "POST".to_string(),
                status_code: 200,
                request_body: serde_json::to_string(&request.messages).ok(),
                response_body: serde_json::to_string(&response).ok(),
                error_message: None,
                latency_ms,
                input_tokens,
                output_tokens,
                cost,
                created_at: Utc::now(),
            };

            // Store log in database (fire and forget to not block response)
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
            let error_status = infer_status_code_from_error(&error_message);
            let latency_ms = start_time.elapsed().as_millis() as i32;

            // Log failed request to database
            let request_log = RequestLog {
                id: Uuid::new_v4(),
                user_id: user_context.user_id,
                api_key_id: user_context.api_key_id,
                model: model_name.clone(),
                provider: provider.get_provider_name().to_string(),
                endpoint: "/v1/chat/completions".to_string(),
                method: "POST".to_string(),
                status_code: error_status.as_u16() as i32,
                request_body: serde_json::to_string(&request.messages).ok(),
                response_body: None,
                error_message: Some(error_message.clone()),
                latency_ms,
                input_tokens: None,
                output_tokens: None,
                cost: None,
                created_at: Utc::now(),
            };

            let db = state.database.clone();
            tokio::spawn(async move {
                if let Err(err) = db.request_logs().create(request_log).await {
                    tracing::warn!("Failed to log request: {}", err);
                }
            });

            let error =
                ErrorResponse::new("completion_error", error_status.as_str(), error_message);
            (error_status, Json(error)).into_response()
        }
    }
}

/// Legacy text completions endpoint (non-chat format)
#[utoipa::path(
    post,
    path = "/v1/completions",
    request_body = CompletionRequest,
    responses(
        (status = 200, description = "Completion successful", body = super::types::CompletionResponse),
        (status = 401, description = "Unauthorized", body = ErrorResponse),
        (status = 400, description = "Bad request", body = ErrorResponse),
        (status = 429, description = "Rate limit exceeded", body = ErrorResponse)
    ),
    tag = "llm",
    security(
        ("Bearer" = [])
    )
)]
pub async fn completions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(mut request): Json<CompletionRequest>,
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

    // Check permissions (use ChatCompletions permission for text completions too)
    if !user_context.has_permission(&Permission::ChatCompletions) {
        let error = ErrorResponse::new(
            "insufficient_permissions",
            "FORBIDDEN",
            "Completions permission required",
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

    // Guardrails: pre_call blocks or masks the prompt; during_call runs alongside the
    // provider call.
    let requested_guardrails = crate::proxy::guardrails::manager::requested_guardrails(
        &serde_json::json!({"guardrails": request.guardrails, "metadata": request.metadata}),
    );
    let guardrail_context = crate::proxy::guardrails::GuardrailContext {
        user_id: user_context.user_id.map(|u| u.to_string()),
        api_key_id: user_context.api_key_id.map(|k| k.to_string()),
        model: Some(model_name.clone()),
        ..Default::default()
    };
    if let Err(blocked) = state
        .guardrail_manager
        .pre_call_prompt(
            &requested_guardrails,
            &mut request.prompt,
            &guardrail_context,
        )
        .await
    {
        return blocked.into_response();
    }
    let prompt_texts = crate::proxy::guardrails::text::prompt_texts(&request.prompt);
    let mut during_call = state.guardrail_manager.spawn_during_call(
        &requested_guardrails,
        prompt_texts.clone(),
        &guardrail_context,
    );

    // Convert request parameters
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
    if let Some(stop) = request.stop.clone() {
        params.insert("stop".to_string(), stop);
    }
    if let Some(n) = request.n {
        params.insert("n".to_string(), serde_json::Value::from(n));
    }
    if let Some(logprobs) = request.logprobs {
        params.insert("logprobs".to_string(), serde_json::Value::from(logprobs));
    }
    if let Some(echo) = request.echo {
        params.insert("echo".to_string(), serde_json::Value::from(echo));
    }
    if let Some(best_of) = request.best_of {
        params.insert("best_of".to_string(), serde_json::Value::from(best_of));
    }
    if let Some(suffix) = request.suffix.clone() {
        params.insert("suffix".to_string(), serde_json::Value::from(suffix));
    }
    if let Some(user) = request.user.clone() {
        params.insert("user".to_string(), serde_json::Value::from(user));
    }

    // Call provider through router to support retries/fallbacks and deployment strategies
    match state
        .router
        .execute_with_retries(&model_name, None, |provider| {
            let prompt = request.prompt.clone();
            let params_clone = params.clone();
            let provider_name = provider.get_provider_name().to_string();
            state
                .observability
                .observe_attempt(&model_name, &provider_name, async move {
                    provider.text_completion(prompt, params_clone).await
                })
        })
        .await
    {
        Ok((mut response, route_result)) => {
            if let Err(blocked) =
                crate::proxy::guardrails::GuardrailManager::finish_during_call(during_call.take())
                    .await
            {
                return blocked.into_response();
            }
            if let Err(blocked) = state
                .guardrail_manager
                .post_call_response(&requested_guardrails, &mut response, &guardrail_context)
                .await
            {
                return blocked.into_response();
            }
            state.guardrail_manager.spawn_logging_only(
                &requested_guardrails,
                prompt_texts,
                crate::proxy::guardrails::text::response_texts(&response),
                &guardrail_context,
            );
            let latency_ms = start_time.elapsed().as_millis() as i32;
            let provider_name = route_result.provider.get_provider_name().to_string();

            // Extract usage information from response
            let input_tokens = response
                .get("usage")
                .and_then(|u| u.get("prompt_tokens"))
                .and_then(|t| t.as_i64())
                .map(|t| t as i32);
            let output_tokens = response
                .get("usage")
                .and_then(|u| u.get("completion_tokens"))
                .and_then(|t| t.as_i64())
                .map(|t| t as i32);

            // Calculate cost using cost service
            let cost = if let (Some(input_tok), Some(output_tok)) = (input_tokens, output_tokens) {
                state
                    .cost_service
                    .calculator
                    .calculate_cost(
                        &model_name,
                        &provider_name,
                        input_tok as u32,
                        output_tok as u32,
                        None,
                    )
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
                endpoint: "/v1/completions".to_string(),
                method: "POST".to_string(),
                status_code: 200,
                request_body: serde_json::to_string(&request.prompt).ok(),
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
                    RequestEvent::from_log(&request_log, Operation::TextCompletion)
                        .with_user(Some(&user_context))
                        .with_input(request.prompt.clone())
                        .with_params(&params)
                        .with_response(&response)
                        .with_deployment(Some(route_result.deployment_id.clone())),
                )
                .await;

            // Store log in database (fire and forget to not block response)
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
            let error_status = infer_status_code_from_error(&error_message);
            let latency_ms = start_time.elapsed().as_millis() as i32;

            // Log failed request to database
            let request_log = RequestLog {
                id: Uuid::new_v4(),
                user_id: user_context.user_id,
                api_key_id: user_context.api_key_id,
                model: model_name.clone(),
                provider: "unknown".to_string(),
                endpoint: "/v1/completions".to_string(),
                method: "POST".to_string(),
                status_code: error_status.as_u16() as i32,
                request_body: serde_json::to_string(&request.prompt).ok(),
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
                    RequestEvent::from_log(&request_log, Operation::TextCompletion)
                        .with_user(Some(&user_context))
                        .with_input(request.prompt.clone())
                        .with_params(&params),
                )
                .await;

            let db = state.database.clone();
            tokio::spawn(async move {
                if let Err(err) = db.request_logs().create(request_log).await {
                    tracing::warn!("Failed to log request: {}", err);
                }
            });

            let error =
                ErrorResponse::new("completion_error", error_status.as_str(), error_message);
            (error_status, Json(error)).into_response()
        }
    }
}
