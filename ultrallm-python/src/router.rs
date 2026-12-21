//! Router for intelligent request routing

use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};
use std::sync::Arc;
use tokio::runtime::Runtime;

use crate::error::into_py_result;
use crate::types::{py_list_to_messages, py_to_json, Choice, CompletionResponse, Message, Usage};

/// Get or create a tokio runtime for sync operations
fn get_runtime() -> Arc<Runtime> {
    static RUNTIME: std::sync::OnceLock<Arc<Runtime>> = std::sync::OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            Arc::new(
                tokio::runtime::Builder::new_multi_thread()
                    .enable_all()
                    .build()
                    .expect("Failed to create tokio runtime"),
            )
        })
        .clone()
}

/// Model deployment configuration
#[pyclass]
#[derive(Clone, Debug)]
pub struct ModelDeployment {
    #[pyo3(get, set)]
    pub name: String,
    #[pyo3(get, set)]
    pub provider: String,
    #[pyo3(get, set)]
    pub model: String,
    #[pyo3(get, set)]
    pub api_key: Option<String>,
    #[pyo3(get, set)]
    pub api_base: Option<String>,
    #[pyo3(get, set)]
    pub tags: Option<Vec<String>>,
    #[pyo3(get, set)]
    pub weight: Option<f64>,
    #[pyo3(get, set)]
    pub rpm: Option<u32>,
    #[pyo3(get, set)]
    pub tpm: Option<u32>,
}

#[pymethods]
impl ModelDeployment {
    #[new]
    #[pyo3(signature = (name, provider, model, api_key=None, api_base=None, tags=None, weight=None, rpm=None, tpm=None))]
    fn new(
        name: String,
        provider: String,
        model: String,
        api_key: Option<String>,
        api_base: Option<String>,
        tags: Option<Vec<String>>,
        weight: Option<f64>,
        rpm: Option<u32>,
        tpm: Option<u32>,
    ) -> Self {
        Self {
            name,
            provider,
            model,
            api_key,
            api_base,
            tags,
            weight,
            rpm,
            tpm,
        }
    }

    fn __repr__(&self) -> String {
        format!(
            "ModelDeployment(name='{}', provider='{}', model='{}')",
            self.name, self.provider, self.model
        )
    }
}

