//! Langfuse Callback Integration
//!
//! Langfuse is an observability platform for LLM applications.
//! This module provides tracing and observability integration.

use anyhow::{Context, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::RwLock;

use super::{
    CallbackContext, CallbackProvider, CallbackRequestData, CallbackResponseData, CallbackStatus,
};

const LANGFUSE_DEFAULT_HOST: &str = "https://cloud.langfuse.com";

/// Langfuse callback for LLM tracing
pub struct LangfuseCallback {
    client: Client,
    public_key: String,
    secret_key: String,
    host: String,
    batch_size: usize,
    flush_interval_ms: u64,
    buffer: Arc<RwLock<Vec<LangfuseEvent>>>,
}

impl LangfuseCallback {
    /// Create a new Langfuse callback
    pub fn new(
        public_key: String,
        secret_key: String,
        host: Option<String>,
        batch_size: usize,
        flush_interval_ms: u64,
    ) -> Self {
        let client = Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .expect("Failed to create HTTP client");

        let callback = Self {
            client,
            public_key,
            secret_key,
            host: host.unwrap_or_else(|| LANGFUSE_DEFAULT_HOST.to_string()),
            batch_size,
            flush_interval_ms,
            buffer: Arc::new(RwLock::new(Vec::new())),
        };

        // Start background flush task
        let buffer = callback.buffer.clone();
        let client = callback.client.clone();
        let host = callback.host.clone();
        let public_key = callback.public_key.clone();
        let secret_key = callback.secret_key.clone();
        let batch_size = callback.batch_size;
        let flush_interval = Duration::from_millis(flush_interval_ms);

        tokio::spawn(async move {
            loop {
                tokio::time::sleep(flush_interval).await;
                if let Err(e) = Self::flush_buffer(
                    &buffer,
                    &client,
                    &host,
                    &public_key,
                    &secret_key,
                    batch_size,
                )
                .await
                {
                    tracing::warn!(error = %e, "Failed to flush Langfuse buffer");
                }
            }
        });

        callback
    }

    /// Get the ingestion URL
    fn get_ingestion_url(&self) -> String {
        format!("{}/api/public/ingestion", self.host)
    }

    /// Add an event to the buffer
    async fn add_event(&self, event: LangfuseEvent) {
        let mut buffer = self.buffer.write().await;
        buffer.push(event);

        // Flush if buffer exceeds batch size
        if buffer.len() >= self.batch_size {
            let events = std::mem::take(&mut *buffer);
            drop(buffer);

            let client = self.client.clone();
            let url = self.get_ingestion_url();
            let public_key = self.public_key.clone();
            let secret_key = self.secret_key.clone();

            tokio::spawn(async move {
                if let Err(e) =
                    Self::send_events(&client, &url, &public_key, &secret_key, events).await
                {
                    tracing::warn!(error = %e, "Failed to send Langfuse events");
                }
            });
        }
    }

    /// Flush the buffer
    async fn flush_buffer(
        buffer: &Arc<RwLock<Vec<LangfuseEvent>>>,
        client: &Client,
        host: &str,
        public_key: &str,
        secret_key: &str,
        _batch_size: usize,
    ) -> Result<()> {
        let mut guard = buffer.write().await;
        if guard.is_empty() {
            return Ok(());
        }

        let events = std::mem::take(&mut *guard);
        drop(guard);

        let url = format!("{}/api/public/ingestion", host);
        Self::send_events(client, &url, public_key, secret_key, events).await
    }

    /// Send events to Langfuse
    async fn send_events(
        client: &Client,
        url: &str,
        public_key: &str,
        secret_key: &str,
        events: Vec<LangfuseEvent>,
    ) -> Result<()> {
        if events.is_empty() {
            return Ok(());
        }

        let batch_size = events.len();
        let batch = LangfuseBatch {
            batch: events,
            metadata: LangfuseMetadata {
                batch_size,
                sdk_integration: "ultrallm".to_string(),
                sdk_name: "ultrallm".to_string(),
                sdk_version: env!("CARGO_PKG_VERSION").to_string(),
                public_key: public_key.to_string(),
            },
        };

        let response = client
            .post(url)
            .basic_auth(public_key, Some(secret_key))
            .header("Content-Type", "application/json")
            .json(&batch)
            .send()
            .await
            .context("Failed to send events to Langfuse")?;

        if !response.status().is_success() {
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow::anyhow!("Langfuse API error: {}", error_text));
        }

        Ok(())
    }
}

#[async_trait]
impl CallbackProvider for LangfuseCallback {
    fn name(&self) -> &str {
        "langfuse"
    }

