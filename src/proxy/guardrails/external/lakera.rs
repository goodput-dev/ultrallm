//! `lakera_v2` (alias `lakera`): Lakera Guard v2.
//!
//! `POST {api_base}/v2/guard` (default `https://api.lakera.ai`) with
//! `Authorization: Bearer <api_key>` and
//! `{"messages": [{"role": "user", "content": <text>}], "breakdown": true,
//!   "project_id"?: ...}`. The response's `flagged` decides; `breakdown[]` entries with
//! `detected: true` become detections. The checked text is sent as a single user
//! message (system prompts included), not as the original message list.

use anyhow::Result;
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};
use std::time::Instant;

use super::{http_client, vendor_error};
use crate::proxy::guardrails::{
    Detection, Guardrail, GuardrailAction, GuardrailContext, GuardrailResult,
};

pub const LAKERA_DEFAULT_BASE: &str = "https://api.lakera.ai";

pub struct LakeraGuardrail {
    name: String,
    action: GuardrailAction,
    client: Client,
    api_key: String,
    api_base: String,
    project_id: Option<String>,
}

impl LakeraGuardrail {
    pub fn new(
        name: String,
        action: GuardrailAction,
        api_key: String,
        api_base: Option<String>,
        project_id: Option<String>,
        timeout_ms: Option<u64>,
    ) -> Self {
        Self {
            name,
            action,
            client: http_client(timeout_ms),
            api_key,
            api_base: api_base
                .unwrap_or_else(|| LAKERA_DEFAULT_BASE.into())
                .trim_end_matches('/')
                .to_string(),
            project_id,
        }
    }

    async fn guard(&self, role: &str, content: &str) -> Result<GuardrailResult> {
        let start = Instant::now();
        let mut body = json!({
            "messages": [{"role": role, "content": content}],
            "breakdown": true
        });
        if let Some(p) = &self.project_id {
            body["project_id"] = json!(p);
        }
        let resp = self
            .client
            .post(format!("{}/v2/guard", self.api_base))
            .bearer_auth(&self.api_key)
            .json(&body)
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(vendor_error("lakera", resp).await);
        }
        let v: Value = resp.json().await?;
        let ms = start.elapsed().as_millis() as u64;
        let flagged = v
            .get("flagged")
            .and_then(Value::as_bool)
            .ok_or_else(|| anyhow::anyhow!("lakera response has no `flagged`"))?;
        if !flagged {
            return Ok(GuardrailResult::pass(&self.name, ms));
        }
        let detections: Vec<Detection> = v
            .get("breakdown")
            .and_then(Value::as_array)
            .map(|b| {
                b.iter()
                    .filter(|d| d.get("detected").and_then(Value::as_bool) == Some(true))
                    .map(|d| Detection {
                        detection_type: d
                            .get("detector_type")
                            .and_then(Value::as_str)
                            .unwrap_or("lakera")
                            .to_string(),
                        matched_text: None,
                        position: None,
                        confidence: 1.0,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let kinds: Vec<&str> = detections
            .iter()
            .map(|d| d.detection_type.as_str())
            .collect();
        let msg = if kinds.is_empty() {
            "Lakera Guard flagged the content".to_string()
        } else {
            format!("Lakera Guard flagged the content: {}", kinds.join(", "))
        };
        Ok(GuardrailResult::fail(
            &self.name,
            self.action.clone(),
            msg,
            detections,
            ms,
        ))
    }
}

#[async_trait]
impl Guardrail for LakeraGuardrail {
    fn name(&self) -> &str {
        &self.name
    }

    fn kind(&self) -> &'static str {
        "lakera_v2"
    }

    async fn check_input(&self, content: &str, _: &GuardrailContext) -> Result<GuardrailResult> {
        self.guard("user", content).await
    }

    async fn check_output(&self, content: &str, _: &GuardrailContext) -> Result<GuardrailResult> {
        self.guard("assistant", content).await
    }
}
