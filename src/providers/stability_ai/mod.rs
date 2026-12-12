//! Stability AI provider for image generation
//!
//! Supports Stable Diffusion and other image generation models from Stability AI.
//! API Documentation: https://platform.stability.ai/docs/api-reference

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use reqwest::{Client, ClientBuilder};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

use crate::providers::ProviderTrait;

/// Stability AI API base URL
const STABILITY_API_BASE: &str = "https://api.stability.ai";

/// Supported Stability AI models
#[derive(Debug, Clone, PartialEq)]
pub enum StabilityModel {
    /// Stable Diffusion 3.5 Large
    SD35Large,
    /// Stable Diffusion 3.5 Large Turbo
    SD35LargeTurbo,
    /// Stable Diffusion 3.5 Medium
    SD35Medium,
    /// Stable Diffusion 3.0 Large
    SD3Large,
    /// Stable Diffusion 3.0 Large Turbo
    SD3LargeTurbo,
    /// Stable Diffusion 3.0 Medium
    SD3Medium,
    /// Stable Diffusion XL 1.0
    SDXL10,
    /// Stable Diffusion 1.6
    SD16,
    /// Stable Image Core
    StableImageCore,
    /// Stable Image Ultra
    StableImageUltra,
}

impl StabilityModel {
    /// Get the API endpoint path for this model
    pub fn endpoint(&self) -> &'static str {
        match self {
            Self::SD35Large => "/v2beta/stable-image/generate/sd3",
            Self::SD35LargeTurbo => "/v2beta/stable-image/generate/sd3",
            Self::SD35Medium => "/v2beta/stable-image/generate/sd3",
            Self::SD3Large => "/v2beta/stable-image/generate/sd3",
            Self::SD3LargeTurbo => "/v2beta/stable-image/generate/sd3",
            Self::SD3Medium => "/v2beta/stable-image/generate/sd3",
            Self::SDXL10 => "/v1/generation/stable-diffusion-xl-1024-v1-0/text-to-image",
            Self::SD16 => "/v1/generation/stable-diffusion-v1-6/text-to-image",
            Self::StableImageCore => "/v2beta/stable-image/generate/core",
            Self::StableImageUltra => "/v2beta/stable-image/generate/ultra",
        }
    }

    /// Get the model identifier for API requests
    pub fn model_id(&self) -> &'static str {
        match self {
            Self::SD35Large => "sd3.5-large",
            Self::SD35LargeTurbo => "sd3.5-large-turbo",
            Self::SD35Medium => "sd3.5-medium",
            Self::SD3Large => "sd3-large",
            Self::SD3LargeTurbo => "sd3-large-turbo",
            Self::SD3Medium => "sd3-medium",
            Self::SDXL10 => "stable-diffusion-xl-1024-v1-0",
            Self::SD16 => "stable-diffusion-v1-6",
            Self::StableImageCore => "core",
            Self::StableImageUltra => "ultra",
        }
    }

    /// Parse model string to StabilityModel
    #[allow(clippy::should_implement_trait)] // returns Option, not FromStr's Result
    pub fn from_str(model: &str) -> Option<Self> {
        let model_lower = model.to_lowercase();
        let model_clean = model_lower
            .trim_start_matches("stability_ai/")
            .trim_start_matches("stability/")
            .trim_start_matches("stable-diffusion-");

        match model_clean {
            "sd3.5-large" | "sd35-large" | "3.5-large" => Some(Self::SD35Large),
            "sd3.5-large-turbo" | "sd35-large-turbo" | "3.5-large-turbo" => {
                Some(Self::SD35LargeTurbo)
            }
            "sd3.5-medium" | "sd35-medium" | "3.5-medium" => Some(Self::SD35Medium),
            "sd3-large" | "3-large" | "3.0-large" => Some(Self::SD3Large),
            "sd3-large-turbo" | "3-large-turbo" | "3.0-large-turbo" => Some(Self::SD3LargeTurbo),
            "sd3-medium" | "3-medium" | "3.0-medium" => Some(Self::SD3Medium),
            "sdxl" | "xl" | "xl-1024-v1-0" | "sdxl-1.0" => Some(Self::SDXL10),
            "sd-1.6" | "1.6" | "v1-6" => Some(Self::SD16),
            "core" | "image-core" | "stable-image-core" => Some(Self::StableImageCore),
            "ultra" | "image-ultra" | "stable-image-ultra" => Some(Self::StableImageUltra),
            _ => None,
        }
    }
}

