//! `azure/text_moderations` (alias `azure_content_safety`): Azure AI Content Safety
//! text analysis.
//!
//! `POST {api_base}/contentsafety/text:analyze?api-version=<api_version>` (default
//! `2024-09-01`) with header `Ocp-Apim-Subscription-Key: <api_key>` and
//! `{"text", "outputType": "FourSeverityLevels", "categories"?}`. The content fails
//! when any `categoriesAnalysis[].severity` reaches `severity_threshold` (default 2,
//! i.e. "low" and above on the 0/2/4/6 scale). Azure limits text to 10,000 characters
//! per call; longer text is checked in chunks.

use anyhow::Result;
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};
use std::time::Instant;

use super::{http_client, vendor_error};
use crate::proxy::guardrails::{
    Detection, Guardrail, GuardrailAction, GuardrailContext, GuardrailResult,
};

pub const AZURE_DEFAULT_API_VERSION: &str = "2024-09-01";
const AZURE_MAX_CHARS: usize = 10_000;

pub struct AzureContentSafetyGuardrail {
    name: String,
    action: GuardrailAction,
    client: Client,
    api_key: String,
    api_base: String,
    api_version: String,
    categories: Option<Vec<String>>,
    severity_threshold: u64,
}

impl AzureContentSafetyGuardrail {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        name: String,
        action: GuardrailAction,
        api_key: String,
        api_base: String,
        api_version: Option<String>,
        categories: Option<Vec<String>>,
        severity_threshold: Option<u64>,
        timeout_ms: Option<u64>,
    ) -> Self {
        Self {
            name,
            action,
            client: http_client(timeout_ms),
            api_key,
            api_base: api_base.trim_end_matches('/').to_string(),
            api_version: api_version.unwrap_or_else(|| AZURE_DEFAULT_API_VERSION.into()),
            categories,
            severity_threshold: severity_threshold.unwrap_or(2),
        }
    }

    async fn analyze(&self, text: &str) -> Result<Vec<(String, u64)>> {
        let mut body = json!({"text": text, "outputType": "FourSeverityLevels"});
        if let Some(c) = &self.categories {
            body["categories"] = json!(c);
        }
        let resp = self
            .client
            .post(format!(
                "{}/contentsafety/text:analyze?api-version={}",
                self.api_base, self.api_version
            ))
            .header("Ocp-Apim-Subscription-Key", &self.api_key)
            .json(&body)
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(vendor_error("azure content safety", resp).await);
        }
        let v: Value = resp.json().await?;
        let list = v
            .get("categoriesAnalysis")
            .and_then(Value::as_array)
            .ok_or_else(|| anyhow::anyhow!("azure response has no `categoriesAnalysis`"))?;
        Ok(list
            .iter()
            .filter_map(|c| {
                Some((
                    c.get("category")?.as_str()?.to_string(),
                    c.get("severity").and_then(Value::as_u64).unwrap_or(0),
                ))
            })
            .collect())
    }
}

#[async_trait]
impl Guardrail for AzureContentSafetyGuardrail {
    fn name(&self) -> &str {
        &self.name
    }

    fn kind(&self) -> &'static str {
        "azure/text_moderations"
    }

    async fn check_input(&self, content: &str, _: &GuardrailContext) -> Result<GuardrailResult> {
        let start = Instant::now();
        let chars: Vec<char> = content.chars().collect();
        let mut detections = Vec::new();
        for chunk in chars.chunks(AZURE_MAX_CHARS) {
            let text: String = chunk.iter().collect();
            for (category, severity) in self.analyze(&text).await? {
                if severity >= self.severity_threshold {
                    detections.push(Detection {
                        detection_type: category,
                        matched_text: None,
                        position: None,
                        confidence: severity as f64 / 7.0,
                    });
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
        let msg = format!("Flagged by Azure Content Safety: {}", kinds.join(", "));
        Ok(GuardrailResult::fail(
            &self.name,
            self.action.clone(),
            msg,
            detections,
            ms,
        ))
    }
}
