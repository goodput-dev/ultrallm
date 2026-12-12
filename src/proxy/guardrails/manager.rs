//! Guardrail Manager
//!
//! Manages and executes guardrails for request/response validation.

use anyhow::Result;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;
use tracing::{debug, warn};

use super::{
    builtin::*, external::*, Guardrail, GuardrailAction, GuardrailCheckResult, GuardrailConfig,
    GuardrailContext, GuardrailResult, GuardrailType,
};

/// Manages guardrail instances and execution
pub struct GuardrailManager {
    /// Input guardrails (run before LLM call)
    input_guardrails: Vec<Arc<dyn Guardrail>>,
    /// Output guardrails (run after LLM response)
    output_guardrails: Vec<Arc<dyn Guardrail>>,
    /// Guardrail configs by ID
    configs: HashMap<String, GuardrailConfig>,
}

impl GuardrailManager {
    /// Create a new guardrail manager
    pub fn new() -> Self {
        Self {
            input_guardrails: Vec::new(),
            output_guardrails: Vec::new(),
            configs: HashMap::new(),
        }
    }

    /// Create with default guardrails enabled
    pub fn with_defaults() -> Self {
        let mut manager = Self::new();

        // Add default input guardrails
        manager.add_input_guardrail(Arc::new(PiiGuardrail::new(
            "builtin_pii".to_string(),
            GuardrailAction::Block,
        )));

        manager.add_input_guardrail(Arc::new(PromptInjectionGuardrail::new(
            "builtin_prompt_injection".to_string(),
            GuardrailAction::Block,
        )));

        manager.add_input_guardrail(Arc::new(ToxicityGuardrail::new(
            "builtin_toxicity".to_string(),
            GuardrailAction::Block,
        )));

        manager.add_input_guardrail(Arc::new(MaxLengthGuardrail::new(
            "builtin_max_length".to_string(),
            GuardrailAction::Block,
            100_000, // 100k chars max
        )));

        manager
    }

    /// Create from configuration
    pub fn from_configs(configs: Vec<GuardrailConfig>) -> Result<Self> {
        let mut manager = Self::new();

        for config in configs {
            if !config.enabled {
                continue;
            }

            let guardrail = manager.create_guardrail(&config)?;

            // Determine if it's input or output guardrail based on params
            let is_output = config
                .params
                .get("check_output")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);

            if is_output {
                manager.output_guardrails.push(guardrail);
            } else {
                manager.input_guardrails.push(guardrail);
            }

            manager.configs.insert(config.id.clone(), config);
        }

        // Sort by priority (higher first)
        manager.input_guardrails.sort_by(|a, b| {
            let priority_a = manager
                .configs
                .values()
                .find(|c| c.name == a.name())
                .map(|c| c.priority)
                .unwrap_or(0);
            let priority_b = manager
                .configs
                .values()
                .find(|c| c.name == b.name())
                .map(|c| c.priority)
                .unwrap_or(0);
            priority_b.cmp(&priority_a)
        });

