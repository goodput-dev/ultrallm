//! DeepInfra provider implementation
//! Serverless inference platform for open-source models

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::providers::openai_models::OpenAIRequest;
use crate::providers::ProviderTrait;

/// DeepInfra provider for serverless model inference
pub struct DeepInfraProvider {
    client: Client,
    api_key: String,
    model_id: String,
}

impl DeepInfraProvider {
    pub fn new(api_key: String, model_id: String) -> Self {
        Self {
            client: Client::new(),
            api_key,
            model_id,
        }
    }

    pub fn from_model_string(model: &str, api_key: String) -> Result<Self> {
        let model_id = if model.starts_with("deepinfra/") {
            model.strip_prefix("deepinfra/").unwrap().to_string()
        } else {
            model.to_string()
        };
        Ok(Self::new(api_key, model_id))
    }

    fn get_base_url(&self) -> &str {
        "https://api.deepinfra.com/v1/openai"
    }

    /// List of popular models available on DeepInfra
    pub fn supported_models() -> Vec<&'static str> {
        vec![
            // Meta Llama models
            "meta-llama/Meta-Llama-3.1-405B-Instruct",
            "meta-llama/Meta-Llama-3.1-70B-Instruct",
            "meta-llama/Meta-Llama-3.1-8B-Instruct",
            "meta-llama/Llama-2-70b-chat-hf",
            "meta-llama/Llama-2-13b-chat-hf",
            "meta-llama/Llama-2-7b-chat-hf",
            "meta-llama/CodeLlama-34b-Instruct-hf",
            // Mistral models
            "mistralai/Mistral-7B-Instruct-v0.3",
            "mistralai/Mixtral-8x7B-Instruct-v0.1",
            "mistralai/Mixtral-8x22B-Instruct-v0.1",
            // Microsoft models
            "microsoft/WizardLM-2-8x22B",
            "microsoft/DialoGPT-medium",
            // Qwen models
            "Qwen/Qwen2.5-72B-Instruct",
            "Qwen/Qwen2.5-7B-Instruct",
            "Qwen/Qwen2-72B-Instruct",
            // NVIDIA models
            "nvidia/Nemotron-4-340B-Instruct",
            // 01-ai models
            "01-ai/Yi-34B-Chat",
            "01-ai/Yi-6B-Chat",
            // Google models
            "google/gemma-2-27b-it",
            "google/gemma-2-9b-it",
            "google/gemma-7b-it",
            // Databricks models
            "databricks/dbrx-instruct",
            // Embedding models
            "BAAI/bge-large-en-v1.5",
            "BAAI/bge-base-en-v1.5",
            "sentence-transformers/all-MiniLM-L6-v2",
            "thenlper/gte-large",
            "intfloat/e5-large-v2",
            // Image generation models
            "stabilityai/stable-diffusion-xl-base-1.0",
            "runwayml/stable-diffusion-v1-5",
            "black-forest-labs/FLUX.1-dev",
            "black-forest-labs/FLUX.1-schnell",
        ]
    }
}

#[async_trait]
impl ProviderTrait for DeepInfraProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        let request = OpenAIRequest {
            model: self.model_id.clone(),
            messages,
            temperature: params.get("temperature").and_then(|v| v.as_f64()),
            max_tokens: params
                .get("max_tokens")
                .and_then(|v| v.as_u64().map(|n| n as u32)),
            top_p: params.get("top_p").and_then(|v| v.as_f64()),
            frequency_penalty: params.get("frequency_penalty").and_then(|v| v.as_f64()),
            presence_penalty: params.get("presence_penalty").and_then(|v| v.as_f64()),
            stop: params.get("stop").cloned(),
            stream: params.get("stream").and_then(|v| v.as_bool()),
            tools: params.get("tools").cloned(),
            tool_choice: params.get("tool_choice").cloned(),
        };

        let response = self
            .client
            .post(format!("{}/chat/completions", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .header("User-Agent", "UltraLLM/1.0")
            .json(&request)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send request to DeepInfra: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("DeepInfra API error {}: {}", status, error_text));
        }

        let deepinfra_response: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse DeepInfra response: {}", e))?;

        Ok(deepinfra_response)
    }

    async fn embedding(&self, input: Value, params: HashMap<String, Value>) -> Result<Value> {
        let request = json!({
            "model": self.model_id,
            "input": input,
            "encoding_format": params.get("encoding_format").unwrap_or(&json!("float"))
        });

        let response = self
            .client
            .post(format!("{}/embeddings", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .header("User-Agent", "UltraLLM/1.0")
            .json(&request)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send embedding request to DeepInfra: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("DeepInfra API error {}: {}", status, error_text));
        }

        let embedding_response: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse DeepInfra embedding response: {}", e))?;

        Ok(embedding_response)
    }

    async fn list_models(&self) -> Result<Value> {
        let response = self
            .client
            .get(format!("{}/models", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .send()
            .await
            .map_err(|e| anyhow!("Failed to list DeepInfra models: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("DeepInfra API error {}: {}", status, error_text));
        }

        let models: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse DeepInfra models response: {}", e))?;

        Ok(models)
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": self.model_id,
            "provider": "deepinfra",
            "max_tokens": self.get_max_tokens(),
            "supports_streaming": true,
            "supports_tools": self.supports_tools(),
            "supports_embeddings": self.supports_embeddings(),
            "supports_image_generation": self.supports_image_generation(),
            "serverless": true,
            "open_source": true
        })
    }

    fn get_provider_name(&self) -> &str {
        "deepinfra"
    }
}

