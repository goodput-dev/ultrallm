//! Fal AI provider for fast image generation
//!
//! Supports various image generation models including FLUX, Stable Diffusion, and more.
//! API Documentation: https://fal.ai/docs

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use reqwest::{Client, ClientBuilder};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

use crate::providers::ProviderTrait;

/// Fal AI API base URL
const FAL_API_BASE: &str = "https://fal.run";

/// Supported Fal AI models
#[derive(Debug, Clone, PartialEq)]
pub enum FalModel {
    /// FLUX.1 [schnell] - Fast generation
    FluxSchnell,
    /// FLUX.1 [dev] - Development version
    FluxDev,
    /// FLUX.1 [pro] - Professional version
    FluxPro,
    /// FLUX.1.1 [pro] - Latest professional
    Flux11Pro,
    /// FLUX.1.1 [pro] Ultra - Highest quality
    Flux11ProUltra,
    /// Stable Diffusion XL
    SDXL,
    /// Stable Diffusion 3
    SD3,
    /// Stable Diffusion 3.5 Large
    SD35Large,
    /// Recraft V3
    RecraftV3,
    /// Ideogram V2
    IdeogramV2,
    /// Playground V2.5
    PlaygroundV25,
    /// Custom model endpoint
    Custom(String),
}

impl FalModel {
    /// Get the API endpoint path for this model
    pub fn endpoint(&self) -> String {
        match self {
            Self::FluxSchnell => "fal-ai/flux/schnell".to_string(),
            Self::FluxDev => "fal-ai/flux/dev".to_string(),
            Self::FluxPro => "fal-ai/flux-pro".to_string(),
            Self::Flux11Pro => "fal-ai/flux-pro/v1.1".to_string(),
            Self::Flux11ProUltra => "fal-ai/flux-pro/v1.1-ultra".to_string(),
            Self::SDXL => "fal-ai/fast-sdxl".to_string(),
            Self::SD3 => "fal-ai/stable-diffusion-v3-medium".to_string(),
            Self::SD35Large => "fal-ai/stable-diffusion-v35-large".to_string(),
            Self::RecraftV3 => "fal-ai/recraft-v3".to_string(),
            Self::IdeogramV2 => "fal-ai/ideogram/v2".to_string(),
            Self::PlaygroundV25 => "fal-ai/playground-v25".to_string(),
            Self::Custom(endpoint) => endpoint.clone(),
        }
    }

    /// Get the model identifier for display
    pub fn model_id(&self) -> String {
        match self {
            Self::FluxSchnell => "flux-schnell".to_string(),
            Self::FluxDev => "flux-dev".to_string(),
            Self::FluxPro => "flux-pro".to_string(),
            Self::Flux11Pro => "flux-1.1-pro".to_string(),
            Self::Flux11ProUltra => "flux-1.1-pro-ultra".to_string(),
            Self::SDXL => "sdxl".to_string(),
            Self::SD3 => "sd3".to_string(),
            Self::SD35Large => "sd3.5-large".to_string(),
            Self::RecraftV3 => "recraft-v3".to_string(),
            Self::IdeogramV2 => "ideogram-v2".to_string(),
            Self::PlaygroundV25 => "playground-v2.5".to_string(),
            Self::Custom(endpoint) => endpoint.clone(),
        }
    }

