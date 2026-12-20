//! Logging stage for request tracking

use anyhow::Result;
use async_trait::async_trait;
use chrono::Utc;
use uuid::Uuid;

use crate::proxy::database::RequestLog;
use crate::proxy::observability::{Operation, RequestEvent};
use crate::proxy::pipeline::{PipelineStage, RequestContext, StageResult};
use crate::proxy::server::AppState;

/// Logging stage - records request details to database
pub struct LoggingStage;

#[async_trait]
impl PipelineStage for LoggingStage {
    fn name(&self) -> &'static str {
        "logging"
    }

    async fn process(&self, ctx: &mut RequestContext, state: &AppState) -> Result<StageResult> {
        let user_context = ctx.user_context.clone();
        let provider_name = ctx
            .provider_name
            .clone()
            .unwrap_or_else(|| "unknown".to_string());

        // Bodies are stored in full here; `AppState::record_request_log` applies
        // `turn_off_message_logging` before the row is written.
        let request_body = serde_json::to_string(&ctx.messages).ok();
        let response_body = ctx
            .response
            .as_ref()
            .and_then(|r| serde_json::to_string(r).ok());

        let request_log = RequestLog {
            id: Uuid::new_v4(),
            user_id: user_context.as_ref().and_then(|uc| uc.user_id),
            api_key_id: user_context.as_ref().and_then(|uc| uc.api_key_id),
            model: ctx.model_name.clone(),
            provider: provider_name,
            endpoint: ctx.endpoint.to_string(),
            method: "POST".to_string(),
            status_code: ctx.status_code as i32,
            request_body,
            response_body,
            error_message: ctx.error.clone(),
            latency_ms: ctx.latency_ms(),
            input_tokens: ctx.actual_input_tokens,
            output_tokens: ctx.actual_output_tokens,
            cost: ctx.cost,
            created_at: Utc::now(),
        };

        // Tamper-evident audit lineage (ROADMAP W1) — emitted alongside the mutable
        // request log. No-op unless an enterprise audit sink is installed.
        // TODO(W1): thread guardrail verdicts through RequestContext to populate them here.
        crate::proxy::audit::spawn_record(
            &state.audit_sink,
            crate::proxy::audit::AuditEvent {
                request_id: request_log.id.to_string(),
                user_id: request_log.user_id.map(|u| u.to_string()),
                api_key_id: request_log.api_key_id.map(|k| k.to_string()),
                organization_id: user_context
                    .as_ref()
                    .and_then(|uc| uc.organization_id)
                    .map(|o| o.to_string()),
                team_id: user_context
                    .as_ref()
                    .and_then(|uc| uc.team_id)
                    .map(|t| t.to_string()),
                model: request_log.model.clone(),
                provider: Some(request_log.provider.clone()),
                endpoint: request_log.endpoint.clone(),
                status_code: request_log.status_code as u16,
                input_tokens: request_log.input_tokens.map(|v| v as i64),
                output_tokens: request_log.output_tokens.map(|v| v as i64),
                cost: request_log.cost,
                guardrail_verdicts: Vec::new(),
                occurred_at: request_log.created_at,
            },
        );

        // Request-completed callbacks and LLM metrics.
        let mut event = RequestEvent::from_log(&request_log, Operation::Chat)
            .with_user(ctx.user_context.as_ref())
            .with_input(ctx.messages.clone())
            .with_params(&ctx.params)
            .with_deployment(ctx.deployment_id.clone());
        if let Some(response) = &ctx.response {
            event = event.with_response(response);
        }
        event.cache_hit = ctx.cache_hit;
        state.observability.emit(event).await;

        state.record_request_log(request_log);

        Ok(StageResult::Continue)
    }
}