        Ok(manager)
    }

    /// Create a guardrail instance from config
    fn create_guardrail(&self, config: &GuardrailConfig) -> Result<Arc<dyn Guardrail>> {
        let guardrail: Arc<dyn Guardrail> = match config.guardrail_type {
            GuardrailType::Pii => Arc::new(PiiGuardrail::new(
                config.name.clone(),
                config.action.clone(),
            )),
            GuardrailType::PromptInjection => Arc::new(PromptInjectionGuardrail::new(
                config.name.clone(),
                config.action.clone(),
            )),
            GuardrailType::Toxicity => Arc::new(ToxicityGuardrail::new(
                config.name.clone(),
                config.action.clone(),
            )),
            GuardrailType::Regex => {
                let patterns: Vec<(String, String)> = config
                    .params
                    .get("patterns")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                let block_on_match = config
                    .params
                    .get("block_on_match")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                Arc::new(RegexGuardrail::new(
                    config.name.clone(),
                    config.action.clone(),
                    patterns,
                    block_on_match,
                )?)
            }
            GuardrailType::MaxLength => {
                let max_chars = config
                    .params
                    .get("max_chars")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(100_000) as usize;
                Arc::new(MaxLengthGuardrail::new(
                    config.name.clone(),
                    config.action.clone(),
                    max_chars,
                ))
            }
            GuardrailType::JsonSchema => {
                let schema = config
                    .params
                    .get("schema")
                    .cloned()
                    .unwrap_or(serde_json::json!({}));
                Arc::new(JsonSchemaGuardrail::new(
                    config.name.clone(),
                    config.action.clone(),
                    schema,
                ))
            }
            GuardrailType::Language | GuardrailType::Profanity => {
                // Use toxicity guardrail as fallback
                Arc::new(ToxicityGuardrail::new(
                    config.name.clone(),
                    config.action.clone(),
                ))
            }
            GuardrailType::Custom => {
                // Custom guardrails would be handled via webhooks
                // For now, return a pass-through
                Arc::new(PassThroughGuardrail::new(config.name.clone()))
            }
            // External guardrails - wrap in ExternalGuardrailWrapper
            GuardrailType::OpenAiModeration => {
                let api_key = config
                    .params
                    .get("api_key")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .ok_or_else(|| anyhow::anyhow!("api_key required for OpenAI Moderation"))?;
                let categories = config
                    .params
                    .get("categories")
                    .and_then(|v| serde_json::from_value(v.clone()).ok());
                let threshold = config.params.get("threshold").and_then(|v| v.as_f64());
                let timeout_ms = config.params.get("timeout_ms").and_then(|v| v.as_u64());

                Arc::new(ExternalGuardrailWrapper::new(
                    config.name.clone(),
                    config.action.clone(),
                    Box::new(OpenAIModerationGuardrail::new(
                        api_key, categories, threshold, timeout_ms,
                    )),
                ))
            }
            GuardrailType::Lakera => {
                let api_key = config
                    .params
                    .get("api_key")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .ok_or_else(|| anyhow::anyhow!("api_key required for Lakera"))?;
                let endpoint = config
                    .params
                    .get("endpoint")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                let threshold = config.params.get("threshold").and_then(|v| v.as_f64());
                let timeout_ms = config.params.get("timeout_ms").and_then(|v| v.as_u64());

                Arc::new(ExternalGuardrailWrapper::new(
                    config.name.clone(),
                    config.action.clone(),
                    Box::new(LakeraGuardrail::new(
                        api_key, endpoint, threshold, timeout_ms,
                    )),
                ))
            }
            GuardrailType::AzureContentSafety => {
                let api_key = config
                    .params
                    .get("api_key")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .ok_or_else(|| anyhow::anyhow!("api_key required for Azure Content Safety"))?;
                let endpoint = config
                    .params
                    .get("endpoint")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .ok_or_else(|| anyhow::anyhow!("endpoint required for Azure Content Safety"))?;
                let categories = config
                    .params
                    .get("categories")
                    .and_then(|v| serde_json::from_value(v.clone()).ok());
                let threshold = config.params.get("threshold").and_then(|v| v.as_f64());
                let timeout_ms = config.params.get("timeout_ms").and_then(|v| v.as_u64());

                Arc::new(ExternalGuardrailWrapper::new(
                    config.name.clone(),
                    config.action.clone(),
                    Box::new(AzureContentSafetyGuardrail::new(
                        api_key, endpoint, categories, threshold, timeout_ms,
                    )),
                ))
            }
            GuardrailType::Presidio => {
                let endpoint = config
                    .params
                    .get("endpoint")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| "http://localhost:5002".to_string());
                let timeout_ms = config.params.get("timeout_ms").and_then(|v| v.as_u64());

                Arc::new(ExternalGuardrailWrapper::new(
                    config.name.clone(),
                    config.action.clone(),
                    Box::new(presidio::PresidioGuardrail::new(endpoint, timeout_ms)),
                ))
            }
        };

        Ok(guardrail)
    }

    /// Add an input guardrail
    pub fn add_input_guardrail(&mut self, guardrail: Arc<dyn Guardrail>) {
        self.input_guardrails.push(guardrail);
    }

    /// Add an output guardrail
    pub fn add_output_guardrail(&mut self, guardrail: Arc<dyn Guardrail>) {
        self.output_guardrails.push(guardrail);
    }

    /// Check input content against all input guardrails
    pub async fn check_input(
        &self,
        content: &str,
        context: &GuardrailContext,
    ) -> GuardrailCheckResult {
        self.run_guardrails(&self.input_guardrails, content, context)
            .await
    }

    /// Check output content against all output guardrails
    pub async fn check_output(
        &self,
        content: &str,
        context: &GuardrailContext,
    ) -> GuardrailCheckResult {
        let mut ctx = context.clone();
        ctx.is_output = true;
        self.run_guardrails(&self.output_guardrails, content, &ctx)
            .await
    }

    /// Run a set of guardrails
    async fn run_guardrails(
        &self,
        guardrails: &[Arc<dyn Guardrail>],
        content: &str,
        context: &GuardrailContext,
    ) -> GuardrailCheckResult {
        let start = Instant::now();
        let mut results = Vec::new();
        let mut overall_action = GuardrailAction::Allow;
        let mut blocked_by = None;

        for guardrail in guardrails {
            let result = match guardrail.check_input(content, context).await {
                Ok(r) => r,
                Err(e) => {
                    warn!(
                        guardrail = guardrail.name(),
                        error = %e,
                        "Guardrail check failed"
                    );
                    continue;
                }
            };

            debug!(
                guardrail = guardrail.name(),
                passed = result.passed,
                action = ?result.action,
                "Guardrail check completed"
            );

            // Update overall action based on result
            if !result.passed {
                match &result.action {
                    GuardrailAction::Block => {
                        if overall_action != GuardrailAction::Block {
                            overall_action = GuardrailAction::Block;
                            blocked_by = Some(guardrail.name().to_string());
                        }
                    }
                    GuardrailAction::Redact => {
                        if overall_action == GuardrailAction::Allow {
                            overall_action = GuardrailAction::Redact;
                        }
                    }
                    GuardrailAction::Transform => {
                        if overall_action == GuardrailAction::Allow {
                            overall_action = GuardrailAction::Transform;
                        }
                    }
                    GuardrailAction::LogOnly => {
                        // Just log, don't change action
                    }
                    GuardrailAction::Allow => {}
                }
            }

            results.push(result);

            // Early exit if blocked
            if overall_action == GuardrailAction::Block {
                break;
            }
        }

        let passed = overall_action != GuardrailAction::Block;

        GuardrailCheckResult {
            passed,
            action: overall_action,
            results,
            total_latency_ms: start.elapsed().as_millis() as u64,
            blocked_by,
        }
    }

    /// Transform content using guardrails that support transformation
    pub async fn transform_content(
        &self,
        content: &str,
        context: &GuardrailContext,
    ) -> Result<String> {
        let mut result = content.to_string();

        for guardrail in &self.input_guardrails {
            result = guardrail.transform(&result, context).await?;
        }

        Ok(result)
    }

    /// Get list of enabled guardrail names
    pub fn list_guardrails(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .input_guardrails
            .iter()
            .map(|g| format!("input:{}", g.name()))
            .collect();
        names.extend(
            self.output_guardrails
                .iter()
                .map(|g| format!("output:{}", g.name())),
        );
        names
    }
}

