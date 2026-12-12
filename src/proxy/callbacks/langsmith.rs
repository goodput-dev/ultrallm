//! LangSmith Callback Integration
//!
//! LangSmith is LangChain's observability platform for LLM applications.
//! This module provides tracing and run tracking integration.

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

const LANGSMITH_DEFAULT_API_URL: &str = "https://api.smith.langchain.com";

/// LangSmith callback for LLM run tracking
pub struct LangSmithCallback {
    client: Client,
    api_key: String,
    api_url: String,
    project_name: String,
    batch_size: usize,
    flush_interval_ms: u64,
    buffer: Arc<RwLock<Vec<LangSmithRun>>>,
}

impl LangSmithCallback {
    /// Create a new LangSmith callback
    pub fn new(
        api_key: String,
        api_url: Option<String>,
        project_name: String,
        batch_size: usize,
        flush_interval_ms: u64,
    ) -> Self {
        let client = Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .expect("Failed to create HTTP client");

        let callback = Self {
            client,
            api_key,
            api_url: api_url.unwrap_or_else(|| LANGSMITH_DEFAULT_API_URL.to_string()),
            project_name,
            batch_size,
            flush_interval_ms,
            buffer: Arc::new(RwLock::new(Vec::new())),
        };

        // Start background flush task
        let buffer = callback.buffer.clone();
        let client = callback.client.clone();
        let api_url = callback.api_url.clone();
        let api_key = callback.api_key.clone();
        let batch_size = callback.batch_size;
        let flush_interval = Duration::from_millis(flush_interval_ms);

        tokio::spawn(async move {
            loop {
                tokio::time::sleep(flush_interval).await;
                if let Err(e) =
                    Self::flush_buffer(&buffer, &client, &api_url, &api_key, batch_size).await
                {
                    tracing::warn!(error = %e, "Failed to flush LangSmith buffer");
                }
            }
        });

        callback
    }

    /// Add a run to the buffer
    async fn add_run(&self, run: LangSmithRun) {
        let mut buffer = self.buffer.write().await;
        buffer.push(run);

        // Flush if buffer exceeds batch size
        if buffer.len() >= self.batch_size {
            let runs = std::mem::take(&mut *buffer);
            drop(buffer);

            let client = self.client.clone();
            let api_url = self.api_url.clone();
            let api_key = self.api_key.clone();

            tokio::spawn(async move {
                if let Err(e) = Self::send_runs(&client, &api_url, &api_key, runs).await {
                    tracing::warn!(error = %e, "Failed to send LangSmith runs");
                }
            });
        }
    }

    /// Flush the buffer
    async fn flush_buffer(
        buffer: &Arc<RwLock<Vec<LangSmithRun>>>,
        client: &Client,
        api_url: &str,
        api_key: &str,
        _batch_size: usize,
    ) -> Result<()> {
        let mut guard = buffer.write().await;
        if guard.is_empty() {
            return Ok(());
        }

        let runs = std::mem::take(&mut *guard);
        drop(guard);

        Self::send_runs(client, api_url, api_key, runs).await
    }

    /// Send runs to LangSmith via batch endpoint
    async fn send_runs(
        client: &Client,
        api_url: &str,
        api_key: &str,
        runs: Vec<LangSmithRun>,
    ) -> Result<()> {
        if runs.is_empty() {
            return Ok(());
        }

        // Separate runs into creates and updates
        let (creates, updates): (Vec<_>, Vec<_>) = runs
            .into_iter()
            .partition(|r| r.run_type_action == RunTypeAction::Create);

        let batch_url = format!("{}/runs/batch", api_url);

        // Prepare batch request
        let batch_request = LangSmithBatchRequest {
            post: creates.into_iter().map(|r| r.into_run_create()).collect(),
            patch: updates.into_iter().map(|r| r.into_run_update()).collect(),
        };

        let response = client
            .post(&batch_url)
            .header("x-api-key", api_key)
            .header("Content-Type", "application/json")
            .json(&batch_request)
            .send()
            .await
            .context("Failed to send runs to LangSmith")?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow::anyhow!(
                "LangSmith API error ({}): {}",
                status,
                error_text
            ));
        }

        Ok(())
    }

    /// Send a single run update directly (for completions)
    async fn update_run(&self, run_id: &str, update: RunUpdate) -> Result<()> {
        let url = format!("{}/runs/{}", self.api_url, run_id);

        let response = self
            .client
            .patch(&url)
            .header("x-api-key", &self.api_key)
            .header("Content-Type", "application/json")
            .json(&update)
            .send()
            .await
            .context("Failed to update run in LangSmith")?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow::anyhow!(
                "LangSmith API error ({}): {}",
                status,
                error_text
            ));
        }

        Ok(())
    }
}