/// Stability AI image generation request
#[derive(Serialize)]
struct StabilityRequest {
    prompt: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    negative_prompt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    aspect_ratio: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    seed: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    output_format: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<String>,
}

/// Stability AI image response
#[derive(Deserialize)]
struct StabilityResponse {
    #[serde(default)]
    image: Option<String>,
    #[serde(default)]
    images: Option<Vec<StabilityImage>>,
    #[serde(default)]
    artifacts: Option<Vec<StabilityArtifact>>,
    #[serde(default)]
    finish_reason: Option<String>,
    #[serde(default)]
    seed: Option<u64>,
}

#[derive(Deserialize)]
struct StabilityImage {
    image: String,
    finish_reason: Option<String>,
    seed: Option<u64>,
}

#[derive(Deserialize)]
struct StabilityArtifact {
    base64: String,
    #[serde(rename = "finishReason")]
    finish_reason: Option<String>,
    seed: Option<u64>,
}

/// Stability AI provider client
pub struct StabilityAIProvider {
    client: Client,
    api_key: String,
    model: StabilityModel,
    model_string: String,
}

impl StabilityAIProvider {
    /// Create a new Stability AI provider
    pub fn new(api_key: String, model: StabilityModel) -> Self {
        let client = ClientBuilder::new()
            .pool_max_idle_per_host(10)
            .timeout(Duration::from_secs(120))
            .build()
            .expect("Failed to create HTTP client");

        let model_string = model.model_id().to_string();

        Self {
            client,
            api_key,
            model,
            model_string,
        }
    }

