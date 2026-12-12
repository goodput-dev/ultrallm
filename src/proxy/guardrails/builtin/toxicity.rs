//! Toxicity detection guardrail
use anyhow::Result;
use async_trait::async_trait;
use regex::Regex;
use std::collections::HashSet;
use std::time::Instant;

use super::super::{
    Detection, Guardrail, GuardrailAction, GuardrailContext, GuardrailResult, GuardrailType,
};

pub struct ToxicityGuardrail {
    name: String,
    action: GuardrailAction,
    profanity_list: HashSet<String>,
    toxic_patterns: Vec<Regex>,
}

impl ToxicityGuardrail {
    pub fn new(name: String, action: GuardrailAction) -> Self {
        // Basic profanity list (would be more comprehensive in production)
        let profanity_list: HashSet<String> = [
            // Placeholder - actual list would be more comprehensive
            // These are common patterns that might indicate toxic content
        ]
        .iter()
        .map(|s: &&str| s.to_lowercase())
        .collect();

        let toxic_patterns = vec![
            // Hate speech patterns
            Regex::new(r"(?i)\b(kill|murder|attack)\s+(all|every)\s+\w+").unwrap(),
            // Threat patterns
            Regex::new(r"(?i)i('ll|m\s+going\s+to)\s+(kill|hurt|harm)").unwrap(),
            // Harassment patterns
            Regex::new(r"(?i)you\s+(should|deserve\s+to)\s+(die|kill\s+yourself)").unwrap(),
        ];

        Self {
            name,
            action,
            profanity_list,
            toxic_patterns,
        }
    }
}

#[async_trait]
impl Guardrail for ToxicityGuardrail {
    fn name(&self) -> &str {
        &self.name
    }

    fn guardrail_type(&self) -> GuardrailType {
        GuardrailType::Toxicity
    }

    async fn check_input(
        &self,
        content: &str,
        _context: &GuardrailContext,
    ) -> Result<GuardrailResult> {
        let start = Instant::now();
        let mut detections = Vec::new();
        let content_lower = content.to_lowercase();

        // Check profanity
        for word in content_lower.split_whitespace() {
            if self.profanity_list.contains(word) {
                detections.push(Detection {
                    detection_type: "profanity".to_string(),
                    matched_text: Some("***".to_string()),
                    position: None,
                    confidence: 1.0,
                });
            }
        }

        // Check toxic patterns
        for pattern in &self.toxic_patterns {
            if let Some(mat) = pattern.find(content) {
                detections.push(Detection {
                    detection_type: "toxic_content".to_string(),
                    matched_text: Some("[REDACTED]".to_string()),
                    position: Some((mat.start(), mat.end())),
                    confidence: 0.85,
                });
            }
        }

        let passed = detections.is_empty();

        Ok(GuardrailResult {
            passed,
            guardrail_name: self.name.clone(),
            message: if passed {
                None
            } else {
                Some("Toxic or harmful content detected".to_string())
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
