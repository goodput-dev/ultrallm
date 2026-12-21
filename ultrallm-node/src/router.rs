//! Router for intelligent request routing

use napi::bindgen_prelude::*;
use napi_derive::napi;
use std::collections::HashMap;
use std::sync::Arc;

use crate::error::into_napi_result;
use crate::types::{messages_to_json, Choice, CompletionResponse, Message, Usage};

/// Model deployment configuration
#[napi(object)]
#[derive(Clone, Debug)]
pub struct ModelDeploymentOptions {
    pub name: String,
    pub provider: String,
    pub model: String,
    #[napi(js_name = "apiKey", ts_type = "string | undefined")]
    pub api_key: Option<String>,
    #[napi(js_name = "apiBase", ts_type = "string | undefined")]
    pub api_base: Option<String>,
    #[napi(ts_type = "string[] | undefined")]
    pub tags: Option<Vec<String>>,
    #[napi(ts_type = "number | undefined")]
    pub weight: Option<f64>,
    #[napi(ts_type = "number | undefined")]
    pub rpm: Option<u32>,
    #[napi(ts_type = "number | undefined")]
    pub tpm: Option<u32>,
}

/// Model deployment wrapper
#[napi]
#[derive(Clone)]
pub struct ModelDeployment {
    inner: ModelDeploymentOptions,
}

#[napi]
impl ModelDeployment {
    #[napi(constructor)]
    pub fn new(options: ModelDeploymentOptions) -> Self {
        Self { inner: options }
    }

    #[napi(getter)]
    pub fn name(&self) -> String {
        self.inner.name.clone()
    }

    #[napi(getter)]
    pub fn provider(&self) -> String {
        self.inner.provider.clone()
    }

    #[napi(getter)]
    pub fn model(&self) -> String {
        self.inner.model.clone()
    }

    #[napi(getter)]
    pub fn tags(&self) -> Option<Vec<String>> {
        self.inner.tags.clone()
    }
}

impl std::fmt::Debug for ModelDeployment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModelDeployment")
            .field("name", &self.inner.name)
            .field("provider", &self.inner.provider)
            .field("model", &self.inner.model)
            .finish()
    }
}

impl From<&ModelDeployment> for ultrallm::proxy::config::ModelConfig {
    fn from(dep: &ModelDeployment) -> Self {
        ultrallm::proxy::config::ModelConfig {
            model_name: dep.inner.name.clone(),
            litellm_params: ultrallm::proxy::config::LiteLLMParams {
                model: format!("{}/{}", dep.inner.provider, dep.inner.model),
                api_key: dep.inner.api_key.clone(),
                api_base: dep.inner.api_base.clone(),
                ..Default::default()
            },
            model_info: Some(ultrallm::proxy::config::ModelInfo {
                id: None,
                max_tokens: None,
                input_cost_per_token: None,
                output_cost_per_token: None,
                supports_streaming: Some(true),
                supports_function_calling: None,
                supports_vision: None,
                extra: Default::default(),
            }),
            rpm: dep.inner.rpm,
            tpm: dep.inner.tpm,
            tags: dep.inner.tags.clone(),
        }
    }
}

/// Route decision result
#[napi(object)]
#[derive(Clone, Debug)]
pub struct RouteResult {
    pub provider: String,
    pub model: String,
    #[napi(js_name = "deploymentId")]
    pub deployment_id: String,
    #[napi(js_name = "estimatedCost", ts_type = "number | undefined")]
    pub estimated_cost: Option<f64>,
}

/// Router health statistics
#[napi(object)]
#[derive(Clone, Debug)]
pub struct RouterStats {
    #[napi(js_name = "totalModels")]
    pub total_models: u32,
    #[napi(js_name = "healthyDeployments")]
    pub healthy_deployments: u32,
    #[napi(js_name = "totalDeployments")]
    pub total_deployments: u32,
}

/// Router options - uses ModelDeploymentOptions instead of ModelDeployment for napi compatibility
#[napi(object)]
#[derive(Clone, Debug)]
pub struct RouterOptions {
    pub models: Vec<ModelDeploymentOptions>,
    #[napi(ts_type = "string | undefined")]
    pub strategy: Option<String>,
    #[napi(ts_type = "string[] | undefined")]
    pub fallbacks: Option<Vec<String>>,
}

/// Router for intelligent request distribution
#[napi]
pub struct Router {
    inner: Arc<ultrallm::proxy::router::ModelRouter>,
    deployments: Vec<ModelDeployment>,
}