    /// Parse model string to FalModel
    #[allow(clippy::should_implement_trait)] // returns Option, not FromStr's Result
    pub fn from_str(model: &str) -> Option<Self> {
        let model_lower = model.to_lowercase();
        let model_clean = model_lower
            .trim_start_matches("fal_ai/")
            .trim_start_matches("fal/");

        match model_clean {
            "flux-schnell" | "flux/schnell" | "schnell" => Some(Self::FluxSchnell),
            "flux-dev" | "flux/dev" | "dev" => Some(Self::FluxDev),
            "flux-pro" | "flux/pro" | "pro" => Some(Self::FluxPro),
            "flux-1.1-pro" | "flux-pro-1.1" | "flux11pro" => Some(Self::Flux11Pro),
            "flux-1.1-pro-ultra" | "flux-pro-1.1-ultra" | "flux11pro-ultra" | "ultra" => {
                Some(Self::Flux11ProUltra)
            }
            "sdxl" | "fast-sdxl" => Some(Self::SDXL),
            "sd3" | "stable-diffusion-3" => Some(Self::SD3),
            "sd3.5-large" | "sd35-large" => Some(Self::SD35Large),
            "recraft-v3" | "recraft" => Some(Self::RecraftV3),
            "ideogram-v2" | "ideogram" => Some(Self::IdeogramV2),
            "playground-v2.5" | "playground" => Some(Self::PlaygroundV25),
            _ => {
                // Check if it's a custom endpoint
                if model_clean.contains('/') || model_clean.starts_with("fal-ai/") {
                    Some(Self::Custom(model_clean.to_string()))
                } else {
                    None
                }
            }
        }
    }
}

/// Fal AI image generation request
#[derive(Serialize)]
struct FalRequest {
    prompt: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    negative_prompt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    image_size: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    num_images: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    num_inference_steps: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    guidance_scale: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    seed: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    enable_safety_checker: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sync_mode: Option<bool>,
}

/// Fal AI image response
#[derive(Deserialize)]
struct FalResponse {
    images: Vec<FalImage>,
    #[serde(default)]
    seed: Option<u64>,
    #[serde(default)]
    has_nsfw_concepts: Option<Vec<bool>>,
    #[serde(default)]
    prompt: Option<String>,
}

#[derive(Deserialize)]
struct FalImage {
    url: String,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
    #[serde(default)]
    content_type: Option<String>,
}

/// Fal AI provider client
pub struct FalAIProvider {
    client: Client,
    api_key: String,
    model: FalModel,
    model_string: String,
}

impl FalAIProvider {
    /// Create a new Fal AI provider
    pub fn new(api_key: String, model: FalModel) -> Self {
        let client = ClientBuilder::new()
            .pool_max_idle_per_host(10)
            .timeout(Duration::from_secs(120))
            .build()
            .expect("Failed to create HTTP client");

        let model_string = model.model_id();

        Self {
            client,
            api_key,
            model,
            model_string,
        }
    }

    /// Create from model string
    pub fn from_model_string(model_str: &str, api_key: String) -> Result<Self> {
        let model = FalModel::from_str(model_str).ok_or_else(|| {
            anyhow!(
                "Unknown Fal AI model: {}. Supported: flux-schnell, flux-dev, flux-pro, \
                 flux-1.1-pro, flux-1.1-pro-ultra, sdxl, sd3, sd3.5-large, recraft-v3, \
                 ideogram-v2, playground-v2.5",
                model_str
            )
        })?;

        Ok(Self::new(api_key, model))
    }

