//! Callback stages for observability integration

use anyhow::Result;
use async_trait::async_trait;
use uuid::Uuid;

use crate::proxy::callbacks::{
    CallbackContext, CallbackRequestData, CallbackResponseData, CallbackStatus, TokenUsage,
};
use crate::proxy::pipeline::{PipelineStage, RequestContext, StageResult};
use crate::proxy::server::AppState;

/// Callback start stage - fires on_request_start event
pub struct CallbackStartStage;

#[async_trait]
impl PipelineStage for CallbackStartStage {
    fn name(&self) -> &'static str {
        "callback_start"
    }

    async fn process(&self, ctx: &mut RequestContext, state: &AppState) -> Result<StageResult> {
        // Cache hits are reported to callbacks too (with a cost of 0).
        let Some(callback_manager) = &state.callback_manager else {
            return Ok(StageResult::Continue);
        };

        let trace_id = ctx.request_id.to_string();
        let span_id = Uuid::new_v4().to_string();

        let callback_context = CallbackContext {
            trace_id: trace_id.clone(),
            span_id: span_id.clone(),
            parent_span_id: None,
            user_id: ctx
                .user_context
                .as_ref()
                .and_then(|uc| uc.user_id.map(|u| u.to_string())),
            api_key_id: ctx
                .user_context
                .as_ref()
                .and_then(|uc| uc.api_key_id.map(|k| k.to_string())),
            model: ctx.model_name.clone(),
            provider: String::new(), // Will be set after routing
            start_time: chrono::Utc::now().timestamp_millis(),
            metadata: ctx
                .route_match
                .as_ref()
                .map(crate::proxy::router::RouteMatch::callback_metadata)
                .unwrap_or_default(),
            tags: ctx.route_options.tags.clone(),
        };

        let callback_request_data = CallbackRequestData {
            messages: ctx.messages.clone(),
            params: ctx.params.clone(),
            estimated_prompt_tokens: Some(ctx.estimated_input_tokens as u64),
        };

        // Store for use in callback_end
        ctx.callback_context = Some(callback_context.clone());
        ctx.callback_request_data = Some(callback_request_data.clone());

        // Fire callback asynchronously
        callback_manager
            .on_request_start(&callback_context, &callback_request_data)
            .await;

        Ok(StageResult::Continue)
    }
}

/// Callback end stage - fires on_request_end event
pub struct CallbackEndStage;

#[async_trait]
impl PipelineStage for CallbackEndStage {
    fn name(&self) -> &'static str {
        "callback_end"
    }

    async fn process(&self, ctx: &mut RequestContext, state: &AppState) -> Result<StageResult> {
        let Some(callback_manager) = &state.callback_manager else {
            return Ok(StageResult::Continue);
        };

        let Some(callback_context) = &ctx.callback_context else {
            return Ok(StageResult::Continue);
        };

        let Some(callback_request_data) = &ctx.callback_request_data else {
            return Ok(StageResult::Continue);
        };

        let mut cb_ctx = callback_context.clone();
        cb_ctx.provider = ctx.provider_name.clone().unwrap_or_default();

        let callback_response = CallbackResponseData {
            content: ctx.output_text(),
            tool_calls: ctx
                .response
                .as_ref()
                .and_then(|r| r.get("choices"))
                .and_then(|c| c.as_array())
                .and_then(|arr| arr.first())
                .and_then(|choice| choice.get("message"))
                .and_then(|msg| msg.get("tool_calls"))
                .cloned(),
            usage: match (ctx.actual_input_tokens, ctx.actual_output_tokens) {
                (Some(input), Some(output)) => Some(TokenUsage {
                    prompt_tokens: input.max(0) as u64,
                    completion_tokens: output.max(0) as u64,
                    total_tokens: (input.max(0) + output.max(0)) as u64,
                }),
                _ => None,
            },
            latency_ms: ctx.latency_ms() as u64,
            status: if ctx.error.is_some() {
                CallbackStatus::Error
            } else {
                CallbackStatus::Success
            },
            error: ctx.error.clone(),
        };

        callback_manager
            .on_request_end(&cb_ctx, callback_request_data, &callback_response)
            .await;

        Ok(StageResult::Continue)
    }
}