    /// Create from model string
    pub fn from_model_string(model_str: &str, api_key: String) -> Result<Self> {
        let model = StabilityModel::from_str(model_str).ok_or_else(|| {
            anyhow!(
                "Unknown Stability AI model: {}. Supported: sd3.5-large, sd3.5-large-turbo, \
                 sd3.5-medium, sd3-large, sd3-large-turbo, sd3-medium, sdxl, sd-1.6, core, ultra",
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
        let endpoint = format!("{}{}", STABILITY_API_BASE, self.model.endpoint());

        // Build request based on model type
        let negative_prompt = params
            .get("negative_prompt")
            .and_then(|v| v.as_str())
            .map(String::from);

        let aspect_ratio = params
            .get("aspect_ratio")
            .or_else(|| params.get("size"))
            .and_then(|v| v.as_str())
            .map(|s| {
                // Convert OpenAI size format to aspect ratio
                match s {
                    "1024x1024" | "512x512" | "256x256" => "1:1".to_string(),
                    "1792x1024" | "1536x1024" => "16:9".to_string(),
                    "1024x1792" | "1024x1536" => "9:16".to_string(),
                    _ => s.to_string(),
                }
            });

        let seed = params.get("seed").and_then(|v| v.as_u64());

        let output_format = params
            .get("output_format")
            .or_else(|| params.get("response_format"))
            .and_then(|v| v.as_str())
            .map(|s| {
                // Map OpenAI format to Stability format
                match s {
                    "b64_json" => "png".to_string(),
                    "url" => "png".to_string(), // We'll convert to data URL
                    _ => s.to_string(),
                }
            });

        // Use multipart form for v2beta endpoints, JSON for v1 endpoints
        let is_v2 = self.model.endpoint().starts_with("/v2");

        let response = if is_v2 {
            // V2 API uses multipart form
            let mut form = reqwest::multipart::Form::new()
                .text("prompt", prompt.to_string())
                .text(
                    "output_format",
                    output_format.unwrap_or_else(|| "png".to_string()),
                );

            if let Some(neg) = negative_prompt {
                form = form.text("negative_prompt", neg);
            }
            if let Some(ar) = aspect_ratio {
                form = form.text("aspect_ratio", ar);
            }
            if let Some(s) = seed {
                form = form.text("seed", s.to_string());
            }
            // Add model for SD3 endpoint
            if self.model.endpoint().contains("sd3") {
                form = form.text("model", self.model.model_id().to_string());
            }

            self.client
                .post(&endpoint)
                .header("Authorization", format!("Bearer {}", self.api_key))
                .header("Accept", "application/json")
                .multipart(form)
                .send()
                .await
                .context("Failed to send request to Stability AI")?
        } else {
            // V1 API uses JSON
            let request_body = json!({
                "text_prompts": [{
                    "text": prompt,
                    "weight": 1.0
                }],
                "cfg_scale": params.get("cfg_scale").and_then(|v| v.as_f64()).unwrap_or(7.0),
                "height": 1024,
                "width": 1024,
                "samples": params.get("n").and_then(|v| v.as_u64()).unwrap_or(1),
                "steps": params.get("steps").and_then(|v| v.as_u64()).unwrap_or(30),
            });

            self.client
                .post(&endpoint)
                .header("Authorization", format!("Bearer {}", self.api_key))
                .header("Content-Type", "application/json")
                .header("Accept", "application/json")
                .json(&request_body)
                .send()
                .await
                .context("Failed to send request to Stability AI")?
        };

        let status = response.status();
        if !status.is_success() {
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow!(
                "Stability AI API error ({}): {}",
                status,
                error_text
            ));
        }

        let response_body: StabilityResponse = response
            .json()
            .await
            .context("Failed to parse Stability AI response")?;

        // Convert to OpenAI-compatible format
        let mut images = Vec::new();

        // Handle different response formats
        if let Some(image) = response_body.image {
            images.push(json!({
                "b64_json": image,
                "revised_prompt": prompt,
            }));
        }

        if let Some(imgs) = response_body.images {
            for img in imgs {
                images.push(json!({
                    "b64_json": img.image,
                    "revised_prompt": prompt,
                }));
            }
        }

        if let Some(artifacts) = response_body.artifacts {
            for artifact in artifacts {
                images.push(json!({
                    "b64_json": artifact.base64,
                    "revised_prompt": prompt,
                }));
            }
        }

        Ok(json!({
            "created": chrono::Utc::now().timestamp(),
            "data": images,
            "model": self.model_string,
            "provider": "stability_ai",
        }))
    }

    /// List supported models
    pub fn supported_models() -> Vec<&'static str> {
        vec![
            "stability_ai/sd3.5-large",
            "stability_ai/sd3.5-large-turbo",
            "stability_ai/sd3.5-medium",
            "stability_ai/sd3-large",
            "stability_ai/sd3-large-turbo",
            "stability_ai/sd3-medium",
            "stability_ai/sdxl",
            "stability_ai/sd-1.6",
            "stability_ai/core",
            "stability_ai/ultra",
        ]
    }
}

#[async_trait]
impl ProviderTrait for StabilityAIProvider {
    async fn chat_completion(
        &self,
        _messages: Value,
        _params: HashMap<String, Value>,
    ) -> Result<Value> {
        Err(anyhow!(
            "Stability AI does not support chat completions. Use image generation instead."
        ))
    }

    async fn embedding(&self, _input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        Err(anyhow!("Stability AI does not support embeddings."))
    }

    async fn list_models(&self) -> Result<Value> {
        Ok(json!({
            "object": "list",
            "data": Self::supported_models().iter().map(|m| {
                json!({
                    "id": m,
                    "object": "model",
                    "created": 1700000000,
                    "owned_by": "stability-ai",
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
            "id": format!("stability_ai/{}", self.model_string),
            "provider": "stability_ai",
            "capabilities": {
                "image_generation": true,
                "chat": false,
                "embeddings": false,
            }
        })
    }

    fn get_provider_name(&self) -> &str {
        "stability_ai"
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
            StabilityModel::from_str("sd3.5-large"),
            Some(StabilityModel::SD35Large)
        );
        assert_eq!(
            StabilityModel::from_str("stability_ai/sd3.5-large-turbo"),
            Some(StabilityModel::SD35LargeTurbo)
        );
        assert_eq!(
            StabilityModel::from_str("sdxl"),
            Some(StabilityModel::SDXL10)
        );
        assert_eq!(
            StabilityModel::from_str("core"),
            Some(StabilityModel::StableImageCore)
        );
        assert_eq!(
            StabilityModel::from_str("ultra"),
            Some(StabilityModel::StableImageUltra)
        );
    }

    #[test]
    fn test_supported_models() {
        let models = StabilityAIProvider::supported_models();
        assert!(models.contains(&"stability_ai/sd3.5-large"));
        assert!(models.contains(&"stability_ai/sdxl"));
        assert!(models.len() >= 10);
    }
}
