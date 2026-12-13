//! Streaming response support for chat completions
//!
//! Provides streaming via callback-based API that can be wrapped in JavaScript
//! to provide AsyncIterator support.

use crate::error::anyhow_to_napi_err;
use crate::types::CompletionOptions;
use futures_util::StreamExt;
use napi::bindgen_prelude::*;
use napi::threadsafe_function::{ThreadsafeFunction, ThreadsafeFunctionCallMode};
use napi_derive::napi;
use std::collections::HashMap;

/// A chunk from a streaming response
#[napi(object)]
#[derive(Clone, Debug)]
pub struct StreamChunk {
    /// The content delta from this chunk
    #[napi(ts_type = "string | undefined")]
    pub content: Option<String>,
    /// The finish reason if this is the final chunk
    #[napi(js_name = "finishReason", ts_type = "string | undefined")]
    pub finish_reason: Option<String>,
    /// The choice index (usually 0)
    pub index: u32,
}

/// Stream event types
#[napi(string_enum)]
#[derive(Clone, Debug)]
pub enum StreamEventType {
    /// A content chunk was received
    Chunk,
    /// An error occurred
    Error,
    /// The stream has completed
    Done,
}

/// A streaming event
#[napi(object)]
#[derive(Clone, Debug)]
pub struct StreamEvent {
    /// The event type
    #[napi(js_name = "type")]
    pub event_type: StreamEventType,
    /// The chunk data (if type is Chunk)
    pub chunk: Option<StreamChunk>,
    /// Error message (if type is Error)
    pub error: Option<String>,
}

/// Parse model string in format "provider/model" or just "model"
fn parse_model_string(model: &str) -> (String, String) {
    if let Some((provider, model_name)) = model.split_once('/') {
        (provider.to_string(), model_name.to_string())
    } else {
        ("openai".to_string(), model.to_string())
    }
}

