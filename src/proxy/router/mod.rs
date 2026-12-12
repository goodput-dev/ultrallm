//! Model routing and load balancing
//!
//! Provides intelligent routing of requests to LLM providers with:
//! - Multiple routing strategies (simple, load balancing, lowest cost)
//! - Automatic fallbacks on failure
//! - Retry logic with exponential backoff
//! - Health-based routing decisions
#![allow(dead_code)]

use anyhow::{Context, Result};
use futures_util::future::join_all;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::providers::registry::ProviderConfig;
use crate::providers::registry::ProviderRegistry;
use crate::providers::ProviderTrait;
use crate::proxy::config::{ModelConfig, RouterSettings};
use crate::proxy::cost::CostService;

pub mod health;
pub mod semantic;
pub mod strategy;

pub use health::{HealthChecker, ProviderHealth};
pub use semantic::{IntentReference, SemanticRoutingConfig, SemanticRoutingStrategy};
pub use strategy::{
    ComplexityLevel, ExtendedRouteContext, Intent, IntentClassification, RoutingStrategy,
};

/// Router for handling model selection and request routing
pub struct ModelRouter {
    /// Available model configurations
    models: Vec<ModelConfig>,

    /// Index for O(1) model lookup: model_name -> indices into `models` vector
    model_index: HashMap<String, Vec<usize>>,

    /// Router settings
    settings: RouterSettings,

    /// Routing strategy
    strategy: Arc<dyn RoutingStrategy>,

    /// Health checker for providers
    health_checker: Arc<HealthChecker>,

    /// Cost service for cost-based routing
    cost_service: Option<Arc<CostService>>,

    /// Provider registry for creating provider instances
    provider_registry: Arc<ProviderRegistry>,

    /// Model group aliases (resolved at lookup time)
    model_aliases: HashMap<String, String>,

    /// Content policy fallbacks (when content is blocked, try these)
    content_policy_fallbacks: HashMap<String, Vec<String>>,

    /// Context window fallbacks (when context exceeds limit, try these)
    context_window_fallbacks: HashMap<String, Vec<String>>,
}

impl ModelRouter {
    /// Create a new model router
    pub fn new(
        models: Vec<ModelConfig>,
        settings: RouterSettings,
        cost_service: Option<Arc<CostService>>,
    ) -> Self {
        Self::with_registry(models, settings, cost_service, None)
    }

    /// Create a new model router with a custom provider registry
    pub fn with_registry(
        models: Vec<ModelConfig>,
        settings: RouterSettings,
        cost_service: Option<Arc<CostService>>,
        provider_registry: Option<Arc<ProviderRegistry>>,
    ) -> Self {
        // Determine routing strategy
        let strategy_name = settings.routing_strategy.as_deref().unwrap_or("simple");
        let strategy = strategy::create_strategy(strategy_name, cost_service.clone());

        // Configure health checker with cooldown settings
        let cooldown_time = settings.cooldown_time.unwrap_or(30);
        let allowed_fails = settings.allowed_fails.unwrap_or(3);
        let health_checker = Arc::new(HealthChecker::with_config(cooldown_time, allowed_fails));

        // Use provided registry or create default
        let provider_registry =
            provider_registry.unwrap_or_else(|| Arc::new(ProviderRegistry::with_defaults()));

        // Extract model aliases from settings
        let model_aliases = settings.model_group_alias.clone().unwrap_or_default();

        // Extract content policy and context window fallbacks
        let content_policy_fallbacks = settings
            .content_policy_fallbacks
            .clone()
            .unwrap_or_default();
        let context_window_fallbacks = settings
            .context_window_fallbacks
            .clone()
            .unwrap_or_default();

        // Build model index for O(1) lookup
        let mut model_index: HashMap<String, Vec<usize>> = HashMap::new();
        for (idx, model) in models.iter().enumerate() {
            model_index
                .entry(model.model_name.clone())
                .or_default()
                .push(idx);
        }

        Self {
            models,
            model_index,
            settings,
            strategy,
            health_checker,
            cost_service,
            provider_registry,
            model_aliases,
            content_policy_fallbacks,
            context_window_fallbacks,
        }
    }

