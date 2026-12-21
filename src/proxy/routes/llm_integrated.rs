//! Integrated LLM routes with routing, caching, budgets, and webhooks
//!
//! This is a complete rewrite of the chat_completions endpoint with all features integrated.
#![allow(clippy::too_many_arguments)]

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json},
};
use chrono::Utc;
use serde_json::Value;
use std::fmt;
use std::time::{Instant, SystemTime};
use uuid::Uuid;

use crate::plugins::context::{CostInfo, PluginRequest, PluginResponse};
use crate::plugins::hooks::{HookResult, PluginHook};
use crate::plugins::PluginContext;
use crate::proxy::{
    auth::{Permission, UserContext},
    cache::{CacheControl, CachedResponse, ChatCacheRequest, TokenUsage as CacheTokenUsage},
    callbacks::{
        CallbackContext, CallbackRequestData, CallbackResponseData, CallbackStatus, TokenUsage,
    },
    database::RequestLog,
    guardrails::{text as guardrail_text, GuardrailContext, GuardrailManager},
    observability::{stream::tap_sse_response, Operation, RequestEvent},
    routes::{ChatCompletionRequest, ErrorResponse},
    server::AppState,
};
use crate::webhooks::{WebhookEvent, WebhookMetadata};

#[derive(Debug)]
struct StreamingNotSupportedError;

impl fmt::Display for StreamingNotSupportedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Streaming is not supported by the selected provider")
    }
}

impl std::error::Error for StreamingNotSupportedError {}

