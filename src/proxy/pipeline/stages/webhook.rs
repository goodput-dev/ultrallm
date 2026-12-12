//! Webhook stage for event notifications

use anyhow::Result;
use async_trait::async_trait;

use crate::proxy::pipeline::{PipelineStage, RequestContext, StageResult};
use crate::proxy::server::AppState;
use crate::webhooks::{WebhookEvent, WebhookMetadata};

/// Webhook stage - triggers webhook events for request lifecycle
pub struct WebhookStage;

#[async_trait]
impl PipelineStage for WebhookStage {
    fn name(&self) -> &'static str {
        "webhook"
    }

    async fn process(&self, ctx: &mut RequestContext, state: &AppState) -> Result<StageResult> {
        let user_id = ctx.user_context.as_ref().and_then(|uc| uc.user_id);

        let metadata = WebhookMetadata {
            user_id: user_id.map(|id| id.to_string()),
            api_key_id: ctx
                .user_context
                .as_ref()
                .and_then(|uc| uc.api_key_id.map(|id| id.to_string())),
            request_id: Some(ctx.request_id.to_string()),
            model: Some(ctx.model_name.clone()),
            provider: ctx.provider_name.clone(),
        };

        let webhook_manager = state.webhook_manager.clone();
        let model_name = ctx.model_name.clone();
        let latency_ms = ctx.latency_ms();

        if ctx.is_success() {
            let input_tokens = ctx.actual_input_tokens.unwrap_or(0);
            let output_tokens = ctx.actual_output_tokens.unwrap_or(0);
            let cost = ctx.cost.unwrap_or(0.0);

            tokio::spawn(async move {
                webhook_manager
                    .send_webhook(
                        WebhookEvent::RequestCompleted,
                        serde_json::json!({
                            "model": model_name,
                            "tokens_used": input_tokens + output_tokens,
                            "cost": cost,
                            "latency_ms": latency_ms,
                        }),
                        metadata,
                    )
                    .await;
            });
        } else {
            let error = ctx
                .error
                .clone()
                .unwrap_or_else(|| "Unknown error".to_string());

            tokio::spawn(async move {
                webhook_manager
                    .send_webhook(
                        WebhookEvent::RequestFailed,
                        serde_json::json!({
                            "model": model_name,
                            "error": error,
                            "latency_ms": latency_ms,
                        }),
                        metadata,
                    )
                    .await;
            });
        }

        Ok(StageResult::Continue)
    }
}