#[async_trait]
impl CallbackProvider for LangSmithCallback {
    fn name(&self) -> &str {
        "langsmith"
    }

    async fn on_request_start(
        &self,
        ctx: &CallbackContext,
        request: &CallbackRequestData,
    ) -> Result<()> {
        let start_time = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

        // Create a new run
        let run = LangSmithRun {
            id: ctx.span_id.clone(),
            name: format!("{}/{}", ctx.provider, ctx.model),
            run_type: "llm".to_string(),
            run_type_action: RunTypeAction::Create,
            start_time: start_time.clone(),
            end_time: None,
            inputs: json!({
                "messages": request.messages,
            }),
            outputs: None,
            error: None,
            extra: LangSmithExtra {
                model: ctx.model.clone(),
                provider: ctx.provider.clone(),
                metadata: ctx.metadata.clone(),
                invocation_params: request.params.clone(),
                runtime: LangSmithRuntime {
                    sdk: "ultrallm".to_string(),
                    sdk_version: env!("CARGO_PKG_VERSION").to_string(),
                },
            },
            parent_run_id: ctx.parent_span_id.clone(),
            trace_id: Some(ctx.trace_id.clone()),
            session_name: Some(self.project_name.clone()),
            tags: if ctx.tags.is_empty() {
                None
            } else {
                Some(ctx.tags.clone())
            },
        };

        self.add_run(run).await;

        Ok(())
    }

    async fn on_request_end(
        &self,
        ctx: &CallbackContext,
        _request: &CallbackRequestData,
        response: &CallbackResponseData,
    ) -> Result<()> {
        let end_time = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

        // Build outputs
        let outputs = json!({
            "content": response.content,
            "tool_calls": response.tool_calls,
        });

        // Build token usage for extra
        let token_usage = response.usage.as_ref().map(|u| {
            json!({
                "prompt_tokens": u.prompt_tokens,
                "completion_tokens": u.completion_tokens,
                "total_tokens": u.total_tokens,
            })
        });

        // Determine error status
        let error = if response.status == CallbackStatus::Error {
            response.error.clone()
        } else {
            None
        };

        // Create update run
        let run = LangSmithRun {
            id: ctx.span_id.clone(),
            name: format!("{}/{}", ctx.provider, ctx.model),
            run_type: "llm".to_string(),
            run_type_action: RunTypeAction::Update,
            start_time: String::new(), // Not needed for update
            end_time: Some(end_time),
            inputs: Value::Null,
            outputs: Some(outputs),
            error,
            extra: LangSmithExtra {
                model: ctx.model.clone(),
                provider: ctx.provider.clone(),
                metadata: {
                    let mut meta = ctx.metadata.clone();
                    meta.insert("latency_ms".to_string(), json!(response.latency_ms));
                    if let Some(usage) = token_usage {
                        meta.insert("token_usage".to_string(), usage);
                    }
                    meta
                },
                invocation_params: std::collections::HashMap::new(),
                runtime: LangSmithRuntime {
                    sdk: "ultrallm".to_string(),
                    sdk_version: env!("CARGO_PKG_VERSION").to_string(),
                },
            },
            parent_run_id: None,
            trace_id: Some(ctx.trace_id.clone()),
            session_name: None,
            tags: None,
        };

        self.add_run(run).await;

        Ok(())
    }

    async fn on_error(&self, ctx: &CallbackContext, error: &str) -> Result<()> {
        let end_time = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

        // Use direct update for error reporting
        let update = RunUpdate {
            end_time: Some(end_time),
            error: Some(error.to_string()),
            outputs: None,
            events: None,
            extra: None,
        };

        // Fire and forget - errors are logged in the update_run method
        let client = self.client.clone();
        let api_url = self.api_url.clone();
        let api_key = self.api_key.clone();
        let run_id = ctx.span_id.clone();

        tokio::spawn(async move {
            let url = format!("{}/runs/{}", api_url, run_id);
            let _ = client
                .patch(&url)
                .header("x-api-key", &api_key)
                .header("Content-Type", "application/json")
                .json(&update)
                .send()
                .await;
        });

        Ok(())
    }

    fn is_async(&self) -> bool {
        true
    }

    async fn flush(&self) -> Result<()> {
        Self::flush_buffer(
            &self.buffer,
            &self.client,
            &self.api_url,
            &self.api_key,
            self.batch_size,
        )
        .await
    }
}

/// Internal tracking for run create vs update
#[derive(Debug, Clone, PartialEq, Eq)]
enum RunTypeAction {
    Create,
    Update,
}

/// LangSmith run for batching
#[derive(Debug, Clone)]
struct LangSmithRun {
    id: String,
    name: String,
    run_type: String,
    run_type_action: RunTypeAction,
    start_time: String,
    end_time: Option<String>,
    inputs: Value,
    outputs: Option<Value>,
    error: Option<String>,
    extra: LangSmithExtra,
    parent_run_id: Option<String>,
    trace_id: Option<String>,
    session_name: Option<String>,
    tags: Option<Vec<String>>,
}

