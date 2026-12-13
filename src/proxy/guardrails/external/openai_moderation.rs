//! `openai_moderation`: OpenAI's moderation endpoint.
//!
//! `POST {api_base}/moderations` (default `https://api.openai.com/v1`) with
//! `Authorization: Bearer <api_key>` and `{"model": <model>, "input": <text>}` (model
//! default `omni-moderation-latest`). The content fails when a result is `flagged`
//! (restricted to `categories` when set), or when a category score reaches
//! `threshold` (when set).

use anyhow::Result;
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};
use std::time::Instant;

use super::{http_client, vendor_error};
use crate::proxy::guardrails::{
    Detection, Guardrail, GuardrailAction, GuardrailContext, GuardrailResult,
};

pub const OPENAI_DEFAULT_BASE: &str = "https://api.openai.com/v1";
pub const OPENAI_DEFAULT_MODERATION_MODEL: &str = "omni-moderation-latest";

pub struct OpenAIModerationGuardrail {
    name: String,
    action: GuardrailAction,
    client: Client,
    api_key: String,
    api_base: String,
    model: String,
    categories: Option<Vec<String>>,
    threshold: Option<f64>,
}

impl OpenAIModerationGuardrail {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        name: String,
        action: GuardrailAction,
        api_key: String,
        api_base: Option<String>,
        model: Option<String>,
        categories: Option<Vec<String>>,
        threshold: Option<f64>,
        timeout_ms: Option<u64>,
    ) -> Self {
        Self {
            name,
            action,
            client: http_client(timeout_ms),
            api_key,
            api_base: api_base
                .unwrap_or_else(|| OPENAI_DEFAULT_BASE.into())
                .trim_end_matches('/')
                .to_string(),
            model: model.unwrap_or_else(|| OPENAI_DEFAULT_MODERATION_MODEL.into()),
            categories,
            threshold,
        }
    }

    fn counts(&self, category: &str) -> bool {
        self.categories
            .as_ref()
            .is_none_or(|c| c.iter().any(|x| x == category))
    }
}

#[async_trait]
impl Guardrail for OpenAIModerationGuardrail {
    fn name(&self) -> &str {
        &self.name
    }

    fn kind(&self) -> &'static str {
        "openai_moderation"
    }

    async fn check_input(&self, content: &str, _: &GuardrailContext) -> Result<GuardrailResult> {
        let start = Instant::now();
        let resp = self
            .client
            .post(format!("{}/moderations", self.api_base))
            .bearer_auth(&self.api_key)
            .json(&json!({"model": self.model, "input": content}))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(vendor_error("openai moderation", resp).await);
        }
        let v: Value = resp.json().await?;
        let results = v
            .get("results")
            .and_then(Value::as_array)
            .ok_or_else(|| anyhow::anyhow!("moderation response has no `results`"))?;
        let mut detections = Vec::new();
        for r in results {
            let scores = r.get("category_scores").and_then(Value::as_object);
            if let Some(cats) = r.get("categories").and_then(Value::as_object) {
                for (cat, on) in cats {
                    if !self.counts(cat) {
                        continue;
                    }
                    let score = scores
                        .and_then(|s| s.get(cat))
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0);
                    let hit = match self.threshold {
                        Some(t) => score >= t,
                        None => on.as_bool() == Some(true),
                    };
                    if hit {
                        detections.push(Detection {
                            detection_type: cat.clone(),
                            matched_text: None,
                            position: None,
                            confidence: score,
                        });
                    }
                }
            }
        }
        let ms = start.elapsed().as_millis() as u64;
        if detections.is_empty() {
            return Ok(GuardrailResult::pass(&self.name, ms));
        }
        let mut kinds: Vec<&str> = detections
            .iter()
            .map(|d| d.detection_type.as_str())
            .collect();
        kinds.sort();
        kinds.dedup();
        let msg = format!("Flagged by OpenAI moderation: {}", kinds.join(", "));
        Ok(GuardrailResult::fail(
            &self.name,
            self.action.clone(),
            msg,
            detections,
            ms,
        ))
    }
}
