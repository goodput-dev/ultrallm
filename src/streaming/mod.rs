//! Streaming support for UltraLLM
//!
//! This module provides Server-Sent Events (SSE) streaming functionality
//! for chat completions, compatible with OpenAI's streaming API.
#![allow(dead_code)]

use anyhow::{Context, Result};
use axum::response::{IntoResponse, Response, Sse};
use futures_util::{Stream, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::pin::Pin;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

/// Default streaming buffer size
/// Balances memory usage with throughput for typical LLM responses
const DEFAULT_STREAM_BUFFER_SIZE: usize = 100;

/// Maximum allowed buffer size to prevent memory issues
const MAX_STREAM_BUFFER_SIZE: usize = 1000;

pub mod chunks;

/// Streaming response chunk for chat completions
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatCompletionChunk {
    pub id: String,
    pub object: String,
    pub created: u64,
    pub model: String,
    pub choices: Vec<ChoiceChunk>,
    pub usage: Option<Usage>,
}

/// Choice chunk for streaming
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChoiceChunk {
    pub index: u32,
    pub delta: Delta,
    pub finish_reason: Option<String>,
}

/// Delta content for streaming
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Delta {
    pub role: Option<String>,
    pub content: Option<String>,
    pub tool_calls: Option<Vec<ToolCall>>,
}

/// Tool call structure
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub r#type: String,
    pub function: Option<Function>,
}

/// Function call structure
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Function {
    pub name: String,
    pub arguments: String,
}

/// Usage statistics
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Usage {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub total_tokens: u32,
}

/// Streaming event types
#[derive(Debug, Clone)]
pub enum StreamingEvent {
    Data(ChatCompletionChunk),
    /// A complete OpenAI `chat.completion.chunk` as JSON (may carry fields the
    /// typed [`ChatCompletionChunk`] cannot: partial tool calls,
    /// `reasoning_content`, usage details).
    Chunk(Value),
    Done,
    Error(String),
}

/// Convert streaming event to SSE format
impl StreamingEvent {
    pub fn to_sse_event(&self) -> Result<axum::response::sse::Event> {
        match self {
            // axum writes the `data: ` prefix itself; OpenAI streams carry no
            // `event:` name.
            StreamingEvent::Data(chunk) => {
                let json = serde_json::to_string(chunk).context("Failed to serialize chunk")?;
                Ok(axum::response::sse::Event::default().data(json))
            }
            StreamingEvent::Chunk(value) => {
                Ok(axum::response::sse::Event::default().data(value.to_string()))
            }
            StreamingEvent::Done => Ok(axum::response::sse::Event::default().data("[DONE]")),
            StreamingEvent::Error(error) => {
                let error_chunk = serde_json::json!({
                    "error": {
                        "message": error,
                        "type": "server_error"
                    }
                });
                Ok(axum::response::sse::Event::default().data(error_chunk.to_string()))
            }
        }
    }
}

/// Registry for stream chunk parsers, allowing custom providers to register
/// their own streaming format parsers.
/// A custom stream chunk parser: `(line, model, provider) -> chunk`.
type StreamChunkParser =
    Box<dyn Fn(&str, &str, &str) -> Result<Option<ChatCompletionChunk>> + Send + Sync>;

pub struct StreamParserRegistry {
    parsers: HashMap<String, StreamChunkParser>,
}

impl StreamParserRegistry {
    /// Create a new empty parser registry
    pub fn new() -> Self {
        Self {
            parsers: HashMap::new(),
        }
    }

    /// Register a custom parser for a provider type
    pub fn register<F>(&mut self, provider_type: &str, parser: F)
    where
        F: Fn(&str, &str, &str) -> Result<Option<ChatCompletionChunk>> + Send + Sync + 'static,
    {
        self.parsers
            .insert(provider_type.to_string(), Box::new(parser));
    }

    /// Parse a chunk using a registered parser, falling back to generic parser
    pub fn parse(
        &self,
        data: &str,
        provider_type: &str,
        model: &str,
        request_id: &str,
    ) -> Result<Option<ChatCompletionChunk>> {
        if let Some(parser) = self.parsers.get(provider_type) {
            return parser(data, model, request_id);
        }
        // Fall back to generic OpenAI-compatible parsing
        let value: serde_json::Value =
            serde_json::from_str(data).context("Failed to parse streaming data as JSON")?;
        if let Ok(chunk) = serde_json::from_value::<ChatCompletionChunk>(value) {
            Ok(Some(chunk))
        } else {
            Ok(None)
        }
    }

