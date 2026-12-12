//! OpenAI Moderation API Guardrail
//!
//! Uses OpenAI's moderation endpoint to check for harmful content.
//! Categories include: hate, harassment, self-harm, sexual, violence, etc.

use anyhow::{Context, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

use super::{ExternalGuardrailProvider, GuardrailContext, GuardrailResult};
use crate::proxy::guardrails::{Detection, GuardrailAction};

const OPENAI_MODERATION_URL: &str = "https://api.openai.com/v1/moderations";

/// OpenAI Moderation guardrail
pub struct OpenAIModerationGuardrail {
    client: Client,
    api_key: String,
    categories: Option<Vec<String>>,
    threshold: f64,
    timeout_ms: u64,
}

impl OpenAIModerationGuardrail {
    /// Create a new OpenAI Moderation guardrail
    pub fn new(
        api_key: String,
        categories: Option<Vec<String>>,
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
            categories,
            threshold: threshold.unwrap_or(0.5),
            timeout_ms: timeout,
        }
    }

    /// Get the list of categories to check
    fn get_categories(&self) -> Vec<&str> {
        if let Some(ref cats) = self.categories {
            cats.iter().map(|s| s.as_str()).collect()
        } else {
            // Default categories
            vec![
                "hate",
                "hate/threatening",
                "harassment",
                "harassment/threatening",
                "self-harm",
                "self-harm/intent",
                "self-harm/instructions",
                "sexual",
                "sexual/minors",
                "violence",
                "violence/graphic",
            ]
        }
    }
}

/// OpenAI Moderation API request
#[derive(Debug, Serialize)]
struct ModerationRequest {
    input: String,
}

/// OpenAI Moderation API response
#[derive(Debug, Deserialize)]
struct ModerationResponse {
    id: String,
    model: String,
    results: Vec<ModerationResult>,
}

#[derive(Debug, Deserialize)]
struct ModerationResult {
    flagged: bool,
    categories: ModerationCategories,
    category_scores: ModerationScores,
}

#[derive(Debug, Deserialize)]
struct ModerationCategories {
    hate: bool,
    #[serde(rename = "hate/threatening")]
    hate_threatening: bool,
    harassment: bool,
    #[serde(rename = "harassment/threatening")]
    harassment_threatening: bool,
    #[serde(rename = "self-harm")]
    self_harm: bool,
    #[serde(rename = "self-harm/intent")]
    self_harm_intent: bool,
    #[serde(rename = "self-harm/instructions")]
    self_harm_instructions: bool,
    sexual: bool,
    #[serde(rename = "sexual/minors")]
    sexual_minors: bool,
    violence: bool,
    #[serde(rename = "violence/graphic")]
    violence_graphic: bool,
}

#[derive(Debug, Deserialize)]
struct ModerationScores {
    hate: f64,
    #[serde(rename = "hate/threatening")]
    hate_threatening: f64,
    harassment: f64,
    #[serde(rename = "harassment/threatening")]
    harassment_threatening: f64,
    #[serde(rename = "self-harm")]
    self_harm: f64,
    #[serde(rename = "self-harm/intent")]
    self_harm_intent: f64,
    #[serde(rename = "self-harm/instructions")]
    self_harm_instructions: f64,
    sexual: f64,
    #[serde(rename = "sexual/minors")]
    sexual_minors: f64,
    violence: f64,
    #[serde(rename = "violence/graphic")]
    violence_graphic: f64,
}

impl ModerationResult {
    fn get_flagged_categories(&self, check_categories: &[&str], threshold: f64) -> Vec<Detection> {
        let mut detections = Vec::new();

        let category_data = [
            ("hate", self.categories.hate, self.category_scores.hate),
            (
                "hate/threatening",
                self.categories.hate_threatening,
                self.category_scores.hate_threatening,
            ),
            (
                "harassment",
                self.categories.harassment,
                self.category_scores.harassment,
            ),
            (
                "harassment/threatening",
                self.categories.harassment_threatening,
                self.category_scores.harassment_threatening,
            ),
            (
                "self-harm",
                self.categories.self_harm,
                self.category_scores.self_harm,
            ),
            (
                "self-harm/intent",
                self.categories.self_harm_intent,
                self.category_scores.self_harm_intent,
            ),
            (
                "self-harm/instructions",
                self.categories.self_harm_instructions,
                self.category_scores.self_harm_instructions,
            ),
            (
                "sexual",
                self.categories.sexual,
                self.category_scores.sexual,
            ),
            (
                "sexual/minors",
                self.categories.sexual_minors,
                self.category_scores.sexual_minors,
            ),
            (
                "violence",
                self.categories.violence,
                self.category_scores.violence,
            ),
            (
                "violence/graphic",
                self.categories.violence_graphic,
                self.category_scores.violence_graphic,
            ),
        ];

        for (name, flagged, score) in category_data {
            if check_categories.contains(&name) && (flagged || score >= threshold) {
                detections.push(Detection {
                    detection_type: format!("openai_moderation:{}", name),
                    matched_text: None,
                    position: None,
                    confidence: score,
                });
            }
        }

        detections
    }
}

#[async_trait]
impl ExternalGuardrailProvider for OpenAIModerationGuardrail {
    fn name(&self) -> &str {
        "openai_moderation"
    }

    async fn check_content(
        &self,
        content: &str,
        _context: &GuardrailContext,
    ) -> Result<GuardrailResult> {
        let start = Instant::now();

        let request = ModerationRequest {
            input: content.to_string(),
        };

        let response = self
            .client
            .post(OPENAI_MODERATION_URL)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .context("Failed to send request to OpenAI Moderation API")?;

        let latency_ms = start.elapsed().as_millis() as u64;

        if !response.status().is_success() {
            let error_text = response.text().await.unwrap_or_default();
            return Ok(GuardrailResult {
                passed: true, // Fail open
                guardrail_name: self.name().to_string(),
                message: Some(format!("OpenAI Moderation API error: {}", error_text)),
                detections: vec![],
                action: GuardrailAction::Allow,
                latency_ms,
            });
        }

        let moderation_response: ModerationResponse = response
            .json()
            .await
            .context("Failed to parse OpenAI Moderation response")?;

        // Check if any content was flagged
        if let Some(result) = moderation_response.results.first() {
            let check_categories = self.get_categories();
            let detections = result.get_flagged_categories(&check_categories, self.threshold);
            let passed = detections.is_empty();

            return Ok(GuardrailResult {
                passed,
                guardrail_name: self.name().to_string(),
                message: if passed {
                    None
                } else {
                    Some(format!(
                        "Content flagged for: {}",
                        detections
                            .iter()
                            .map(|d| d.detection_type.clone())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ))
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
    fn test_default_categories() {
        let guardrail = OpenAIModerationGuardrail::new("test-key".to_string(), None, None, None);

        let categories = guardrail.get_categories();
        assert!(categories.contains(&"hate"));
        assert!(categories.contains(&"violence"));
        assert!(categories.contains(&"sexual"));
    }

    #[test]
    fn test_custom_categories() {
        let guardrail = OpenAIModerationGuardrail::new(
            "test-key".to_string(),
            Some(vec!["hate".to_string(), "violence".to_string()]),
            None,
            None,
        );

        let categories = guardrail.get_categories();
        assert_eq!(categories.len(), 2);
        assert!(categories.contains(&"hate"));
        assert!(categories.contains(&"violence"));
    }
}
