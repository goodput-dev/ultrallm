//! Budget enforcement stages

use anyhow::Result;
use async_trait::async_trait;

use crate::proxy::pipeline::{PipelineStage, RequestContext, StageError, StageResult};
use crate::proxy::server::AppState;
use crate::webhooks::WebhookEvent;

/// Budget check stage - verifies user has sufficient budget before request
pub struct BudgetCheckStage;

#[async_trait]
impl PipelineStage for BudgetCheckStage {
    fn name(&self) -> &'static str {
        "budget_check"
    }

    async fn process(&self, ctx: &mut RequestContext, state: &AppState) -> Result<StageResult> {
        // Skip if cache hit
        if ctx.cache_hit {
            return Ok(StageResult::Continue);
        }

        let user_context = match &ctx.user_context {
            Some(uc) => uc,
            None => return Ok(StageResult::Continue),
        };

        match state
            .cost_service
            .budget_manager
            .check_budget(
                user_context.user_id,
                user_context.api_key_id,
                ctx.estimated_cost,
            )
            .await
        {
            Ok(true) => Ok(StageResult::Continue),
            Ok(false) => {
                tracing::warn!(
                    "Budget limit exceeded for user={:?}, model={}",
                    user_context.user_id,
                    ctx.model_name
                );

                // Trigger webhook
                trigger_budget_exceeded_webhook(state, ctx, user_context.user_id).await;

                Ok(StageResult::Error(StageError::payment_required(
                    "Budget limit exceeded for this user or API key",
                )))
            }
            Err(err) => {
                tracing::error!(
                    "Budget check failed for user={:?}, model={}: {}",
                    user_context.user_id,
                    ctx.model_name,
                    err
                );

                Ok(StageResult::Error(StageError::internal_error(
                    "Unable to verify spending budget at this time",
                )))
            }
        }
    }
}

/// Budget update stage - updates spend records after successful request
pub struct BudgetUpdateStage;

#[async_trait]
impl PipelineStage for BudgetUpdateStage {
    fn name(&self) -> &'static str {
        "budget_update"
    }

    async fn process(&self, ctx: &mut RequestContext, state: &AppState) -> Result<StageResult> {
        // Skip if no cost calculated or cache hit
        if ctx.cache_hit {
            return Ok(StageResult::Continue);
        }

        let Some(cost) = ctx.cost else {
            return Ok(StageResult::Continue);
        };

        let user_context = match &ctx.user_context {
            Some(uc) => uc,
            None => return Ok(StageResult::Continue),
        };

        if let Err(err) = state
            .cost_service
            .budget_manager
            .update_usage(user_context.user_id, user_context.api_key_id, cost)
            .await
        {
            tracing::warn!("Failed to update budget usage: {}", err);
        }

        Ok(StageResult::Continue)
    }
}

async fn trigger_budget_exceeded_webhook(
    state: &AppState,
    ctx: &RequestContext,
    user_id: Option<uuid::Uuid>,
) {
    let webhook_manager = state.webhook_manager.clone();
    let model_name = ctx.model_name.clone();
    let estimated_cost = ctx.estimated_cost;

    tokio::spawn(async move {
        webhook_manager
            .send_webhook(
                WebhookEvent::BudgetExceeded,
                serde_json::json!({
                    "user_id": user_id,
                    "model": model_name,
                    "estimated_cost": estimated_cost,
                }),
                crate::webhooks::WebhookMetadata {
                    user_id: user_id.map(|id| id.to_string()),
                    api_key_id: None,
                    request_id: None,
                    model: Some(model_name),
                    provider: None,
                },
            )
            .await;
    });
}
