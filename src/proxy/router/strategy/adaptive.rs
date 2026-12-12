//! Adaptive routing strategy combining latency, success rate, and cost

use anyhow::Result;
use async_trait::async_trait;
use std::sync::Arc;

use super::latency::LatencyTracker;
use super::{RouteDecision, RoutingStrategy};
use crate::proxy::config::ModelConfig;
use crate::proxy::cost::CostService;

/// Adaptive strategy - combines latency, success rate, and cost
pub struct AdaptiveStrategy {
    tracker: Arc<LatencyTracker>,
    cost_service: Option<Arc<CostService>>,
    /// Weight for latency (0.0 to 1.0)
    latency_weight: f64,
    /// Weight for cost (0.0 to 1.0)
    cost_weight: f64,
    /// Weight for success rate (0.0 to 1.0)
    success_weight: f64,
}

impl AdaptiveStrategy {
    pub fn new(tracker: Arc<LatencyTracker>, cost_service: Option<Arc<CostService>>) -> Self {
        Self {
            tracker,
            cost_service,
            latency_weight: 0.4,
            cost_weight: 0.3,
            success_weight: 0.3,
        }
    }

    /// Create with custom weights
    pub fn with_weights(
        tracker: Arc<LatencyTracker>,
        cost_service: Option<Arc<CostService>>,
        latency_weight: f64,
        cost_weight: f64,
        success_weight: f64,
    ) -> Self {
        // Normalize weights
        let total = latency_weight + cost_weight + success_weight;
        Self {
            tracker,
            cost_service,
            latency_weight: latency_weight / total,
            cost_weight: cost_weight / total,
            success_weight: success_weight / total,
        }
    }

    /// Get the latency tracker
    pub fn tracker(&self) -> Arc<LatencyTracker> {
        self.tracker.clone()
    }
}

#[async_trait]
impl RoutingStrategy for AdaptiveStrategy {
    async fn select_deployment<'a>(
        &self,
        deployments: &'a [&'a ModelConfig],
        model_name: &str,
        input_tokens: Option<u32>,
    ) -> Result<RouteDecision<'a>> {
        if deployments.is_empty() {
            anyhow::bail!("No deployments available");
        }

        let stats = self.tracker.get_all_stats().await;
        let input_tokens = input_tokens.unwrap_or(1000);
        let output_tokens = 500;

        // Calculate scores for each deployment
        let mut scores: Vec<(usize, f64, String)> = Vec::new();

        // Find max values for normalization
        let mut max_latency = 1.0f64;
        let mut max_cost = 0.001f64;

        for deployment in deployments.iter() {
            let deployment_id = format!(
                "{}:{}",
                deployment.model_name, deployment.litellm_params.model
            );

            if let Some(s) = stats.get(&deployment_id) {
                if s.avg_latency_ms > max_latency {
                    max_latency = s.avg_latency_ms;
                }
            }

            if let Some(ref cost_service) = self.cost_service {
                let provider = deployment
                    .litellm_params
                    .model
                    .split('/')
                    .next()
                    .unwrap_or("openai");

                if let Ok(cost_result) = cost_service
                    .calculator
                    .calculate_cost(model_name, provider, input_tokens, output_tokens, None)
                    .await
                {
                    if cost_result.total_cost > max_cost {
                        max_cost = cost_result.total_cost;
                    }
                }
            }
        }

        for (i, deployment) in deployments.iter().enumerate() {
            let deployment_id = format!(
                "{}:{}",
                deployment.model_name, deployment.litellm_params.model
            );

            // Get latency score (normalized, lower is better)
            let latency_score = stats
                .get(&deployment_id)
                .map(|s| s.avg_latency_ms / max_latency)
                .unwrap_or(0.5); // Unknown gets middle score

            // Get success score (higher is better, so invert for scoring)
            let success_score = 1.0
                - stats
                    .get(&deployment_id)
                    .map(|s| s.success_rate)
                    .unwrap_or(0.9); // Unknown gets 90% assumed success

            // Get cost score
            let cost_score = if let Some(ref cost_service) = self.cost_service {
                let provider = deployment
                    .litellm_params
                    .model
                    .split('/')
                    .next()
                    .unwrap_or("openai");

                cost_service
                    .calculator
                    .calculate_cost(model_name, provider, input_tokens, output_tokens, None)
                    .await
                    .map(|r| r.total_cost / max_cost)
                    .unwrap_or(0.5)
            } else {
                0.5
            };

            // Combined weighted score (lower is better)
            let total_score = self.latency_weight * latency_score
                + self.cost_weight * cost_score
                + self.success_weight * success_score;

            let reason = format!(
                "adaptive_score_{:.3}(lat={:.2},cost={:.2},succ={:.2})",
                total_score, latency_score, cost_score, success_score
            );

            scores.push((i, total_score, reason));
        }

        // Sort by score (lowest first)
        scores.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));

        let (best_index, _, reason) = scores.into_iter().next().unwrap();

        Ok(RouteDecision {
            deployment: deployments[best_index],
            index: best_index,
            estimated_cost: None,
            reason,
        })
    }

    fn name(&self) -> &str {
        "adaptive"
    }
}
