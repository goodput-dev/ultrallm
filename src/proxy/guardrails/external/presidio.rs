//! `presidio`: PII detection and masking with a self-hosted Microsoft Presidio.
//!
//! Check: `POST {analyzer}/analyze` with `{"text", "language", "entities"?,
//! "score_threshold"?}`; the response is a list of `{entity_type, start, end, score}`.
//! Mask: the same analysis, then `POST {anonymizer}/anonymize` with `{"text",
//! "analyzer_results"}`; Presidio's default anonymizer replaces each entity with
//! `<ENTITY_TYPE>`, and the returned `text` is what goes upstream.
//!
//! Like LiteLLM, `pii_entities_config` maps entity types to `MASK` or `BLOCK`: a
//! `BLOCK` entity blocks the request, other findings are masked. When it is set, only
//! its entities are analysed.

use anyhow::Result;
use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Instant;

use super::{http_client, vendor_error};
use crate::proxy::guardrails::{
    Detection, Guardrail, GuardrailAction, GuardrailContext, GuardrailResult,
};

#[derive(Debug, Clone, Deserialize)]
struct AnalyzerResult {
    entity_type: String,
    start: usize,
    end: usize,
    #[serde(default)]
    score: f64,
}

pub struct PresidioGuardrail {
    name: String,
    client: Client,
    analyzer_base: String,
    anonymizer_base: String,
    language: String,
    score_threshold: Option<f64>,
    /// Entity -> action (`Block` or `Redact`).
    entities: HashMap<String, GuardrailAction>,
    /// Action when no per-entity action applies.
    default_action: GuardrailAction,
}

impl PresidioGuardrail {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        name: String,
        analyzer_base: String,
        anonymizer_base: String,
        language: Option<String>,
        score_threshold: Option<f64>,
        entities: HashMap<String, GuardrailAction>,
        default_action: GuardrailAction,
        timeout_ms: Option<u64>,
    ) -> Self {
        Self {
            name,
            client: http_client(timeout_ms),
            analyzer_base: analyzer_base.trim_end_matches('/').to_string(),
            anonymizer_base: anonymizer_base.trim_end_matches('/').to_string(),
            language: language.unwrap_or_else(|| "en".into()),
            score_threshold,
            entities,
            default_action,
        }
    }

    async fn analyze(&self, text: &str) -> Result<Vec<AnalyzerResult>> {
        let mut body = json!({"text": text, "language": self.language});
        if !self.entities.is_empty() {
            let mut list: Vec<&String> = self.entities.keys().collect();
            list.sort();
            body["entities"] = json!(list);
        }
        if let Some(t) = self.score_threshold {
            body["score_threshold"] = json!(t);
        }
        let resp = self
            .client
            .post(format!("{}/analyze", self.analyzer_base))
            .json(&body)
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(vendor_error("presidio analyzer", resp).await);
        }
        let results: Vec<AnalyzerResult> = resp.json().await?;
        Ok(results
            .into_iter()
            .filter(|r| self.score_threshold.is_none_or(|t| r.score >= t))
            .collect())
    }
}

#[async_trait]
impl Guardrail for PresidioGuardrail {
    fn name(&self) -> &str {
        &self.name
    }

    fn kind(&self) -> &'static str {
        "presidio"
    }

    async fn check_input(&self, content: &str, _: &GuardrailContext) -> Result<GuardrailResult> {
        let start = Instant::now();
        if content.trim().is_empty() {
            return Ok(GuardrailResult::pass(&self.name, 0));
        }
        let results = self.analyze(content).await?;
        let ms = start.elapsed().as_millis() as u64;
        if results.is_empty() {
            return Ok(GuardrailResult::pass(&self.name, ms));
        }
        let blocked: Vec<&str> = results
            .iter()
            .filter(|r| self.entities.get(&r.entity_type) == Some(&GuardrailAction::Block))
            .map(|r| r.entity_type.as_str())
            .collect();
        let detections = results
            .iter()
            .map(|r| Detection {
                detection_type: r.entity_type.clone(),
                matched_text: Some(format!("<{}>", r.entity_type)),
                position: Some((r.start, r.end)),
                confidence: r.score,
            })
            .collect();
        if let Some(first) = blocked.first() {
            return Ok(GuardrailResult::fail(
                &self.name,
                GuardrailAction::Block,
                format!("Blocked PII entity detected: {first}"),
                detections,
                ms,
            ));
        }
        let mut kinds: Vec<&str> = results.iter().map(|r| r.entity_type.as_str()).collect();
        kinds.sort();
        kinds.dedup();
        Ok(GuardrailResult::fail(
            &self.name,
            self.default_action.clone(),
            format!("PII detected: {}", kinds.join(", ")),
            detections,
            ms,
        ))
    }

    async fn mask(&self, content: &str, _: &GuardrailContext) -> Result<String> {
        if content.trim().is_empty() {
            return Ok(content.to_string());
        }
        let results = self.analyze(content).await?;
        if results.is_empty() {
            return Ok(content.to_string());
        }
        let analyzer_results: Vec<Value> = results
            .iter()
            .map(|r| {
                json!({"entity_type": r.entity_type, "start": r.start, "end": r.end, "score": r.score})
            })
            .collect();
        let resp = self
            .client
            .post(format!("{}/anonymize", self.anonymizer_base))
            .json(&json!({"text": content, "analyzer_results": analyzer_results}))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(vendor_error("presidio anonymizer", resp).await);
        }
        let body: Value = resp.json().await?;
        body.get("text")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| anyhow::anyhow!("presidio anonymizer response has no `text`"))
    }

    fn supports_mask(&self) -> bool {
        true
    }
}