    async fn on_request_start(
        &self,
        ctx: &CallbackContext,
        request: &CallbackRequestData,
    ) -> Result<()> {
        // Create trace event
        let trace_event = LangfuseEvent {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp: chrono::Utc::now().to_rfc3339(),
            event_type: "trace-create".to_string(),
            body: TraceBody {
                id: ctx.trace_id.clone(),
                name: Some(format!("{}/{}", ctx.provider, ctx.model)),
                user_id: ctx.user_id.clone(),
                metadata: Some(ctx.metadata.clone()),
                tags: Some(ctx.tags.clone()),
                session_id: ctx.api_key_id.clone(),
                release: None,
                version: None,
                public: Some(false),
                input: Some(request.messages.clone()),
                output: None,
            }
            .into_value(),
        };

        self.add_event(trace_event).await;

        // Create generation span
        let generation_event = LangfuseEvent {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp: chrono::Utc::now().to_rfc3339(),
            event_type: "generation-create".to_string(),
            body: GenerationBody {
                id: ctx.span_id.clone(),
                trace_id: ctx.trace_id.clone(),
                parent_observation_id: ctx.parent_span_id.clone(),
                name: Some(format!("llm-{}", ctx.model)),
                start_time: chrono::Utc::now().to_rfc3339(),
                end_time: None,
                model: Some(ctx.model.clone()),
                model_parameters: Some(request.params.clone()),
                input: Some(request.messages.clone()),
                output: None,
                usage: None,
                level: Some("DEFAULT".to_string()),
                status_message: None,
                completion_start_time: None,
            }
            .into_value(),
        };

        self.add_event(generation_event).await;

        Ok(())
    }

    async fn on_request_end(
        &self,
        ctx: &CallbackContext,
        _request: &CallbackRequestData,
        response: &CallbackResponseData,
    ) -> Result<()> {
        // Update generation with results
        let usage = response.usage.as_ref().map(|u| LangfuseUsage {
            prompt_tokens: Some(u.prompt_tokens as i64),
            completion_tokens: Some(u.completion_tokens as i64),
            total_tokens: Some(u.total_tokens as i64),
            input: None,
            output: None,
            total: None,
            unit: Some("TOKENS".to_string()),
        });

        let level = match response.status {
            CallbackStatus::Success => "DEFAULT",
            CallbackStatus::Error => "ERROR",
            CallbackStatus::Timeout => "WARNING",
            CallbackStatus::RateLimited => "WARNING",
            CallbackStatus::ContentFiltered => "WARNING",
        };

        let update_event = LangfuseEvent {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp: chrono::Utc::now().to_rfc3339(),
            event_type: "generation-update".to_string(),
            body: json!({
                "id": ctx.span_id,
                "traceId": ctx.trace_id,
                "endTime": chrono::Utc::now().to_rfc3339(),
                "output": response.content,
                "usage": usage,
                "level": level,
                "statusMessage": response.error,
            }),
        };

        self.add_event(update_event).await;

        Ok(())
    }

    async fn on_error(&self, ctx: &CallbackContext, error: &str) -> Result<()> {
        let error_event = LangfuseEvent {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp: chrono::Utc::now().to_rfc3339(),
            event_type: "generation-update".to_string(),
            body: json!({
                "id": ctx.span_id,
                "traceId": ctx.trace_id,
                "endTime": chrono::Utc::now().to_rfc3339(),
                "level": "ERROR",
                "statusMessage": error,
            }),
        };

        self.add_event(error_event).await;

        Ok(())
    }

    fn is_async(&self) -> bool {
        true
    }

    async fn flush(&self) -> Result<()> {
        Self::flush_buffer(
            &self.buffer,
            &self.client,
            &self.host,
            &self.public_key,
            &self.secret_key,
            self.batch_size,
        )
        .await
    }
}

/// Request-completed events from `litellm_settings` callbacks: one `trace-create` and one
/// finished `generation-create` per request, as LiteLLM's Langfuse logger sends.
#[async_trait]
impl crate::proxy::observability::EventSink for LangfuseCallback {
    fn name(&self) -> &str {
        "langfuse"
    }