    /// Route a request to an appropriate model deployment
    pub async fn route_request(
        &self,
        model_name: &str,
        input_tokens: Option<u32>,
    ) -> Result<RouteResult> {
        // Resolve model alias if one exists
        let resolved_model = self.resolve_model_alias(model_name);
        let model_name = resolved_model.as_str();

        // Find all deployments of the requested model
        let deployments = self.find_model_deployments(model_name);

        if deployments.is_empty() {
            anyhow::bail!("Model '{}' not found in configuration", model_name);
        }

        // Get deployment health status
        let healthy_deployments = self.filter_healthy_deployments(&deployments).await;

        if healthy_deployments.is_empty() {
            tracing::warn!("No healthy deployments for model '{}'", model_name);
            // Use all deployments as fallback
            return self
                .select_deployment(&deployments, model_name, input_tokens)
                .await;
        }

        self.select_deployment(&healthy_deployments, model_name, input_tokens)
            .await
    }

    /// Route a request with optional tag filtering
    ///
    /// When tags are provided and tag filtering is enabled, only deployments
    /// with matching tags will be considered. Tags match if the deployment
    /// has any of the requested tags.
    pub async fn route_request_with_tags(
        &self,
        model_name: &str,
        input_tokens: Option<u32>,
        request_tags: Option<&[String]>,
    ) -> Result<RouteResult> {
        // If no tags provided or tag filtering disabled, use regular routing
        if request_tags.is_none()
            || request_tags.map(|t| t.is_empty()).unwrap_or(true)
            || !self.settings.enable_tag_filtering.unwrap_or(false)
        {
            return self.route_request(model_name, input_tokens).await;
        }

        let tags = request_tags.unwrap();

        // Resolve model alias if one exists
        let resolved_model = self.resolve_model_alias(model_name);
        let model_name = resolved_model.as_str();

        // Find all deployments of the requested model
        let deployments = self.find_model_deployments(model_name);

        if deployments.is_empty() {
            anyhow::bail!("Model '{}' not found in configuration", model_name);
        }

        // Filter by tags first
        let tagged_deployments = self.filter_deployments_by_tags(&deployments, tags);

        if tagged_deployments.is_empty() {
            tracing::warn!(
                "No deployments matching tags {:?} for model '{}', falling back to all deployments",
                tags,
                model_name
            );
            // Fall back to regular routing without tag filter
            return self.route_request(model_name, input_tokens).await;
        }

        // Then filter by health
        let healthy_deployments = self.filter_healthy_deployments(&tagged_deployments).await;

        if healthy_deployments.is_empty() {
            tracing::warn!(
                "No healthy deployments matching tags {:?} for model '{}'",
                tags,
                model_name
            );
            // Use all tagged deployments as fallback
            return self
                .select_deployment(&tagged_deployments, model_name, input_tokens)
                .await;
        }

        self.select_deployment(&healthy_deployments, model_name, input_tokens)
            .await
    }

