//! Guardrails, configured from the top-level `guardrails:` list (LiteLLM format).
//!
//! Nothing runs unless it is configured. Each configured guardrail has a name, a type
//! (`litellm_params.guardrail`), one or more modes (`pre_call`, `during_call`,
//! `post_call`, `logging_only`) and `default_on`. A guardrail with `default_on: false`
//! runs only when a request names it in `guardrails: [...]` (request body or
//! `metadata.guardrails`). See docs/GUARDRAILS.md.
//!
//! Built-in types: `ultrallm_pii`, `ultrallm_prompt_injection`, `ultrallm_max_length`,
//! `ultrallm_regex`, `ultrallm_json_schema`. Vendor types: `presidio`, `lakera_v2`
//! (alias `lakera`), `openai_moderation`, `azure/text_moderations` (alias
//! `azure_content_safety`).

use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

pub mod builtin;
pub mod external;
pub mod manager;
pub mod text;

pub use builtin::*;
pub use external::*;
pub use manager::{GuardrailBlocked, GuardrailManager, GuardrailSummary};

/// Result of one guardrail check.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuardrailResult {
    /// Whether the content passed.
    pub passed: bool,
    /// Name of the guardrail.
    pub guardrail_name: String,
    /// Why it failed.
    pub message: Option<String>,
    /// What was found.
    pub detections: Vec<Detection>,
    /// What to do: `Allow` when passed, otherwise the guardrail's configured action.
    pub action: GuardrailAction,
    /// Time taken in milliseconds.
    pub latency_ms: u64,
}

impl GuardrailResult {
    /// A passing result.
    pub fn pass(name: &str, latency_ms: u64) -> Self {
        Self {
            passed: true,
            guardrail_name: name.to_string(),
            message: None,
            detections: vec![],
            action: GuardrailAction::Allow,
            latency_ms,
        }
    }

    /// A failing result with the given action.
    pub fn fail(
        name: &str,
        action: GuardrailAction,
        message: impl Into<String>,
        detections: Vec<Detection>,
        latency_ms: u64,
    ) -> Self {
        Self {
            passed: false,
            guardrail_name: name.to_string(),
            message: Some(message.into()),
            detections,
            action,
            latency_ms,
        }
    }
}

/// One finding.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Detection {
    /// Type, e.g. `EMAIL_ADDRESS`, `prompt_injection`, `hate`.
    pub detection_type: String,
    /// The matched text, masked for PII.
    pub matched_text: Option<String>,
    /// Byte span in the checked text.
    pub position: Option<(usize, usize)>,
    /// Confidence or score (0.0 - 1.0).
    pub confidence: f64,
}

/// What a failing guardrail does.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GuardrailAction {
    /// Let the content through.
    Allow,
    /// Reject the request (HTTP 400).
    Block,
    /// Mask the offending spans and continue (the masked text is what goes upstream).
    #[serde(alias = "mask")]
    Redact,
    /// Record the verdict and continue.
    #[serde(alias = "log", alias = "log_only")]
    LogOnly,
}

impl GuardrailAction {
    /// Parses `block`, `mask`/`redact`, `log`/`log_only`/`logging_only`, `allow`.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "block" => Some(Self::Block),
            "mask" | "redact" => Some(Self::Redact),
            "log" | "log_only" | "logging_only" => Some(Self::LogOnly),
            "allow" => Some(Self::Allow),
            _ => None,
        }
    }
}

/// When a guardrail runs (LiteLLM `mode`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum GuardrailMode {
    /// On the input, before the provider call. Can block or mask.
    PreCall,
    /// On the input, in parallel with the provider call. Can block (the provider
    /// response is discarded), cannot mask.
    DuringCall,
    /// On the (non-streaming) response. Can block or mask.
    PostCall,
    /// On input and output after the response is sent. Never blocks; logs the verdict.
    LoggingOnly,
}

impl GuardrailMode {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "pre_call" => Some(Self::PreCall),
            "during_call" => Some(Self::DuringCall),
            "post_call" => Some(Self::PostCall),
            "logging_only" => Some(Self::LoggingOnly),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::PreCall => "pre_call",
            Self::DuringCall => "during_call",
            Self::PostCall => "post_call",
            Self::LoggingOnly => "logging_only",
        }
    }
}

/// A guardrail implementation.
#[async_trait]
pub trait Guardrail: Send + Sync {
    /// The configured name (`guardrail_name`).
    fn name(&self) -> &str;

    /// The type (`litellm_params.guardrail`), e.g. `ultrallm_pii`, `presidio`.
    fn kind(&self) -> &'static str;

    /// Checks input text (prompts).
    async fn check_input(
        &self,
        content: &str,
        context: &GuardrailContext,
    ) -> Result<GuardrailResult>;

    /// Checks output text (responses). Defaults to the input check.
    async fn check_output(
        &self,
        content: &str,
        context: &GuardrailContext,
    ) -> Result<GuardrailResult> {
        self.check_input(content, context).await
    }

    /// Masks offending spans in one piece of text. Called once per text segment when
    /// a check returns [`GuardrailAction::Redact`]. The default returns the text as is.
    async fn mask(&self, content: &str, _context: &GuardrailContext) -> Result<String> {
        Ok(content.to_string())
    }

    /// Whether [`Guardrail::mask`] does anything (used to validate `action: mask`).
    fn supports_mask(&self) -> bool {
        false
    }
}

/// Context passed to guardrails.
#[derive(Debug, Clone, Default)]
pub struct GuardrailContext {
    pub user_id: Option<String>,
    pub api_key_id: Option<String>,
    pub model: Option<String>,
    pub metadata: HashMap<String, Value>,
    /// Whether this is an output (response) check.
    pub is_output: bool,
}

/// Aggregated result of running several guardrails.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuardrailCheckResult {
    pub passed: bool,
    pub action: GuardrailAction,
    pub results: Vec<GuardrailResult>,
    pub total_latency_ms: u64,
    pub blocked_by: Option<String>,
}

impl GuardrailCheckResult {
    pub fn pass() -> Self {
        Self {
            passed: true,
            action: GuardrailAction::Allow,
            results: vec![],
            total_latency_ms: 0,
            blocked_by: None,
        }
    }
}
