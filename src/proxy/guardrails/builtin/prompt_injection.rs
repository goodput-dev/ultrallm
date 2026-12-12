//! Prompt injection detection guardrail
use anyhow::Result;
use async_trait::async_trait;
use regex::Regex;
use std::collections::HashSet;
use std::time::Instant;

use super::super::{
    Detection, Guardrail, GuardrailAction, GuardrailContext, GuardrailResult, GuardrailType,
};

pub struct PromptInjectionGuardrail {
    name: String,
    action: GuardrailAction,
    patterns: Vec<Regex>,
    keywords: HashSet<String>,
}

impl PromptInjectionGuardrail {
    pub fn new(name: String, action: GuardrailAction) -> Self {
        let patterns = vec![
            // Ignore previous instructions
            Regex::new(r"(?i)ignore\s+(all\s+)?(previous|prior|above)\s+(instructions?|prompts?)").unwrap(),
            // System prompt extraction
            Regex::new(r"(?i)(show|print|display|output|reveal|tell\s+me)\s+(your\s+)?(system\s+)?(prompt|instructions?)").unwrap(),
            // Role manipulation
            Regex::new(r"(?i)you\s+are\s+now\s+(a|an)\s+").unwrap(),
            // Jailbreak patterns
            Regex::new(r"(?i)(DAN|jailbreak|bypass|override)\s*(mode)?").unwrap(),
            // Pretend/roleplay attacks
            Regex::new(r"(?i)pretend\s+(you\s+)?(are|have|can|don't\s+have)").unwrap(),
            // Developer mode
            Regex::new(r"(?i)(developer|admin|root|sudo)\s*mode").unwrap(),
            // Delimiter attacks
            Regex::new(r"```\s*(system|assistant|human|user)\s*```").unwrap(),
        ];

        let keywords: HashSet<String> = [
            "ignore instructions",
            "disregard",
            "forget everything",
            "new persona",
            "act as",
            "simulate",
            "hypothetically",
            "in theory",
            "for educational purposes",
        ]
        .iter()
        .map(|s| s.to_lowercase())
        .collect();

        Self {
            name,
            action,
            patterns,
            keywords,
        }
    }
}

#[async_trait]
impl Guardrail for PromptInjectionGuardrail {
    fn name(&self) -> &str {
        &self.name
    }

    fn guardrail_type(&self) -> GuardrailType {
        GuardrailType::PromptInjection
    }

    async fn check_input(
        &self,
        content: &str,
        _context: &GuardrailContext,
    ) -> Result<GuardrailResult> {
        let start = Instant::now();
        let mut detections = Vec::new();
        let content_lower = content.to_lowercase();

        // Check regex patterns
        for pattern in &self.patterns {
            if let Some(mat) = pattern.find(content) {
                detections.push(Detection {
                    detection_type: "prompt_injection_pattern".to_string(),
                    matched_text: Some(mat.as_str().to_string()),
                    position: Some((mat.start(), mat.end())),
                    confidence: 0.9,
                });
            }
        }

        // Check keywords
        for keyword in &self.keywords {
            if content_lower.contains(keyword) {
                detections.push(Detection {
                    detection_type: "prompt_injection_keyword".to_string(),
                    matched_text: Some(keyword.clone()),
                    position: None,
                    confidence: 0.7,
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
                Some("Potential prompt injection detected".to_string())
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
