//! Observe a streamed (SSE) chat response without changing it.
//!
//! The tap reads the OpenAI-shaped `data:` chunks as they pass through to the client and
//! records time to first chunk, the response model and id, finish reasons, usage (when the
//! upstream sends it, e.g. with `stream_options.include_usage`), streamed text and any
//! error chunk. When the stream ends, or the client disconnects, one [`RequestEvent`] is
//! emitted.

use std::sync::Arc;
use std::time::{Instant, SystemTime};

use axum::body::Body;
use axum::response::Response;
use futures_util::StreamExt;
use serde_json::Value;

use super::{ObservabilityHub, RequestEvent};
use crate::proxy::config::ModelConfig;
use crate::proxy::cost::CostService;

/// Cap on streamed text kept for callbacks.
const MAX_CAPTURED_TEXT: usize = 64 * 1024;

struct Tap {
    hub: Arc<ObservabilityHub>,
    cost: Option<Arc<CostService>>,
    /// The deployment that served the stream: priced by its `litellm_params.model` and
    /// cost overrides, not by the user-facing model alias.
    deployment: Option<ModelConfig>,
    /// The last `usage` object seen in the stream.
    usage: Option<Value>,
    event: Option<RequestEvent>,
    started: Instant,
    line_buf: String,
    text: String,
}

impl Tap {
    fn on_bytes(&mut self, bytes: &[u8]) {
        let Some(ev) = self.event.as_mut() else {
            return;
        };
        if ev.ttft.is_none() && !bytes.is_empty() {
            ev.ttft = Some(self.started.elapsed());
        }
        self.line_buf.push_str(&String::from_utf8_lossy(bytes));
        while let Some(pos) = self.line_buf.find('\n') {
            let line: String = self.line_buf.drain(..=pos).collect();
            let line = line.trim();
            let Some(data) = line.strip_prefix("data:") else {
                continue;
            };
            let data = data.trim();
            if data.is_empty() || data == "[DONE]" {
                continue;
            }
            if let Ok(chunk) = serde_json::from_str::<Value>(data) {
                Self::apply_chunk(ev, &mut self.text, &chunk);
                if let Some(usage) = chunk.get("usage").filter(|u| u.is_object()) {
                    self.usage = Some(usage.clone());
                }
            }
        }
    }

    fn apply_chunk(ev: &mut RequestEvent, text: &mut String, chunk: &Value) {
        if let Some(err) = chunk.get("error") {
            let msg = err
                .get("message")
                .and_then(|m| m.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| err.to_string());
            ev.error = Some(msg);
            if ev.status_code < 400 {
                ev.status_code = 500;
            }
            return;
        }
        if let Some(m) = chunk.get("model").and_then(|m| m.as_str()) {
            ev.response_model = Some(m.to_string());
        }
        if ev.response_id.is_none() {
            if let Some(id) = chunk.get("id").and_then(|m| m.as_str()) {
                ev.response_id = Some(id.to_string());
            }
        }
        if let Some(usage) = chunk.get("usage").filter(|u| u.is_object()) {
            if let Some(p) = usage.get("prompt_tokens").and_then(|t| t.as_u64()) {
                ev.input_tokens = Some(p);
            }
            if let Some(c) = usage.get("completion_tokens").and_then(|t| t.as_u64()) {
                ev.output_tokens = Some(c);
            }
        }
        if let Some(choices) = chunk.get("choices").and_then(|c| c.as_array()) {
            for choice in choices {
                if let Some(f) = choice.get("finish_reason").and_then(|f| f.as_str()) {
                    ev.finish_reasons.push(f.to_string());
                }
                if let Some(t) = choice
                    .get("delta")
                    .and_then(|d| d.get("content"))
                    .and_then(|c| c.as_str())
                {
                    if text.len() + t.len() <= MAX_CAPTURED_TEXT {
                        text.push_str(t);
                    }
                }
            }
        }
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        let Some(mut ev) = self.event.take() else {
            return;
        };
        ev.end_time = SystemTime::now();
        if !self.text.is_empty() {
            ev.output = Some(serde_json::json!({
                "role": "assistant",
                "content": std::mem::take(&mut self.text),
            }));
        }
        let hub = self.hub.clone();
        let cost = self.cost.clone();
        if ev.cost_usd.is_none() {
            if let (Some(cost), Some(deployment), Some(usage)) =
                (cost.as_ref(), self.deployment.as_ref(), self.usage.as_ref())
            {
                ev.cost_usd = Some(cost.cost_for_deployment(deployment, usage));
            }
        }
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        handle.spawn(async move {
            if ev.cost_usd.is_none() {
                if let (Some(cost), Some(input), Some(output)) =
                    (cost, ev.input_tokens, ev.output_tokens)
                {
                    let provider = ev.provider.clone().unwrap_or_default();
                    ev.cost_usd = cost
                        .calculator
                        .calculate_cost(
                            &ev.requested_model,
                            &provider,
                            input as u32,
                            output as u32,
                            None,
                        )
                        .await
                        .ok()
                        .map(|r| r.total_cost);
                }
            }
            hub.emit(ev).await;
        });
    }
}

/// Wrap a streaming response so `event` is completed from the stream and emitted when it
/// ends. `started` is when the request arrived (for time to first token). With
/// `deployment`, cost is computed for that deployment's model and overrides.
pub fn tap_sse_response(
    response: Response,
    hub: Arc<ObservabilityHub>,
    cost: Option<Arc<CostService>>,
    deployment: Option<ModelConfig>,
    mut event: RequestEvent,
    started: Instant,
) -> Response {
    event.stream = true;
    let (parts, body) = response.into_parts();
    let mut tap = Tap {
        hub,
        cost,
        deployment,
        usage: None,
        event: Some(event),
        started,
        line_buf: String::new(),
        text: String::new(),
    };
    let stream = body.into_data_stream().map(move |item| {
        match &item {
            Ok(bytes) => tap.on_bytes(bytes),
            Err(e) => {
                if let Some(ev) = tap.event.as_mut() {
                    ev.error = Some(e.to_string());
                    ev.status_code = 500;
                }
            }
        }
        item
    });
    Response::from_parts(parts, Body::from_stream(stream))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxy::observability::Operation;

    #[test]
    fn chunks_fill_the_event() {
        let mut ev = RequestEvent::new(Operation::Chat, "/v1/chat/completions", "m");
        let mut text = String::new();
        Tap::apply_chunk(
            &mut ev,
            &mut text,
            &serde_json::json!({"id": "c1", "model": "m-1", "choices": [{"delta": {"content": "Hel"}}]}),
        );
        Tap::apply_chunk(
            &mut ev,
            &mut text,
            &serde_json::json!({"id": "c1", "model": "m-1", "choices": [{"delta": {"content": "lo"}, "finish_reason": "stop"}]}),
        );
        Tap::apply_chunk(
            &mut ev,
            &mut text,
            &serde_json::json!({"id": "c1", "choices": [], "usage": {"prompt_tokens": 4, "completion_tokens": 2}}),
        );
        assert_eq!(text, "Hello");
        assert_eq!(ev.response_model.as_deref(), Some("m-1"));
        assert_eq!(ev.finish_reasons, vec!["stop"]);
        assert_eq!((ev.input_tokens, ev.output_tokens), (Some(4), Some(2)));
        assert!(!ev.is_failure());
        Tap::apply_chunk(
            &mut ev,
            &mut text,
            &serde_json::json!({"error": {"message": "boom", "type": "server_error"}}),
        );
        assert!(ev.is_failure());
        assert_eq!(ev.error.as_deref(), Some("boom"));
    }
}
