//! Guardrails Framework
//!
//! Provides safety checks for LLM requests and responses including:
//! - PII detection (SSN, credit cards, emails, phones)
//! - Prompt injection detection
//! - Content moderation (toxicity, profanity)
//! - JSON schema validation
//! - Custom regex patterns

use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub mod builtin;
pub mod external;
pub mod manager;

pub use builtin::*;
pub use external::*;
pub use manager::GuardrailManager;

/// Result of a guardrail check
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuardrailResult {
    /// Whether the check passed
    pub passed: bool,
    /// Name of the guardrail
    pub guardrail_name: String,
    /// Detailed message if check failed
    pub message: Option<String>,
    /// Matched patterns or detections
    pub detections: Vec<Detection>,
    /// Suggested action
    pub action: GuardrailAction,
    /// Time taken for check in milliseconds
    pub latency_ms: u64,
}

/// Detection details from guardrail check
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Detection {
    /// Type of detection (e.g., "ssn", "credit_card", "prompt_injection")
    pub detection_type: String,
    /// Matched text (may be redacted)
    pub matched_text: Option<String>,
    /// Position in the text
    pub position: Option<(usize, usize)>,
    /// Confidence score (0.0 - 1.0)
    pub confidence: f64,
}

/// Action to take based on guardrail result
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum GuardrailAction {
    /// Allow the request to proceed
    Allow,
    /// Block the request
    Block,
    /// Redact sensitive content and proceed
    Redact,
    /// Log and allow (shadow mode)
    LogOnly,
    /// Transform the content
    Transform,
}

/// Guardrail configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuardrailConfig {
    /// Unique identifier
    pub id: String,
    /// Human-readable name
    pub name: String,
    /// Guardrail type
    pub guardrail_type: GuardrailType,
    /// Whether enabled
    pub enabled: bool,
    /// Action to take on detection
    pub action: GuardrailAction,
    /// Custom configuration parameters
    #[serde(default)]
    pub params: HashMap<String, serde_json::Value>,
    /// Priority (higher = runs first)
    #[serde(default)]
    pub priority: i32,
}

/// Types of built-in guardrails
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GuardrailType {
    /// PII detection
    Pii,
    /// Prompt injection detection
    PromptInjection,
    /// Toxicity detection
    Toxicity,
    /// Profanity filter
    Profanity,
    /// Regex pattern matching
    Regex,
    /// JSON schema validation
    JsonSchema,
    /// Maximum length check
    MaxLength,
    /// Language detection
    Language,
    /// Custom (external webhook)
    Custom,
    // External Guardrails
    /// OpenAI Moderation API
    OpenAiModeration,
    /// Lakera AI - Prompt injection detection
    Lakera,
    /// Azure Content Safety
    AzureContentSafety,
    /// Presidio - PII detection with entity recognition
    Presidio,
}

/// Mode for when to run the guardrail
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum GuardrailMode {
    /// Run before the LLM call
    #[default]
    PreCall,
    /// Run after the LLM call
    PostCall,
    /// Run during streaming
    DuringCall,
}

/// Trait for implementing guardrail checks
#[async_trait]
pub trait Guardrail: Send + Sync {
    /// Get guardrail name
    fn name(&self) -> &str;

    /// Get guardrail type
    fn guardrail_type(&self) -> GuardrailType;

    /// Check input content before sending to LLM
    async fn check_input(
        &self,
        content: &str,
        context: &GuardrailContext,
    ) -> Result<GuardrailResult>;

    /// Check output content from LLM (optional)
    async fn check_output(
        &self,
        content: &str,
        context: &GuardrailContext,
    ) -> Result<GuardrailResult> {
        // Default: same as input check
        self.check_input(content, context).await
    }

    /// Transform content if needed (for Redact/Transform actions)
    async fn transform(&self, content: &str, _context: &GuardrailContext) -> Result<String> {
        Ok(content.to_string())
    }
}

/// Context passed to guardrails
#[derive(Debug, Clone, Default)]
pub struct GuardrailContext {
    /// User ID if authenticated
    pub user_id: Option<String>,
    /// API key ID
    pub api_key_id: Option<String>,
    /// Request model
    pub model: Option<String>,
    /// Request metadata
    pub metadata: HashMap<String, serde_json::Value>,
    /// Whether this is input or output check
    pub is_output: bool,
}

/// Aggregated results from multiple guardrails
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuardrailCheckResult {
    /// Overall pass/fail
    pub passed: bool,
    /// Combined action to take
    pub action: GuardrailAction,
    /// Individual guardrail results
    pub results: Vec<GuardrailResult>,
    /// Total latency
    pub total_latency_ms: u64,
    /// Blocking guardrail name if failed
    pub blocked_by: Option<String>,
}

impl GuardrailCheckResult {
    /// Create a passing result
    pub fn pass() -> Self {
        Self {
            passed: true,
            action: GuardrailAction::Allow,
            results: vec![],
            total_latency_ms: 0,
            blocked_by: None,
        }
    }

    /// Create a blocking result
    pub fn block(guardrail_name: String, message: String) -> Self {
        Self {
            passed: false,
            action: GuardrailAction::Block,
            results: vec![GuardrailResult {
                passed: false,
                guardrail_name: guardrail_name.clone(),
                message: Some(message),
                detections: vec![],
                action: GuardrailAction::Block,
                latency_ms: 0,
            }],
            total_latency_ms: 0,
            blocked_by: Some(guardrail_name),
        }
    }
}
