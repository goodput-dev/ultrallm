//! Lowest cost routing strategy

use anyhow::Result;
use async_trait::async_trait;
use std::sync::Arc;

use super::{RouteDecision, RoutingStrategy};
use crate::proxy::config::ModelConfig;
use crate::proxy::cost::model_map::{estimate_request_cost, CostOverrides};
use crate::proxy::cost::CostService;

/// Prompt tokens assumed when the caller passes no estimate.
pub(crate) const DEFAULT_INPUT_TOKENS: u32 = 1000;
/// Output tokens assumed when pricing deployments against each other.
pub(crate) const DEFAULT_OUTPUT_TOKENS: u64 = 500;

/// Estimated cost of a request on one deployment, from its `litellm_params.model` and
/// its per-deployment cost overrides. Unpriced deployments estimate as 0.
pub(crate) fn estimate_deployment_cost(deployment: &ModelConfig, input_tokens: u64) -> f64 {
    estimate_request_cost(
        &deployment.litellm_params.model,
        input_tokens,
        Some(DEFAULT_OUTPUT_TOKENS),
        &CostOverrides::from_deployment(deployment),
    )
}

/// Lowest cost strategy - select deployment with lowest estimated cost
pub struct LowestCostStrategy {
    _cost_service: Arc<CostService>,
}

impl LowestCostStrategy {
    pub fn new(cost_service: Arc<CostService>) -> Self {
        Self {
            _cost_service: cost_service,
        }
    }
}

#[async_trait]
impl RoutingStrategy for LowestCostStrategy {
    async fn select_deployment<'a>(
        &self,
        deployments: &'a [&'a ModelConfig],
        _model_name: &str,
        input_tokens: Option<u32>,
    ) -> Result<RouteDecision<'a>> {
        if deployments.is_empty() {
            anyhow::bail!("No deployments available");
        }

        let input_tokens = input_tokens.unwrap_or(DEFAULT_INPUT_TOKENS) as u64;

        // Price each deployment by its own `litellm_params.model` (and its cost
        // overrides), not the user-facing model_name: deployments of one group can be
        // different models with different prices.
        let mut best_index = 0;
        let mut lowest_cost = f64::MAX;
        for (i, deployment) in deployments.iter().enumerate() {
            let cost = estimate_deployment_cost(deployment, input_tokens);
            if cost < lowest_cost {
                lowest_cost = cost;
                best_index = i;
            }
        }

        Ok(RouteDecision {
            deployment: deployments[best_index],
            index: best_index,
            estimated_cost: Some(lowest_cost),
            reason: format!("lowest_cost_{:.6}", lowest_cost),
        })
    }

    fn name(&self) -> &str {
        "lowest_cost"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxy::config::LiteLLMParams;

    fn deployment(model: &str, extra: serde_json::Value) -> ModelConfig {
        ModelConfig {
            model_name: "chat".into(),
            litellm_params: LiteLLMParams {
                model: model.into(),
                additional_params: extra
                    .as_object()
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .collect(),
                ..Default::default()
            },
            model_info: None,
            rpm: None,
            tpm: None,
            tags: None,
        }
    }

    #[test]
    fn deployments_priced_by_their_own_model() {
        // Same group name; the deployment models differ in price.
        let dear = deployment("openai/gpt-4o", serde_json::json!({}));
        let cheap = deployment("openai/gpt-4o-mini", serde_json::json!({}));
        assert!(estimate_deployment_cost(&cheap, 1000) < estimate_deployment_cost(&dear, 1000));
        // Per-deployment overrides count.
        let free = deployment(
            "openai/gpt-4o",
            serde_json::json!({"input_cost_per_token": 0.0, "output_cost_per_token": 0.0}),
        );
        assert_eq!(estimate_deployment_cost(&free, 1000), 0.0);
    }
}