impl DeepInfraProvider {
    fn get_max_tokens(&self) -> u32 {
        match self.model_id.as_str() {
            "meta-llama/Meta-Llama-3.1-405B-Instruct" => 131072,
            "meta-llama/Meta-Llama-3.1-70B-Instruct" => 131072,
            "meta-llama/Meta-Llama-3.1-8B-Instruct" => 131072,
            "microsoft/WizardLM-2-8x22B" => 65536,
            "mistralai/Mixtral-8x22B-Instruct-v0.1" => 65536,
            "mistralai/Mixtral-8x7B-Instruct-v0.1" => 32768,
            "Qwen/Qwen2.5-72B-Instruct" => 32768,
            "nvidia/Nemotron-4-340B-Instruct" => 4096,
            _ => 4096, // Default
        }
    }

    fn supports_tools(&self) -> bool {
        // Most modern models on DeepInfra support function calling
        self.model_id.contains("Instruct")
            || self.model_id.contains("Chat")
            || self.model_id.contains("chat")
    }

    fn supports_embeddings(&self) -> bool {
        self.model_id.contains("bge")
            || self.model_id.contains("e5")
            || self.model_id.contains("gte")
            || self.model_id.contains("sentence-transformers")
            || self.model_id.contains("MiniLM")
    }

    fn supports_image_generation(&self) -> bool {
        self.model_id.contains("stable-diffusion") || self.model_id.contains("FLUX")
    }

    fn get_model_family(&self) -> &str {
        if self.model_id.contains("meta-llama") {
            "llama"
        } else if self.model_id.contains("mistralai") {
            "mistral"
        } else if self.model_id.contains("Qwen") {
            "qwen"
        } else if self.model_id.contains("microsoft") {
            "microsoft"
        } else if self.model_id.contains("google") {
            "google"
        } else if self.model_id.contains("nvidia") {
            "nvidia"
        } else if self.model_id.contains("01-ai") {
            "yi"
        } else if self.model_id.contains("stabilityai")
            || self.model_id.contains("black-forest-labs")
        {
            "image_generation"
        } else if self.supports_embeddings() {
            "embedding"
        } else {
            "unknown"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_model_parsing() {
        let api_key = "test-key".to_string();

        let provider = DeepInfraProvider::from_model_string(
            "deepinfra/meta-llama/Meta-Llama-3.1-70B-Instruct",
            api_key.clone(),
        )
        .unwrap();
        assert_eq!(provider.model_id, "meta-llama/Meta-Llama-3.1-70B-Instruct");

        let provider =
            DeepInfraProvider::from_model_string("mistralai/Mixtral-8x7B-Instruct-v0.1", api_key)
                .unwrap();
        assert_eq!(provider.model_id, "mistralai/Mixtral-8x7B-Instruct-v0.1");
    }

    #[test]
    fn test_capabilities() {
        let provider = DeepInfraProvider::new(
            "test".to_string(),
            "meta-llama/Meta-Llama-3.1-405B-Instruct".to_string(),
        );
        assert_eq!(provider.get_max_tokens(), 131072);
        assert!(provider.supports_tools());
        assert!(!provider.supports_embeddings());
        assert_eq!(provider.get_model_family(), "llama");

        let provider =
            DeepInfraProvider::new("test".to_string(), "BAAI/bge-large-en-v1.5".to_string());
        assert!(provider.supports_embeddings());
        assert!(!provider.supports_tools());
        assert_eq!(provider.get_model_family(), "embedding");

        let provider = DeepInfraProvider::new(
            "test".to_string(),
            "stabilityai/stable-diffusion-xl-base-1.0".to_string(),
        );
        assert!(provider.supports_image_generation());
        assert_eq!(provider.get_model_family(), "image_generation");
    }

    #[test]
    fn test_supported_models() {
        let models = DeepInfraProvider::supported_models();
        assert!(models.contains(&"meta-llama/Meta-Llama-3.1-405B-Instruct"));
        assert!(models.contains(&"mistralai/Mixtral-8x7B-Instruct-v0.1"));
        assert!(models.contains(&"BAAI/bge-large-en-v1.5"));
        assert!(models.len() > 30);
    }
}