    /// List registered provider types
    pub fn providers(&self) -> Vec<&str> {
        self.parsers.keys().map(|s| s.as_str()).collect()
    }
}

impl Default for StreamParserRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// Stream adapter for different providers
pub trait StreamAdapter: Send + Sync {
    /// Convert provider-specific streaming response to our standard format
    fn adapt_stream(
        &self,
        provider_stream: Pin<Box<dyn Stream<Item = Result<Value>> + Send>>,
        model: String,
        request_id: String,
    ) -> Pin<Box<dyn Stream<Item = Result<StreamingEvent>> + Send>>;
}

/// Map translated chunk values onto streaming events: each chunk becomes
/// [`StreamingEvent::Chunk`], an error becomes [`StreamingEvent::Error`] (and
/// ends the stream), and a clean end yields [`StreamingEvent::Done`].
fn chunks_to_events(
    chunks: Pin<Box<dyn Stream<Item = Result<Value>> + Send>>,
) -> Pin<Box<dyn Stream<Item = Result<StreamingEvent>> + Send>> {
    let events = futures_util::stream::unfold(Some(chunks), |state| async move {
        let mut chunks = state?;
        match chunks.next().await {
            Some(Ok(v)) => Some((Ok(StreamingEvent::Chunk(v)), Some(chunks))),
            Some(Err(e)) => Some((Ok(StreamingEvent::Error(e.to_string())), None)),
            None => Some((Ok(StreamingEvent::Done), None)),
        }
    });
    Box::pin(events)
}

/// OpenAI streaming adapter: input items are parsed OpenAI chunk JSON (or raw
/// `data` strings such as `"[DONE]"`); output chunks are normalised.
pub struct OpenAIStreamAdapter;

impl StreamAdapter for OpenAIStreamAdapter {
    fn adapt_stream(
        &self,
        provider_stream: Pin<Box<dyn Stream<Item = Result<Value>> + Send>>,
        model: String,
        _request_id: String,
    ) -> Pin<Box<dyn Stream<Item = Result<StreamingEvent>> + Send>> {
        let translator = Box::new(chunks::OpenAiTranslator::new("openai", &model));
        chunks_to_events(chunks::translate_values(translator, provider_stream))
    }
}

/// Anthropic streaming adapter: input items are parsed Anthropic Messages API
/// stream events (`message_start`, `content_block_delta`, ...). Text, tool
/// calls, thinking, finish reason and usage are all translated; the stream
/// ends at `message_stop`.
pub struct AnthropicStreamAdapter;

impl StreamAdapter for AnthropicStreamAdapter {
    fn adapt_stream(
        &self,
        provider_stream: Pin<Box<dyn Stream<Item = Result<Value>> + Send>>,
        model: String,
        request_id: String,
    ) -> Pin<Box<dyn Stream<Item = Result<StreamingEvent>> + Send>> {
        let translator = Box::new(chunks::AnthropicTranslator::new(&model, Some(request_id)));
        chunks_to_events(chunks::translate_values(translator, provider_stream))
    }
}

/// Create an SSE response from a stream of events
pub fn create_sse_response(
    event_stream: Pin<Box<dyn Stream<Item = Result<StreamingEvent>> + Send>>,
) -> Response {
    let sse_stream = event_stream.map(|event_result| match event_result {
        Ok(event) => event.to_sse_event(),
        Err(e) => StreamingEvent::Error(e.to_string()).to_sse_event(),
    });

    Sse::new(sse_stream)
        .keep_alive(
            axum::response::sse::KeepAlive::new()
                .interval(std::time::Duration::from_secs(15))
                .text("keep-alive-text"),
        )
        .into_response()
}

/// Parse SSE data from raw text
pub fn parse_sse_data(line: &str) -> Option<Value> {
    if let Some(data) = line.strip_prefix("data: ") {
        // Remove "data: " prefix
        if data == "[DONE]" {
            None
        } else {
            serde_json::from_str(data).ok()
        }
    } else {
        None
    }
}

/// Enhanced streaming chat completions handler
pub struct StreamingChatHandler {
    provider_type: String,
    buffer_size: usize,
}

impl StreamingChatHandler {
    pub fn new(provider_type: String) -> Self {
        Self {
            provider_type,
            buffer_size: DEFAULT_STREAM_BUFFER_SIZE,
        }
    }

