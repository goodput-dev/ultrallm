//! Model pricing database
//!
//! Maintains pricing information for 800+ models across all supported providers
//! with support for dynamic pricing updates and provider-specific features.
//!
//! Optimized for O(1) lookups using dual-index structure:
//! - Primary index: provider/model (e.g., "openai/gpt-4o")
//! - Secondary index: model-only (e.g., "gpt-4o")

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

/// Model pricing information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelPricingInfo {
    pub model: String,
    pub provider: String,
    pub input_cost_per_token: f64,
    pub output_cost_per_token: f64,
    pub context_window: u32,
    pub max_output_tokens: Option<u32>,
    pub supports_streaming: bool,
    pub supports_function_calling: bool,
    pub supports_vision: bool,
    pub batch_discount: Option<f64>,
    pub cache_read_discount: Option<f64>,
    pub regional_pricing: Option<HashMap<String, RegionalPricing>>,
}

/// Regional pricing variations
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegionalPricing {
    pub input_cost_per_token: f64,
    pub output_cost_per_token: f64,
    pub availability: bool,
}

/// Model pricing database with O(1) lookups
///
/// Uses dual-index structure for efficient lookups:
/// - `pricing_data`: provider/model -> pricing (e.g., "openai/gpt-4o")
/// - `model_index`: model-only -> pricing (e.g., "gpt-4o")
pub struct ModelPricing {
    /// Primary index: provider/model -> Arc<ModelPricingInfo>
    pricing_data: HashMap<String, Arc<ModelPricingInfo>>,
    /// Secondary index: model-only -> Arc<ModelPricingInfo>
    model_index: HashMap<String, Arc<ModelPricingInfo>>,
}

impl ModelPricing {
    /// Load pricing data from embedded JSON file.
    ///
    /// The pricing data is embedded at compile time via `include_str!` for
    /// zero-config deployment. Use `load_from_file()` to overlay runtime
    /// pricing from an external file.
    pub async fn load() -> Result<Self> {
        let pricing_json = include_str!("../../../data/pricing.json");
        Self::load_from_json(pricing_json)
    }

    /// Load pricing from a JSON string.
    fn load_from_json(json_str: &str) -> Result<Self> {
        let entries: Vec<ModelPricingInfo> = serde_json::from_str(json_str)
            .map_err(|e| anyhow::anyhow!("Failed to parse pricing JSON: {}", e))?;

        let mut pricing_data = HashMap::with_capacity(entries.len());
        let mut model_index = HashMap::with_capacity(entries.len());

        for info in entries {
            let key = format!("{}/{}", info.provider, info.model);
            let arc_info = Arc::new(info);
            pricing_data.insert(key, arc_info.clone());
            model_index.insert(arc_info.model.clone(), arc_info);
        }

        Ok(Self {
            pricing_data,
            model_index,
        })
    }

    /// Load pricing from an external JSON file, overlaying the embedded defaults.
    pub async fn load_with_override(override_path: &std::path::Path) -> Result<Self> {
        let mut pricing = Self::load().await?;

        if override_path.exists() {
            let override_json = std::fs::read_to_string(override_path)
                .map_err(|e| anyhow::anyhow!("Failed to read pricing override file: {}", e))?;
            let entries: Vec<ModelPricingInfo> = serde_json::from_str(&override_json)
                .map_err(|e| anyhow::anyhow!("Failed to parse pricing override JSON: {}", e))?;

            for info in entries {
                let key = format!("{}/{}", info.provider, info.model);
                let model_name = info.model.clone();
                let arc_info = Arc::new(info);
                pricing.pricing_data.insert(key, arc_info.clone());
                pricing.model_index.insert(model_name, arc_info);
            }
        }

        Ok(pricing)
    }

