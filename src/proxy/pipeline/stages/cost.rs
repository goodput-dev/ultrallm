//! Cost calculation stage

use anyhow::Result;
use async_trait::async_trait;

use crate::proxy::pipeline::{PipelineStage, RequestContext, StageResult};
use crate::proxy::server::AppState;

/// Cost calculation stage - calculates actual cost from token usage
pub struct CostCalculateStage;

#[async_trait]
impl PipelineStage for CostCalculateStage {
    fn name(&self) -> &'static str {
        "cost_calculate"
    }

    async fn process(&self, ctx: &mut RequestContext, state: &AppState) -> Result<StageResult> {
        // Skip if cache hit or no response
        if ctx.cache_hit || ctx.response.is_none() {
            return Ok(StageResult::Continue);
        }

        // Price the deployment that served the request (its litellm_params.model and
        // per-deployment cost overrides), not the user-facing model_name, using the
        // full usage object so cached and reasoning tokens get their own rates.
        let deployment = ctx.deployment_id.as_deref().and_then(|id| {
            state.router.models().iter().find(|d| {
                let key = format!(
                    "{}:{}:{}",
                    d.model_name,
                    d.litellm_params.model,
                    d.litellm_params.api_base.as_deref().unwrap_or("default")
                );
                key == id
            })
        });
        let usage = ctx.response.as_ref().and_then(|r| r.get("usage")).cloned();

        let cost = match (deployment, usage) {
            (Some(d), Some(usage)) => Some(state.cost_service.cost_for_deployment(d, &usage)),
            _ => {
                let (input_tokens, output_tokens) =
                    match (ctx.actual_input_tokens, ctx.actual_output_tokens) {
                        (Some(inp), Some(out)) => (inp, out),
                        _ => return Ok(StageResult::Continue),
                    };
                let provider_name = ctx
                    .provider_name
                    .clone()
                    .unwrap_or_else(|| "unknown".to_string());
                state
                    .cost_service
                    .calculator
                    .calculate_cost(
                        &ctx.model_name,
                        &provider_name,
                        input_tokens as u32,
                        output_tokens as u32,
                        None,
                    )
                    .await
                    .ok()
                    .map(|result| result.total_cost)
            }
        };

        ctx.cost = cost;

        Ok(StageResult::Continue)
    }
}
