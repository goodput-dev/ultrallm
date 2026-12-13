//! Completion functions for LLM inference

use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};
use pyo3::IntoPyObjectExt;
use std::sync::Arc;
use tokio::runtime::Runtime;

use crate::error::into_py_result;
use crate::provider::Provider;
use crate::streaming::StreamingResponse;
use crate::types::{
    py_list_to_messages, py_to_json, Choice, CompletionResponse, EmbeddingData, EmbeddingResponse,
    EmbeddingUsage, Message, Usage,
};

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

/// Synchronous completion function
///
/// # Arguments
/// * `model` - Model identifier in format "provider/model" (e.g., "openai/gpt-4")
/// * `messages` - List of message dicts with "role" and "content" keys
/// * `api_key` - Optional API key (uses environment variable if not provided)
/// * `stream` - Whether to stream the response
/// * `kwargs` - Additional parameters (temperature, max_tokens, etc.)
///
/// # Returns
/// CompletionResponse or StreamingResponse if stream=True
#[pyfunction]
#[pyo3(signature = (model, messages, api_key=None, stream=false, **kwargs))]
pub fn completion<'py>(
    py: Python<'py>,
    model: &str,
    messages: &Bound<'py, PyList>,
    api_key: Option<String>,
    stream: bool,
    kwargs: Option<&Bound<'py, PyDict>>,
) -> PyResult<Py<PyAny>> {
    // Parse provider and model from string
    let (provider_name, model_name) = parse_model_string(model)?;

    // Convert messages
    let messages_json = into_py_result(py_list_to_messages(py, messages))?;

    // Extract parameters from kwargs
    let params = extract_params(py, kwargs)?;

    if stream {
        // Return streaming response
        let provider =
            Provider::new_internal(&provider_name, &model_name, api_key, None, params.clone())?;
        let streaming = StreamingResponse::new(provider, messages_json, params)?;
        streaming.into_py_any(py)
    } else {
        // Synchronous completion
        let runtime = get_runtime();
        let result = runtime.block_on(async {
            execute_completion(&provider_name, &model_name, api_key, messages_json, params).await
        });
        let response = into_py_result(result)?;
        response.into_py_any(py)
    }
}

/// Asynchronous completion function
///
/// Same as `completion` but returns a coroutine for async/await usage
#[pyfunction]
#[pyo3(signature = (model, messages, api_key=None, stream=false, **kwargs))]
pub fn acompletion<'py>(
    py: Python<'py>,
    model: String,
    messages: &Bound<'py, PyList>,
    api_key: Option<String>,
    stream: bool,
    kwargs: Option<&Bound<'py, PyDict>>,
) -> PyResult<Py<PyAny>> {
    // Clone data for the async block
    let messages_json = into_py_result(py_list_to_messages(py, messages))?;
    let params = extract_params(py, kwargs)?;

    if stream {
        // For streaming, we return immediately with an async iterator
        let (provider_name, model_name) = parse_model_string(&model)?;
        let provider =
            Provider::new_internal(&provider_name, &model_name, api_key, None, params.clone())?;
        let streaming = StreamingResponse::new(provider, messages_json, params)?;
        // Return the streaming response directly - it implements async iterator
        streaming.into_py_any(py)
    } else {
        // Return a coroutine for non-streaming
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let (provider_name, model_name) = parse_model_string(&model)?;
            let result =
                execute_completion(&provider_name, &model_name, api_key, messages_json, params)
                    .await;
            into_py_result(result)
        })
        .map(|any| any.into())
    }
}

/// Parse model string in format "provider/model" or just "model"
fn parse_model_string(model: &str) -> PyResult<(String, String)> {
    if let Some((provider, model_name)) = model.split_once('/') {
        Ok((provider.to_string(), model_name.to_string()))
    } else {
        // Default to OpenAI if no provider specified
        Ok(("openai".to_string(), model.to_string()))
    }
}

/// Extract parameters from kwargs dict
fn extract_params<'py>(
    py: Python<'py>,
    kwargs: Option<&Bound<'py, PyDict>>,
) -> PyResult<serde_json::Map<String, serde_json::Value>> {
    let mut params = serde_json::Map::new();

    if let Some(dict) = kwargs {
        for (key, value) in dict.iter() {
            let key_str: String = key.extract()?;
            let value_json = crate::types::py_to_json(py, &value)
                .map_err(|e| pyo3::exceptions::PyValueError::new_err(e.to_string()))?;
            params.insert(key_str, value_json);
        }
    }

    Ok(params)
}

