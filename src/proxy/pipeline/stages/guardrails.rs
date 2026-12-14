//! Guardrail stages.
//!
//! - [`InputGuardrailStage`] (before the provider): runs `pre_call` guardrails, which
//!   block or mask `ctx.messages` in place, then starts `during_call` guardrails in the
//!   background.
//! - [`OutputGuardrailStage`] (after the provider): awaits the `during_call` checks,
//!   runs `post_call` guardrails on the response (block or mask), and starts
//!   `logging_only` checks.

use anyhow::Result;
use async_trait::async_trait;
use axum::http::StatusCode;

use crate::proxy::guardrails::{text, GuardrailBlocked, GuardrailContext, GuardrailManager};
use crate::proxy::pipeline::{PipelineStage, RequestContext, StageError, StageResult};
use crate::proxy::server::AppState;

fn guardrail_context(ctx: &RequestContext, is_output: bool) -> GuardrailContext {
    GuardrailContext {
        user_id: ctx
            .user_context
            .as_ref()
            .and_then(|uc| uc.user_id.map(|u| u.to_string())),
        api_key_id: ctx
            .user_context
            .as_ref()
            .and_then(|uc| uc.api_key_id.map(|k| k.to_string())),
        model: Some(ctx.model_name.clone()),
        is_output,
        ..Default::default()
    }
}

fn stage_error(b: GuardrailBlocked) -> StageResult {
    StageResult::Error(StageError::new(
        StatusCode::from_u16(b.status).unwrap_or(StatusCode::BAD_REQUEST),
        b.code,
        b.message,
    ))
}

/// Runs `pre_call` guardrails and starts `during_call` ones.
pub struct InputGuardrailStage;

#[async_trait]
impl PipelineStage for InputGuardrailStage {
    fn name(&self) -> &'static str {
        "input_guardrails"
    }

    async fn process(&self, ctx: &mut RequestContext, state: &AppState) -> Result<StageResult> {
        let gctx = guardrail_context(ctx, false);
        let requested = ctx.requested_guardrails.clone();
        if let Err(blocked) = state
            .guardrail_manager
            .pre_call_messages(&requested, &mut ctx.messages, &gctx)
            .await
        {
            tracing::warn!(
                "Request blocked by guardrail: request_id={}, guardrail={}",
                ctx.request_id,
                blocked.guardrail
            );
            return Ok(stage_error(blocked));
        }
        ctx.during_call_guardrails = state.guardrail_manager.spawn_during_call(
            &requested,
            text::message_texts(&ctx.messages),
            &gctx,
        );
        Ok(StageResult::Continue)
    }
}

/// Awaits `during_call`, runs `post_call`, starts `logging_only`.
pub struct OutputGuardrailStage;

#[async_trait]
impl PipelineStage for OutputGuardrailStage {
    fn name(&self) -> &'static str {
        "output_guardrails"
    }

    async fn process(&self, ctx: &mut RequestContext, state: &AppState) -> Result<StageResult> {
        if let Err(blocked) =
            GuardrailManager::finish_during_call(ctx.during_call_guardrails.take()).await
        {
            tracing::warn!(
                "Request blocked by during_call guardrail: request_id={}, guardrail={}",
                ctx.request_id,
                blocked.guardrail
            );
            ctx.response = None;
            return Ok(stage_error(blocked));
        }

        let Some(mut response) = ctx.response.take() else {
            return Ok(StageResult::Continue);
        };
        let gctx = guardrail_context(ctx, true);
        let requested = ctx.requested_guardrails.clone();
        let outcome = state
            .guardrail_manager
            .post_call_response(&requested, &mut response, &gctx)
            .await;
        if let Err(blocked) = outcome {
            tracing::warn!(
                "Response blocked by output guardrail: request_id={}, guardrail={}",
                ctx.request_id,
                blocked.guardrail
            );
            if let Some(callback_manager) = &state.callback_manager {
                if let Some(callback_ctx) = &ctx.callback_context {
                    let mut cb_ctx = callback_ctx.clone();
                    cb_ctx.provider = ctx.provider_name.clone().unwrap_or_default();
                    callback_manager.on_error(&cb_ctx, &blocked.message).await;
                }
            }
            return Ok(stage_error(blocked));
        }
        state.guardrail_manager.spawn_logging_only(
            &requested,
            text::message_texts(&ctx.messages),
            text::response_texts(&response),
            &gctx,
        );
        ctx.response = Some(response);
        Ok(StageResult::Continue)
    }
}
