//! Simple routing strategies: Simple, RoundRobin, Random

use anyhow::Result;
use async_trait::async_trait;
use rand::Rng;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::{RouteDecision, RoutingStrategy};
use crate::proxy::config::ModelConfig;

/// Simple strategy - always select the first deployment
pub struct SimpleStrategy;

#[async_trait]
impl RoutingStrategy for SimpleStrategy {
    async fn select_deployment<'a>(
        &self,
        deployments: &'a [&'a ModelConfig],
        _model_name: &str,
        _input_tokens: Option<u32>,
    ) -> Result<RouteDecision<'a>> {
        if deployments.is_empty() {
            anyhow::bail!("No deployments available");
        }

        Ok(RouteDecision {
            deployment: deployments[0],
            index: 0,
            estimated_cost: None,
            reason: "simple_strategy_first_deployment".to_string(),
        })
    }

    fn name(&self) -> &str {
        "simple"
    }
}

/// Round-robin strategy - distribute requests evenly
pub struct RoundRobinStrategy {
    counter: AtomicUsize,
}

impl RoundRobinStrategy {
    pub fn new() -> Self {
        Self {
            counter: AtomicUsize::new(0),
        }
    }
}

impl Default for RoundRobinStrategy {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl RoutingStrategy for RoundRobinStrategy {
    async fn select_deployment<'a>(
        &self,
        deployments: &'a [&'a ModelConfig],
        _model_name: &str,
        _input_tokens: Option<u32>,
    ) -> Result<RouteDecision<'a>> {
        if deployments.is_empty() {
            anyhow::bail!("No deployments available");
        }

        let index = self.counter.fetch_add(1, Ordering::Relaxed) % deployments.len();

        Ok(RouteDecision {
            deployment: deployments[index],
            index,
            estimated_cost: None,
            reason: format!("round_robin_index_{}", index),
        })
    }

    fn name(&self) -> &str {
        "round_robin"
    }
}

/// Random strategy - randomly select a deployment
pub struct RandomStrategy;

#[async_trait]
impl RoutingStrategy for RandomStrategy {
    async fn select_deployment<'a>(
        &self,
        deployments: &'a [&'a ModelConfig],
        _model_name: &str,
        _input_tokens: Option<u32>,
    ) -> Result<RouteDecision<'a>> {
        if deployments.is_empty() {
            anyhow::bail!("No deployments available");
        }

        let mut rng = rand::thread_rng();
        let index = rng.gen_range(0..deployments.len());

        Ok(RouteDecision {
            deployment: deployments[index],
            index,
            estimated_cost: None,
            reason: format!("random_selection_index_{}", index),
        })
    }

    fn name(&self) -> &str {
        "random"
    }
}
