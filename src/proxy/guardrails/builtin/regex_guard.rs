//! Custom regex pattern guardrail
use anyhow::Result;
use async_trait::async_trait;
use regex::Regex;
use std::time::Instant;

use super::super::{
    Detection, Guardrail, GuardrailAction, GuardrailContext, GuardrailResult, GuardrailType,
};

pub struct RegexGuardrail {
    name: String,
    action: GuardrailAction,
    patterns: Vec<(String, Regex)>, // (pattern_name, regex)
    block_on_match: bool,
}

impl RegexGuardrail {
    pub fn new(
        name: String,
        action: GuardrailAction,
        patterns: Vec<(String, String)>,
        block_on_match: bool,
    ) -> Result<Self> {
        let compiled_patterns: Result<Vec<_>, _> = patterns
            .into_iter()
            .map(|(name, pattern)| Regex::new(&pattern).map(|r| (name, r)))
            .collect();

        Ok(Self {
            name,
            action,
            patterns: compiled_patterns?,
            block_on_match,
        })
    }
}

#[async_trait]
impl Guardrail for RegexGuardrail {
    fn name(&self) -> &str {
        &self.name
    }

    fn guardrail_type(&self) -> GuardrailType {
        GuardrailType::Regex
    }

    async fn check_input(
        &self,
        content: &str,
        _context: &GuardrailContext,
    ) -> Result<GuardrailResult> {
        let start = Instant::now();
        let mut detections = Vec::new();

        for (pattern_name, regex) in &self.patterns {
            for mat in regex.find_iter(content) {
                detections.push(Detection {
                    detection_type: format!("regex_{}", pattern_name),
                    matched_text: Some(mat.as_str().to_string()),
                    position: Some((mat.start(), mat.end())),
                    confidence: 1.0,
                });
            }
        }

        let has_match = !detections.is_empty();
        let passed = if self.block_on_match {
            !has_match
        } else {
            has_match
        };

        Ok(GuardrailResult {
            passed,
            guardrail_name: self.name.clone(),
            message: if passed {
                None
            } else {
                Some(format!(
                    "Regex pattern matched: {} instance(s)",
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
}