/// Extract content from a streaming chunk JSON
fn extract_content_from_chunk(chunk: &serde_json::Value) -> Option<String> {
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

/// Parse SSE data line into JSON
fn parse_sse_data(line: &str) -> Option<serde_json::Value> {
    let data = line.strip_prefix("data: ")?;
    let data = data.trim();

    // Check for stream end marker
    if data == "[DONE]" {
        return None;
    }

    serde_json::from_str(data).ok()
}

/// Streaming completion with callback
///
/// Calls the provided callback for each chunk received from the stream.
/// The callback receives StreamEvent objects with type, chunk data, or error info.
///
/// # Example
/// ```javascript
/// await completionStream(options, (event) => {
///   if (event.type === 'Chunk' && event.chunk?.content) {
///     process.stdout.write(event.chunk.content);
///   } else if (event.type === 'Error') {
///     console.error('Stream error:', event.error);
///   } else if (event.type === 'Done') {
///     console.log('\nStream complete');
///   }
/// });
/// ```
#[napi]
pub async fn completion_stream(
    options: CompletionOptions,
    #[napi(ts_arg_type = "(event: StreamEvent) => void")] callback: ThreadsafeFunction<
        StreamEvent,
        (),
    >,
) -> Result<()> {
    let (provider_name, model_name) = parse_model_string(&options.model);

    // Execute the streaming request
    let result = execute_stream(&provider_name, &model_name, &options, &callback).await;

    match result {
        Ok(()) => {
            // Send done event
            let done_event = StreamEvent {
                event_type: StreamEventType::Done,
                chunk: None,
                error: None,
            };
            callback.call(Ok(done_event), ThreadsafeFunctionCallMode::Blocking);
            Ok(())
        }
        Err(e) => {
            // Send error event
            let error_event = StreamEvent {
                event_type: StreamEventType::Error,
                chunk: None,
                error: Some(e.to_string()),
            };
            callback.call(Ok(error_event), ThreadsafeFunctionCallMode::Blocking);
            Err(anyhow_to_napi_err(e))
        }
    }
}

/// Execute streaming request
async fn execute_stream(
    provider_name: &str,
    model_name: &str,
    options: &CompletionOptions,
    callback: &ThreadsafeFunction<StreamEvent, ()>,
) -> anyhow::Result<()> {
    // Create provider configuration
    let provider_config = ultrallm::providers::registry::ProviderConfig {
        provider_type: provider_name.to_string(),
        model: model_name.to_string(),
        api_key: options.api_key.clone(),
        api_base: None,
        additional_params: HashMap::new(),
        ..Default::default()
    };

    // Create provider instance
    let registry = ultrallm::providers::registry::ProviderRegistry::with_defaults();
    let provider = registry.create_provider(&provider_config)?;

    // Build messages
    let messages: Vec<serde_json::Value> = options
        .messages
        .iter()
        .map(|m| {
            serde_json::json!({
                "role": m.role,
                "content": m.content,
            })
        })
        .collect();
    let messages_value = serde_json::Value::Array(messages);

    // Build params
    let mut provider_params: HashMap<String, serde_json::Value> = HashMap::new();
    provider_params.insert("model".to_string(), serde_json::json!(model_name));
    if let Some(temp) = options.temperature {
        provider_params.insert("temperature".to_string(), serde_json::json!(temp));
    }
    if let Some(max_tok) = options.max_tokens {
        provider_params.insert("max_tokens".to_string(), serde_json::json!(max_tok));
    }

    // Call streaming endpoint
    let response_opt = provider
        .chat_completion_stream(messages_value, provider_params)
        .await?;

    if let Some(response) = response_opt {
        let mut stream = response.bytes_stream();
        let mut buffer = String::new();
        let mut chunk_index: u32 = 0;

        while let Some(chunk_result) = stream.next().await {
            match chunk_result {
                Ok(bytes) => {
                    // Append bytes to buffer
                    if let Ok(text) = std::str::from_utf8(&bytes) {
                        buffer.push_str(text);
                    }

                    // Process complete lines
                    while let Some(newline_pos) = buffer.find('\n') {
                        let line = buffer[..newline_pos].to_string();
                        buffer = buffer[newline_pos + 1..].to_string();

                        let line = line.trim();
                        if line.is_empty() {
                            continue;
                        }

                        // Parse SSE data
                        if let Some(json_data) = parse_sse_data(line) {
                            let content = extract_content_from_chunk(&json_data);
                            let finish_reason = extract_finish_reason(&json_data);

                            // Only send if we have content or finish reason
                            if content.is_some() || finish_reason.is_some() {
                                let stream_chunk = StreamChunk {
                                    content,
                                    finish_reason,
                                    index: chunk_index,
                                };
                                chunk_index += 1;

                                let event = StreamEvent {
                                    event_type: StreamEventType::Chunk,
                                    chunk: Some(stream_chunk),
                                    error: None,
                                };

                                callback.call(Ok(event), ThreadsafeFunctionCallMode::Blocking);
                            }
                        }
                    }
                }
                Err(e) => {
                    return Err(anyhow::anyhow!("Stream read error: {}", e));
                }
            }
        }
    }

    Ok(())
}

/// Create an async iterable stream for completions
///
/// Returns a StreamController that can be used to consume the stream
/// as an async iterator in JavaScript.
///
/// # Example
/// ```javascript
/// const stream = createCompletionStream(options);
/// for await (const chunk of stream) {
///   if (chunk.content) {
///     process.stdout.write(chunk.content);
///   }
/// }
/// ```
#[napi]
pub struct StreamController {
    options: CompletionOptions,
    started: std::sync::atomic::AtomicBool,
}

#[napi]
impl StreamController {
    /// Create a new stream controller
    #[napi(constructor)]
    pub fn new(options: CompletionOptions) -> Self {
        Self {
            options,
            started: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// Get the model being used
    #[napi(getter)]
    pub fn model(&self) -> String {
        self.options.model.clone()
    }

    /// Check if the stream has started
    #[napi(getter)]
    pub fn is_started(&self) -> bool {
        self.started.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Start the stream with a callback
    /// The callback will be called for each chunk/event
    #[napi]
    pub async fn start(
        &self,
        #[napi(ts_arg_type = "(event: StreamEvent) => void")] callback: ThreadsafeFunction<
            StreamEvent,
            (),
        >,
    ) -> Result<()> {
        // Use compare_exchange to atomically check and set started flag
        let was_started = self.started.compare_exchange(
            false,
            true,
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
        );

        if was_started.is_err() {
            return Err(napi::Error::new(
                Status::GenericFailure,
                "Stream already started",
            ));
        }
        completion_stream(self.options.clone(), callback).await
    }
}

/// Helper to collect all chunks from a stream into a single response
#[napi]
pub struct StreamCollector {
    chunks: Vec<StreamChunk>,
    error: Option<String>,
    done: bool,
}

#[napi]
impl StreamCollector {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            chunks: Vec::new(),
            error: None,
            done: false,
        }
    }

    /// Add a stream event to the collector
    #[napi]
    pub fn add_event(&mut self, event: StreamEvent) {
        match event.event_type {
            StreamEventType::Chunk => {
                if let Some(chunk) = event.chunk {
                    self.chunks.push(chunk);
                }
            }
            StreamEventType::Error => {
                self.error = event.error;
                self.done = true;
            }
            StreamEventType::Done => {
                self.done = true;
            }
        }
    }

    /// Check if the stream is complete
    #[napi(getter)]
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// Get the error if any
    #[napi(getter)]
    pub fn get_error(&self) -> Option<String> {
        self.error.clone()
    }

    /// Get all collected chunks
    #[napi(getter)]
    pub fn get_chunks(&self) -> Vec<StreamChunk> {
        self.chunks.clone()
    }

    /// Get the combined content from all chunks
    #[napi]
    pub fn get_content(&self) -> String {
        self.chunks
            .iter()
            .filter_map(|c| c.content.clone())
            .collect::<Vec<_>>()
            .join("")
    }

    /// Get the finish reason from the last chunk
    #[napi]
    pub fn get_finish_reason(&self) -> Option<String> {
        self.chunks
            .iter()
            .rev()
            .find_map(|c| c.finish_reason.clone())
    }
}

impl Default for StreamCollector {
    fn default() -> Self {
        Self::new()
    }
}
