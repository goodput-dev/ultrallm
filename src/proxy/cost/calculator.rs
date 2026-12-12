//! Cost calculator over the model cost map.
//!
//! A thin, backwards-compatible wrapper over [`super::model_map`]: `model` is looked up
//! in the LiteLLM map with `provider` as a hint. Unknown models cost 0 (with a one-time
//! warning); no rate is invented. Prefer the deployment-aware functions in
//! [`super::model_map`] (`cost_for_usage`, `estimate_request_cost`) in new code.

use anyhow::Result;
use serde_json::{json, Value};
use std::collections::HashMap;

use super::model_map::{self, CostOverrides, UsageTokens};
use super::CostResult;

/// Cost calculator for LLM requests
pub struct CostCalculator {
    _private: (),
}

/// Uses `provider` as a lookup hint when the map knows the model under that provider,
/// and ignores it otherwise (callers pass loose provider names like `azure_openai`).
fn overrides_for_provider(model: &str, provider: &str) -> CostOverrides {
    let hint = Some(provider.to_string())
        .filter(|p| !p.is_empty() && p != "unknown")
        .filter(|p| {
            model_map::ModelCostMap::embedded()
                .lookup(model, Some(p))
                .is_some()
        });
    CostOverrides {
        provider: hint,
        ..Default::default()
    }
}

impl CostCalculator {
    /// Create new cost calculator
    pub async fn new() -> Result<Self> {
        // Parse the embedded map now rather than on the first request.
        let _ = model_map::ModelCostMap::embedded();
        Ok(Self { _private: () })
    }

    /// Calculate cost for a request.
    ///
    /// `input_tokens` is the prompt token count including any cached tokens (OpenAI
    /// convention). `additional_params` may carry `cached_tokens` /
    /// `cache_read_input_tokens`, `cache_creation_input_tokens` and `reasoning_tokens`,
    /// which are priced at the map's cache and reasoning rates.
    pub async fn calculate_cost(
        &self,
        model: &str,
        provider: &str,
        input_tokens: u32,
        output_tokens: u32,
        additional_params: Option<HashMap<String, Value>>,
    ) -> Result<CostResult> {
        let params = additional_params.unwrap_or_default();
        let get = |k: &str| params.get(k).and_then(Value::as_u64).unwrap_or(0);
        let cache_read = get("cached_tokens").max(get("cache_read_input_tokens"));
        let usage = json!({
            "prompt_tokens": input_tokens,
            "completion_tokens": output_tokens,
            "prompt_tokens_details": {"cached_tokens": cache_read},
            "cache_creation_input_tokens": get("cache_creation_input_tokens"),
            "completion_tokens_details": {"reasoning_tokens": get("reasoning_tokens")},
        });
        let breakdown =
            model_map::breakdown_for_usage(model, &usage, &overrides_for_provider(model, provider));

        let mut cost_breakdown = HashMap::new();
        cost_breakdown.insert("input_tokens".to_string(), breakdown.input_cost);
        cost_breakdown.insert("output_tokens".to_string(), breakdown.output_cost);
        if breakdown.cache_read_cost > 0.0 {
            cost_breakdown.insert("cache_read".to_string(), breakdown.cache_read_cost);
        }
        if breakdown.cache_creation_cost > 0.0 {
            cost_breakdown.insert("cache_creation".to_string(), breakdown.cache_creation_cost);
        }
        if breakdown.reasoning_cost > 0.0 {
            cost_breakdown.insert("reasoning_tokens".to_string(), breakdown.reasoning_cost);
        }

        let input_cost =
            breakdown.input_cost + breakdown.cache_read_cost + breakdown.cache_creation_cost;
        let output_cost = breakdown.output_cost + breakdown.reasoning_cost;
        Ok(CostResult {
            total_cost: breakdown.total,
            input_cost,
            output_cost,
            input_tokens,
            output_tokens,
            model: model.to_string(),
            provider: provider.to_string(),
            cost_breakdown,
        })
    }

    /// Cost of an OpenAI- or Anthropic-shaped `usage` object for a deployment model.
    pub fn cost_for_usage(
        &self,
        deployment_model: &str,
        usage: &Value,
        overrides: &CostOverrides,
    ) -> f64 {
        model_map::cost_for_usage(deployment_model, usage, overrides)
    }

