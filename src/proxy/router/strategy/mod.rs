//! Routing strategies for model selection
//!
//! Implements different strategies for selecting which model deployment to use:
//! - Simple: Use first available deployment
//! - RoundRobin: Distribute requests evenly across deployments
//! - Random: Randomly select a deployment
//! - LowestCost: Select deployment with lowest estimated cost
//! - Weighted: Distribute based on configured weights
//! - LowestLatency: Select deployment with lowest average latency
//! - Adaptive: Combine latency and success rate for optimal selection

use anyhow::Result;
use async_trait::async_trait;
use std::collections::HashMap;
use std::sync::Arc;

use crate::proxy::config::ModelConfig;
use crate::proxy::cost::CostService;

pub mod adaptive;
pub mod conditional;
pub mod cost;
pub mod latency;
pub mod simple;
pub mod weighted;

// Re-export all public types so they remain importable from `crate::proxy::router::strategy::*`
pub use adaptive::AdaptiveStrategy;
pub use conditional::{
    ComplexityLevel, ConditionalStrategy, ExtendedRouteContext, Intent, IntentClassification,
    QueryExpression, QueryValue, RequestContext, RoutingCondition,
};
pub use cost::LowestCostStrategy;
pub use latency::{LatencyStats, LatencyTracker, LowestLatencyStrategy};
pub use simple::{RandomStrategy, RoundRobinStrategy, SimpleStrategy};
pub use weighted::WeightedStrategy;

/// Trait for routing strategies
#[async_trait]
pub trait RoutingStrategy: Send + Sync {
    /// Select a deployment from available options
    async fn select_deployment<'a>(
        &self,
        deployments: &'a [&'a ModelConfig],
        model_name: &str,
        input_tokens: Option<u32>,
    ) -> Result<RouteDecision<'a>>;

    /// Get strategy name
    fn name(&self) -> &str;
}

/// Result of a routing decision
pub struct RouteDecision<'a> {
    /// Selected deployment
    pub deployment: &'a ModelConfig,

    /// Index in the deployments array
    pub index: usize,

    /// Estimated cost (if applicable)
    pub estimated_cost: Option<f64>,

    /// Reason for selection (for debugging)
    pub reason: String,
}

/// Registry for routing strategies, allowing dynamic registration of custom strategies.
pub struct StrategyRegistry {
    strategies: HashMap<String, Arc<dyn RoutingStrategy>>,
}

impl StrategyRegistry {
    /// Create a new empty strategy registry
    pub fn new() -> Self {
        Self {
            strategies: HashMap::new(),
        }
    }

    /// Register a strategy under a name
    pub fn register(&mut self, name: &str, strategy: Arc<dyn RoutingStrategy>) {
        self.strategies.insert(name.to_string(), strategy);
    }

    /// Get a strategy by name
    pub fn get(&self, name: &str) -> Option<Arc<dyn RoutingStrategy>> {
        self.strategies.get(name).cloned()
    }

    /// List all registered strategy names
    pub fn names(&self) -> Vec<&str> {
        self.strategies.keys().map(|s| s.as_str()).collect()
    }

    /// Create a registry pre-populated with all built-in strategies
    pub fn with_defaults(
        cost_service: Option<Arc<CostService>>,
        latency_tracker: Option<Arc<LatencyTracker>>,
    ) -> Self {
        let tracker = latency_tracker.unwrap_or_else(|| Arc::new(LatencyTracker::new()));
        let mut registry = Self::new();

        registry.register("simple", Arc::new(SimpleStrategy));
        registry.register("shuffle", Arc::new(RandomStrategy));
        registry.register("simple-shuffle", Arc::new(RandomStrategy));
        registry.register("random", Arc::new(RandomStrategy));
        registry.register("round_robin", Arc::new(RoundRobinStrategy::new()));
        registry.register("load_balancing", Arc::new(RoundRobinStrategy::new()));
        registry.register("least-busy", Arc::new(RoundRobinStrategy::new()));
        registry.register("weighted", Arc::new(WeightedStrategy::new()));
        registry.register("usage-based-routing", Arc::new(WeightedStrategy::new()));
        registry.register(
            "lowest_latency",
            Arc::new(LowestLatencyStrategy::new(tracker.clone())),
        );
        registry.register(
            "latency",
            Arc::new(LowestLatencyStrategy::new(tracker.clone())),
        );
        registry.register(
            "latency-based-routing",
            Arc::new(LowestLatencyStrategy::new(tracker.clone())),
        );
        registry.register(
            "adaptive",
            Arc::new(AdaptiveStrategy::new(tracker.clone(), cost_service.clone())),
        );

        if let Some(ref cs) = cost_service {
            registry.register("lowest_cost", Arc::new(LowestCostStrategy::new(cs.clone())));
        }

        registry
    }
}