#[napi]
impl Router {
    /// Create a new router
    #[napi(constructor)]
    pub fn new(options: RouterOptions) -> Result<Self> {
        // Convert model deployment options to ModelDeployment and then to ModelConfig
        let deployments: Vec<ModelDeployment> = options
            .models
            .iter()
            .map(|opt| ModelDeployment { inner: opt.clone() })
            .collect();

        let model_configs: Vec<ultrallm::proxy::config::ModelConfig> =
            deployments.iter().map(|dep| dep.into()).collect();

        let retry_policy = ultrallm::proxy::config::RetryPolicy {
            max_retries: Some(3),
            backoff_factor: Some(2.0),
            max_backoff: Some(60),
            ..Default::default()
        };

        // Build router settings
        let settings = ultrallm::proxy::config::RouterSettings {
            routing_strategy: options.strategy.clone(),
            // A flat list of fallbacks applies to every model (LiteLLM's default_fallbacks).
            default_fallbacks: options.fallbacks.clone(),
            retry_policy: Some(retry_policy),
            timeout: Some(120),
            cooldown_time: Some(30),
            allowed_fails: Some(3),
            enable_tag_filtering: Some(true),
            ..Default::default()
        };

        // Create the router
        let inner = ultrallm::proxy::router::ModelRouter::new(model_configs, settings, None);

        Ok(Self {
            inner: Arc::new(inner),
            deployments,
        })
    }

    /// Route a request to the best deployment
    #[napi]
    pub async fn route(
        &self,
        model: String,
        tags: Option<Vec<String>>,
        input_tokens: Option<u32>,
    ) -> Result<RouteResult> {
        let inner = self.inner.clone();

        let result = if let Some(ref tag_list) = tags {
            inner
                .route_request_with_tags(&model, input_tokens, Some(tag_list))
                .await
        } else {
            inner.route_request(&model, input_tokens).await
        };

        let route = into_napi_result(result)?;

        // Extract provider and model from the deployment config
        let model_str = route.deployment.litellm_params.model.clone();
        let (provider_name, model_name) = if let Some((p, m)) = model_str.split_once('/') {
            (p.to_string(), m.to_string())
        } else {
            ("unknown".to_string(), model_str)
        };

        Ok(RouteResult {
            provider: provider_name,
            model: model_name,
            deployment_id: route.deployment_id.clone(),
            estimated_cost: route.estimated_cost,
        })
    }

    /// Execute a completion with automatic routing
    #[napi]
    pub async fn completion(
        &self,
        model: String,
        messages: Vec<Message>,
        tags: Option<Vec<String>>,
    ) -> Result<CompletionResponse> {
        let inner = self.inner.clone();

        // Route the request
        let route = if let Some(ref tag_list) = tags {
            inner
                .route_request_with_tags(&model, None, Some(tag_list))
                .await
        } else {
            inner.route_request(&model, None).await
        };

        let route = into_napi_result(route)?;

        // Get model name from deployment
        let model_name = route.deployment.litellm_params.model.clone();

        // Build messages as JSON value
        let messages_json = messages_to_json(&messages);
        let messages_value = serde_json::Value::Array(messages_json);

        // Build params for the provider
        let mut provider_params: HashMap<String, serde_json::Value> = HashMap::new();
        provider_params.insert("model".to_string(), serde_json::json!(&model_name));

        // Use the provider from the route result directly
        let response = into_napi_result(
            route
                .provider
                .chat_completion(messages_value, provider_params)
                .await,
        )?;

        // Parse response
        let id = response["id"].as_str().unwrap_or("").to_string();
        let response_model = response["model"]
            .as_str()
            .unwrap_or(&model_name)
            .to_string();
        let created = response["created"].as_u64().unwrap_or(0) as u32;

        let choices: Vec<Choice> = response["choices"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .enumerate()
                    .map(|(i, choice)| Choice {
                        index: i as u32,
                        message: Message {
                            role: choice["message"]["role"]
                                .as_str()
                                .unwrap_or("assistant")
                                .to_string(),
                            content: choice["message"]["content"]
                                .as_str()
                                .unwrap_or("")
                                .to_string(),
                            name: choice["message"]["name"].as_str().map(|s| s.to_string()),
                        },
                        finish_reason: choice["finish_reason"].as_str().map(|s| s.to_string()),
                    })
                    .collect()
            })
            .unwrap_or_default();

        let usage = Usage {
            prompt_tokens: response["usage"]["prompt_tokens"].as_u64().unwrap_or(0) as u32,
            completion_tokens: response["usage"]["completion_tokens"].as_u64().unwrap_or(0) as u32,
            total_tokens: response["usage"]["total_tokens"].as_u64().unwrap_or(0) as u32,
        };

        Ok(CompletionResponse {
            id,
            model: response_model,
            choices,
            usage,
            created,
        })
    }

    /// Get router health statistics
    #[napi]
    pub async fn get_stats(&self) -> RouterStats {
        let stats = self.inner.get_stats().await;

        RouterStats {
            total_models: stats.total_models as u32,
            healthy_deployments: stats.healthy_deployments as u32,
            total_deployments: stats.total_deployments as u32,
        }
    }

    /// Get the number of configured deployments
    #[napi(getter)]
    pub fn deployment_count(&self) -> u32 {
        self.deployments.len() as u32
    }
}