    /// Estimate cost before making request
    pub async fn estimate_cost(
        &self,
        model: &str,
        provider: &str,
        estimated_input_tokens: u32,
        estimated_output_tokens: u32,
    ) -> Result<f64> {
        Ok(model_map::estimate_request_cost(
            model,
            estimated_input_tokens as u64,
            Some(estimated_output_tokens as u64),
            &overrides_for_provider(model, provider),
        ))
    }

    /// Per-token input and output prices for a model; `(0.0, 0.0)` when unknown.
    pub async fn get_model_pricing_info(&self, model: &str, provider: &str) -> Result<(f64, f64)> {
        Ok(
            model_map::resolve_pricing(model, &overrides_for_provider(model, provider))
                .map(|e| {
                    (
                        e.input_cost_per_token.unwrap_or(0.0),
                        e.output_cost_per_token.unwrap_or(0.0),
                    )
                })
                .unwrap_or((0.0, 0.0)),
        )
    }

    /// Token counts parsed from a usage object (exposed for callers that log them).
    pub fn usage_tokens(usage: &Value) -> UsageTokens {
        UsageTokens::from_usage(usage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rates(model: &str) -> (f64, f64) {
        let e = model_map::model_info(model).unwrap();
        (
            e.input_cost_per_token.unwrap(),
            e.output_cost_per_token.unwrap(),
        )
    }

    #[tokio::test]
    async fn basic_cost_matches_map() {
        let calculator = CostCalculator::new().await.unwrap();
        let (i, o) = rates("gpt-4o");
        let result = calculator
            .calculate_cost("gpt-4o", "openai", 1000, 500, None)
            .await
            .unwrap();
        assert!((result.total_cost - (1000.0 * i + 500.0 * o)).abs() < 1e-12);
        assert_eq!(result.input_tokens, 1000);
        assert!(result.cost_breakdown.contains_key("input_tokens"));
        assert!(result.cost_breakdown.contains_key("output_tokens"));
    }

    #[tokio::test]
    async fn provider_prefixed_model_and_hint() {
        let calculator = CostCalculator::new().await.unwrap();
        let a = calculator
            .calculate_cost("openai/gpt-4o", "openai", 1000, 500, None)
            .await
            .unwrap();
        let b = calculator
            .calculate_cost("gpt-4o", "unknown", 1000, 500, None)
            .await
            .unwrap();
        assert_eq!(a.total_cost, b.total_cost);
        assert!(a.total_cost > 0.0);
    }

    #[tokio::test]
    async fn unknown_model_costs_zero() {
        let calculator = CostCalculator::new().await.unwrap();
        let r = calculator
            .calculate_cost("unknown-model-xyz", "unknown-provider", 1000, 500, None)
            .await
            .unwrap();
        assert_eq!(r.total_cost, 0.0);
        assert_eq!(
            calculator
                .get_model_pricing_info("unknown-model-xyz", "unknown-provider")
                .await
                .unwrap(),
            (0.0, 0.0)
        );
    }

    #[tokio::test]
    async fn cache_params_reduce_cost() {
        let calculator = CostCalculator::new().await.unwrap();
        let plain = calculator
            .calculate_cost("claude-sonnet-4-5", "anthropic", 1000, 100, None)
            .await
            .unwrap();
        let mut params = HashMap::new();
        params.insert("cache_read_input_tokens".to_string(), json!(800));
        let cached = calculator
            .calculate_cost("claude-sonnet-4-5", "anthropic", 1000, 100, Some(params))
            .await
            .unwrap();
        assert!(cached.total_cost < plain.total_cost);
        assert!(cached.cost_breakdown.contains_key("cache_read"));
    }

    #[tokio::test]
    async fn cost_scales_linearly() {
        let calculator = CostCalculator::new().await.unwrap();
        let small = calculator
            .calculate_cost("gpt-4o", "openai", 100, 50, None)
            .await
            .unwrap();
        let large = calculator
            .calculate_cost("gpt-4o", "openai", 1000, 500, None)
            .await
            .unwrap();
        assert!((large.total_cost / small.total_cost - 10.0).abs() < 1e-9);
    }

    #[tokio::test]
    async fn estimate_and_pricing_info() {
        let calculator = CostCalculator::new().await.unwrap();
        let (i, o) = rates("gpt-4o");
        let est = calculator
            .estimate_cost("gpt-4o", "openai", 1000, 500)
            .await
            .unwrap();
        assert!((est - (1000.0 * i + 500.0 * o)).abs() < 1e-12);
        assert_eq!(
            calculator
                .get_model_pricing_info("gpt-4o", "openai")
                .await
                .unwrap(),
            (i, o)
        );
    }
}