impl Default for StrategyRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// Create a routing strategy by name (convenience function, uses registry internally)
pub fn create_strategy(
    name: &str,
    cost_service: Option<Arc<CostService>>,
) -> Arc<dyn RoutingStrategy> {
    create_strategy_with_tracker(name, cost_service, None)
}

/// Create a routing strategy by name with optional latency tracker
pub fn create_strategy_with_tracker(
    name: &str,
    cost_service: Option<Arc<CostService>>,
    latency_tracker: Option<Arc<LatencyTracker>>,
) -> Arc<dyn RoutingStrategy> {
    let registry = StrategyRegistry::with_defaults(cost_service.clone(), latency_tracker.clone());

    if let Some(strategy) = registry.get(name) {
        return strategy;
    }

    // Handle special cases
    match name {
        "semantic" | "intent" | "intent-based" => {
            tracing::warn!(
                "Semantic routing strategy requires async initialization with embedding provider. \
                 Use create_semantic_strategy_async() or configure via semantic_routing config. \
                 Falling back to adaptive strategy."
            );
            let tracker = latency_tracker.unwrap_or_else(|| Arc::new(LatencyTracker::new()));
            Arc::new(AdaptiveStrategy::new(tracker, cost_service))
        }
        _ => {
            tracing::warn!("Unknown routing strategy '{}', using simple", name);
            Arc::new(SimpleStrategy)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_test_deployment(name: &str) -> ModelConfig {
        use crate::proxy::config::LiteLLMParams;

        ModelConfig {
            model_name: name.to_string(),
            litellm_params: LiteLLMParams {
                model: format!("provider/{}", name),
                api_key: Some("test".to_string()),
                ..Default::default()
            },
            model_info: None,
            rpm: None,
            tpm: None,
            tags: None,
        }
    }

    #[tokio::test]
    async fn test_simple_strategy() {
        let strategy = SimpleStrategy;
        let deployments = [
            create_test_deployment("model1"),
            create_test_deployment("model2"),
        ];
        let deployment_refs: Vec<&ModelConfig> = deployments.iter().collect();

        let decision = strategy
            .select_deployment(&deployment_refs, "test", None)
            .await
            .unwrap();
        assert_eq!(decision.index, 0);
        assert_eq!(decision.deployment.model_name, "model1");
    }

    #[tokio::test]
    async fn test_round_robin_strategy() {
        let strategy = RoundRobinStrategy::new();
        let deployments = [
            create_test_deployment("model1"),
            create_test_deployment("model2"),
            create_test_deployment("model3"),
        ];
        let deployment_refs: Vec<&ModelConfig> = deployments.iter().collect();

        // First call should select index 0
        let decision = strategy
            .select_deployment(&deployment_refs, "test", None)
            .await
            .unwrap();
        assert_eq!(decision.index, 0);

        // Second call should select index 1
        let decision = strategy
            .select_deployment(&deployment_refs, "test", None)
            .await
            .unwrap();
        assert_eq!(decision.index, 1);

        // Third call should select index 2
        let decision = strategy
            .select_deployment(&deployment_refs, "test", None)
            .await
            .unwrap();
        assert_eq!(decision.index, 2);

        // Fourth call should wrap around to index 0
        let decision = strategy
            .select_deployment(&deployment_refs, "test", None)
            .await
            .unwrap();
        assert_eq!(decision.index, 0);
    }

    #[tokio::test]
    async fn test_random_strategy() {
        let strategy = RandomStrategy;
        let deployments = [
            create_test_deployment("model1"),
            create_test_deployment("model2"),
        ];
        let deployment_refs: Vec<&ModelConfig> = deployments.iter().collect();

        // Random should select a valid index
        let decision = strategy
            .select_deployment(&deployment_refs, "test", None)
            .await
            .unwrap();
        assert!(decision.index < 2);
    }

    #[tokio::test]
    async fn test_create_strategy() {
        let strategy = create_strategy("simple", None);
        assert_eq!(strategy.name(), "simple");

        let strategy = create_strategy("round_robin", None);
        assert_eq!(strategy.name(), "round_robin");

        let strategy = create_strategy("random", None);
        assert_eq!(strategy.name(), "random");

        let strategy = create_strategy("weighted", None);
        assert_eq!(strategy.name(), "weighted");

        // Unknown strategy should fall back to simple
        let strategy = create_strategy("unknown", None);
        assert_eq!(strategy.name(), "simple");
    }
}
