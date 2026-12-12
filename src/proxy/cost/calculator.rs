//! Cost calculation engine
//!
//! Calculates costs for LLM requests based on model pricing, token usage,
//! and provider-specific pricing models.
#![allow(clippy::too_many_arguments)]

use anyhow::Result;
use serde_json::Value;
use std::collections::HashMap;

use super::{CostResult, ModelPricing};

/// Cost calculator for LLM requests
pub struct CostCalculator {
    model_pricing: ModelPricing,
}

impl CostCalculator {
    /// Create new cost calculator
    pub async fn new() -> Result<Self> {
        let model_pricing = ModelPricing::load().await?;

        Ok(Self { model_pricing })
    }

    /// Calculate cost for a request
    pub async fn calculate_cost(
        &self,
        model: &str,
        provider: &str,
        input_tokens: u32,
        output_tokens: u32,
        additional_params: Option<HashMap<String, Value>>,
    ) -> Result<CostResult> {
        // Get model pricing information
        let pricing = self.model_pricing.get_pricing(model, provider).await?;

        // Calculate base token costs
        let input_cost = (input_tokens as f64) * pricing.input_cost_per_token;
        let output_cost = (output_tokens as f64) * pricing.output_cost_per_token;

        let mut cost_breakdown = HashMap::new();
        cost_breakdown.insert("input_tokens".to_string(), input_cost);
        cost_breakdown.insert("output_tokens".to_string(), output_cost);

        // Apply provider-specific cost adjustments
        let adjusted_costs = self
            .apply_provider_adjustments(
                provider,
                input_cost,
                output_cost,
                input_tokens,
                output_tokens,
                additional_params,
                &mut cost_breakdown,
            )
            .await?;

        let total_cost = adjusted_costs.0 + adjusted_costs.1;

        Ok(CostResult {
            total_cost,
            input_cost: adjusted_costs.0,
            output_cost: adjusted_costs.1,
            input_tokens,
            output_tokens,
            model: model.to_string(),
            provider: provider.to_string(),
            cost_breakdown,
        })
    }

    /// Apply provider-specific cost adjustments
    async fn apply_provider_adjustments(
        &self,
        provider: &str,
        mut input_cost: f64,
        mut output_cost: f64,
        input_tokens: u32,
        output_tokens: u32,
        additional_params: Option<HashMap<String, Value>>,
        cost_breakdown: &mut HashMap<String, f64>,
    ) -> Result<(f64, f64)> {
        match provider {
            "anthropic" => {
                // Handle Claude prompt caching
                if let Some(params) = &additional_params {
                    if let Some(cache_creation_tokens) = params.get("cache_creation_input_tokens") {
                        if let Some(tokens) = cache_creation_tokens.as_u64() {
                            let cache_cost = (tokens as f64) * 0.00001125; // Cache creation cost
                            input_cost += cache_cost;
                            cost_breakdown.insert("cache_creation".to_string(), cache_cost);
                        }
                    }

                    if let Some(cache_read_tokens) = params.get("cache_read_input_tokens") {
                        if let Some(tokens) = cache_read_tokens.as_u64() {
                            let cache_read_cost = (tokens as f64) * 0.0000015; // Cache read cost
                            input_cost += cache_read_cost;
                            cost_breakdown.insert("cache_read".to_string(), cache_read_cost);
                        }
                    }
                }
            }

            "openai" => {
                // Handle reasoning tokens for o1 models
                if let Some(params) = &additional_params {
                    if let Some(reasoning_tokens) = params.get("reasoning_tokens") {
                        if let Some(tokens) = reasoning_tokens.as_u64() {
                            let reasoning_cost = (tokens as f64) * 0.00006; // o1 reasoning cost
                            output_cost += reasoning_cost;
                            cost_breakdown.insert("reasoning_tokens".to_string(), reasoning_cost);
                        }
                    }
                }

                // Handle batch processing discount (50% off)
                if let Some(params) = &additional_params {
                    if params
                        .get("is_batch")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false)
                    {
                        input_cost *= 0.5;
                        output_cost *= 0.5;
                        cost_breakdown
                            .insert("batch_discount".to_string(), -(input_cost + output_cost));
                    }
                }
            }

            "google" | "vertex_ai" => {
                // Handle different regions and context lengths
                if input_tokens + output_tokens > 128000 {
                    // Higher cost for longer contexts
                    input_cost *= 1.5;
                    output_cost *= 1.5;
                    cost_breakdown.insert(
                        "long_context_multiplier".to_string(),
                        input_cost + output_cost,
                    );
                }
            }

            "aws" | "bedrock" => {
                // Handle region-specific pricing
                if let Some(params) = &additional_params {
                    if let Some(region) = params.get("region").and_then(|v| v.as_str()) {
                        let region_multiplier = match region {
                            "us-east-1" => 1.0,
                            "us-west-2" => 1.1,
                            "eu-west-1" => 1.2,
                            _ => 1.0,
                        };
                        input_cost *= region_multiplier;
                        output_cost *= region_multiplier;
                        if region_multiplier != 1.0 {
                            cost_breakdown.insert(
                                "region_adjustment".to_string(),
                                (input_cost + output_cost) * (region_multiplier - 1.0),
                            );
                        }
                    }
                }
            }

            "replicate" => {
                // Handle per-second billing for some models
                if let Some(params) = &additional_params {
                    if let Some(duration) = params.get("duration_seconds") {
                        if let Some(seconds) = duration.as_f64() {
                            let time_cost = seconds * 0.00025; // Example per-second cost
                            cost_breakdown.insert("time_based_cost".to_string(), time_cost);
                            return Ok((input_cost, output_cost + time_cost));
                        }
                    }
                }
            }

            "openrouter" => {
                // Apply OpenRouter markup
                input_cost *= 1.1; // 10% markup
                output_cost *= 1.1;
                cost_breakdown.insert(
                    "openrouter_markup".to_string(),
                    (input_cost + output_cost) * 0.1,
                );
            }

            _ => {
                // Default provider, no adjustments
            }
        }

