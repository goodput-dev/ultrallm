//! Streaming response support for chat completions

use pyo3::prelude::*;
use std::sync::Arc;
use tokio::runtime::Runtime;
use tokio::sync::mpsc;

use crate::provider::Provider;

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

/// A chunk from a streaming response
#[pyclass]
#[derive(Clone, Debug)]
pub struct StreamChunk {
    #[pyo3(get)]
    pub content: Option<String>,
    #[pyo3(get)]
    pub finish_reason: Option<String>,
    #[pyo3(get)]
    pub index: u32,
}

#[pymethods]
impl StreamChunk {
    fn __repr__(&self) -> String {
        format!(
            "StreamChunk(content={:?}, finish_reason={:?})",
            self.content, self.finish_reason
        )
    }
}

/// Streaming response that can be iterated over
#[pyclass]
pub struct StreamingResponse {
    receiver: Arc<tokio::sync::Mutex<mpsc::Receiver<StreamChunk>>>,
    runtime: Arc<Runtime>,
    _handle: Option<tokio::task::JoinHandle<()>>,
}

impl StreamingResponse {
    /// Create a new streaming response
    pub fn new(
        provider: Provider,
        messages: Vec<serde_json::Value>,
        params: serde_json::Map<String, serde_json::Value>,
    ) -> PyResult<Self> {
        let runtime = get_runtime();
        let (tx, rx) = mpsc::channel(100);

        let inner = provider.inner().clone();
        let model = provider.model.clone();

        // Spawn the streaming task
        let handle = runtime.spawn(async move {
            use futures_util::StreamExt;
            use std::collections::HashMap;

            // Build messages as JSON value
            let messages_value = serde_json::Value::Array(messages);

            // Build params for the provider
            let mut provider_params: HashMap<String, serde_json::Value> = HashMap::new();
            provider_params.insert("model".to_string(), serde_json::json!(model));
            provider_params.insert("stream".to_string(), serde_json::json!(true));
            if let Some(temp) = params.get("temperature") {
                provider_params.insert("temperature".to_string(), temp.clone());
            }
            if let Some(max_tok) = params.get("max_tokens") {
                provider_params.insert("max_tokens".to_string(), max_tok.clone());
            }
            if let Some(top_p) = params.get("top_p") {
                provider_params.insert("top_p".to_string(), top_p.clone());
            }

            match inner
                .chat_completion_stream(messages_value, provider_params)
                .await
            {
                Ok(Some(response)) => {
                    // Stream bytes from the response
                    let mut stream = response.bytes_stream();
                    let mut buffer = String::new();

                    while let Some(chunk_result) = stream.next().await {
                        match chunk_result {
                            Ok(bytes) => {
                                // Append bytes to buffer
                                if let Ok(text) = std::str::from_utf8(&bytes) {
                                    buffer.push_str(text);

                                    // Process complete SSE lines
                                    while let Some(pos) = buffer.find("\n\n") {
                                        let event = buffer[..pos].to_string();
                                        buffer = buffer[pos + 2..].to_string();

                                        // Parse SSE event
                                        for line in event.lines() {
                                            if let Some(data) = line.strip_prefix("data: ") {
                                                if data == "[DONE]" {
                                                    let stream_chunk = StreamChunk {
                                                        content: None,
                                                        finish_reason: Some("stop".to_string()),
                                                        index: 0,
                                                    };
                                                    let _ = tx.send(stream_chunk).await;
                                                    return;
                                                }

                                                // Parse JSON data
                                                if let Ok(json) =
                                                    serde_json::from_str::<serde_json::Value>(data)
                                                {
                                                    if let Some(content) =
                                                        extract_content_from_chunk(&json)
                                                    {
                                                        let stream_chunk = StreamChunk {
                                                            content: Some(content),
                                                            finish_reason: None,
                                                            index: 0,
                                                        };
                                                        if tx.send(stream_chunk).await.is_err() {
                                                            return;
                                                        }
                                                    }
                                                    if let Some(finish_reason) =
                                                        extract_finish_reason(&json)
                                                    {
                                                        let stream_chunk = StreamChunk {
                                                            content: None,
                                                            finish_reason: Some(finish_reason),
                                                            index: 0,
                                                        };
                                                        let _ = tx.send(stream_chunk).await;
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            Err(e) => {
                                tracing::error!("Stream error: {}", e);
                                break;
                            }
                        }
                    }
                }
                Ok(None) => {
                    tracing::error!("Streaming not supported by this provider");
                }
                Err(e) => {
                    tracing::error!("Failed to start stream: {}", e);
                }
            }
        });

        Ok(Self {
            receiver: Arc::new(tokio::sync::Mutex::new(rx)),
            runtime,
            _handle: Some(handle),
        })
    }
}

#[pymethods]
impl StreamingResponse {
    /// Sync iterator protocol
    fn __iter__(slf: PyRef<'_, Self>) -> Py<Self> {
        slf.into()
    }

    /// Sync next item
    fn __next__(slf: PyRefMut<'_, Self>) -> Option<StreamChunk> {
        let receiver = slf.receiver.clone();
        let runtime = slf.runtime.clone();

        runtime.block_on(async {
            let mut rx = receiver.lock().await;
            rx.recv().await
        })
    }

    /// Async iterator protocol
    fn __aiter__(slf: PyRef<'_, Self>) -> Py<Self> {
        slf.into()
    }

    /// Async next item
    fn __anext__<'py>(&'py self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        let receiver = self.receiver.clone();

        let future = pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let mut rx = receiver.lock().await;
            match rx.recv().await {
                Some(chunk) => Ok(Some(chunk)),
                None => Ok(None),
            }
        })?;

        Ok(Some(future))
    }

    fn __repr__(&self) -> String {
        "StreamingResponse(...)".to_string()
    }
}

/// Extract content from a streaming chunk
fn extract_content_from_chunk(chunk: &serde_json::Value) -> Option<String> {
    // Handle different chunk formats
    // OpenAI format: {"choices": [{"delta": {"content": "..."}}]}
    if let Some(choices) = chunk.get("choices") {
        if let Some(first_choice) = choices.as_array().and_then(|a| a.first()) {
            if let Some(delta) = first_choice.get("delta") {
                if let Some(content) = delta.get("content") {
                    return content.as_str().map(|s| s.to_string());
                }
            }
        }
    }
    // Direct content field
    if let Some(content) = chunk.get("content") {
        return content.as_str().map(|s| s.to_string());
    }
    None
}

/// Extract finish reason from a streaming chunk
fn extract_finish_reason(chunk: &serde_json::Value) -> Option<String> {
    if let Some(choices) = chunk.get("choices") {
        if let Some(first_choice) = choices.as_array().and_then(|a| a.first()) {
            if let Some(reason) = first_choice.get("finish_reason") {
                if !reason.is_null() {
                    return reason.as_str().map(|s| s.to_string());
                }
            }
        }
    }
    None
}
