//! Built-in Guardrail Implementations
//!
//! Pre-built guardrails for common safety checks:
//! - PII detection (SSN, credit cards, emails, phone numbers)
//! - Prompt injection detection
//! - Toxicity/profanity filtering
//! - Custom regex pattern matching
//! - Max length enforcement
//! - JSON schema validation

mod json_schema;
mod max_length;
mod pii;
mod prompt_injection;
mod regex_guard;
mod toxicity;

pub use json_schema::JsonSchemaGuardrail;
pub use max_length::MaxLengthGuardrail;
pub use pii::PiiGuardrail;
pub use prompt_injection::PromptInjectionGuardrail;
pub use regex_guard::RegexGuardrail;
pub use toxicity::ToxicityGuardrail;