        Ok((input_cost, output_cost))
    }

    /// Estimate cost before making request
    pub async fn estimate_cost(
        &self,
        model: &str,
        provider: &str,
        estimated_input_tokens: u32,
        estimated_output_tokens: u32,
    ) -> Result<f64> {
        let cost_result = self
            .calculate_cost(
                model,
                provider,
                estimated_input_tokens,
                estimated_output_tokens,
                None,
            )
            .await?;

        Ok(cost_result.total_cost)
    }

    /// Get cost per token for a model
    pub async fn get_model_pricing_info(&self, model: &str, provider: &str) -> Result<(f64, f64)> {
        let pricing = self.model_pricing.get_pricing(model, provider).await?;
        Ok((pricing.input_cost_per_token, pricing.output_cost_per_token))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_create_cost_calculator() {
        let calculator = CostCalculator::new().await;
        assert!(calculator.is_ok());
    }

    #[tokio::test]
    async fn test_calculate_basic_cost() {
        let calculator = CostCalculator::new().await.unwrap();

        let result = calculator
            .calculate_cost("gpt-4o", "openai", 1000, 500, None)
            .await
            .unwrap();

        assert!(result.total_cost > 0.0);
        assert_eq!(result.input_tokens, 1000);
        assert_eq!(result.output_tokens, 500);
        assert_eq!(result.model, "gpt-4o");
        assert_eq!(result.provider, "openai");
    }

    #[tokio::test]
    async fn test_cost_breakdown_exists() {
        let calculator = CostCalculator::new().await.unwrap();

        let result = calculator
            .calculate_cost("gpt-4o", "openai", 1000, 500, None)
            .await
            .unwrap();

        assert!(result.cost_breakdown.contains_key("input_tokens"));
        assert!(result.cost_breakdown.contains_key("output_tokens"));
    }

    #[tokio::test]
    async fn test_anthropic_cache_creation_cost() {
        let calculator = CostCalculator::new().await.unwrap();

        let mut params = HashMap::new();
        params.insert(
            "cache_creation_input_tokens".to_string(),
            serde_json::json!(1000),
        );

        let result = calculator
            .calculate_cost(
                "claude-3-5-sonnet-20241022",
                "anthropic",
                1000,
                500,
                Some(params),
            )
            .await
            .unwrap();

        assert!(result.cost_breakdown.contains_key("cache_creation"));
    }

    #[tokio::test]
    async fn test_anthropic_cache_read_cost() {
        let calculator = CostCalculator::new().await.unwrap();

        let mut params = HashMap::new();
        params.insert(
            "cache_read_input_tokens".to_string(),
            serde_json::json!(5000),
        );

        let result = calculator
            .calculate_cost(
                "claude-3-5-sonnet-20241022",
                "anthropic",
                1000,
                500,
                Some(params),
            )
            .await
            .unwrap();

        assert!(result.cost_breakdown.contains_key("cache_read"));
    }

    #[tokio::test]
    async fn test_openai_batch_discount() {
        let calculator = CostCalculator::new().await.unwrap();

        // Without batch
        let result_normal = calculator
            .calculate_cost("gpt-4o", "openai", 1000, 500, None)
            .await
            .unwrap();

        // With batch discount
        let mut params = HashMap::new();
        params.insert("is_batch".to_string(), serde_json::json!(true));

        let result_batch = calculator
            .calculate_cost("gpt-4o", "openai", 1000, 500, Some(params))
            .await
            .unwrap();

        // Batch should be cheaper (50% discount)
        assert!(result_batch.total_cost < result_normal.total_cost);
        assert!(result_batch.cost_breakdown.contains_key("batch_discount"));
    }

    #[tokio::test]
    async fn test_openai_reasoning_tokens() {
        let calculator = CostCalculator::new().await.unwrap();

        let mut params = HashMap::new();
        params.insert("reasoning_tokens".to_string(), serde_json::json!(1000));

        let result = calculator
            .calculate_cost("o1-preview", "openai", 1000, 500, Some(params))
            .await
            .unwrap();

        assert!(result.cost_breakdown.contains_key("reasoning_tokens"));
    }

    #[tokio::test]
    async fn test_openrouter_markup() {
        let calculator = CostCalculator::new().await.unwrap();

        let result = calculator
            .calculate_cost("gpt-4o", "openrouter", 1000, 500, None)
            .await
            .unwrap();

        assert!(result.cost_breakdown.contains_key("openrouter_markup"));
    }

    #[tokio::test]
    async fn test_bedrock_region_pricing() {
        let calculator = CostCalculator::new().await.unwrap();

        let mut params_east = HashMap::new();
        params_east.insert("region".to_string(), serde_json::json!("us-east-1"));

        let mut params_west = HashMap::new();
        params_west.insert("region".to_string(), serde_json::json!("us-west-2"));

        let result_east = calculator
            .calculate_cost("claude-3-haiku", "bedrock", 1000, 500, Some(params_east))
            .await
            .unwrap();

        let result_west = calculator
            .calculate_cost("claude-3-haiku", "bedrock", 1000, 500, Some(params_west))
            .await
            .unwrap();

        // us-west-2 should be more expensive (1.1x multiplier)
        assert!(result_west.total_cost > result_east.total_cost);
    }

    #[tokio::test]
    async fn test_estimate_cost() {
        let calculator = CostCalculator::new().await.unwrap();

        let estimated = calculator
            .estimate_cost("gpt-4o", "openai", 1000, 500)
            .await
            .unwrap();

        assert!(estimated > 0.0);
    }

    #[tokio::test]
    async fn test_get_model_pricing_info() {
        let calculator = CostCalculator::new().await.unwrap();

        let (input_cost, output_cost) = calculator
            .get_model_pricing_info("gpt-4o", "openai")
            .await
            .unwrap();

        assert!(input_cost > 0.0);
        assert!(output_cost > 0.0);
        // Output typically costs more than input
        assert!(output_cost > input_cost);
    }

    #[tokio::test]
    async fn test_cost_scales_with_tokens() {
        let calculator = CostCalculator::new().await.unwrap();

        let result_small = calculator
            .calculate_cost("gpt-4o", "openai", 100, 50, None)
            .await
            .unwrap();

        let result_large = calculator
            .calculate_cost("gpt-4o", "openai", 1000, 500, None)
            .await
            .unwrap();

        // 10x tokens should result in 10x cost
        let ratio = result_large.total_cost / result_small.total_cost;
        assert!((ratio - 10.0).abs() < 0.01);
    }

    #[tokio::test]
    async fn test_groq_is_cheaper_than_openai() {
        let calculator = CostCalculator::new().await.unwrap();

        let openai_cost = calculator
            .calculate_cost("gpt-4o", "openai", 1000, 500, None)
            .await
            .unwrap();

        let groq_cost = calculator
            .calculate_cost("llama-3.1-8b-instant", "groq", 1000, 500, None)
            .await
            .unwrap();

        assert!(groq_cost.total_cost < openai_cost.total_cost);
    }
}