impl Default for GuardrailManager {
    fn default() -> Self {
        Self::new()
    }
}

/// Pass-through guardrail for custom types
struct PassThroughGuardrail {
    name: String,
}

impl PassThroughGuardrail {
    fn new(name: String) -> Self {
        Self { name }
    }
}

#[async_trait::async_trait]
impl Guardrail for PassThroughGuardrail {
    fn name(&self) -> &str {
        &self.name
    }

    fn guardrail_type(&self) -> GuardrailType {
        GuardrailType::Custom
    }

    async fn check_input(
        &self,
        _content: &str,
        _context: &GuardrailContext,
    ) -> Result<GuardrailResult> {
        Ok(GuardrailResult {
            passed: true,
            guardrail_name: self.name.clone(),
            message: None,
            detections: vec![],
            action: GuardrailAction::Allow,
            latency_ms: 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_manager_with_defaults() {
        let manager = GuardrailManager::with_defaults();
        let context = GuardrailContext::default();

        // Test clean content
        let result = manager
            .check_input("Hello, how are you today?", &context)
            .await;
        assert!(result.passed);

        // Test PII detection
        let result = manager.check_input("My SSN is 123-45-6789", &context).await;
        assert!(!result.passed);
        assert_eq!(result.action, GuardrailAction::Block);
    }

    #[tokio::test]
    async fn test_manager_transform() {
        let manager = GuardrailManager::with_defaults();
        let context = GuardrailContext::default();

        let content = "Contact me at test@example.com or call 555-123-4567";
        let transformed = manager.transform_content(content, &context).await.unwrap();

        assert!(transformed.contains("[EMAIL REDACTED]"));
        assert!(transformed.contains("[PHONE REDACTED]"));
    }
}
