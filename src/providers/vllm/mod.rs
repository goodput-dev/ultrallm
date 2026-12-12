//! vLLM provider implementation
//! High-throughput serving for LLMs

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::providers::openai_models::OpenAIRequest;
use crate::providers::ProviderTrait;

/// vLLM provider for high-throughput inference
pub struct VLLMProvider {
    client: Client,
    base_url: String,
    model_id: String,
}

impl VLLMProvider {
    pub fn new(base_url: String, model_id: String) -> Self {
        Self {
            client: Client::new(),
            base_url,
            model_id,
        }
    }

    pub fn from_model_string(model: &str, base_url: Option<String>) -> Result<Self> {
        let model_id = if model.starts_with("vllm/") {
            model.strip_prefix("vllm/").unwrap().to_string()
        } else {
            model.to_string()
        };

        let base_url = base_url.unwrap_or_else(|| "http://localhost:8000".to_string());
        Ok(Self::new(base_url, model_id))
    }

    fn get_api_url(&self, endpoint: &str) -> String {
        format!("{}/v1/{}", self.base_url.trim_end_matches('/'), endpoint)
    }

    /// Common models deployed with vLLM
    pub fn common_models() -> Vec<&'static str> {
        vec![
            // Meta Llama models
            "meta-llama/Meta-Llama-3.1-405B-Instruct",
            "meta-llama/Meta-Llama-3.1-70B-Instruct",
            "meta-llama/Meta-Llama-3.1-8B-Instruct",
            "meta-llama/Llama-2-70b-chat-hf",
            "meta-llama/Llama-2-13b-chat-hf",
            "meta-llama/Llama-2-7b-chat-hf",
            "meta-llama/CodeLlama-34b-Instruct-hf",
            "meta-llama/CodeLlama-13b-Instruct-hf",
            "meta-llama/CodeLlama-7b-Instruct-hf",
            // Mistral models
            "mistralai/Mistral-7B-Instruct-v0.3",
            "mistralai/Mixtral-8x7B-Instruct-v0.1",
            "mistralai/Mixtral-8x22B-Instruct-v0.1",
            "mistralai/Mistral-Large-Instruct-2407",
            // Qwen models
            "Qwen/Qwen2.5-72B-Instruct",
            "Qwen/Qwen2.5-32B-Instruct",
            "Qwen/Qwen2.5-14B-Instruct",
            "Qwen/Qwen2.5-7B-Instruct",
            "Qwen/Qwen2-72B-Instruct",
            "Qwen/CodeQwen1.5-7B-Chat",
            // Google models
            "google/gemma-2-27b-it",
            "google/gemma-2-9b-it",
            "google/gemma-7b-it",
            "google/codegemma-7b-it",
            // Microsoft models
            "microsoft/Phi-3-medium-4k-instruct",
            "microsoft/Phi-3-mini-4k-instruct",
            "microsoft/DialoGPT-medium",
            // Alibaba models
            "alibaba/Qwen-VL-Chat",
            // DeepSeek models
            "deepseek-ai/deepseek-coder-33b-instruct",
            "deepseek-ai/deepseek-llm-67b-chat",
            "deepseek-ai/DeepSeek-V2-Chat",
            // 01-ai models
            "01-ai/Yi-34B-Chat",
            "01-ai/Yi-6B-Chat",
            // Other popular models
            "NousResearch/Nous-Hermes-2-Mixtral-8x7B-DPO",
            "teknium/OpenHermes-2.5-Mistral-7B",
            "HuggingFaceH4/zephyr-7b-beta",
            "WizardLM/WizardCoder-Python-34B-V1.0",
            "WizardLM/WizardLM-70B-V1.0",
        ]
    }
}

#[async_trait]
impl ProviderTrait for VLLMProvider {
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

        // Add vLLM-specific parameters
        let mut request_value = serde_json::to_value(&request)?;

        // vLLM supports additional parameters
        if let Some(top_k) = params.get("top_k") {
            request_value["top_k"] = top_k.clone();
        }

        if let Some(repetition_penalty) = params.get("repetition_penalty") {
            request_value["repetition_penalty"] = repetition_penalty.clone();
        }

        if let Some(length_penalty) = params.get("length_penalty") {
            request_value["length_penalty"] = length_penalty.clone();
        }

        if let Some(use_beam_search) = params.get("use_beam_search") {
            request_value["use_beam_search"] = use_beam_search.clone();
        }

        if let Some(best_of) = params.get("best_of") {
            request_value["best_of"] = best_of.clone();
        }

        let response = self
            .client
            .post(self.get_api_url("chat/completions"))
            .header("Content-Type", "application/json")
            .json(&request_value)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send request to vLLM: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("vLLM API error {}: {}", status, error_text));
        }

        let vllm_response: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse vLLM response: {}", e))?;

        Ok(vllm_response)
    }

    async fn embedding(&self, input: Value, params: HashMap<String, Value>) -> Result<Value> {
        let request = json!({
            "model": self.model_id,
            "input": input,
            "encoding_format": params.get("encoding_format").unwrap_or(&json!("float"))
        });

        let response = self
            .client
            .post(self.get_api_url("embeddings"))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send embedding request to vLLM: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("vLLM API error {}: {}", status, error_text));
        }

        let embedding_response: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse vLLM embedding response: {}", e))?;

        Ok(embedding_response)
    }

    async fn list_models(&self) -> Result<Value> {
        let response = self
            .client
            .get(self.get_api_url("models"))
            .send()
            .await
            .map_err(|e| anyhow!("Failed to list vLLM models: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("vLLM API error {}: {}", status, error_text));
        }

        let models: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse vLLM models response: {}", e))?;

        Ok(models)
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": self.model_id,
            "provider": "vllm",
            "supports_streaming": true,
            "supports_tools": true,
            "supports_vision": self.supports_vision(),
            "supports_code": self.supports_code(),
            "supports_embeddings": true,
            "high_throughput": true,
            "continuous_batching": true,
            "base_url": self.base_url,
            "model_family": self.get_model_family(),
            "vllm_features": {
                "paged_attention": true,
                "tensor_parallelism": true,
                "pipeline_parallelism": true,
                "speculative_decoding": true,
                "quantization": true
            }
        })
    }

    fn get_provider_name(&self) -> &str {
        "vllm"
    }
}