    /// Get pricing for a model - O(1) lookup
    ///
    /// Lookup order:
    /// 1. Exact match on provider/model key
    /// 2. Exact match on model name in model_index
    /// 3. Return default pricing for unknown models
    pub async fn get_pricing(&self, model: &str, provider: &str) -> Result<Arc<ModelPricingInfo>> {
        // Try exact match first (O(1))
        let key = format!("{}/{}", provider, model);
        if let Some(pricing) = self.pricing_data.get(&key) {
            return Ok(pricing.clone()); // Clone the Arc, not the data
        }

        // Try model-only index (O(1))
        if let Some(pricing) = self.model_index.get(model) {
            return Ok(pricing.clone());
        }

        // Try without provider prefix if model already includes provider (e.g., "openai/gpt-4o")
        if let Some(pricing) = self.pricing_data.get(model) {
            return Ok(pricing.clone());
        }

        // Return default pricing for unknown models (no O(n) fallback!)
        Ok(Arc::new(Self::default_pricing(model, provider)))
    }

    /// Create default pricing for unknown models
    fn default_pricing(model: &str, provider: &str) -> ModelPricingInfo {
        ModelPricingInfo {
            model: model.to_string(),
            provider: provider.to_string(),
            input_cost_per_token: 0.000001, // Default $0.001 per 1K tokens
            output_cost_per_token: 0.000002, // Default $0.002 per 1K tokens
            context_window: 4096,
            max_output_tokens: Some(2048),
            supports_streaming: true,
            supports_function_calling: false,
            supports_vision: false,
            batch_discount: None,
            cache_read_discount: None,
            regional_pricing: None,
        }
    }

    /// Get all models for a provider
    pub async fn get_provider_models(&self, provider: &str) -> Vec<Arc<ModelPricingInfo>> {
        self.pricing_data
            .values()
            .filter(|pricing| pricing.provider == provider)
            .cloned()
            .collect()
    }

