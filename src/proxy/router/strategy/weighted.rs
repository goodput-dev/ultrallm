//! Weighted routing strategy

use anyhow::Result;
use async_trait::async_trait;
use rand::Rng;
use std::sync::Arc;
use tokio::sync::RwLock;

use super::{RouteDecision, RoutingStrategy};
use crate::proxy::config::ModelConfig;

/// Weighted strategy - distribute based on configured weights
pub struct WeightedStrategy {
    weights: Arc<RwLock<std::collections::HashMap<String, f64>>>,
}

impl WeightedStrategy {
    pub fn new() -> Self {
        Self {
            weights: Arc::new(RwLock::new(std::collections::HashMap::new())),
        }
    }

    /// Set weight for a deployment
    pub async fn set_weight(&self, deployment_id: String, weight: f64) {
        let mut weights = self.weights.write().await;
        weights.insert(deployment_id, weight);
    }
}

impl Default for WeightedStrategy {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl RoutingStrategy for WeightedStrategy {
    async fn select_deployment<'a>(
        &self,
        deployments: &'a [&'a ModelConfig],
        _model_name: &str,
        _input_tokens: Option<u32>,
    ) -> Result<RouteDecision<'a>> {
        if deployments.is_empty() {
            anyhow::bail!("No deployments available");
        }

        let weights = self.weights.read().await;

        // If no weights configured, fall back to random
        if weights.is_empty() {
            let mut rng = rand::thread_rng();
            let index = rng.gen_range(0..deployments.len());
            return Ok(RouteDecision {
                deployment: deployments[index],
                index,
                estimated_cost: None,
                reason: "weighted_fallback_random".to_string(),
            });
        }

        // Calculate total weight
        let mut deployment_weights = Vec::new();
        let mut total_weight = 0.0;

        for deployment in deployments {
            let deployment_id = format!(
                "{}:{}",
                deployment.model_name, deployment.litellm_params.model
            );
            let weight = weights.get(&deployment_id).copied().unwrap_or(1.0);
            deployment_weights.push(weight);
            total_weight += weight;
        }

        // Select based on weights
        let mut rng = rand::thread_rng();
        let mut random = rng.gen::<f64>() * total_weight;

        for (i, &weight) in deployment_weights.iter().enumerate() {
            random -= weight;
            if random <= 0.0 {
                return Ok(RouteDecision {
                    deployment: deployments[i],
                    index: i,
                    estimated_cost: None,
                    reason: format!("weighted_selection_weight_{:.2}", weight),
                });
            }
        }

        // Fallback to last deployment
        let index = deployments.len() - 1;
        Ok(RouteDecision {
            deployment: deployments[index],
            index,
            estimated_cost: None,
            reason: "weighted_fallback_last".to_string(),
        })
    }

    fn name(&self) -> &str {
        "weighted"
    }
}