impl From<&ModelDeployment> for ultrallm::proxy::config::ModelConfig {
    fn from(dep: &ModelDeployment) -> Self {
        ultrallm::proxy::config::ModelConfig {
            model_name: dep.name.clone(),
            litellm_params: ultrallm::proxy::config::LiteLLMParams {
                model: format!("{}/{}", dep.provider, dep.model),
                api_key: dep.api_key.clone(),
                api_base: dep.api_base.clone(),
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
            rpm: dep.rpm,
            tpm: dep.tpm,
            tags: dep.tags.clone(),
        }
    }
}

/// Route decision result
#[pyclass]
#[derive(Clone, Debug)]
pub struct RouteResult {
    #[pyo3(get)]
    pub provider: String,
    #[pyo3(get)]
    pub model: String,
    #[pyo3(get)]
    pub deployment_id: String,
    #[pyo3(get)]
    pub estimated_cost: Option<f64>,
}

#[pymethods]
impl RouteResult {
    fn __repr__(&self) -> String {
        format!(
            "RouteResult(provider='{}', model='{}', deployment_id='{}')",
            self.provider, self.model, self.deployment_id
        )
    }
}

/// Router health statistics
#[pyclass]
#[derive(Clone, Debug)]
pub struct RouterStats {
    #[pyo3(get)]
    pub total_models: usize,
    #[pyo3(get)]
    pub healthy_deployments: usize,
    #[pyo3(get)]
    pub total_deployments: usize,
}

#[pymethods]
impl RouterStats {
    fn __repr__(&self) -> String {
        format!(
            "RouterStats(total_models={}, healthy={}/{})",
            self.total_models, self.healthy_deployments, self.total_deployments
        )
    }
}

/// Router for intelligent request distribution
#[pyclass]
pub struct Router {
    inner: Arc<ultrallm::proxy::router::ModelRouter>,
    deployments: Vec<ModelDeployment>,
}

#[pymethods]
impl Router {
    /// Create a new router
    ///
    /// # Arguments
    /// * `models` - List of ModelDeployment configurations
    /// * `strategy` - Routing strategy: "simple", "round_robin", "random", "lowest_cost", "weighted", "latency", "adaptive"
    /// * `fallbacks` - List of fallback model names
    /// * `kwargs` - Additional router settings
    #[new]
    #[pyo3(signature = (models, strategy="simple", fallbacks=None, **kwargs))]
    fn new<'py>(
        models: &Bound<'py, PyList>,
        strategy: &str,
        fallbacks: Option<Vec<String>>,
        kwargs: Option<&Bound<'py, PyDict>>,
    ) -> PyResult<Self> {
        // Convert Python model deployments to Rust
        let mut deployments: Vec<ModelDeployment> = Vec::new();
        let mut model_configs: Vec<ultrallm::proxy::config::ModelConfig> = Vec::new();

        for item in models.iter() {
            let dep: ModelDeployment = item.extract()?;
            model_configs.push((&dep).into());
            deployments.push(dep);
        }

        // Extract retry policy from kwargs
        let mut retry_policy = ultrallm::proxy::config::RetryPolicy {
            max_retries: Some(3),
            backoff_factor: Some(2.0),
            max_backoff: Some(60),
            ..Default::default()
        };
        if let Some(dict) = kwargs {
            if let Some(retry_dict) = dict.get_item("retry_policy")? {
                if let Ok(rp) = retry_dict.cast::<PyDict>() {
                    if let Some(max_retries) = rp.get_item("max_retries")? {
                        retry_policy.max_retries = Some(max_retries.extract().unwrap_or(3));
                    }
                    if let Some(backoff) = rp.get_item("backoff_factor")? {
                        retry_policy.backoff_factor = Some(backoff.extract().unwrap_or(2.0));
                    }
                    if let Some(max_backoff) = rp.get_item("max_backoff")? {
                        retry_policy.max_backoff = Some(max_backoff.extract().unwrap_or(60));
                    }
                }
            }
        }

        // Build router settings
        let settings = ultrallm::proxy::config::RouterSettings {
            routing_strategy: Some(strategy.to_string()),
            // A flat list of fallbacks applies to every model (LiteLLM's default_fallbacks).
            default_fallbacks: fallbacks,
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
    ///
    /// # Arguments
    /// * `model` - Model name to route
    /// * `tags` - Optional tags for filtering deployments
    /// * `input_tokens` - Optional estimated input tokens for cost-based routing
    ///
    /// # Returns
    /// RouteResult with selected deployment info
    #[pyo3(signature = (model, tags=None, input_tokens=None))]
    fn route(
        &self,
        model: &str,
        tags: Option<Vec<String>>,
        input_tokens: Option<u32>,
    ) -> PyResult<RouteResult> {
        let runtime = get_runtime();
        let inner = self.inner.clone();
        let model = model.to_string();

        let result = runtime.block_on(async move {
            if let Some(ref tag_list) = tags {
                inner
                    .route_request_with_tags(&model, input_tokens, Some(tag_list))
                    .await
            } else {
                inner.route_request(&model, input_tokens).await
            }
        });

        let route = into_py_result(result)?;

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

    /// Execute a completion with automatic routing and retries
    ///
    /// # Arguments
    /// * `model` - Model name to use
    /// * `messages` - List of message dicts
    /// * `kwargs` - Additional parameters (temperature, max_tokens, etc.)
    #[pyo3(signature = (model, messages, **kwargs))]
    fn completion<'py>(
        &self,
        py: Python<'py>,
        model: &str,
        messages: &Bound<'py, PyList>,
        kwargs: Option<&Bound<'py, PyDict>>,
    ) -> PyResult<CompletionResponse> {
        let messages_json = into_py_result(py_list_to_messages(py, messages))?;

        // Extract tags and other params
        let mut tags: Option<Vec<String>> = None;
        let mut params = serde_json::Map::new();

        if let Some(dict) = kwargs {
            for (key, value) in dict.iter() {
                let key_str: String = key.extract()?;
                if key_str == "metadata" {
                    if let Ok(meta) = value.cast::<PyDict>() {
                        if let Some(t) = meta.get_item("tags")? {
                            tags = t.extract().ok();
                        }
                    }
                } else {
                    let value_json = py_to_json(py, &value)
                        .map_err(|e| pyo3::exceptions::PyValueError::new_err(e.to_string()))?;
                    params.insert(key_str, value_json);
                }
            }
        }

        let runtime = get_runtime();
        let inner = self.inner.clone();
        let model = model.to_string();

        let result = runtime.block_on(async move {
            execute_routed_completion(inner, &model, tags.as_deref(), messages_json, params).await
        });

        into_py_result(result)
    }

    /// Execute an async completion with automatic routing and retries
    #[pyo3(signature = (model, messages, **kwargs))]
    fn acompletion<'py>(
        &self,
        py: Python<'py>,
        model: String,
        messages: &Bound<'py, PyList>,
        kwargs: Option<&Bound<'py, PyDict>>,
    ) -> PyResult<Py<PyAny>> {
        let messages_json = into_py_result(py_list_to_messages(py, messages))?;

        // Extract tags and other params
        let mut tags: Option<Vec<String>> = None;
        let mut params = serde_json::Map::new();

        if let Some(dict) = kwargs {
            for (key, value) in dict.iter() {
                let key_str: String = key.extract()?;
                if key_str == "metadata" {
                    if let Ok(meta) = value.cast::<PyDict>() {
                        if let Some(t) = meta.get_item("tags")? {
                            tags = t.extract().ok();
                        }
                    }
                } else {
                    let value_json = py_to_json(py, &value)
                        .map_err(|e| pyo3::exceptions::PyValueError::new_err(e.to_string()))?;
                    params.insert(key_str, value_json);
                }
            }
        }

        let inner = self.inner.clone();

        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let result =
                execute_routed_completion(inner, &model, tags.as_deref(), messages_json, params)
                    .await;
            into_py_result(result)
        })
        .map(|any| any.into())
    }

    /// Get router health statistics
    fn get_stats(&self) -> PyResult<RouterStats> {
        let runtime = get_runtime();
        let inner = self.inner.clone();

        let stats = runtime.block_on(async move { inner.get_stats().await });

        Ok(RouterStats {
            total_models: stats.total_models,
            healthy_deployments: stats.healthy_deployments,
            total_deployments: stats.total_deployments,
        })
    }

    /// Get configured deployments
    fn get_deployments(&self) -> Vec<ModelDeployment> {
        self.deployments.clone()
    }

    fn __repr__(&self) -> String {
        format!("Router(deployments={})", self.deployments.len())
    }
}

