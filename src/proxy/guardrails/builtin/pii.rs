//! PII detection guardrail
use anyhow::Result;
use async_trait::async_trait;
use regex::Regex;
use std::time::Instant;

use super::super::{
    Detection, Guardrail, GuardrailAction, GuardrailContext, GuardrailResult, GuardrailType,
};

/// PII (Personally Identifiable Information) Detection Guardrail
pub struct PiiGuardrail {
    name: String,
    action: GuardrailAction,
    // Patterns for different PII types
    ssn_pattern: Regex,
    credit_card_pattern: Regex,
    email_pattern: Regex,
    phone_pattern: Regex,
    ip_address_pattern: Regex,
}

impl PiiGuardrail {
    pub fn new(name: String, action: GuardrailAction) -> Self {
        Self {
            name,
            action,
            // US Social Security Number
            ssn_pattern: Regex::new(r"\b\d{3}-\d{2}-\d{4}\b").unwrap(),
            // Credit card (simplified - major cards)
            credit_card_pattern: Regex::new(
                r"\b(?:4[0-9]{12}(?:[0-9]{3})?|5[1-5][0-9]{14}|3[47][0-9]{13}|6(?:011|5[0-9]{2})[0-9]{12})\b"
            ).unwrap(),
            // Email address
            email_pattern: Regex::new(r"\b[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Z|a-z]{2,}\b").unwrap(),
            // Phone numbers (US format)
            phone_pattern: Regex::new(r"\b(?:\+1[-.\s]?)?\(?[0-9]{3}\)?[-.\s]?[0-9]{3}[-.\s]?[0-9]{4}\b").unwrap(),
            // IP addresses
            ip_address_pattern: Regex::new(r"\b(?:(?:25[0-5]|2[0-4][0-9]|[01]?[0-9][0-9]?)\.){3}(?:25[0-5]|2[0-4][0-9]|[01]?[0-9][0-9]?)\b").unwrap(),
        }
    }

    fn detect_pii(&self, content: &str) -> Vec<Detection> {
        let mut detections = Vec::new();

        // Check SSN
        for mat in self.ssn_pattern.find_iter(content) {
            detections.push(Detection {
                detection_type: "ssn".to_string(),
                matched_text: Some("***-**-****".to_string()), // Redacted
                position: Some((mat.start(), mat.end())),
                confidence: 1.0,
            });
        }

        // Check credit cards
        for mat in self.credit_card_pattern.find_iter(content) {
            detections.push(Detection {
                detection_type: "credit_card".to_string(),
                matched_text: Some("****-****-****-****".to_string()),
                position: Some((mat.start(), mat.end())),
                confidence: 0.95,
            });
        }

        // Check emails
        for mat in self.email_pattern.find_iter(content) {
            detections.push(Detection {
                detection_type: "email".to_string(),
                matched_text: Some("***@***.***".to_string()),
                position: Some((mat.start(), mat.end())),
                confidence: 1.0,
            });
        }

        // Check phone numbers
        for mat in self.phone_pattern.find_iter(content) {
            detections.push(Detection {
                detection_type: "phone".to_string(),
                matched_text: Some("(***) ***-****".to_string()),
                position: Some((mat.start(), mat.end())),
                confidence: 0.9,
            });
        }

        // Check IP addresses
        for mat in self.ip_address_pattern.find_iter(content) {
            detections.push(Detection {
                detection_type: "ip_address".to_string(),
                matched_text: Some("***.***.***.***".to_string()),
                position: Some((mat.start(), mat.end())),
                confidence: 1.0,
            });
        }

        detections
    }
}

#[async_trait]
impl Guardrail for PiiGuardrail {
    fn name(&self) -> &str {
        &self.name
    }

    fn guardrail_type(&self) -> GuardrailType {
        GuardrailType::Pii
    }

    async fn check_input(
        &self,
        content: &str,
        _context: &GuardrailContext,
    ) -> Result<GuardrailResult> {
        let start = Instant::now();
        let detections = self.detect_pii(content);
        let passed = detections.is_empty();

        Ok(GuardrailResult {
            passed,
            guardrail_name: self.name.clone(),
            message: if passed {
                None
            } else {
                Some(format!(
                    "PII detected: {} instance(s) of sensitive information",
                    detections.len()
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

    async fn transform(&self, content: &str, _context: &GuardrailContext) -> Result<String> {
        let mut result = content.to_string();

        // Redact SSNs
        result = self
            .ssn_pattern
            .replace_all(&result, "[SSN REDACTED]")
            .to_string();
        // Redact credit cards
        result = self
            .credit_card_pattern
            .replace_all(&result, "[CC REDACTED]")
            .to_string();
        // Redact emails
        result = self
            .email_pattern
            .replace_all(&result, "[EMAIL REDACTED]")
            .to_string();
        // Redact phones
        result = self
            .phone_pattern
            .replace_all(&result, "[PHONE REDACTED]")
            .to_string();
        // Redact IPs
        result = self
            .ip_address_pattern
            .replace_all(&result, "[IP REDACTED]")
            .to_string();

        Ok(result)
    }
}