    /// Create handler with custom buffer size
    pub fn with_buffer_size(provider_type: String, buffer_size: usize) -> Self {
        Self {
            provider_type,
            buffer_size: buffer_size.min(MAX_STREAM_BUFFER_SIZE),
        }
    }

    /// Create a streaming response from an HTTP response
    pub async fn create_streaming_response(
        &self,
        response: reqwest::Response,
        model: String,
        request_id: String,
    ) -> Result<Response> {
        self.create_streaming_response_with_collector(response, model, request_id, None)
            .await
    }

    /// Like [`Self::create_streaming_response`]; when `collector` is given, every chunk
    /// of a stream that ends normally (upstream finished, client still connected) is sent
    /// to it once the stream is done, e.g. to store the completion in the cache.
    pub async fn create_streaming_response_with_collector(
        &self,
        response: reqwest::Response,
        model: String,
        request_id: String,
        collector: Option<tokio::sync::oneshot::Sender<Vec<Value>>>,
    ) -> Result<Response> {
        let (tx, rx) = mpsc::channel(self.buffer_size);
        let provider_type = self.provider_type.clone();

        tokio::spawn(async move {
            if let Err(e) = Self::process_streaming_response(
                response,
                tx.clone(),
                model,
                request_id,
                provider_type,
                collector,
            )
            .await
            {
                let _ = tx.send(StreamingEvent::Error(e.to_string())).await;
            }
        });

        let stream = ReceiverStream::new(rx);
        Ok(create_sse_response(Box::pin(stream.map(Ok))))
    }

    /// Process the streaming response from the provider: translate it with
    /// [`chunks::chunk_stream`] and forward every chunk as a
    /// [`StreamingEvent::Chunk`], ending with `Done` or an `Error`.
    async fn process_streaming_response(
        response: reqwest::Response,
        tx: mpsc::Sender<StreamingEvent>,
        model: String,
        _request_id: String,
        provider_type: String,
        collector: Option<tokio::sync::oneshot::Sender<Vec<Value>>>,
    ) -> Result<()> {
        let mut stream = chunks::chunk_stream(&provider_type, response, &model);
        let mut collected: Option<Vec<Value>> = collector.as_ref().map(|_| Vec::new());
        while let Some(item) = stream.next().await {
            match item {
                Ok(chunk) => {
                    if let Some(c) = collected.as_mut() {
                        c.push(chunk.clone());
                    }
                    if tx.send(StreamingEvent::Chunk(chunk)).await.is_err() {
                        return Ok(()); // client went away
                    }
                }
                Err(e) => {
                    tracing::warn!("Streaming error from {}: {}", provider_type, e);
                    let _ = tx.send(StreamingEvent::Error(e.to_string())).await;
                    return Ok(());
                }
            }
        }
        if tx.send(StreamingEvent::Done).await.is_ok() {
            if let (Some(sender), Some(chunks)) = (collector, collected) {
                let _ = sender.send(chunks);
            }
        }
        Ok(())
    }
}

/// An SSE response that replays ready-made `chat.completion.chunk` values and ends with
/// `[DONE]` (used to serve cache hits to streaming requests).
pub fn sse_from_chunks(chunks: Vec<Value>) -> Response {
    let events = chunks
        .into_iter()
        .map(|c| Ok::<_, anyhow::Error>(StreamingEvent::Chunk(c)))
        .chain(std::iter::once(Ok(StreamingEvent::Done)));
    create_sse_response(Box::pin(futures_util::stream::iter(events)))
}