/// Execute a routed completion request
async fn execute_routed_completion(
    router: Arc<ultrallm::proxy::router::ModelRouter>,
    model: &str,
    tags: Option<&[String]>,
    messages: Vec<serde_json::Value>,
    params: serde_json::Map<String, serde_json::Value>,
) -> anyhow::Result<CompletionResponse> {
    use std::collections::HashMap;

    // Route the request - this gives us an already-instantiated provider
    let route = if let Some(tag_list) = tags {
        router
            .route_request_with_tags(model, None, Some(tag_list))
            .await?
    } else {
        router.route_request(model, None).await?
    };

    // Get model name from deployment
    let model_name = route.deployment.litellm_params.model.clone();

    // Build messages as JSON value
    let messages_value = serde_json::Value::Array(messages);

    // Build params for the provider
    let mut provider_params: HashMap<String, serde_json::Value> = HashMap::new();
    provider_params.insert("model".to_string(), serde_json::json!(&model_name));
    for (k, v) in params.iter() {
        provider_params.insert(k.clone(), v.clone());
    }

    // Use the provider from the route result directly
    let response = route
        .provider
        .chat_completion(messages_value, provider_params)
        .await?;

    // Parse response
    let id = response["id"].as_str().unwrap_or("").to_string();
    let response_model = response["model"]
        .as_str()
        .unwrap_or(&model_name)
        .to_string();
    let created = response["created"].as_u64().unwrap_or(0);

    let choices: Vec<Choice> = response["choices"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .enumerate()
                .map(|(i, choice)| {
                    let message = Message {
                        role: choice["message"]["role"]
                            .as_str()
                            .unwrap_or("assistant")
                            .to_string(),
                        content: choice["message"]["content"]
                            .as_str()
                            .unwrap_or("")
                            .to_string(),
                        name: choice["message"]["name"].as_str().map(|s| s.to_string()),
                    };
                    Choice {
                        index: i as u32,
                        message,
                        finish_reason: choice["finish_reason"].as_str().map(|s| s.to_string()),
                    }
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