    /// Filter deployments by tags
    ///
    /// Returns deployments that have at least one matching tag from the requested tags.
    fn filter_deployments_by_tags<'a>(
        &self,
        deployments: &[&'a ModelConfig],
        request_tags: &[String],
    ) -> Vec<&'a ModelConfig> {
        deployments
            .iter()
            .filter(|deployment| {
                if let Some(deployment_tags) = &deployment.tags {
                    // Check if any of the request tags match the deployment's tags
                    request_tags.iter().any(|tag| deployment_tags.contains(tag))
                } else {
                    false
                }
            })
            .copied()
            .collect()
    }

    /// Execute a request with automatic retries and fallbacks
    pub async fn execute_with_retries<F, Fut, T>(
        &self,
        model_name: &str,
        input_tokens: Option<u32>,
        request_fn: F,
    ) -> Result<(T, RouteResult)>
    where
        F: Fn(Arc<dyn ProviderTrait>) -> Fut,
        Fut: std::future::Future<Output = Result<T>>,
    {
        let retry_policy = self.settings.retry_policy.as_ref();
        // Attempts per model: `num_retries` retries after the first attempt (LiteLLM), or
        // ultrallm's older `retry_policy.max_retries` total attempts.
        let max_retries = retry_policy
            .and_then(|p| p.max_retries)
            .or(self.settings.num_retries.map(|n| n + 1))
            .unwrap_or(3)
            .max(1);
        let backoff_factor = retry_policy.and_then(|p| p.backoff_factor).unwrap_or(2.0);
        let max_backoff = retry_policy.and_then(|p| p.max_backoff).unwrap_or(60);

        let mut last_error = None;

        // Get fallback chain
        let fallback_models = self.get_fallback_chain(model_name);
        let models_to_try = if fallback_models.is_empty() {
            vec![model_name.to_string()]
        } else {
            let mut chain = vec![model_name.to_string()];
            chain.extend(fallback_models);
            chain
        };

        // Try each model in the fallback chain
        for current_model in models_to_try {
            let mut attempt = 0;

            // Retry logic for current model
            while attempt < max_retries {
                match self.route_request(&current_model, input_tokens).await {
                    Ok(route_result) => {
                        let provider = route_result.provider.clone();
                        let deployment_id = route_result.deployment_id.clone();

                        let start = Instant::now();
                        match request_fn(provider.clone()).await {
                            Ok(result) => {
                                let latency = start.elapsed();

                                // Record success
                                self.health_checker
                                    .record_success(&deployment_id, latency)
                                    .await;

                                tracing::info!(
                                    "Request succeeded: model={}, deployment={}, attempt={}, latency={:?}",
                                    current_model, deployment_id, attempt + 1, latency
                                );

                                return Ok((result, route_result));
                            }
                            Err(err) => {
                                let latency = start.elapsed();

                                // Record failure
                                self.health_checker
                                    .record_failure(&deployment_id, latency)
                                    .await;

                                tracing::warn!(
                                    "Request failed: model={}, deployment={}, attempt={}, error={}",
                                    current_model,
                                    deployment_id,
                                    attempt + 1,
                                    err
                                );

                                last_error = Some(err);
                                attempt += 1;

                                if attempt < max_retries {
                                    // Calculate backoff delay
                                    let backoff_secs = (backoff_factor.powi(attempt as i32) as u64)
                                        .min(max_backoff);

                                    tracing::info!(
                                        "Retrying after {} seconds (attempt {}/{})",
                                        backoff_secs,
                                        attempt,
                                        max_retries
                                    );

                                    tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
                                }
                            }
                        }
                    }
                    Err(err) => {
                        tracing::error!("Failed to route request: {}", err);
                        last_error = Some(err);
                        break; // Move to next model in fallback chain
                    }
                }
            }

            // Log fallback attempt
            if current_model != model_name {
                tracing::info!(
                    "Exhausted retries for {}, trying fallback model: {}",
                    model_name,
                    current_model
                );
            }
        }

        // All retries and fallbacks exhausted
        Err(last_error.unwrap_or_else(|| {
            anyhow::anyhow!(
                "All retries exhausted for model '{}' and fallbacks",
                model_name
            )
        }))
    }

    /// Find all deployments of a model (O(1) lookup using index)
    fn find_model_deployments(&self, model_name: &str) -> Vec<&ModelConfig> {
        self.model_index
            .get(model_name)
            .map(|indices| indices.iter().map(|&idx| &self.models[idx]).collect())
            .unwrap_or_default()
    }

    /// Filter deployments by health status (parallel health checks)
    ///
    /// Uses concurrent health checks instead of sequential for better performance.
    /// With 10 deployments at 100ms each:
    /// - Sequential: 1000ms total
    /// - Parallel: ~100ms total
    async fn filter_healthy_deployments<'a>(
        &self,
        deployments: &[&'a ModelConfig],
    ) -> Vec<&'a ModelConfig> {
        if deployments.is_empty() {
            return Vec::new();
        }

        // Create health check futures for all deployments in parallel
        let health_futures = deployments.iter().map(|deployment| {
            let deployment_id = self.get_deployment_id(deployment);
            async move {
                let is_healthy = self.health_checker.is_healthy(&deployment_id).await;
                (*deployment, is_healthy)
            }
        });

        // Execute all health checks concurrently
        let results = join_all(health_futures).await;

        // Filter to healthy deployments
        results
            .into_iter()
            .filter_map(
                |(deployment, is_healthy)| {
                    if is_healthy {
                        Some(deployment)
                    } else {
                        None
                    }
                },
            )
            .collect()
    }

    /// Select a deployment using the routing strategy
    async fn select_deployment(
        &self,
        deployments: &[&ModelConfig],
        model_name: &str,
        input_tokens: Option<u32>,
    ) -> Result<RouteResult> {
        // Use routing strategy to select deployment
        let decision = self
            .strategy
            .select_deployment(deployments, model_name, input_tokens)
            .await?;

        // Create provider instance using the registry
        let provider_config = self.create_provider_config(decision.deployment);
        let provider = self
            .provider_registry
            .create_provider(&provider_config)
            .context("Failed to create provider")?;

        Ok(RouteResult {
            provider,
            deployment: decision.deployment.clone(),
            deployment_id: self.get_deployment_id(decision.deployment),
            estimated_cost: decision.estimated_cost,
        })
    }

    /// Fallback models for a model: its own `fallbacks` entry, else `default_fallbacks`.
    fn get_fallback_chain(&self, model_name: &str) -> Vec<String> {
        self.settings
            .fallbacks
            .as_ref()
            .and_then(|f| f.get(model_name))
            .cloned()
            .or_else(|| self.settings.default_fallbacks.clone())
            .unwrap_or_default()
            .into_iter()
            .filter(|m| m != model_name)
            .collect()
    }

    /// Resolve a model alias to the actual model name
    fn resolve_model_alias(&self, model_name: &str) -> String {
        if let Some(aliased_to) = self.model_aliases.get(model_name) {
            tracing::debug!("Resolved model alias '{}' -> '{}'", model_name, aliased_to);
            aliased_to.clone()
        } else {
            model_name.to_string()
        }
    }

    /// Get content policy fallbacks for a model
    pub fn get_content_policy_fallbacks(&self, model_name: &str) -> Vec<String> {
        self.content_policy_fallbacks
            .get(model_name)
            .cloned()
            .unwrap_or_default()
    }

    /// Get context window fallbacks for a model
    pub fn get_context_window_fallbacks(&self, model_name: &str) -> Vec<String> {
        self.context_window_fallbacks
            .get(model_name)
            .cloned()
            .unwrap_or_default()
    }

    /// Check if error indicates content policy violation
    pub fn is_content_policy_error(error: &anyhow::Error) -> bool {
        let error_str = error.to_string().to_lowercase();
        error_str.contains("content_policy")
            || error_str.contains("content policy")
            || error_str.contains("flagged")
            || error_str.contains("moderation")
            || error_str.contains("content_filter")
    }

    /// Check if error indicates context window exceeded
    pub fn is_context_window_error(error: &anyhow::Error) -> bool {
        let error_str = error.to_string().to_lowercase();
        error_str.contains("context_length")
            || error_str.contains("context length")
            || error_str.contains("token limit")
            || error_str.contains("maximum context")
            || error_str.contains("too many tokens")
    }

    /// Create provider configuration from model config
    fn create_provider_config(&self, model_config: &ModelConfig) -> ProviderConfig {
        Self::provider_config_for(model_config)
    }

    /// Everything a deployment's `litellm_params` says about reaching its
    /// provider, as a [`ProviderConfig`]: typed fields for the parameters
    /// LiteLLM documents (api_version, organization, timeouts, extra_headers,
    /// aws_*, vertex_*, azure_ad_token, custom_llm_provider) and every other
    /// key as JSON in `additional_params`.
    pub fn provider_config_for(model_config: &ModelConfig) -> ProviderConfig {
        use std::time::Duration;
        let p = &model_config.litellm_params;
        let mut extra = p.additional_params.clone();
        let mut take_str = |key: &str| -> Option<String> {
            match extra.remove(key) {
                Some(serde_json::Value::String(s)) if !s.is_empty() => Some(s),
                Some(serde_json::Value::Null) | None => None,
                Some(serde_json::Value::String(_)) => None,
                Some(other) => Some(other.to_string()),
            }
        };
        let organization = take_str("organization");
        let vertex_credentials = take_str("vertex_credentials");
        let azure_ad_token = take_str("azure_ad_token");
        let custom_llm_provider = take_str("custom_llm_provider");
        let aws_bedrock_runtime_endpoint = take_str("aws_bedrock_runtime_endpoint");
        let mut extra_headers = std::collections::HashMap::new();
        for key in ["headers", "extra_headers"] {
            if let Some(serde_json::Value::Object(map)) = extra.remove(key) {
                for (k, v) in map {
                    let v = match v {
                        serde_json::Value::String(s) => s,
                        other => other.to_string(),
                    };
                    extra_headers.insert(k, v);
                }
            }
        }
        ProviderConfig {
            provider_type: String::new(), // custom_llm_provider, else the model prefix
            model: p.model.clone(),
            api_key: p.api_key.clone().filter(|k| !k.is_empty()),
            api_base: p.api_base.clone().filter(|b| !b.is_empty()),
            api_version: p.api_version.clone(),
            organization,
            timeout: p.timeout.filter(|t| *t > 0).map(Duration::from_secs),
            stream_timeout: p.stream_timeout.filter(|t| *t > 0).map(Duration::from_secs),
            extra_headers,
            aws_access_key_id: p.aws_access_key_id.clone(),
            aws_secret_access_key: p.aws_secret_access_key.clone(),
            aws_session_token: p.aws_session_token.clone(),
            aws_region_name: p.aws_region_name.clone(),
            aws_bedrock_runtime_endpoint,
            vertex_project: p.vertex_project.clone(),
            vertex_location: p.vertex_location.clone(),
            vertex_credentials,
            azure_ad_token,
            custom_llm_provider,
            additional_params: extra,
        }
    }

    /// Get deployment ID (unique identifier for a model deployment)
    fn get_deployment_id(&self, model_config: &ModelConfig) -> String {
        format!(
            "{}:{}:{}",
            model_config.model_name,
            model_config.litellm_params.model,
            model_config
                .litellm_params
                .api_base
                .as_deref()
                .unwrap_or("default")
        )
    }

    /// Get router statistics
    pub async fn get_stats(&self) -> RouterStats {
        let health_stats = self.health_checker.get_all_stats().await;

        RouterStats {
            total_models: self.models.len(),
            healthy_deployments: health_stats.values().filter(|h| h.is_healthy).count(),
            total_deployments: health_stats.len(),
            deployment_stats: health_stats,
        }
    }

    /// Get a reference to the health checker
    pub fn health_checker(&self) -> Arc<HealthChecker> {
        self.health_checker.clone()
    }

    /// Get the configured models
    pub fn models(&self) -> &[ModelConfig] {
        &self.models
    }
}

