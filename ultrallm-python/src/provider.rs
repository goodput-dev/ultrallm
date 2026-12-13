//! Provider wrapper for direct provider access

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

/// A provider instance for direct LLM access
#[pyclass]
pub struct Provider {
    inner: Arc<dyn ultrallm::providers::ProviderTrait>,
    pub(crate) model: String,
    pub(crate) provider_name: String,
}

impl Provider {
    /// Internal constructor for creating provider instances
    pub(crate) fn new_internal(
        provider_name: &str,
        model: &str,
        api_key: Option<String>,
        api_base: Option<String>,
        _extra_params: serde_json::Map<String, serde_json::Value>,
    ) -> PyResult<Self> {
        use std::collections::HashMap;

        let config = ultrallm::providers::registry::ProviderConfig {
            provider_type: provider_name.to_string(),
            model: model.to_string(),
            api_key,
            api_base,
            additional_params: HashMap::new(),
            ..Default::default()
        };

        let registry = ultrallm::providers::registry::ProviderRegistry::with_defaults();
        let inner = into_py_result(registry.create_provider(&config))?;

        Ok(Self {
            inner,
            model: model.to_string(),
            provider_name: provider_name.to_string(),
        })
    }

    /// Get the underlying provider trait object
    pub(crate) fn inner(&self) -> &Arc<dyn ultrallm::providers::ProviderTrait> {
        &self.inner
    }
}

#[pymethods]
impl Provider {
    /// Create a new provider instance
    ///
    /// # Arguments
    /// * `model` - Model identifier in format "provider/model" (e.g., "openai/gpt-4")
    /// * `api_key` - Optional API key (uses environment variable if not provided)
    /// * `api_base` - Optional custom API base URL
    /// * `kwargs` - Additional provider-specific parameters
    #[new]
    #[pyo3(signature = (model, api_key=None, api_base=None, **kwargs))]
    fn new<'py>(
        py: Python<'py>,
        model: &str,
        api_key: Option<String>,
        api_base: Option<String>,
        kwargs: Option<&Bound<'py, PyDict>>,
    ) -> PyResult<Self> {
        // Parse provider and model from string
        let (provider_name, model_name) = if let Some((p, m)) = model.split_once('/') {
            (p.to_string(), m.to_string())
        } else {
            ("openai".to_string(), model.to_string())
        };

        // Extract extra params from kwargs
        let mut extra_params = serde_json::Map::new();
        if let Some(dict) = kwargs {
            for (key, value) in dict.iter() {
                let key_str: String = key.extract()?;
                let value_json = py_to_json(py, &value)
                    .map_err(|e| pyo3::exceptions::PyValueError::new_err(e.to_string()))?;
                extra_params.insert(key_str, value_json);
            }
        }

        Self::new_internal(&provider_name, &model_name, api_key, api_base, extra_params)
    }

    /// Get the provider name
    #[getter]
    fn provider(&self) -> &str {
        &self.provider_name
    }

    /// Get the model name
    #[getter]
    fn model(&self) -> &str {
        &self.model
    }

    /// String representation
    fn __repr__(&self) -> String {
        format!("Provider(model='{}/{}')", self.provider_name, self.model)
    }

    /// Execute a chat completion (synchronous)
    ///
    /// # Arguments
    /// * `messages` - List of message dicts with "role" and "content" keys
    /// * `kwargs` - Additional parameters (temperature, max_tokens, etc.)
    #[pyo3(signature = (messages, **kwargs))]
    fn chat_completion<'py>(
        &self,
        py: Python<'py>,
        messages: &Bound<'py, PyList>,
        kwargs: Option<&Bound<'py, PyDict>>,
    ) -> PyResult<CompletionResponse> {
        let messages_json = into_py_result(py_list_to_messages(py, messages))?;

        let mut params = serde_json::Map::new();
        if let Some(dict) = kwargs {
            for (key, value) in dict.iter() {
                let key_str: String = key.extract()?;
                let value_json = py_to_json(py, &value)
                    .map_err(|e| pyo3::exceptions::PyValueError::new_err(e.to_string()))?;
                params.insert(key_str, value_json);
            }
        }

        let runtime = get_runtime();
        let inner = self.inner.clone();
        let model = self.model.clone();

        let result = runtime.block_on(async move {
            execute_chat_completion(inner, &model, messages_json, params).await
        });

        into_py_result(result)
    }

    /// Execute a chat completion (asynchronous)
    ///
    /// # Arguments
    /// * `messages` - List of message dicts with "role" and "content" keys
    /// * `kwargs` - Additional parameters (temperature, max_tokens, etc.)
    #[pyo3(signature = (messages, **kwargs))]
    fn chat_completion_async<'py>(
        &self,
        py: Python<'py>,
        messages: &Bound<'py, PyList>,
        kwargs: Option<&Bound<'py, PyDict>>,
    ) -> PyResult<Py<PyAny>> {
        let messages_json = into_py_result(py_list_to_messages(py, messages))?;

        let mut params = serde_json::Map::new();
        if let Some(dict) = kwargs {
            for (key, value) in dict.iter() {
                let key_str: String = key.extract()?;
                let value_json = py_to_json(py, &value)
                    .map_err(|e| pyo3::exceptions::PyValueError::new_err(e.to_string()))?;
                params.insert(key_str, value_json);
            }
        }

        let inner = self.inner.clone();
        let model = self.model.clone();

        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let result = execute_chat_completion(inner, &model, messages_json, params).await;
            into_py_result(result)
        })
        .map(|any| any.into())
    }
}

/// Execute a chat completion request
async fn execute_chat_completion(
    provider: Arc<dyn ultrallm::providers::ProviderTrait>,
    model: &str,
    messages: Vec<serde_json::Value>,
    params: serde_json::Map<String, serde_json::Value>,
) -> anyhow::Result<CompletionResponse> {
    use std::collections::HashMap;

    // Build messages as JSON value
    let messages_value = serde_json::Value::Array(messages);

    // Build params for the provider
    let mut provider_params: HashMap<String, serde_json::Value> = HashMap::new();
    provider_params.insert("model".to_string(), serde_json::json!(model));
    for (k, v) in params.iter() {
        provider_params.insert(k.clone(), v.clone());
    }

    // Execute completion
    let response = provider
        .chat_completion(messages_value, provider_params)
        .await?;

    // Parse response
    let id = response["id"].as_str().unwrap_or("").to_string();
    let response_model = response["model"].as_str().unwrap_or(model).to_string();
    let created = response["created"].as_u64().unwrap_or(0);

    // Parse choices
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

    // Parse usage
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
