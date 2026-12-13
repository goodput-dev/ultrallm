//! Cost calculation and tracking system
//!
//! Provides comprehensive cost tracking for LLM requests with support for
//! multiple providers, model-specific pricing, and enterprise budget management.

pub mod budget;
pub mod calculator;
pub mod model_map;
pub mod pricing;
pub mod tracker;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

pub use budget::BudgetManager;
pub use calculator::CostCalculator;
pub use model_map::{CostBreakdown, CostOverrides, ModelCostEntry, ModelCostMap, UsageTokens};
pub use tracker::CostTracker;

use crate::proxy::config::ProxyConfig;

/// Cost calculation result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CostResult {
    /// Total cost in USD
    pub total_cost: f64,

    /// Input tokens cost
    pub input_cost: f64,

    /// Output tokens cost
    pub output_cost: f64,

    /// Number of input tokens
    pub input_tokens: u32,

    /// Number of output tokens
    pub output_tokens: u32,

    /// Model used for calculation
    pub model: String,

    /// Provider used
    pub provider: String,

    /// Additional cost breakdown
    pub cost_breakdown: HashMap<String, f64>,
}

/// Budget limit configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BudgetLimit {
    pub id: Uuid,
    pub entity_type: BudgetEntityType,
    pub entity_id: String,
    pub limit_type: BudgetLimitType,
    pub limit_value: f64,
    pub current_usage: f64,
    pub reset_at: Option<chrono::DateTime<chrono::Utc>>,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

/// Budget entity types
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum BudgetEntityType {
    User,
    Team,
    Organization,
    Model,
    Global,
}

/// Budget limit types
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum BudgetLimitType {
    Daily,
    Weekly,
    Monthly,
    Total,
}

/// Spend tracking record
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpendRecord {
    pub id: Uuid,
    pub user_id: Option<Uuid>,
    pub api_key_id: Option<Uuid>,
    pub model: String,
    pub provider: String,
    pub cost: f64,
    pub input_tokens: u32,
    pub output_tokens: u32,
    pub request_id: String,
    pub start_time: chrono::DateTime<chrono::Utc>,
    pub end_time: chrono::DateTime<chrono::Utc>,
    pub metadata: HashMap<String, serde_json::Value>,
}

/// Cost service for unified cost operations
pub struct CostService {
    pub calculator: CostCalculator,
    pub tracker: CostTracker,
    pub budget_manager: BudgetManager,
}

impl CostService {
    /// Create new cost service
    pub async fn new(
        database: Arc<dyn crate::proxy::database::DatabaseAdapter>,
        config: Arc<ProxyConfig>,
    ) -> Result<Self> {
        let calculator = CostCalculator::new().await?;
        let tracker = CostTracker::new(database.clone(), config).await?;
        let budget_manager = BudgetManager::new(database).await?;

        Ok(Self {
            calculator,
            tracker,
            budget_manager,
        })
    }

    /// The cost-map entry for a model (looked up like a deployment model, e.g.
    /// `openai/gpt-4o` or `gpt-4o`): context window (`max_input_tokens`,
    /// `max_output_tokens`), `mode`, prices and `supports_*` flags. No overrides applied.
    pub fn model_info(&self, model: &str) -> Option<ModelCostEntry> {
        model_map::model_info(model)
    }

    /// The effective pricing for a configured deployment: the map entry for its
    /// `litellm_params.model` with its `litellm_params` / `model_info` cost overrides.
    pub fn deployment_pricing(
        &self,
        deployment: &crate::proxy::config::ModelConfig,
    ) -> Option<ModelCostEntry> {
        model_map::resolve_pricing(
            &deployment.litellm_params.model,
            &CostOverrides::from_deployment(deployment),
        )
    }

    /// Cost in USD of a response `usage` object (OpenAI or Anthropic shape, cached and
    /// reasoning tokens included) for a deployment model. 0 for unknown models.
    pub fn cost_for_usage(
        &self,
        deployment_model: &str,
        usage: &serde_json::Value,
        overrides: &CostOverrides,
    ) -> f64 {
        model_map::cost_for_usage(deployment_model, usage, overrides)
    }

    /// [`Self::cost_for_usage`] for a configured deployment (applies its overrides).
    pub fn cost_for_deployment(
        &self,
        deployment: &crate::proxy::config::ModelConfig,
        usage: &serde_json::Value,
    ) -> f64 {
        model_map::cost_for_usage(
            &deployment.litellm_params.model,
            usage,
            &CostOverrides::from_deployment(deployment),
        )
    }

    /// Pre-request estimate for a model group (the most expensive deployment named
    /// `model_name`): prompt tokens × input price + output tokens × output price, with
    /// output tokens from `max_completion_tokens`/`max_tokens` or
    /// [`model_map::DEFAULT_ESTIMATED_OUTPUT_TOKENS`].
    pub fn estimate_request_cost(
        &self,
        deployments: &[crate::proxy::config::ModelConfig],
        model_name: &str,
        prompt_tokens: u64,
        max_output_tokens: Option<u64>,
    ) -> f64 {
        model_map::estimate_for_model_group(
            deployments,
            model_name,
            prompt_tokens,
            max_output_tokens,
        )
    }

    /// Calculate cost for a request
    pub async fn calculate_cost(
        &self,
        model: &str,
        provider: &str,
        input_tokens: u32,
        output_tokens: u32,
        additional_params: Option<HashMap<String, serde_json::Value>>,
    ) -> Result<CostResult> {
        self.calculator
            .calculate_cost(
                model,
                provider,
                input_tokens,
                output_tokens,
                additional_params,
            )
            .await
    }

    /// Check if request is within budget
    pub async fn check_budget(
        &self,
        user_id: Option<Uuid>,
        api_key_id: Option<Uuid>,
        estimated_cost: f64,
    ) -> Result<bool> {
        self.budget_manager
            .check_budget(user_id, api_key_id, estimated_cost)
            .await
    }

    /// Track spend for completed request
    pub async fn track_spend(&self, spend_record: SpendRecord) -> Result<()> {
        // Record the spend
        self.tracker.record_spend(spend_record.clone()).await?;

        // Update budget usage
        self.budget_manager
            .update_usage(
                spend_record.user_id,
                spend_record.api_key_id,
                spend_record.cost,
            )
            .await?;

        Ok(())
    }

    /// Get spend analytics for date range
    pub async fn get_spend_analytics(
        &self,
        user_id: Option<Uuid>,
        start: chrono::DateTime<chrono::Utc>,
        end: chrono::DateTime<chrono::Utc>,
    ) -> Result<serde_json::Value> {
        self.tracker.get_spend_analytics(user_id, start, end).await
    }

    /// Get budget status
    pub async fn get_budget_status(
        &self,
        user_id: Option<Uuid>,
        api_key_id: Option<Uuid>,
    ) -> Result<Vec<BudgetLimit>> {
        self.budget_manager
            .get_budget_status(user_id, api_key_id)
            .await
    }
}
