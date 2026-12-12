//! Max length guardrail
use anyhow::Result;
use async_trait::async_trait;
use std::time::Instant;

use super::super::{
    Detection, Guardrail, GuardrailAction, GuardrailContext, GuardrailResult, GuardrailType,
};

pub struct MaxLengthGuardrail {
    name: String,
    action: GuardrailAction,
    max_chars: usize,
    max_tokens_estimate: Option<usize>, // Rough token estimate (chars / 4)
}

impl MaxLengthGuardrail {
    pub fn new(name: String, action: GuardrailAction, max_chars: usize) -> Self {
        Self {
            name,
            action,
            max_chars,
            max_tokens_estimate: Some(max_chars / 4),
        }
    }

    pub fn with_token_limit(mut self, max_tokens: usize) -> Self {
        self.max_tokens_estimate = Some(max_tokens);
        self
    }
}

#[async_trait]
impl Guardrail for MaxLengthGuardrail {
    fn name(&self) -> &str {
        &self.name
    }

    fn guardrail_type(&self) -> GuardrailType {
        GuardrailType::MaxLength
    }

    async fn check_input(
        &self,
        content: &str,
        _context: &GuardrailContext,
    ) -> Result<GuardrailResult> {
        let start = Instant::now();
        let char_count = content.chars().count();
        let token_estimate = char_count / 4;

        let mut detections = Vec::new();
        let mut passed = true;

        if char_count > self.max_chars {
            passed = false;
            detections.push(Detection {
                detection_type: "max_chars_exceeded".to_string(),
                matched_text: None,
                position: None,
                confidence: 1.0,
            });
        }

        if let Some(max_tokens) = self.max_tokens_estimate {
            if token_estimate > max_tokens {
                passed = false;
                detections.push(Detection {
                    detection_type: "max_tokens_exceeded".to_string(),
                    matched_text: None,
                    position: None,
                    confidence: 0.8, // Estimate uncertainty
                });
            }
        }

        Ok(GuardrailResult {
            passed,
            guardrail_name: self.name.clone(),
            message: if passed {
                None
            } else {
                Some(format!(
                    "Content length {} exceeds maximum {}",
                    char_count, self.max_chars
                ))
            },
            detections,
            action: if passed {
                GuardrailAction::Allow
            } else {
                self.action.clone()
            },
            latency_ms: start.elapsed().as_millis() as u64,
        })
    }
}
