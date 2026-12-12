//! External Guardrail Providers
//!
//! Integrations with third-party moderation and safety APIs including:
//! - OpenAI Moderation API
//! - Lakera AI (prompt injection detection)
//! - Azure Content Safety
//! - Presidio (PII detection with entity recognition)

mod azure_content_safety;
mod lakera;
mod openai_moderation;

pub use azure_content_safety::AzureContentSafetyGuardrail;
pub use lakera::LakeraGuardrail;
pub use openai_moderation::OpenAIModerationGuardrail;

use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use super::{Guardrail, GuardrailAction, GuardrailContext, GuardrailResult, GuardrailType};

/// Trait for external guardrail providers
#[async_trait]
pub trait ExternalGuardrailProvider: Send + Sync {
    /// Get the provider name
    fn name(&self) -> &str;

    /// Check content for violations
    async fn check_content(
        &self,
        content: &str,
        context: &GuardrailContext,
    ) -> Result<GuardrailResult>;

    /// Get the timeout in milliseconds
    fn timeout_ms(&self) -> u64 {
        5000 // 5 second default
    }
}

/// Configuration for external guardrail providers
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalGuardrailConfig {
    /// Provider type
    pub provider: ExternalGuardrailType,
    /// API key for the provider
    pub api_key: Option<String>,
    /// API endpoint (optional, uses defaults)
    pub endpoint: Option<String>,
    /// Categories to check (provider-specific)
    pub categories: Option<Vec<String>>,
    /// Threshold for blocking (0.0 - 1.0)
    pub threshold: Option<f64>,
    /// Timeout in milliseconds
    pub timeout_ms: Option<u64>,
    /// Whether enabled by default
    pub default_on: bool,
}

/// Types of external guardrail providers
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ExternalGuardrailType {
    /// OpenAI Moderation API
    OpenAiModeration,
    /// Lakera AI
    Lakera,
    /// Azure Content Safety
    AzureContentSafety,
    /// Microsoft Presidio
    Presidio,
}

/// Factory for creating external guardrail providers
pub struct ExternalGuardrailFactory;

impl ExternalGuardrailFactory {
    /// Create an external guardrail provider from configuration
    pub fn create(config: &ExternalGuardrailConfig) -> Result<Box<dyn ExternalGuardrailProvider>> {
        match config.provider {
            ExternalGuardrailType::OpenAiModeration => {
                let api_key = config
                    .api_key
                    .clone()
                    .ok_or_else(|| anyhow::anyhow!("API key required for OpenAI Moderation"))?;
                Ok(Box::new(OpenAIModerationGuardrail::new(
                    api_key,
                    config.categories.clone(),
                    config.threshold,
                    config.timeout_ms,
                )))
            }
            ExternalGuardrailType::Lakera => {
                let api_key = config
                    .api_key
                    .clone()
                    .ok_or_else(|| anyhow::anyhow!("API key required for Lakera"))?;
                Ok(Box::new(LakeraGuardrail::new(
                    api_key,
                    config.endpoint.clone(),
                    config.threshold,
                    config.timeout_ms,
                )))
            }
            ExternalGuardrailType::AzureContentSafety => {
                let api_key = config
                    .api_key
                    .clone()
                    .ok_or_else(|| anyhow::anyhow!("API key required for Azure Content Safety"))?;
                let endpoint = config
                    .endpoint
                    .clone()
                    .ok_or_else(|| anyhow::anyhow!("Endpoint required for Azure Content Safety"))?;
                Ok(Box::new(AzureContentSafetyGuardrail::new(
                    api_key,
                    endpoint,
                    config.categories.clone(),
                    config.threshold,
                    config.timeout_ms,
                )))
            }
            ExternalGuardrailType::Presidio => {
                // Presidio is typically self-hosted
                let endpoint = config
                    .endpoint
                    .clone()
                    .unwrap_or_else(|| "http://localhost:5002".to_string());
                Ok(Box::new(presidio::PresidioGuardrail::new(
                    endpoint,
                    config.timeout_ms,
                )))
            }
        }
    }
}

/// Wrapper to adapt ExternalGuardrailProvider to Guardrail trait
pub struct ExternalGuardrailWrapper {
    name: String,
    action: GuardrailAction,
    provider: Box<dyn ExternalGuardrailProvider>,
}

