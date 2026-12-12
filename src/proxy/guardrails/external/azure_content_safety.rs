//! Azure Content Safety Guardrail
//!
//! Azure AI Content Safety provides detection of harmful content across
//! categories: hate, violence, self-harm, sexual.

use anyhow::{Context, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

use super::{ExternalGuardrailProvider, GuardrailContext, GuardrailResult};
use crate::proxy::guardrails::{Detection, GuardrailAction};

/// Azure Content Safety guardrail
pub struct AzureContentSafetyGuardrail {
    client: Client,
    api_key: String,
    endpoint: String,
    categories: Vec<String>,
    threshold: i32,
    timeout_ms: u64,
}

impl AzureContentSafetyGuardrail {
    /// Create a new Azure Content Safety guardrail
    ///
    /// # Arguments
    /// * `api_key` - Azure subscription key
    /// * `endpoint` - Azure Content Safety endpoint (e.g., https://{resource}.cognitiveservices.azure.com)
    /// * `categories` - Categories to check (hate, violence, self-harm, sexual)
    /// * `threshold` - Severity threshold (0-6, where 0 = safe, 6 = severe)
    /// * `timeout_ms` - Request timeout in milliseconds
    pub fn new(
        api_key: String,
        endpoint: String,
        categories: Option<Vec<String>>,
        threshold: Option<f64>,
        timeout_ms: Option<u64>,
    ) -> Self {
        let timeout = timeout_ms.unwrap_or(5000);
        let client = Client::builder()
            .timeout(Duration::from_millis(timeout))
            .build()
            .expect("Failed to create HTTP client");

        // Default categories
        let categories = categories.unwrap_or_else(|| {
            vec![
                "Hate".to_string(),
                "Violence".to_string(),
                "SelfHarm".to_string(),
                "Sexual".to_string(),
            ]
        });

        // Convert threshold from 0.0-1.0 to 0-6 severity scale
        let threshold = threshold.map(|t| (t * 6.0).round() as i32).unwrap_or(2); // Default: block severity 2 and above

        Self {
            client,
            api_key,
            endpoint: endpoint.trim_end_matches('/').to_string(),
            categories,
            threshold,
            timeout_ms: timeout,
        }
    }

    fn get_analyze_url(&self) -> String {
        format!(
            "{}/contentsafety/text:analyze?api-version=2023-10-01",
            self.endpoint
        )
    }
}

/// Azure Content Safety API request
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AnalyzeTextRequest {
    text: String,
    categories: Vec<String>,
    output_type: String,
}

/// Azure Content Safety API response
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AnalyzeTextResponse {
    #[serde(default)]
    categories_analysis: Vec<CategoryAnalysis>,
    #[serde(default)]
    blocklists_match: Vec<BlocklistMatch>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CategoryAnalysis {
    category: String,
    severity: i32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BlocklistMatch {
    blocklist_name: String,
    blocklist_item_id: String,
    blocklist_item_text: String,
}

#[async_trait]
impl ExternalGuardrailProvider for AzureContentSafetyGuardrail {
    fn name(&self) -> &str {
        "azure_content_safety"
    }

    async fn check_content(
        &self,
        content: &str,
        _context: &GuardrailContext,
    ) -> Result<GuardrailResult> {
        let start = Instant::now();

        let request = AnalyzeTextRequest {
            text: content.to_string(),
            categories: self.categories.clone(),
            output_type: "FourSeverityLevels".to_string(),
        };

        let response = self
            .client
            .post(self.get_analyze_url())
            .header("Ocp-Apim-Subscription-Key", &self.api_key)
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .context("Failed to send request to Azure Content Safety")?;

        let latency_ms = start.elapsed().as_millis() as u64;

        if !response.status().is_success() {
            let error_text = response.text().await.unwrap_or_default();
            return Ok(GuardrailResult {
                passed: true, // Fail open
                guardrail_name: self.name().to_string(),
                message: Some(format!("Azure Content Safety error: {}", error_text)),
                detections: vec![],
                action: GuardrailAction::Allow,
                latency_ms,
            });
        }

        let azure_response: AnalyzeTextResponse = response
            .json()
            .await
            .context("Failed to parse Azure Content Safety response")?;

        // Check for categories exceeding threshold
        let mut detections = Vec::new();

        for analysis in &azure_response.categories_analysis {
            if analysis.severity >= self.threshold {
                detections.push(Detection {
                    detection_type: format!("azure_content_safety:{}", analysis.category),
                    matched_text: None,
                    position: None,
                    confidence: analysis.severity as f64 / 6.0, // Normalize to 0-1
                });
            }
        }

        // Also check blocklist matches
        for blocklist_match in &azure_response.blocklists_match {
            detections.push(Detection {
                detection_type: format!("blocklist:{}", blocklist_match.blocklist_name),
                matched_text: Some(blocklist_match.blocklist_item_text.clone()),
                position: None,
                confidence: 1.0,
            });
        }

        let passed = detections.is_empty();

        Ok(GuardrailResult {
            passed,
            guardrail_name: self.name().to_string(),
            message: if passed {
                None
            } else {
                let types: Vec<String> = detections
                    .iter()
                    .map(|d| d.detection_type.clone())
                    .collect();
                Some(format!(
                    "Azure Content Safety detected: {}",
                    types.join(", ")
                ))
            },
            detections,
            action: if passed {
                GuardrailAction::Allow
            } else {
                GuardrailAction::Block
            },
            latency_ms,
        })
    }

    fn timeout_ms(&self) -> u64 {
        self.timeout_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_categories() {
        let guardrail = AzureContentSafetyGuardrail::new(
            "test-key".to_string(),
            "https://test.cognitiveservices.azure.com".to_string(),
            None,
            None,
            None,
        );

        assert_eq!(guardrail.categories.len(), 4);
        assert!(guardrail.categories.contains(&"Hate".to_string()));
        assert!(guardrail.categories.contains(&"Violence".to_string()));
    }

    #[test]
    fn test_custom_threshold() {
        let guardrail = AzureContentSafetyGuardrail::new(
            "test-key".to_string(),
            "https://test.cognitiveservices.azure.com".to_string(),
            None,
            Some(0.5), // 0.5 * 6 = 3
            None,
        );

        assert_eq!(guardrail.threshold, 3);
    }

    #[test]
    fn test_analyze_url() {
        let guardrail = AzureContentSafetyGuardrail::new(
            "test-key".to_string(),
            "https://test.cognitiveservices.azure.com/".to_string(),
            None,
            None,
            None,
        );

        let url = guardrail.get_analyze_url();
        assert_eq!(
            url,
            "https://test.cognitiveservices.azure.com/contentsafety/text:analyze?api-version=2023-10-01"
        );
    }
}