/// Execute a completion request
async fn execute_completion(
    provider_name: &str,
    model_name: &str,
    api_key: Option<String>,
    messages: Vec<serde_json::Value>,
    params: serde_json::Map<String, serde_json::Value>,
) -> anyhow::Result<CompletionResponse> {
    use std::collections::HashMap;

    // Create provider configuration
    let provider_config = ultrallm::providers::registry::ProviderConfig {
        provider_type: provider_name.to_string(),
        model: model_name.to_string(),
        api_key,
        api_base: None,
        additional_params: HashMap::new(),
        ..Default::default()
    };

    // Create provider instance
    let registry = ultrallm::providers::registry::ProviderRegistry::with_defaults();
    let provider = registry.create_provider(&provider_config)?;

    // Build messages as JSON value
    let messages_value = serde_json::Value::Array(messages);

    // Build params for the provider
    let mut provider_params: HashMap<String, serde_json::Value> = HashMap::new();
    provider_params.insert("model".to_string(), serde_json::json!(model_name));
    for (k, v) in params.iter() {
        provider_params.insert(k.clone(), v.clone());
    }

    // Execute completion
    let response = provider
        .chat_completion(messages_value, provider_params)
        .await?;

    // Parse response
    let id = response["id"].as_str().unwrap_or("").to_string();
    let model = response["model"].as_str().unwrap_or(model_name).to_string();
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
        model,
        choices,
        usage,
        created,
    })
}

/// Synchronous embedding function
///
/// # Arguments
/// * `model` - Model identifier in format "provider/model" (e.g., "openai/text-embedding-ada-002")
/// * `input` - String or list of strings to embed
/// * `api_key` - Optional API key (uses environment variable if not provided)
/// * `kwargs` - Additional parameters
///
/// # Returns
/// EmbeddingResponse
#[pyfunction]
#[pyo3(signature = (model, input, api_key=None, **kwargs))]
pub fn embedding<'py>(
    py: Python<'py>,
    model: &str,
    input: &Bound<'py, PyAny>,
    api_key: Option<String>,
    kwargs: Option<&Bound<'py, PyDict>>,
) -> PyResult<EmbeddingResponse> {
    // Parse provider and model from string
    let (provider_name, model_name) = parse_model_string(model)?;

    // Convert input to JSON value
    let input_json = py_to_json(py, input)
        .map_err(|e| pyo3::exceptions::PyValueError::new_err(e.to_string()))?;

    // Extract parameters from kwargs
    let params = extract_params(py, kwargs)?;

    // Execute synchronously
    let runtime = get_runtime();
    let result = runtime.block_on(async {
        execute_embedding(&provider_name, &model_name, api_key, input_json, params).await
    });
    into_py_result(result)
}

/// Asynchronous embedding function
///
/// Same as `embedding` but returns a coroutine for async/await usage
#[pyfunction]
#[pyo3(signature = (model, input, api_key=None, **kwargs))]
pub fn aembedding<'py>(
    py: Python<'py>,
    model: String,
    input: &Bound<'py, PyAny>,
    api_key: Option<String>,
    kwargs: Option<&Bound<'py, PyDict>>,
) -> PyResult<Py<PyAny>> {
    // Convert input to JSON value
    let input_json = py_to_json(py, input)
        .map_err(|e| pyo3::exceptions::PyValueError::new_err(e.to_string()))?;

    let params = extract_params(py, kwargs)?;

    pyo3_async_runtimes::tokio::future_into_py(py, async move {
        let (provider_name, model_name) = parse_model_string(&model)?;
        let result =
            execute_embedding(&provider_name, &model_name, api_key, input_json, params).await;
        into_py_result(result)
    })
    .map(|any| any.into())
}

/// Execute an embedding request
async fn execute_embedding(
    provider_name: &str,
    model_name: &str,
    api_key: Option<String>,
    input: serde_json::Value,
    params: serde_json::Map<String, serde_json::Value>,
) -> anyhow::Result<EmbeddingResponse> {
    use std::collections::HashMap;

    // Create provider configuration
    let provider_config = ultrallm::providers::registry::ProviderConfig {
        provider_type: provider_name.to_string(),
        model: model_name.to_string(),
        api_key,
        api_base: None,
        additional_params: HashMap::new(),
        ..Default::default()
    };

    // Create provider instance
    let registry = ultrallm::providers::registry::ProviderRegistry::with_defaults();
    let provider = registry.create_provider(&provider_config)?;

    // Build params for the provider
    let mut provider_params: HashMap<String, serde_json::Value> = HashMap::new();
    provider_params.insert("model".to_string(), serde_json::json!(model_name));
    for (k, v) in params.iter() {
        provider_params.insert(k.clone(), v.clone());
    }

    // Execute embedding
    let response = provider.embedding(input, provider_params).await?;

    // Parse response
    let model = response["model"].as_str().unwrap_or(model_name).to_string();

    // Parse data array
    let data: Vec<EmbeddingData> = response["data"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .enumerate()
                .map(|(i, item)| {
                    let embedding: Vec<f64> = item["embedding"]
                        .as_array()
                        .map(|e| e.iter().filter_map(|v| v.as_f64()).collect())
                        .unwrap_or_default();

                    EmbeddingData {
                        object: item["object"].as_str().unwrap_or("embedding").to_string(),
                        index: item["index"].as_u64().unwrap_or(i as u64) as u32,
                        embedding,
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    // Parse usage
    let usage = EmbeddingUsage {
        prompt_tokens: response["usage"]["prompt_tokens"].as_u64().unwrap_or(0) as u32,
        total_tokens: response["usage"]["total_tokens"].as_u64().unwrap_or(0) as u32,
    };

    Ok(EmbeddingResponse {
        object: response["object"].as_str().unwrap_or("list").to_string(),
        data,
        model,
        usage,
    })
}
