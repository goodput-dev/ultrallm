//! Guardrail stages for input and output validation

use anyhow::Result;
use async_trait::async_trait;

use crate::proxy::guardrails::GuardrailContext;
use crate::proxy::pipeline::{PipelineStage, RequestContext, StageError, StageResult};
use crate::proxy::server::AppState;

/// Input guardrail stage - validates request content before processing
pub struct InputGuardrailStage;

#[async_trait]
impl PipelineStage for InputGuardrailStage {
    fn name(&self) -> &'static str {
        "input_guardrails"
    }

    async fn process(&self, ctx: &mut RequestContext, state: &AppState) -> Result<StageResult> {
        let input_text = ctx.input_text();

        let guardrail_context = GuardrailContext {
            user_id: ctx
                .user_context
                .as_ref()
                .and_then(|uc| uc.user_id.map(|u| u.to_string())),
            model: Some(ctx.model_name.clone()),
            is_output: false,
            ..Default::default()
        };

        let result = state
            .guardrail_manager
            .check_input(&input_text, &guardrail_context)
            .await;

        if !result.passed {
            let blocked_by = result.blocked_by.clone().unwrap_or_default();
            tracing::warn!(
                "Request blocked by guardrail: request_id={}, blocked_by={}",
                ctx.request_id,
                blocked_by
            );
            return Ok(StageResult::Error(StageError::bad_request(
                "content_policy_violation",
                format!("Content blocked by: {}", blocked_by),
            )));
        }

        Ok(StageResult::Continue)
    }
}

/// Output guardrail stage - validates response content before returning
pub struct OutputGuardrailStage;

#[async_trait]
impl PipelineStage for OutputGuardrailStage {
    fn name(&self) -> &'static str {
        "output_guardrails"
    }

    async fn process(&self, ctx: &mut RequestContext, state: &AppState) -> Result<StageResult> {
        // Skip if no response (error case)
        if ctx.response.is_none() {
            return Ok(StageResult::Continue);
        }

        let output_text = ctx.output_text();

        let guardrail_context = GuardrailContext {
            user_id: ctx
                .user_context
                .as_ref()
                .and_then(|uc| uc.user_id.map(|u| u.to_string())),
            model: Some(ctx.model_name.clone()),
            is_output: true,
            ..Default::default()
        };

        let result = state
            .guardrail_manager
            .check_output(&output_text, &guardrail_context)
            .await;

        if !result.passed {
            tracing::warn!(
                "Response blocked by output guardrail: request_id={}, blocked_by={:?}",
                ctx.request_id,
                result.blocked_by
            );

            // Fire callback error if configured
            if let Some(callback_manager) = &state.callback_manager {
                if let Some(callback_ctx) = &ctx.callback_context {
                    let mut cb_ctx = callback_ctx.clone();
                    cb_ctx.provider = ctx.provider_name.clone().unwrap_or_default();
                    callback_manager
                        .on_error(&cb_ctx, "Output filtered by content policy")
                        .await;
                }
            }

            return Ok(StageResult::Error(StageError::new(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "output_filtered",
                "Response filtered by content policy",
            )));
        }

        Ok(StageResult::Continue)
    }
}
