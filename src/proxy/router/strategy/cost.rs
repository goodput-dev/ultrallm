//! Lowest cost routing strategy

use anyhow::Result;
use async_trait::async_trait;
use std::sync::Arc;

use super::{RouteDecision, RoutingStrategy};
use crate::proxy::config::ModelConfig;
use crate::proxy::cost::CostService;

/// Lowest cost strategy - select deployment with lowest estimated cost
pub struct LowestCostStrategy {
    cost_service: Arc<CostService>,
}

impl LowestCostStrategy {
    pub fn new(cost_service: Arc<CostService>) -> Self {
        Self { cost_service }
    }
}

#[async_trait]
impl RoutingStrategy for LowestCostStrategy {
    async fn select_deployment<'a>(
        &self,
        deployments: &'a [&'a ModelConfig],
        model_name: &str,
        input_tokens: Option<u32>,
    ) -> Result<RouteDecision<'a>> {
        if deployments.is_empty() {
            anyhow::bail!("No deployments available");
        }

        let input_tokens = input_tokens.unwrap_or(1000); // Default estimate
        let output_tokens = 500; // Default estimate

        let mut best_index = 0;
        let mut lowest_cost = f64::MAX;

        for (i, deployment) in deployments.iter().enumerate() {
            // Extract provider from model string (e.g., "openai/gpt-4" -> "openai")
            let provider = deployment
                .litellm_params
                .model
                .split('/')
                .next()
                .unwrap_or("openai");

            // Calculate estimated cost
            match self
                .cost_service
                .calculator
                .calculate_cost(model_name, provider, input_tokens, output_tokens, None)
                .await
            {
                Ok(cost_result) => {
                    if cost_result.total_cost < lowest_cost {
                        lowest_cost = cost_result.total_cost;
                        best_index = i;
                    }
                }
                Err(err) => {
                    tracing::warn!(
                        "Failed to calculate cost for deployment {}: {}",
                        deployment.model_name,
                        err
                    );
                }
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