impl VLLMProvider {
    fn supports_vision(&self) -> bool {
        self.model_id.contains("Vision")
            || self.model_id.contains("VL")
            || self.model_id.contains("vision")
            || self.model_id.contains("llava")
    }

    fn supports_code(&self) -> bool {
        self.model_id.contains("Code")
            || self.model_id.contains("code")
            || self.model_id.contains("Coder")
            || self.model_id.contains("coder")
            || self.model_id.contains("Wizard")
            || self.model_id.contains("deepseek")
    }

    fn get_model_family(&self) -> &str {
        if self.model_id.contains("Llama") || self.model_id.contains("llama") {
            "llama"
        } else if self.model_id.contains("Mistral") || self.model_id.contains("Mixtral") {
            "mistral"
        } else if self.model_id.contains("Qwen") {
            "qwen"
        } else if self.model_id.contains("gemma") {
            "gemma"
        } else if self.model_id.contains("Phi") {
            "phi"
        } else if self.model_id.contains("DeepSeek") || self.model_id.contains("deepseek") {
            "deepseek"
        } else if self.model_id.contains("Yi") {
            "yi"
        } else if self.model_id.contains("Hermes") {
            "hermes"
        } else if self.model_id.contains("Wizard") {
            "wizard"
        } else if self.model_id.contains("Zephyr") {
            "zephyr"
        } else {
            "unknown"
        }
    }

    /// Check if the model supports specific vLLM features
    pub fn supports_feature(&self, feature: &str) -> bool {
        match feature {
            "continuous_batching" => true,
            "paged_attention" => true,
            "tensor_parallelism" => true,
            "pipeline_parallelism" => self.is_large_model(),
            "speculative_decoding" => true,
            "quantization" => true,
            "vision" => self.supports_vision(),
            "function_calling" => self.supports_code() || self.model_id.contains("Instruct"),
            _ => false,
        }
    }

    fn is_large_model(&self) -> bool {
        // Models that benefit from pipeline parallelism (case-insensitive)
        let model_upper = self.model_id.to_uppercase();
        model_upper.contains("405B")
            || model_upper.contains("70B")
            || model_upper.contains("72B")
            || model_upper.contains("67B")
            || model_upper.contains("34B")
            || model_upper.contains("33B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_model_parsing() {
        let provider =
            VLLMProvider::from_model_string("vllm/meta-llama/Meta-Llama-3.1-8B-Instruct", None)
                .unwrap();
        assert_eq!(provider.model_id, "meta-llama/Meta-Llama-3.1-8B-Instruct");
        assert_eq!(provider.base_url, "http://localhost:8000");

        let provider = VLLMProvider::from_model_string(
            "mistralai/Mistral-7B-Instruct-v0.3",
            Some("http://my-vllm:8000".to_string()),
        )
        .unwrap();
        assert_eq!(provider.model_id, "mistralai/Mistral-7B-Instruct-v0.3");
        assert_eq!(provider.base_url, "http://my-vllm:8000");
    }

    #[test]
    fn test_capabilities() {
        let provider = VLLMProvider::new(
            "http://localhost:8000".to_string(),
            "alibaba/Qwen-VL-Chat".to_string(),
        );
        assert!(provider.supports_vision());
        assert_eq!(provider.get_model_family(), "qwen");

        let provider = VLLMProvider::new(
            "http://localhost:8000".to_string(),
            "meta-llama/CodeLlama-34b-Instruct-hf".to_string(),
        );
        assert!(provider.supports_code());
        assert!(provider.is_large_model());
        assert_eq!(provider.get_model_family(), "llama");

        let provider = VLLMProvider::new(
            "http://localhost:8000".to_string(),
            "mistralai/Mixtral-8x7B-Instruct-v0.1".to_string(),
        );
        assert_eq!(provider.get_model_family(), "mistral");
    }

    #[test]
    fn test_features() {
        let provider = VLLMProvider::new(
            "http://localhost:8000".to_string(),
            "meta-llama/Meta-Llama-3.1-405B-Instruct".to_string(),
        );
        assert!(provider.supports_feature("continuous_batching"));
        assert!(provider.supports_feature("paged_attention"));
        assert!(provider.supports_feature("tensor_parallelism"));
        assert!(provider.supports_feature("pipeline_parallelism"));
        assert!(provider.is_large_model());

        let provider = VLLMProvider::new(
            "http://localhost:8000".to_string(),
            "microsoft/Phi-3-mini-4k-instruct".to_string(),
        );
        assert!(!provider.is_large_model());
        assert!(!provider.supports_feature("pipeline_parallelism"));
    }

    #[test]
    fn test_common_models() {
        let models = VLLMProvider::common_models();
        assert!(models.contains(&"meta-llama/Meta-Llama-3.1-405B-Instruct"));
        assert!(models.contains(&"mistralai/Mixtral-8x7B-Instruct-v0.1"));
        assert!(models.contains(&"Qwen/Qwen2.5-72B-Instruct"));
        assert!(models.len() > 35);
    }
}