impl ExternalGuardrailWrapper {
    pub fn new(
        name: String,
        action: GuardrailAction,
        provider: Box<dyn ExternalGuardrailProvider>,
    ) -> Self {
        Self {
            name,
            action,
            provider,
        }
    }
}

#[async_trait]
impl Guardrail for ExternalGuardrailWrapper {
    fn name(&self) -> &str {
        &self.name
    }

    fn guardrail_type(&self) -> GuardrailType {
        // Map provider name to type
        match self.provider.name() {
            "openai_moderation" => GuardrailType::OpenAiModeration,
            "lakera" => GuardrailType::Lakera,
            "azure_content_safety" => GuardrailType::AzureContentSafety,
            "presidio" => GuardrailType::Presidio,
            _ => GuardrailType::Custom,
        }
    }

    async fn check_input(
        &self,
        content: &str,
        context: &GuardrailContext,
    ) -> Result<GuardrailResult> {
        let mut result = self.provider.check_content(content, context).await?;

        // Override action with configured action if check failed
        if !result.passed {
            result.action = self.action.clone();
        }

        Ok(result)
    }
}

/// Presidio guardrail implementation
pub mod presidio {
    use super::*;
    use reqwest::Client;
    use std::time::Duration;

    /// Microsoft Presidio guardrail for PII detection
    pub struct PresidioGuardrail {
        client: Client,
        endpoint: String,
        timeout_ms: u64,
    }

    impl PresidioGuardrail {
        pub fn new(endpoint: String, timeout_ms: Option<u64>) -> Self {
            let timeout = timeout_ms.unwrap_or(5000);
            let client = Client::builder()
                .timeout(Duration::from_millis(timeout))
                .build()
                .expect("Failed to create HTTP client");

            Self {
                client,
                endpoint,
                timeout_ms: timeout,
            }
        }
    }

    #[async_trait]
    impl ExternalGuardrailProvider for PresidioGuardrail {
        fn name(&self) -> &str {
            "presidio"
        }

        async fn check_content(
            &self,
            content: &str,
            _context: &GuardrailContext,
        ) -> Result<GuardrailResult> {
            use serde_json::json;
            use std::time::Instant;

            let start = Instant::now();

            let analyze_url = format!("{}/analyze", self.endpoint);

            let response = self
                .client
                .post(&analyze_url)
                .json(&json!({
                    "text": content,
                    "language": "en"
                }))
                .send()
                .await;

            let latency_ms = start.elapsed().as_millis() as u64;

            match response {
                Ok(resp) => {
                    if resp.status().is_success() {
                        let results: Vec<serde_json::Value> = resp.json().await?;
                        let detections: Vec<super::super::Detection> = results
                            .iter()
                            .map(|r| super::super::Detection {
                                detection_type: r["entity_type"]
                                    .as_str()
                                    .unwrap_or("unknown")
                                    .to_string(),
                                matched_text: r["text"].as_str().map(|s| s.to_string()),
                                position: Some((
                                    r["start"].as_u64().unwrap_or(0) as usize,
                                    r["end"].as_u64().unwrap_or(0) as usize,
                                )),
                                confidence: r["score"].as_f64().unwrap_or(0.0),
                            })
                            .collect();

                        let passed = detections.is_empty();
                        Ok(GuardrailResult {
                            passed,
                            guardrail_name: "presidio".to_string(),
                            message: if passed {
                                None
                            } else {
                                Some(format!("Found {} PII entities", detections.len()))
                            },
                            detections,
                            action: if passed {
                                super::super::GuardrailAction::Allow
                            } else {
                                super::super::GuardrailAction::Block
                            },
                            latency_ms,
                        })
                    } else {
                        Ok(GuardrailResult {
                            passed: true,
                            guardrail_name: "presidio".to_string(),
                            message: Some(format!("Presidio returned error: {}", resp.status())),
                            detections: vec![],
                            action: super::super::GuardrailAction::Allow,
                            latency_ms,
                        })
                    }
                }
                Err(e) => Ok(GuardrailResult {
                    passed: true,
                    guardrail_name: "presidio".to_string(),
                    message: Some(format!("Presidio unavailable: {}", e)),
                    detections: vec![],
                    action: super::super::GuardrailAction::Allow,
                    latency_ms,
                }),
            }
        }

        fn timeout_ms(&self) -> u64 {
            self.timeout_ms
        }
    }
}