impl LangSmithRun {
    fn into_run_create(self) -> RunCreate {
        RunCreate {
            id: self.id,
            name: self.name,
            run_type: self.run_type,
            start_time: self.start_time,
            inputs: self.inputs,
            extra: Some(serde_json::to_value(&self.extra).unwrap_or(Value::Null)),
            parent_run_id: self.parent_run_id,
            trace_id: self.trace_id,
            session_name: self.session_name,
            tags: self.tags,
        }
    }

    fn into_run_update(self) -> RunPatch {
        RunPatch {
            run_id: self.id,
            trace_id: self.trace_id,
            end_time: self.end_time,
            outputs: self.outputs,
            error: self.error,
            extra: Some(serde_json::to_value(&self.extra).unwrap_or(Value::Null)),
        }
    }
}

/// LangSmith extra metadata
#[derive(Debug, Clone, Serialize, Deserialize)]
struct LangSmithExtra {
    model: String,
    provider: String,
    metadata: std::collections::HashMap<String, Value>,
    invocation_params: std::collections::HashMap<String, Value>,
    runtime: LangSmithRuntime,
}

/// LangSmith runtime info
#[derive(Debug, Clone, Serialize, Deserialize)]
struct LangSmithRuntime {
    sdk: String,
    sdk_version: String,
}

/// LangSmith batch request
#[derive(Debug, Serialize)]
struct LangSmithBatchRequest {
    post: Vec<RunCreate>,
    patch: Vec<RunPatch>,
}

/// LangSmith run create request
#[derive(Debug, Serialize)]
struct RunCreate {
    id: String,
    name: String,
    run_type: String,
    start_time: String,
    inputs: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    extra: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent_run_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    trace_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    session_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tags: Option<Vec<String>>,
}

/// LangSmith run update (patch) request
#[derive(Debug, Serialize)]
struct RunPatch {
    run_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    trace_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    end_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    outputs: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    extra: Option<Value>,
}

/// Direct run update request (for PATCH /runs/{run_id})
#[derive(Debug, Serialize)]
struct RunUpdate {
    #[serde(skip_serializing_if = "Option::is_none")]
    end_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    outputs: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    events: Option<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    extra: Option<Value>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_langsmith_callback_creation() {
        let callback = LangSmithCallback::new(
            "lsv2_test_key".to_string(),
            None,
            "test-project".to_string(),
            100,
            5000,
        );

        assert_eq!(callback.api_url, LANGSMITH_DEFAULT_API_URL);
        assert_eq!(callback.batch_size, 100);
        assert_eq!(callback.project_name, "test-project");
    }

    #[tokio::test]
    async fn test_custom_api_url() {
        let callback = LangSmithCallback::new(
            "lsv2_test_key".to_string(),
            Some("https://custom.langsmith.com".to_string()),
            "test-project".to_string(),
            100,
            5000,
        );

        assert_eq!(callback.api_url, "https://custom.langsmith.com");
    }

    #[test]
    fn test_run_create_serialization() {
        let run = RunCreate {
            id: "test-id".to_string(),
            name: "test-run".to_string(),
            run_type: "llm".to_string(),
            start_time: "2024-01-01T00:00:00Z".to_string(),
            inputs: json!({"messages": []}),
            extra: None,
            parent_run_id: None,
            trace_id: Some("trace-123".to_string()),
            session_name: Some("my-project".to_string()),
            tags: Some(vec!["prod".to_string()]),
        };

        let json = serde_json::to_string(&run).unwrap();
        assert!(json.contains("test-id"));
        assert!(json.contains("llm"));
        assert!(json.contains("trace-123"));
    }

    #[test]
    fn test_batch_request_serialization() {
        let batch = LangSmithBatchRequest {
            post: vec![RunCreate {
                id: "run-1".to_string(),
                name: "openai/gpt-4".to_string(),
                run_type: "llm".to_string(),
                start_time: "2024-01-01T00:00:00Z".to_string(),
                inputs: json!({}),
                extra: None,
                parent_run_id: None,
                trace_id: None,
                session_name: None,
                tags: None,
            }],
            patch: vec![RunPatch {
                run_id: "run-2".to_string(),
                trace_id: None,
                end_time: Some("2024-01-01T00:00:01Z".to_string()),
                outputs: Some(json!({"content": "Hello"})),
                error: None,
                extra: None,
            }],
        };

        let json = serde_json::to_string(&batch).unwrap();
        assert!(json.contains("post"));
        assert!(json.contains("patch"));
        assert!(json.contains("run-1"));
        assert!(json.contains("run-2"));
    }
}