    /// Generate an image from a text prompt
    pub async fn generate_image(
        &self,
        prompt: &str,
        params: &HashMap<String, Value>,
    ) -> Result<Value> {
        let endpoint = format!("{}/{}", FAL_API_BASE, self.model.endpoint());

        // Parse image size from OpenAI format or Fal format
        let image_size = params
            .get("image_size")
            .or_else(|| params.get("size"))
            .and_then(|v| v.as_str())
            .map(|s| {
                // Convert OpenAI size format to Fal format
                match s {
                    "1024x1024" => "square_hd".to_string(),
                    "512x512" | "256x256" => "square".to_string(),
                    "1792x1024" | "1536x1024" => "landscape_16_9".to_string(),
                    "1024x1792" | "1024x1536" => "portrait_16_9".to_string(),
                    _ => s.to_string(),
                }
            });

        let request = FalRequest {
            prompt: prompt.to_string(),
            negative_prompt: params
                .get("negative_prompt")
                .and_then(|v| v.as_str())
                .map(String::from),
            image_size,
            num_images: params
                .get("n")
                .or_else(|| params.get("num_images"))
                .and_then(|v| v.as_u64())
                .map(|n| n as u32),
            num_inference_steps: params
                .get("steps")
                .or_else(|| params.get("num_inference_steps"))
                .and_then(|v| v.as_u64())
                .map(|n| n as u32),
            guidance_scale: params
                .get("guidance_scale")
                .or_else(|| params.get("cfg_scale"))
                .and_then(|v| v.as_f64()),
            seed: params.get("seed").and_then(|v| v.as_u64()),
            enable_safety_checker: params
                .get("enable_safety_checker")
                .and_then(|v| v.as_bool()),
            sync_mode: Some(true), // Always use sync mode for simpler response handling
        };

        let response = self
            .client
            .post(&endpoint)
            .header("Authorization", format!("Key {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .context("Failed to send request to Fal AI")?;

        let status = response.status();
        if !status.is_success() {
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow!("Fal AI API error ({}): {}", status, error_text));
        }

        let response_body: FalResponse = response
            .json()
            .await
            .context("Failed to parse Fal AI response")?;

        // Convert to OpenAI-compatible format
        let images: Vec<Value> = response_body
            .images
            .iter()
            .map(|img| {
                json!({
                    "url": img.url,
                    "revised_prompt": response_body.prompt.as_deref().unwrap_or(prompt),
                })
            })
            .collect();

        Ok(json!({
            "created": chrono::Utc::now().timestamp(),
            "data": images,
            "model": self.model_string,
            "provider": "fal_ai",
        }))
    }

    /// List supported models
    pub fn supported_models() -> Vec<&'static str> {
        vec![
            "fal_ai/flux-schnell",
            "fal_ai/flux-dev",
            "fal_ai/flux-pro",
            "fal_ai/flux-1.1-pro",
            "fal_ai/flux-1.1-pro-ultra",
            "fal_ai/sdxl",
            "fal_ai/sd3",
            "fal_ai/sd3.5-large",
            "fal_ai/recraft-v3",
            "fal_ai/ideogram-v2",
            "fal_ai/playground-v2.5",
        ]
    }
}

#[async_trait]
impl ProviderTrait for FalAIProvider {
    async fn chat_completion(
        &self,
        _messages: Value,
        _params: HashMap<String, Value>,
    ) -> Result<Value> {
        Err(anyhow!(
            "Fal AI does not support chat completions. Use image generation instead."
        ))
    }

    async fn embedding(&self, _input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        Err(anyhow!("Fal AI does not support embeddings."))
    }

    async fn list_models(&self) -> Result<Value> {
        Ok(json!({
            "object": "list",
            "data": Self::supported_models().iter().map(|m| {
                json!({
                    "id": m,
                    "object": "model",
                    "created": 1700000000,
                    "owned_by": "fal-ai",
                    "capabilities": {
                        "image_generation": true,
                        "chat": false,
                        "embeddings": false,
                    }
                })
            }).collect::<Vec<_>>()
        }))
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": format!("fal_ai/{}", self.model_string),
            "provider": "fal_ai",
            "capabilities": {
                "image_generation": true,
                "chat": false,
                "embeddings": false,
            }
        })
    }

    fn get_provider_name(&self) -> &str {
        "fal_ai"
    }

    fn supports_streaming(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_model_parsing() {
        assert_eq!(
            FalModel::from_str("flux-schnell"),
            Some(FalModel::FluxSchnell)
        );
        assert_eq!(
            FalModel::from_str("fal_ai/flux-dev"),
            Some(FalModel::FluxDev)
        );
        assert_eq!(
            FalModel::from_str("flux-1.1-pro-ultra"),
            Some(FalModel::Flux11ProUltra)
        );
        assert_eq!(FalModel::from_str("sdxl"), Some(FalModel::SDXL));
        assert_eq!(FalModel::from_str("recraft-v3"), Some(FalModel::RecraftV3));
    }

    #[test]
    fn test_supported_models() {
        let models = FalAIProvider::supported_models();
        assert!(models.contains(&"fal_ai/flux-schnell"));
        assert!(models.contains(&"fal_ai/sdxl"));
        assert!(models.len() >= 10);
    }
}