/// Result of routing a request
pub struct RouteResult {
    /// Selected provider instance
    pub provider: Arc<dyn ProviderTrait>,

    /// Selected model deployment
    pub deployment: ModelConfig,

    /// Deployment identifier
    pub deployment_id: String,

    /// Estimated cost for this route
    pub estimated_cost: Option<f64>,
}

/// Router statistics
#[derive(Debug, Clone)]
pub struct RouterStats {
    pub total_models: usize,
    pub healthy_deployments: usize,
    pub total_deployments: usize,
    pub deployment_stats: HashMap<String, ProviderHealth>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_test_model(name: &str, provider: &str) -> ModelConfig {
        use crate::proxy::config::LiteLLMParams;

        ModelConfig {
            model_name: name.to_string(),
            litellm_params: LiteLLMParams {
                model: provider.to_string(),
                api_key: Some("test-key".to_string()),
                ..Default::default()
            },
            model_info: None,
            rpm: None,
            tpm: None,
            tags: None,
        }
    }

    #[tokio::test]
    async fn test_find_model_deployments() {
        let models = vec![
            create_test_model("gpt-4", "openai/gpt-4"),
            create_test_model("gpt-4", "openai/gpt-4"), // Duplicate for load balancing
            create_test_model("claude", "anthropic/claude-3-opus"),
        ];

        let settings = RouterSettings {
            routing_strategy: Some("simple".to_string()),
            ..Default::default()
        };

        let router = ModelRouter::new(models, settings, None);

        let gpt4_deployments = router.find_model_deployments("gpt-4");
        assert_eq!(gpt4_deployments.len(), 2);

        let claude_deployments = router.find_model_deployments("claude");
        assert_eq!(claude_deployments.len(), 1);

        let nonexistent = router.find_model_deployments("nonexistent");
        assert_eq!(nonexistent.len(), 0);
    }
}