    async fn export(&self, ev: &crate::proxy::observability::RequestEvent) {
        let ts = |t: std::time::SystemTime| chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339();
        let trace_id = ev.request_id.clone();
        let name = format!("{} {}", ev.operation.semconv_name(), ev.requested_model);
        let failed = ev.is_failure();
        let mut metadata = serde_json::Map::new();
        metadata.insert("requested_model".into(), json!(ev.requested_model));
        metadata.insert("endpoint".into(), json!(ev.endpoint));
        metadata.insert("status_code".into(), json!(ev.status_code));
        if let Some(p) = &ev.provider {
            metadata.insert("provider".into(), json!(p));
        }
        if let Some(d) = &ev.deployment_id {
            metadata.insert("deployment_id".into(), json!(d));
        }
        if let Some(t) = &ev.team_id {
            metadata.insert("team_id".into(), json!(t));
        }
        if let Some(a) = &ev.api_key_alias {
            metadata.insert("api_key_alias".into(), json!(a));
        }
        if ev.cache_hit {
            metadata.insert("cache_hit".into(), json!(true));
        }

        self.add_event(LangfuseEvent {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp: ts(ev.start_time),
            event_type: "trace-create".to_string(),
            body: json!({
                "id": trace_id,
                "timestamp": ts(ev.start_time),
                "name": name,
                "userId": ev.user_id,
                "input": ev.input,
                "output": ev.output,
                "metadata": metadata,
            }),
        })
        .await;

        let usage = match (ev.input_tokens, ev.output_tokens) {
            (None, None) => Value::Null,
            (i, o) => json!({
                "input": i.unwrap_or(0),
                "output": o.unwrap_or(0),
                "total": i.unwrap_or(0) + o.unwrap_or(0),
                "unit": "TOKENS",
            }),
        };
        let mut body = json!({
            "id": uuid::Uuid::new_v4().to_string(),
            "traceId": trace_id,
            "name": name,
            "startTime": ts(ev.start_time),
            "endTime": ts(ev.end_time),
            "model": ev.response_model.clone().unwrap_or_else(|| ev.requested_model.clone()),
            "modelParameters": ev.request_params,
            "input": ev.input,
            "output": ev.output,
            "usage": usage,
            "level": if failed { "ERROR" } else { "DEFAULT" },
            "statusMessage": ev.error,
            "metadata": metadata,
        });
        if let Some(ttft) = ev.ttft {
            body["completionStartTime"] = json!(ts(ev.start_time + ttft));
        }
        if let Some(cost) = ev.cost_usd {
            body["costDetails"] = json!({ "total": cost });
        }
        self.add_event(LangfuseEvent {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp: ts(ev.end_time),
            event_type: "generation-create".to_string(),
            body,
        })
        .await;
    }
}

/// Langfuse event for batching
#[derive(Debug, Clone, Serialize, Deserialize)]
struct LangfuseEvent {
    id: String,
    timestamp: String,
    #[serde(rename = "type")]
    event_type: String,
    body: Value,
}

/// Langfuse batch request
#[derive(Debug, Serialize)]
struct LangfuseBatch {
    batch: Vec<LangfuseEvent>,
    metadata: LangfuseMetadata,
}

/// Langfuse metadata
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LangfuseMetadata {
    batch_size: usize,
    sdk_integration: String,
    sdk_name: String,
    sdk_version: String,
    public_key: String,
}

/// Trace body for Langfuse
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TraceBody {
    id: String,
    name: Option<String>,
    user_id: Option<String>,
    metadata: Option<std::collections::HashMap<String, Value>>,
    tags: Option<Vec<String>>,
    session_id: Option<String>,
    release: Option<String>,
    version: Option<String>,
    public: Option<bool>,
    input: Option<Value>,
    output: Option<Value>,
}

impl TraceBody {
    fn into_value(self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// Generation body for Langfuse
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GenerationBody {
    id: String,
    trace_id: String,
    parent_observation_id: Option<String>,
    name: Option<String>,
    start_time: String,
    end_time: Option<String>,
    model: Option<String>,
    model_parameters: Option<std::collections::HashMap<String, Value>>,
    input: Option<Value>,
    output: Option<Value>,
    usage: Option<LangfuseUsage>,
    level: Option<String>,
    status_message: Option<String>,
    completion_start_time: Option<String>,
}

impl GenerationBody {
    fn into_value(self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// Langfuse usage information
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LangfuseUsage {
    prompt_tokens: Option<i64>,
    completion_tokens: Option<i64>,
    total_tokens: Option<i64>,
    input: Option<i64>,
    output: Option<i64>,
    total: Option<i64>,
    unit: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_langfuse_callback_creation() {
        let callback = LangfuseCallback::new(
            "pk-test".to_string(),
            "sk-test".to_string(),
            None,
            100,
            5000,
        );

        assert_eq!(callback.host, LANGFUSE_DEFAULT_HOST);
        assert_eq!(callback.batch_size, 100);
    }

    #[tokio::test]
    async fn test_custom_host() {
        let callback = LangfuseCallback::new(
            "pk-test".to_string(),
            "sk-test".to_string(),
            Some("https://custom.langfuse.com".to_string()),
            100,
            5000,
        );

        assert_eq!(callback.host, "https://custom.langfuse.com");
    }
}
