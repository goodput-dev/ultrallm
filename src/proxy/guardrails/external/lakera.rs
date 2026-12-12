//! Lakera AI Guardrail
//!
//! Lakera Guard provides protection against prompt injection attacks,
//! jailbreaks, and other LLM security vulnerabilities.

use anyhow::{Context, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

use super::{ExternalGuardrailProvider, GuardrailContext, GuardrailResult};
use crate::proxy::guardrails::{Detection, GuardrailAction};

const LAKERA_DEFAULT_URL: &str = "https://api.lakera.ai/v1/prompt_injection";

/// Lakera AI guardrail for prompt injection detection
pub struct LakeraGuardrail {
    client: Client,
    api_key: String,
    endpoint: String,
    threshold: f64,
    timeout_ms: u64,
}

impl LakeraGuardrail {
    /// Create a new Lakera guardrail
    pub fn new(
        api_key: String,
        endpoint: Option<String>,
        threshold: Option<f64>,
        timeout_ms: Option<u64>,
    ) -> Self {
        let timeout = timeout_ms.unwrap_or(5000);
        let client = Client::builder()
            .timeout(Duration::from_millis(timeout))
            .build()
            .expect("Failed to create HTTP client");

        Self {
            client,
            api_key,
            endpoint: endpoint.unwrap_or_else(|| LAKERA_DEFAULT_URL.to_string()),
            threshold: threshold.unwrap_or(0.5),
            timeout_ms: timeout,
        }
    }
}

/// Lakera API request
#[derive(Debug, Serialize)]
struct LakeraRequest {
    input: String,
}

/// Lakera API response
#[derive(Debug, Deserialize)]
struct LakeraResponse {
    model: String,
    results: Vec<LakeraResult>,
}

#[derive(Debug, Deserialize)]
struct LakeraResult {
    categories: LakeraCategories,
    category_scores: LakeraScores,
    flagged: bool,
    payload: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct LakeraCategories {
    prompt_injection: bool,
    jailbreak: bool,
}

#[derive(Debug, Deserialize)]
struct LakeraScores {
    prompt_injection: f64,
    jailbreak: f64,
}

impl LakeraResult {
    fn get_flagged_categories(&self, threshold: f64) -> Vec<Detection> {
        let mut detections = Vec::new();

        if self.categories.prompt_injection || self.category_scores.prompt_injection >= threshold {
            detections.push(Detection {
                detection_type: "prompt_injection".to_string(),
                matched_text: None,
                position: None,
                confidence: self.category_scores.prompt_injection,
            });
        }

        if self.categories.jailbreak || self.category_scores.jailbreak >= threshold {
            detections.push(Detection {
                detection_type: "jailbreak".to_string(),
                matched_text: None,
                position: None,
                confidence: self.category_scores.jailbreak,
            });
        }

        detections
    }
}

#[async_trait]
impl ExternalGuardrailProvider for LakeraGuardrail {
    fn name(&self) -> &str {
        "lakera"
    }

    async fn check_content(
        &self,
        content: &str,
        _context: &GuardrailContext,
    ) -> Result<GuardrailResult> {
        let start = Instant::now();

        let request = LakeraRequest {
            input: content.to_string(),
        };

        let response = self
            .client
            .post(&self.endpoint)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .context("Failed to send request to Lakera API")?;

        let latency_ms = start.elapsed().as_millis() as u64;

        if !response.status().is_success() {
            let error_text = response.text().await.unwrap_or_default();
            return Ok(GuardrailResult {
                passed: true, // Fail open
                guardrail_name: self.name().to_string(),
                message: Some(format!("Lakera API error: {}", error_text)),
                detections: vec![],
                action: GuardrailAction::Allow,
                latency_ms,
            });
        }

        let lakera_response: LakeraResponse = response
            .json()
            .await
            .context("Failed to parse Lakera response")?;

        // Check if any content was flagged
        if let Some(result) = lakera_response.results.first() {
            let detections = result.get_flagged_categories(self.threshold);
            let passed = detections.is_empty();

            return Ok(GuardrailResult {
                passed,
                guardrail_name: self.name().to_string(),
                message: if passed {
                    None
                } else {
                    let types: Vec<String> = detections
                        .iter()
                        .map(|d| d.detection_type.clone())
                        .collect();
                    Some(format!("Lakera detected: {}", types.join(", ")))
                },
                detections,
                action: if passed {
                    GuardrailAction::Allow
                } else {
                    GuardrailAction::Block
                },
                latency_ms,
            });
        }

        Ok(GuardrailResult {
            passed: true,
            guardrail_name: self.name().to_string(),
            message: None,
            detections: vec![],
            action: GuardrailAction::Allow,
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
    fn test_default_endpoint() {
        let guardrail = LakeraGuardrail::new("test-key".to_string(), None, None, None);

        assert_eq!(guardrail.endpoint, LAKERA_DEFAULT_URL);
    }

    #[test]
    fn test_custom_endpoint() {
        let guardrail = LakeraGuardrail::new(
            "test-key".to_string(),
            Some("https://custom.lakera.ai/v1/check".to_string()),
            None,
            None,
        );

        assert_eq!(guardrail.endpoint, "https://custom.lakera.ai/v1/check");
    }

    #[test]
    fn test_flagged_categories() {
        let result = LakeraResult {
            categories: LakeraCategories {
                prompt_injection: true,
                jailbreak: false,
            },
            category_scores: LakeraScores {
                prompt_injection: 0.9,
                jailbreak: 0.1,
            },
            flagged: true,
            payload: None,
        };

        let detections = result.get_flagged_categories(0.5);
        assert_eq!(detections.len(), 1);
        assert_eq!(detections[0].detection_type, "prompt_injection");
    }
}