/// Convert a regular response to streaming format (fallback for non-streaming providers)
pub fn convert_to_streaming_response(
    response: Value,
    model: String,
    request_id: String,
) -> Vec<ChatCompletionChunk> {
    let mut chunks = Vec::new();

    // Extract content from the response
    if let Some(choices) = response.get("choices").and_then(|c| c.as_array()) {
        for (index, choice) in choices.iter().enumerate() {
            if let Some(message) = choice.get("message") {
                if let Some(content) = message.get("content").and_then(|c| c.as_str()) {
                    // Split content into smaller chunks for streaming effect
                    let words: Vec<&str> = content.split_whitespace().collect();
                    let chunk_size = 3; // Smaller chunks for better streaming feel

                    for (chunk_index, word_chunk) in words.chunks(chunk_size).enumerate() {
                        let chunk_content = word_chunk.join(" ");
                        let is_last = chunk_index == words.len().div_ceil(chunk_size) - 1;

                        chunks.push(ChatCompletionChunk {
                            id: request_id.clone(),
                            object: "chat.completion.chunk".to_string(),
                            created: chrono::Utc::now().timestamp() as u64,
                            model: model.clone(),
                            choices: vec![ChoiceChunk {
                                index: index as u32,
                                delta: Delta {
                                    role: if chunk_index == 0 {
                                        message
                                            .get("role")
                                            .and_then(|r| r.as_str())
                                            .map(|s| s.to_string())
                                    } else {
                                        None
                                    },
                                    content: Some(if chunk_index == 0 && is_last {
                                        chunk_content
                                    } else if chunk_index == 0 {
                                        chunk_content + " "
                                    } else if is_last {
                                        chunk_content
                                    } else {
                                        chunk_content + " "
                                    }),
                                    tool_calls: None,
                                },
                                finish_reason: if is_last {
                                    choice
                                        .get("finish_reason")
                                        .and_then(|f| f.as_str())
                                        .map(|s| s.to_string())
                                } else {
                                    None
                                },
                            }],
                            usage: if is_last {
                                response
                                    .get("usage")
                                    .and_then(|u| serde_json::from_value(u.clone()).ok())
                            } else {
                                None
                            },
                        });
                    }
                }
            }
        }
    }

    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_sse_data() {
        let data_line = "data: {\"test\": \"value\"}";
        let parsed = parse_sse_data(data_line);
        assert!(parsed.is_some());

        let done_line = "data: [DONE]";
        let done_parsed = parse_sse_data(done_line);
        assert!(done_parsed.is_none());

        let invalid_line = "invalid line";
        let invalid_parsed = parse_sse_data(invalid_line);
        assert!(invalid_parsed.is_none());
    }

    #[tokio::test]
    async fn anthropic_adapter_translates_whole_stream() {
        use serde_json::json;
        let events: Vec<Result<Value>> = vec![
            Ok(
                json!({"type": "message_start", "message": {"id": "msg_1", "usage": {"input_tokens": 4, "output_tokens": 1}}}),
            ),
            Ok(
                json!({"type": "content_block_start", "index": 0, "content_block": {"type": "tool_use", "id": "toolu_1", "name": "f", "input": {}}}),
            ),
            Ok(
                json!({"type": "content_block_delta", "index": 0, "delta": {"type": "input_json_delta", "partial_json": "{\"a\":1}"}}),
            ),
            Ok(
                json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}, "usage": {"output_tokens": 7}}),
            ),
            Ok(json!({"type": "message_stop"})),
        ];
        let input: Pin<Box<dyn Stream<Item = Result<Value>> + Send>> =
            Box::pin(futures_util::stream::iter(events));
        let out: Vec<StreamingEvent> = AnthropicStreamAdapter
            .adapt_stream(input, "m".into(), "req-1".into())
            .map(|r| r.unwrap())
            .collect()
            .await;
        let chunks: Vec<&Value> = out
            .iter()
            .filter_map(|e| match e {
                StreamingEvent::Chunk(v) => Some(v),
                _ => None,
            })
            .collect();
        assert_eq!(chunks.len(), 5, "{out:?}");
        assert!(chunks.iter().all(|c| c["id"] == "req-1"));
        assert_eq!(
            chunks[1]["choices"][0]["delta"]["tool_calls"][0]["id"],
            "toolu_1"
        );
        assert_eq!(chunks[3]["choices"][0]["finish_reason"], "tool_calls");
        assert_eq!(chunks[4]["usage"]["total_tokens"], 11);
        assert!(matches!(out.last(), Some(StreamingEvent::Done)));
    }

    #[test]
    fn sse_event_has_single_data_prefix() {
        let event = StreamingEvent::Chunk(serde_json::json!({"a": 1}))
            .to_sse_event()
            .unwrap();
        let rendered = format!("{:?}", event);
        assert!(!rendered.contains("data: data:"), "{rendered}");
        assert!(!rendered.contains("event:"), "{rendered}");
    }

    #[test]
    fn test_streaming_event_to_sse() {
        let chunk = ChatCompletionChunk {
            id: "test-id".to_string(),
            object: "chat.completion.chunk".to_string(),
            created: 123456789,
            model: "test-model".to_string(),
            choices: vec![],
            usage: None,
        };

        let event = StreamingEvent::Data(chunk);
        // Basic test to ensure no panic during SSE event creation
        let sse_result = event.to_sse_event();
        assert!(sse_result.is_ok());
    }
}