/// Integrated chat completions endpoint with all features
pub async fn chat_completions_integrated(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<ChatCompletionRequest>,
) -> impl IntoResponse {
    let start_time = Instant::now();
    let request_id = Uuid::new_v4();

    // Extract fields to avoid borrow issues
    // Use get_model() to apply default model from config if not specified
    let mut model_name = request.get_model(&state);
    let mut messages = request.messages.clone();
    let requested_guardrails = crate::proxy::guardrails::manager::requested_guardrails(
        &serde_json::json!({"guardrails": request.guardrails, "metadata": request.metadata}),
    );
    let mut route_options = crate::proxy::router::RouteOptions {
        tags: crate::proxy::router::tags::request_tags(
            &headers,
            &serde_json::json!({"tags": request.extra.get("tags"), "metadata": request.metadata}),
        ),
        ..Default::default()
    };

    // 1. AUTHENTICATION
    let user_context = match extract_user_context(&state, &headers).await {
        Ok(Some(context)) => context,
        Ok(None) => {
            return create_error_response(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "Authentication required",
            );
        }
        Err(err) => {
            return create_error_response(StatusCode::UNAUTHORIZED, "auth_error", &err.to_string());
        }
    };

    let is_streaming = request.stream.unwrap_or(false);
    let params = build_request_params(&request);

    let mut plugin_context = PluginContext::new(
        PluginRequest {
            model: model_name.clone(),
            messages: messages.clone(),
            params: params.clone(),
            stream: is_streaming,
            headers: headers_to_map(&headers),
        },
        user_context.user_id,
        user_context.api_key_id,
    );

    plugin_context = match invoke_plugin_hook(
        &state.plugin_manager,
        PluginHook::OnRequest,
        plugin_context,
    )
    .await
    {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };

    // 2. AUTHORIZATION - Check permissions
    if !user_context.has_permission(&Permission::ChatCompletions) {
        return create_error_response(
            StatusCode::FORBIDDEN,
            "insufficient_permissions",
            "Chat completions permission required",
        );
    }

    // 2.2 AUTO-ROUTING: a router alias becomes the matched route's model.
    let route_match = crate::proxy::pipeline::stages::resolve_route(
        &state,
        &mut model_name,
        &mut route_options,
        &headers,
        &messages,
        &params,
        &request.metadata.clone().unwrap_or_default(),
        Some(&user_context),
    )
    .await;

    // 2.5 INPUT GUARDRAILS (pre_call: block or mask the messages sent upstream;
    // during_call: started now, awaited before anything is returned)
    let guardrail_context = GuardrailContext {
        user_id: user_context.user_id.map(|u| u.to_string()),
        api_key_id: user_context.api_key_id.map(|k| k.to_string()),
        model: Some(model_name.clone()),
        is_output: false,
        ..Default::default()
    };
    if let Err(blocked) = state
        .guardrail_manager
        .pre_call_messages(&requested_guardrails, &mut messages, &guardrail_context)
        .await
    {
        tracing::warn!(
            "Request blocked by guardrail: request_id={}, guardrail={}",
            request_id,
            blocked.guardrail
        );
        plugin_context.response = Some(PluginResponse {
            data: blocked.body(),
            status_code: blocked.status,
            headers: std::collections::HashMap::new(),
            latency_ms: start_time.elapsed().as_millis() as i64,
        });
        fire_plugin_hook(
            &state.plugin_manager,
            PluginHook::OnError,
            plugin_context.clone(),
        )
        .await;
        fire_plugin_hook(
            &state.plugin_manager,
            PluginHook::OnComplete,
            plugin_context.clone(),
        )
        .await;
        return blocked.into_response();
    }
    let mut during_call = state.guardrail_manager.spawn_during_call(
        &requested_guardrails,
        guardrail_text::message_texts(&messages),
        &guardrail_context,
    );

    // 4. BUDGET ENFORCEMENT
    // Estimate cost for budget check
    let estimated_input_tokens = estimate_tokens(&messages);
    // Pre-request cost estimate from the model cost map, priced by the deployments of
    // the requested model group (refined with actual usage after the response).
    let estimated_cost = state.cost_service.estimate_request_cost(
        state.router.models(),
        &model_name,
        estimated_input_tokens as u64,
        request.max_tokens.map(u64::from),
    );

    // Check user budget
    match state
        .cost_service
        .budget_manager
        .check_budget(
            user_context.user_id,
            user_context.api_key_id,
            estimated_cost,
        )
        .await
    {
        Ok(true) => {}
        Ok(false) => {
            plugin_context.response = Some(PluginResponse {
                data: serde_json::json!({"error": "Budget limit exceeded"}),
                status_code: StatusCode::PAYMENT_REQUIRED.as_u16(),
                headers: std::collections::HashMap::new(),
                latency_ms: start_time.elapsed().as_millis() as i64,
            });

            fire_plugin_hook(
                &state.plugin_manager,
                PluginHook::OnError,
                plugin_context.clone(),
            )
            .await;

            tracing::warn!(
                "Budget limit exceeded for user={:?}, model={}",
                user_context.user_id,
                model_name
            );

            trigger_webhook(
                &state,
                WebhookEvent::BudgetExceeded,
                serde_json::json!({
                    "user_id": user_context.user_id,
                    "model": model_name,
                    "estimated_cost": estimated_cost,
                }),
                user_context.user_id,
                Some(model_name.clone()),
            )
            .await;

            fire_plugin_hook(
                &state.plugin_manager,
                PluginHook::OnComplete,
                plugin_context.clone(),
            )
            .await;

            return create_error_response(
                StatusCode::PAYMENT_REQUIRED,
                "budget_exceeded",
                "Budget limit exceeded for this user or API key",
            );
        }
        Err(err) => {
            plugin_context.response = Some(PluginResponse {
                data: serde_json::json!({"error": err.to_string()}),
                status_code: StatusCode::INTERNAL_SERVER_ERROR.as_u16(),
                headers: std::collections::HashMap::new(),
                latency_ms: start_time.elapsed().as_millis() as i64,
            });

            tracing::error!(
                "Budget check failed for user={:?}, model={}: {}",
                user_context.user_id,
                model_name,
                err
            );

            fire_plugin_hook(
                &state.plugin_manager,
                PluginHook::OnError,
                plugin_context.clone(),
            )
            .await;
            fire_plugin_hook(
                &state.plugin_manager,
                PluginHook::OnComplete,
                plugin_context.clone(),
            )
            .await;

            return create_error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "budget_check_failed",
                "Unable to verify spending budget at this time",
            );
        }
    }

    // 4.5 CACHE LOOKUP (after the budget check, like the pipeline). Streaming requests
    // share entries with non-streaming ones; a hit is replayed as an SSE stream.
    let cache_lookup = match &state.cache_manager {
        Some(cache_manager) => {
            let (no_cache, no_store, ttl) =
                crate::proxy::pipeline::context::parse_cache_control_headers(&headers);
            let mut control = CacheControl::from_header_parts(no_cache, no_store, ttl);
            if let Some(cache) = &request.cache {
                control.apply_body(cache);
            }
            cache_manager
                .lookup_chat(ChatCacheRequest {
                    model: &model_name,
                    messages: &messages,
                    params: &params,
                    user: Some(&user_context),
                    control: &control,
                })
                .await
        }
        None => None,
    };
    if let Some(hit) = cache_lookup.as_ref().and_then(|l| l.hit.clone()) {
        tracing::info!(
            "Cache hit for request_id={}, model={}, streaming={}",
            request_id,
            model_name,
            is_streaming
        );
        let cached = hit.response.clone();

        plugin_context.response = Some(PluginResponse {
            data: cached.response.clone(),
            status_code: StatusCode::OK.as_u16(),
            headers: std::collections::HashMap::new(),
            latency_ms: start_time.elapsed().as_millis() as i64,
        });
        plugin_context = match invoke_plugin_hook(
            &state.plugin_manager,
            PluginHook::OnResponse,
            plugin_context,
        )
        .await
        {
            Ok(ctx) => ctx,
            Err(response) => return response,
        };
        fire_plugin_hook(
            &state.plugin_manager,
            PluginHook::OnComplete,
            plugin_context.clone(),
        )
        .await;

        // Log the cached response (nothing was spent upstream).
        log_request(
            &state,
            &user_context,
            &request,
            &model_name,
            &cached.provider,
            Some(&cached.response),
            None,
            start_time.elapsed().as_millis() as i32,
            cached.tokens.as_ref().map(|t| t.input_tokens as i32),
            cached.tokens.as_ref().map(|t| t.output_tokens as i32),
            Some(0.0),
            200,
        )
        .await;

        let mut response = if is_streaming {
            let include_usage = params
                .get("stream_options")
                .and_then(|o| o.get("include_usage"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            crate::streaming::sse_from_chunks(crate::proxy::cache::stream::completion_to_chunks(
                &cached.response,
                include_usage,
            ))
        } else {
            (StatusCode::OK, Json(cached.response.clone())).into_response()
        };
        set_cache_key_header(&mut response, &hit.key);
        return response;
    }

    // 5. PREPARE REQUEST PARAMETERS (already collected in `params`)

    // 5.5 FIRE CALLBACK ON_REQUEST_START
    let trace_id = request_id.to_string();
    let span_id = Uuid::new_v4().to_string();
    let callback_context = CallbackContext {
        trace_id: trace_id.clone(),
        span_id: span_id.clone(),
        parent_span_id: None,
        user_id: user_context.user_id.map(|u| u.to_string()),
        api_key_id: user_context.api_key_id.map(|k| k.to_string()),
        model: model_name.clone(),
        provider: String::new(), // Will be set after routing
        start_time: chrono::Utc::now().timestamp_millis(),
        metadata: crate::proxy::router::callback_metadata(route_match.as_ref(), &route_options),
        tags: route_options.tags.clone(),
    };

    let callback_request_data = CallbackRequestData {
        messages: messages.clone(),
        params: params.clone(),
        estimated_prompt_tokens: Some(estimated_input_tokens as u64),
    };

    if let Some(callback_manager) = &state.callback_manager {
        callback_manager
            .on_request_start(&callback_context, &callback_request_data)
            .await;
    }

    // 6. HANDLE STREAMING REQUESTS
    if is_streaming {
        use crate::streaming::StreamingChatHandler;

        let streaming_attempt = state
            .router
            .execute_with_options(
                &model_name,
                Some(estimated_input_tokens),
                &route_options,
                |provider| {
                    let messages_clone = messages.clone();
                    let params_clone = params.clone();
                    async move {
                        if !provider.supports_streaming() {
                            return Err(StreamingNotSupportedError.into());
                        }

                        match provider
                            .chat_completion_stream(messages_clone, params_clone)
                            .await?
                        {
                            Some(response) => Ok(response),
                            None => Err(StreamingNotSupportedError.into()),
                        }
                    }
                },
            )
            .await;

        match streaming_attempt {
            Ok((response, route_result)) => {
                // during_call guardrails must pass before any streamed byte is returned.
                // post_call guardrails do not run on streaming responses.
                if let Err(blocked) = GuardrailManager::finish_during_call(during_call.take()).await
                {
                    return blocked.into_response();
                }
                state.guardrail_manager.spawn_logging_only(
                    &requested_guardrails,
                    guardrail_text::message_texts(&messages),
                    Vec::new(),
                    &guardrail_context,
                );
                let provider_name = route_result.provider.get_provider_name().to_string();
                let handler = StreamingChatHandler::new(provider_name.clone());

                // Store the finished stream in the cache, rebuilt as a chat completion.
                let collector = match (&state.cache_manager, &cache_lookup) {
                    (Some(cache_manager), Some(lookup)) if lookup.store_allowed => {
                        let (tx, rx) = tokio::sync::oneshot::channel::<Vec<Value>>();
                        let cache_manager = cache_manager.clone();
                        let lookup = lookup.clone();
                        let model = model_name.clone();
                        let provider = provider_name.clone();
                        tokio::spawn(async move {
                            let Ok(chunks) = rx.await else {
                                return;
                            };
                            let Some(completion) =
                                crate::proxy::cache::stream::chunks_to_completion(&chunks)
                            else {
                                tracing::debug!("stream did not finish cleanly; not cached");
                                return;
                            };
                            let tokens = completion.get("usage").and_then(|u| {
                                Some(CacheTokenUsage {
                                    input_tokens: u.get("prompt_tokens")?.as_u64()? as u32,
                                    output_tokens: u.get("completion_tokens")?.as_u64()? as u32,
                                    total_tokens: u.get("total_tokens")?.as_u64()? as u32,
                                })
                            });
                            cache_manager
                                .store_chat(
                                    &lookup,
                                    CachedResponse {
                                        response: completion,
                                        cached_at: Utc::now(),
                                        model,
                                        provider,
                                        cost: None,
                                        tokens,
                                    },
                                )
                                .await;
                        });
                        Some(tx)
                    }
                    _ => None,
                };

                match handler
                    .create_streaming_response_with_collector(
                        response,
                        model_name.clone(),
                        request_id.to_string(),
                        collector,
                    )
                    .await
                {
                    Ok(mut sse_response) => {
                        if let Some(lookup) = &cache_lookup {
                            set_cache_key_header(&mut sse_response, &lookup.key);
                        }
                        crate::proxy::pipeline::stages::add_route_headers(
                            &mut sse_response,
                            route_match.as_ref(),
                            &route_options,
                        );
                        trigger_webhook(
                            &state,
                            WebhookEvent::StreamingStarted,
                            serde_json::json!({ "model": model_name }),
                            user_context.user_id,
                            Some(model_name.clone()),
                        )
                        .await;

                        plugin_context.response = Some(PluginResponse {
                            data: serde_json::json!({"streaming": true}),
                            status_code: StatusCode::OK.as_u16(),
                            headers: std::collections::HashMap::new(),
                            latency_ms: start_time.elapsed().as_millis() as i64,
                        });
                        plugin_context = match invoke_plugin_hook(
                            &state.plugin_manager,
                            PluginHook::OnResponse,
                            plugin_context,
                        )
                        .await
                        {
                            Ok(ctx) => ctx,
                            Err(response) => return response,
                        };
                        fire_plugin_hook(
                            &state.plugin_manager,
                            PluginHook::OnComplete,
                            plugin_context.clone(),
                        )
                        .await;

                        // Completed from the stream itself (usage, model, TTFT) when it ends.
                        let mut event =
                            RequestEvent::new(Operation::Chat, "/v1/chat/completions", &model_name)
                                .with_user(Some(&user_context))
                                .with_input(messages.clone())
                                .with_params(&params)
                                .with_deployment(Some(route_result.deployment_id.clone()));
                        event.request_id = request_id.to_string();
                        event.tags = route_options.tags.clone();
                        event.route = route_match.clone();
                        event.affinity = route_options.affinity();
                        event.provider = Some(provider_name.clone());
                        event.start_time = SystemTime::now()
                            .checked_sub(start_time.elapsed())
                            .unwrap_or_else(SystemTime::now);
                        let deployment = state
                            .router
                            .models()
                            .iter()
                            .find(|d| {
                                crate::proxy::router::ModelRouter::deployment_id_of(d)
                                    == route_result.deployment_id
                            })
                            .cloned();
                        return tap_sse_response(
                            sse_response,
                            state.observability.clone(),
                            Some(state.cost_service.clone()),
                            deployment,
                            event,
                            start_time,
                        );
                    }
                    Err(err) => {
                        tracing::error!("Failed to create streaming response: {}", err);
                        return create_error_response(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            "streaming_error",
                            &format!("Streaming error: {}", err),
                        );
                    }
                }
            }
            Err(err) => {
                if err.downcast_ref::<StreamingNotSupportedError>().is_some() {
                    tracing::warn!(
                        "No streaming-capable provider available for model {}, falling back to standard response",
                        model_name
                    );
                } else {
                    tracing::error!("Streaming request failed: {}", err);

                    let mut event =
                        RequestEvent::new(Operation::Chat, "/v1/chat/completions", &model_name)
                            .with_user(Some(&user_context))
                            .with_input(messages.clone())
                            .with_params(&params);
                    event.request_id = request_id.to_string();
                    event.tags = route_options.tags.clone();
                    event.route = route_match.clone();
                    event.affinity = route_options.affinity();
                    event.stream = true;
                    event.start_time = SystemTime::now()
                        .checked_sub(start_time.elapsed())
                        .unwrap_or_else(SystemTime::now);
                    event.status_code = 500;
                    event.error = Some(err.to_string());
                    state.observability.emit(event).await;

                    plugin_context.response = Some(PluginResponse {
                        data: serde_json::json!({"error": err.to_string()}),
                        status_code: provider_error_status(&err).as_u16(),
                        headers: std::collections::HashMap::new(),
                        latency_ms: start_time.elapsed().as_millis() as i64,
                    });
                    fire_plugin_hook(
                        &state.plugin_manager,
                        PluginHook::OnError,
                        plugin_context.clone(),
                    )
                    .await;
                    fire_plugin_hook(
                        &state.plugin_manager,
                        PluginHook::OnComplete,
                        plugin_context.clone(),
                    )
                    .await;

                    trigger_webhook(
                        &state,
                        WebhookEvent::RequestFailed,
                        serde_json::json!({
                            "model": model_name,
                            "error": err.to_string(),
                        }),
                        user_context.user_id,
                        Some(model_name.clone()),
                    )
                    .await;

                    return provider_error_response(&err, "streaming_error");
                }
            }
        }
    }

    // 8. EXECUTE REQUEST with retries and fallbacks via router
    let response_result = state
        .router
        .execute_with_options(
            &model_name,
            Some(estimated_input_tokens),
            &route_options,
            |provider| {
                let messages_clone = messages.clone();
                let params_clone = params.clone();
                let provider_name = provider.get_provider_name().to_string();
                state
                    .observability
                    .observe_attempt(&model_name, &provider_name, async move {
                        provider.chat_completion(messages_clone, params_clone).await
                    })
            },
        )
        .await;

    match response_result {
        Ok((mut response, route_result)) => {
            if let Err(blocked) = GuardrailManager::finish_during_call(during_call.take()).await {
                return blocked.into_response();
            }
            let latency_ms = start_time.elapsed().as_millis() as i32;
            let provider_name = route_result.provider.get_provider_name().to_string();

            // Extract usage information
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

            // 9. CALCULATE ACTUAL COST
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

            // 10. UPDATE BUDGET USAGE
            if let Some(cost_val) = cost {
                if let Err(err) = state
                    .cost_service
                    .budget_manager
                    .update_usage(user_context.user_id, user_context.api_key_id, cost_val)
                    .await
                {
                    tracing::warn!("Failed to update budget usage: {}", err);
                }
            }

            // 11. CACHE RESPONSE
            if let (Some(cache_manager), Some(lookup)) = (&state.cache_manager, &cache_lookup) {
                cache_manager
                    .store_chat(
                        lookup,
                        CachedResponse {
                            response: response.clone(),
                            cached_at: Utc::now(),
                            model: model_name.clone(),
                            provider: provider_name.clone(),
                            cost,
                            tokens: match (input_tokens, output_tokens) {
                                (Some(input), Some(output)) => Some(CacheTokenUsage {
                                    input_tokens: input.max(0) as u32,
                                    output_tokens: output.max(0) as u32,
                                    total_tokens: (input.max(0) + output.max(0)) as u32,
                                }),
                                _ => None,
                            },
                        },
                    )
                    .await;
            }
            plugin_context.response = Some(PluginResponse {
                data: response.clone(),
                status_code: StatusCode::OK.as_u16(),
                headers: std::collections::HashMap::new(),
                latency_ms: latency_ms as i64,
            });
            if let Some(cost_val) = cost {
                if let (Some(input_tok), Some(output_tok)) = (input_tokens, output_tokens) {
                    plugin_context.cost = Some(CostInfo {
                        input_tokens: input_tok.max(0) as u32,
                        output_tokens: output_tok.max(0) as u32,
                        total_cost: cost_val,
                        input_cost: cost_val,
                        output_cost: 0.0,
                        provider: provider_name.clone(),
                    });
                }
            }
            plugin_context = match invoke_plugin_hook(
                &state.plugin_manager,
                PluginHook::OnResponse,
                plugin_context,
            )
            .await
            {
                Ok(ctx) => ctx,
                Err(response) => return response,
            };
            fire_plugin_hook(
                &state.plugin_manager,
                PluginHook::OnComplete,
                plugin_context.clone(),
            )
            .await;

            // 11.5 OUTPUT GUARDRAILS (post_call: block, or mask the returned text)
            if let Err(blocked) = state
                .guardrail_manager
                .post_call_response(&requested_guardrails, &mut response, &guardrail_context)
                .await
            {
                tracing::warn!(
                    "Response blocked by output guardrail: request_id={}, guardrail={}",
                    request_id,
                    blocked.guardrail
                );
                if let Some(callback_manager) = &state.callback_manager {
                    let mut ctx = callback_context.clone();
                    ctx.provider = provider_name.clone();
                    callback_manager.on_error(&ctx, &blocked.message).await;
                }
                return blocked.into_response();
            }
            state.guardrail_manager.spawn_logging_only(
                &requested_guardrails,
                guardrail_text::message_texts(&messages),
                guardrail_text::response_texts(&response),
                &guardrail_context,
            );

            // 11.6 FIRE CALLBACK ON_REQUEST_END
            if let Some(callback_manager) = &state.callback_manager {
                let mut ctx = callback_context.clone();
                ctx.provider = provider_name.clone();

                let callback_response = CallbackResponseData {
                    content: extract_output_text(&response),
                    tool_calls: response
                        .get("choices")
                        .and_then(|c| c.as_array())
                        .and_then(|arr| arr.first())
                        .and_then(|choice| choice.get("message"))
                        .and_then(|msg| msg.get("tool_calls"))
                        .cloned(),
                    usage: if let (Some(inp), Some(out)) = (input_tokens, output_tokens) {
                        Some(TokenUsage {
                            prompt_tokens: inp.max(0) as u64,
                            completion_tokens: out.max(0) as u64,
                            total_tokens: (inp.max(0) + out.max(0)) as u64,
                        })
                    } else {
                        None
                    },
                    latency_ms: latency_ms as u64,
                    status: CallbackStatus::Success,
                    error: None,
                };

                callback_manager
                    .on_request_end(&ctx, &callback_request_data, &callback_response)
                    .await;
            }

            // 12. LOG REQUEST
            log_request(
                &state,
                &user_context,
                &request,
                &model_name,
                &provider_name,
                Some(&response),
                None,
                latency_ms,
                input_tokens,
                output_tokens,
                cost,
                200,
            )
            .await;

            // 13. TRIGGER SUCCESS WEBHOOK
            trigger_webhook(
                &state,
                WebhookEvent::RequestCompleted,
                serde_json::json!({
                    "model": model_name,
                    "tokens_used": input_tokens.unwrap_or(0) + output_tokens.unwrap_or(0),
                    "cost": cost.unwrap_or(0.0),
                    "latency_ms": latency_ms,
                }),
                user_context.user_id,
                Some(model_name.clone()),
            )
            .await;

            let mut resp = (StatusCode::OK, Json(response)).into_response();
            crate::proxy::pipeline::stages::add_route_headers(
                &mut resp,
                route_match.as_ref(),
                &route_options,
            );
            resp
        }
        Err(err) => {
            let error_message = err.to_string();
            let error_status = provider_error_status(&err);
            let latency_ms = start_time.elapsed().as_millis() as i32;
            plugin_context.response = Some(PluginResponse {
                data: serde_json::json!({"error": error_message}),
                status_code: error_status.as_u16(),
                headers: std::collections::HashMap::new(),
                latency_ms: latency_ms as i64,
            });
            fire_plugin_hook(
                &state.plugin_manager,
                PluginHook::OnError,
                plugin_context.clone(),
            )
            .await;
            fire_plugin_hook(
                &state.plugin_manager,
                PluginHook::OnComplete,
                plugin_context.clone(),
            )
            .await;

            tracing::error!(
                "Request failed after all retries: request_id={}, model={}, error={}",
                request_id,
                model_name,
                error_message
            );

            // Log failed request
            log_request(
                &state,
                &user_context,
                &request,
                &model_name,
                "unknown",
                None,
                Some(&error_message),
                latency_ms,
                None,
                None,
                None,
                error_status.as_u16() as i32,
            )
            .await;

            // Trigger failure webhook
            trigger_webhook(
                &state,
                WebhookEvent::RequestFailed,
                serde_json::json!({
                    "model": model_name,
                    "error": error_message,
                    "latency_ms": latency_ms,
                }),
                user_context.user_id,
                Some(model_name.clone()),
            )
            .await;

            provider_error_response(&err, "completion_error")
        }
    }
}

/// Helper: Extract user context from headers
async fn extract_user_context(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<Option<UserContext>, crate::proxy::auth::AuthError> {
    let auth_header = headers.get("authorization").and_then(|h| h.to_str().ok());

    match state.auth_service.authenticate_request(auth_header).await? {
        crate::proxy::auth::AuthResult::User(user) => Ok(Some(UserContext::from_user(&user))),
        crate::proxy::auth::AuthResult::ApiKey(api_key, user) => {
            Ok(Some(UserContext::from_api_key(&api_key, user.as_ref())?))
        }
        crate::proxy::auth::AuthResult::MasterKey => Ok(Some(UserContext::from_master_key())),
        crate::proxy::auth::AuthResult::None => Ok(None),
        crate::proxy::auth::AuthResult::Failed(_msg) => {
            Err(crate::proxy::auth::AuthError::InvalidCredentials)
        }
    }
}

/// Helper: Create error response
fn create_error_response(
    status: StatusCode,
    error_code: &str,
    message: &str,
) -> axum::response::Response {
    let error = ErrorResponse::new(error_code, error_code.to_uppercase(), message);
    (status, Json(error)).into_response()
}

/// HTTP status for a failed provider call: the typed upstream status when
/// the error is a `ProviderError`, else a `status NNN` found in the message,
/// else 500.
fn provider_error_status(err: &anyhow::Error) -> StatusCode {
    match crate::providers::error::ProviderError::find(err) {
        Some(pe) => StatusCode::from_u16(pe.status_code()).unwrap_or(StatusCode::BAD_GATEWAY),
        None => infer_status_code_from_error(&err.to_string()),
    }
}

/// OpenAI-shaped error response for a failed provider call, keeping the
/// upstream status and error code.
fn provider_error_response(err: &anyhow::Error, fallback_code: &str) -> axum::response::Response {
    match crate::providers::error::ProviderError::find(err) {
        Some(pe) => (provider_error_status(err), Json(pe.openai_error_body())).into_response(),
        None => create_error_response(
            infer_status_code_from_error(&err.to_string()),
            fallback_code,
            &err.to_string(),
        ),
    }
}

fn infer_status_code_from_error(message: &str) -> StatusCode {
    let re = regex::Regex::new(r"status\s+(\d{3})").ok();
    if let Some(re) = re {
        if let Some(caps) = re.captures(message) {
            if let Some(code_match) = caps.get(1) {
                if let Ok(code) = code_match.as_str().parse::<u16>() {
                    if let Ok(status) = StatusCode::from_u16(code) {
                        return status;
                    }
                }
            }
        }
    }
    StatusCode::INTERNAL_SERVER_ERROR
}

/// Helper: Estimate tokens from messages using direct value traversal
fn estimate_tokens(messages: &Value) -> u32 {
    count_value_chars(messages) / 4
}

/// Count approximate character length of a JSON value without serialization
fn count_value_chars(value: &Value) -> u32 {
    match value {
        Value::Null => 4,
        Value::Bool(b) => {
            if *b {
                4
            } else {
                5
            }
        }
        Value::Number(n) => n.to_string().len() as u32,
        Value::String(s) => s.len() as u32,
        Value::Array(arr) => arr.iter().map(count_value_chars).sum::<u32>() + arr.len() as u32 * 2,
        Value::Object(obj) => {
            obj.iter()
                .map(|(k, v)| k.len() as u32 + count_value_chars(v) + 4)
                .sum::<u32>()
                + 2
        }
    }
}

/// Helper: Extract output text from response for guardrail checking
fn extract_output_text(response: &Value) -> String {
    response
        .get("choices")
        .and_then(|c| c.as_array())
        .and_then(|arr| arr.first())
        .and_then(|choice| choice.get("message"))
        .and_then(|msg| msg.get("content"))
        .and_then(|content| content.as_str())
        .unwrap_or("")
        .to_string()
}

/// Helper: tell the client which cache key the request used (LiteLLM's
/// `x-litellm-cache-key`, usable with `POST /cache/delete`).
fn set_cache_key_header(response: &mut axum::response::Response, key: &str) {
    if let Ok(value) = axum::http::HeaderValue::from_str(key) {
        response.headers_mut().insert("x-litellm-cache-key", value);
    }
}

/// Helper: Log request to database
async fn log_request(
    state: &AppState,
    user_context: &UserContext,
    request: &ChatCompletionRequest,
    model_name: &str,
    provider_name: &str,
    response: Option<&Value>,
    error: Option<&str>,
    latency_ms: i32,
    input_tokens: Option<i32>,
    output_tokens: Option<i32>,
    cost: Option<f64>,
    status_code: i32,
) {
    let request_log = RequestLog {
        id: Uuid::new_v4(),
        user_id: user_context.user_id,
        api_key_id: user_context.api_key_id,
        model: model_name.to_string(),
        provider: provider_name.to_string(),
        endpoint: "/v1/chat/completions".to_string(),
        method: "POST".to_string(),
        status_code,
        request_body: serde_json::to_string(&request.messages).ok(),
        response_body: response.and_then(|r| serde_json::to_string(r).ok()),
        error_message: error.map(String::from),
        latency_ms,
        input_tokens,
        output_tokens,
        cost,
        created_at: Utc::now(),
    };

    // Request-completed callbacks and LLM metrics.
    let mut event = RequestEvent::from_log(&request_log, Operation::Chat)
        .with_user(Some(user_context))
        .with_input(request.messages.clone())
        .with_params(&build_request_params(request));
    if let Some(response) = response {
        event = event.with_response(response);
    }
    state.observability.emit(event).await;

    let db = state.database.clone();
    tokio::spawn(async move {
        if let Err(err) = db.request_logs().create(request_log).await {
            tracing::warn!("Failed to log request: {}", err);
        }
    });
}

/// Helper: Trigger webhook event
async fn trigger_webhook(
    state: &AppState,
    event: WebhookEvent,
    data: serde_json::Value,
    user_id: Option<Uuid>,
    model: Option<String>,
) {
    let metadata = WebhookMetadata {
        user_id: user_id.map(|id| id.to_string()),
        api_key_id: None,
        request_id: None,
        model,
        provider: None,
    };

    let webhook_manager = state.webhook_manager.clone();
    tokio::spawn(async move {
        webhook_manager.send_webhook(event, data, metadata).await;
    });
}

/// Build the provider parameters from a ChatCompletionRequest: every
/// OpenAI parameter the client sent (named or not), minus proxy-only keys.
fn build_request_params(
    request: &ChatCompletionRequest,
) -> std::collections::HashMap<String, serde_json::Value> {
    request.provider_params()
}

fn headers_to_map(headers: &HeaderMap) -> std::collections::HashMap<String, String> {
    headers
        .iter()
        .filter_map(|(name, value)| {
            value
                .to_str()
                .ok()
                .map(|v| (name.to_string(), v.to_string()))
        })
        .collect()
}

async fn invoke_plugin_hook(
    plugin_manager: &crate::plugins::PluginManager,
    hook: PluginHook,
    context: PluginContext,
) -> Result<PluginContext, axum::response::Response> {
    match plugin_manager.execute_hook(hook, context).await {
        Ok(HookResult::Continue(ctx)) | Ok(HookResult::Modified(ctx)) => Ok(ctx),
        Ok(HookResult::Abort(reason)) => Err(create_error_response(
            StatusCode::BAD_REQUEST,
            "plugin_abort",
            &reason,
        )),
        Err(err) => {
            tracing::error!("Plugin hook {} failed: {}", hook.name(), err);
            Err(create_error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "plugin_error",
                "Plugin execution failed",
            ))
        }
    }
}

async fn fire_plugin_hook(
    plugin_manager: &crate::plugins::PluginManager,
    hook: PluginHook,
    context: PluginContext,
) {
    if let Err(err) = plugin_manager.execute_hook(hook, context).await {
        tracing::error!("Plugin hook {} error: {}", hook.name(), err);
    }
}