    /// Get cheapest model for a capability
    pub async fn get_cheapest_model(
        &self,
        supports_function_calling: Option<bool>,
        supports_vision: Option<bool>,
        min_context_window: Option<u32>,
    ) -> Option<Arc<ModelPricingInfo>> {
        let mut candidates: Vec<&Arc<ModelPricingInfo>> = self
            .pricing_data
            .values()
            .filter(|pricing| {
                if let Some(needs_functions) = supports_function_calling {
                    if pricing.supports_function_calling != needs_functions {
                        return false;
                    }
                }
                if let Some(needs_vision) = supports_vision {
                    if pricing.supports_vision != needs_vision {
                        return false;
                    }
                }
                if let Some(min_context) = min_context_window {
                    if pricing.context_window < min_context {
                        return false;
                    }
                }
                true
            })
            .collect();

        candidates.sort_by(|a, b| {
            let cost_a = a.input_cost_per_token + a.output_cost_per_token;
            let cost_b = b.input_cost_per_token + b.output_cost_per_token;
            cost_a
                .partial_cmp(&cost_b)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        candidates.first().map(|pricing| (*pricing).clone())
    }

    /// Update pricing for a model (for dynamic pricing)
    pub async fn update_pricing(
        &mut self,
        model: &str,
        provider: &str,
        new_pricing: ModelPricingInfo,
    ) -> Result<()> {
        let key = format!("{}/{}", provider, model);
        let arc_pricing = Arc::new(new_pricing);
        // Update primary index
        self.pricing_data.insert(key, arc_pricing.clone());
        // Update secondary index
        self.model_index.insert(model.to_string(), arc_pricing);
        Ok(())
    }

    /// Get all available models
    pub fn get_all_models(&self) -> Vec<Arc<ModelPricingInfo>> {
        self.pricing_data.values().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_load_pricing() {
        let pricing = ModelPricing::load().await.expect("Failed to load pricing");
        assert!(!pricing.pricing_data.is_empty());
    }

    #[tokio::test]
    async fn test_get_openai_pricing() {
        let pricing = ModelPricing::load().await.unwrap();
        let gpt4o = pricing.get_pricing("gpt-4o", "openai").await.unwrap();

        assert_eq!(gpt4o.model, "gpt-4o");
        assert_eq!(gpt4o.provider, "openai");
        assert!(gpt4o.input_cost_per_token > 0.0);
        assert!(gpt4o.output_cost_per_token > 0.0);
        assert!(gpt4o.supports_streaming);
        assert!(gpt4o.supports_vision);
    }

    #[tokio::test]
    async fn test_get_anthropic_pricing() {
        let pricing = ModelPricing::load().await.unwrap();
        let claude = pricing
            .get_pricing("claude-3-5-sonnet-20241022", "anthropic")
            .await
            .unwrap();

        assert_eq!(claude.provider, "anthropic");
        assert!(claude.cache_read_discount.is_some());
        assert_eq!(claude.cache_read_discount.unwrap(), 0.9);
    }

    #[tokio::test]
    async fn test_get_groq_pricing() {
        let pricing = ModelPricing::load().await.unwrap();
        let llama = pricing
            .get_pricing("llama-3.1-8b-instant", "groq")
            .await
            .unwrap();

        assert_eq!(llama.provider, "groq");
        // Groq is cheaper than OpenAI
        assert!(llama.input_cost_per_token < 0.0000005);
    }

    #[tokio::test]
    async fn test_default_pricing_for_unknown_model() {
        let pricing = ModelPricing::load().await.unwrap();
        let unknown = pricing
            .get_pricing("unknown-model-xyz", "unknown-provider")
            .await
            .unwrap();

        // Should return default pricing
        assert_eq!(unknown.model, "unknown-model-xyz");
        assert!(unknown.input_cost_per_token > 0.0);
    }

    #[tokio::test]
    async fn test_get_provider_models() {
        let pricing = ModelPricing::load().await.unwrap();
        let openai_models = pricing.get_provider_models("openai").await;

        assert!(!openai_models.is_empty());
        for model in openai_models {
            assert_eq!(model.provider, "openai");
        }
    }

    #[tokio::test]
    async fn test_get_cheapest_model() {
        let pricing = ModelPricing::load().await.unwrap();

        // Get cheapest model with function calling
        let cheapest = pricing.get_cheapest_model(Some(true), None, None).await;

        assert!(cheapest.is_some());
        assert!(cheapest.unwrap().supports_function_calling);
    }

    #[tokio::test]
    async fn test_get_cheapest_vision_model() {
        let pricing = ModelPricing::load().await.unwrap();

        let cheapest_vision = pricing.get_cheapest_model(None, Some(true), None).await;

        assert!(cheapest_vision.is_some());
        assert!(cheapest_vision.unwrap().supports_vision);
    }

    #[tokio::test]
    async fn test_update_pricing() {
        let mut pricing = ModelPricing::load().await.unwrap();

        let new_pricing = ModelPricingInfo {
            model: "test-model".to_string(),
            provider: "test".to_string(),
            input_cost_per_token: 0.001,
            output_cost_per_token: 0.002,
            context_window: 8192,
            max_output_tokens: Some(4096),
            supports_streaming: true,
            supports_function_calling: false,
            supports_vision: false,
            batch_discount: None,
            cache_read_discount: None,
            regional_pricing: None,
        };

        pricing
            .update_pricing("test-model", "test", new_pricing)
            .await
            .unwrap();

        let retrieved = pricing.get_pricing("test-model", "test").await.unwrap();
        assert_eq!(retrieved.input_cost_per_token, 0.001);
    }

    #[tokio::test]
    async fn test_batch_discount() {
        let pricing = ModelPricing::load().await.unwrap();
        let gpt4o = pricing.get_pricing("gpt-4o", "openai").await.unwrap();

        assert!(gpt4o.batch_discount.is_some());
        assert_eq!(gpt4o.batch_discount.unwrap(), 0.5); // 50% discount
    }
}
