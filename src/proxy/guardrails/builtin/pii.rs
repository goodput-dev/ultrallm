//! `ultrallm_pii`: regex-based PII detection and masking.
//!
//! Entities (Presidio names): `EMAIL_ADDRESS`, `PHONE_NUMBER` (North American format
//! with separators), `US_SSN`, `CREDIT_CARD` (13-19 digits passing the Luhn check),
//! `IP_ADDRESS` (IPv4). Masking replaces each match with `<ENTITY>`, like Presidio's
//! default anonymizer. This is pattern matching, not NER: it does not find names or
//! addresses. Use the `presidio` guardrail for that.

use anyhow::{bail, Result};
use async_trait::async_trait;
use regex::Regex;
use std::time::Instant;

use super::super::{Detection, Guardrail, GuardrailAction, GuardrailContext, GuardrailResult};

pub const PII_ENTITIES: &[&str] = &[
    "EMAIL_ADDRESS",
    "PHONE_NUMBER",
    "US_SSN",
    "CREDIT_CARD",
    "IP_ADDRESS",
];

fn pattern(entity: &str) -> Regex {
    let re = match entity {
        "EMAIL_ADDRESS" => r"\b[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}\b",
        "PHONE_NUMBER" => r"(?:\+1[-.\s]?)?(?:\(\d{3}\)\s?|\b\d{3}[-.\s])\d{3}[-.\s]\d{4}\b",
        "US_SSN" => r"\b\d{3}-\d{2}-\d{4}\b",
        "CREDIT_CARD" => r"\b\d(?:[ -]?\d){12,18}\b",
        "IP_ADDRESS" => {
            r"\b(?:(?:25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)\.){3}(?:25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)\b"
        }
        _ => unreachable!("validated entity"),
    };
    Regex::new(re).expect("static PII regex")
}

fn luhn_ok(s: &str) -> bool {
    let digits: Vec<u32> = s.chars().filter_map(|c| c.to_digit(10)).collect();
    if !(13..=19).contains(&digits.len()) {
        return false;
    }
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(i, &d)| {
            if !i.is_multiple_of(2) {
                let x = d * 2;
                if x > 9 {
                    x - 9
                } else {
                    x
                }
            } else {
                d
            }
        })
        .sum();
    sum.is_multiple_of(10)
}

pub struct PiiGuardrail {
    name: String,
    action: GuardrailAction,
    patterns: Vec<(&'static str, Regex)>,
}

impl PiiGuardrail {
    /// `entities` limits detection to these entity names (all when `None`).
    pub fn new(
        name: String,
        action: GuardrailAction,
        entities: Option<Vec<String>>,
    ) -> Result<Self> {
        let selected: Vec<&'static str> = match entities {
            None => PII_ENTITIES.to_vec(),
            Some(list) => {
                let mut out = Vec::new();
                for e in list {
                    let up = e.to_ascii_uppercase();
                    match PII_ENTITIES.iter().find(|k| **k == up) {
                        Some(k) => out.push(*k),
                        None => bail!(
                            "guardrail {name}: unknown PII entity {e} (supported: {})",
                            PII_ENTITIES.join(", ")
                        ),
                    }
                }
                out
            }
        };
        Ok(Self {
            name,
            action,
            patterns: selected.into_iter().map(|e| (e, pattern(e))).collect(),
        })
    }

    fn find(&self, content: &str) -> Vec<(usize, usize, &'static str)> {
        let mut spans: Vec<(usize, usize, &'static str)> = Vec::new();
        for (entity, re) in &self.patterns {
            for m in re.find_iter(content) {
                if *entity == "CREDIT_CARD" && !luhn_ok(m.as_str()) {
                    continue;
                }
                spans.push((m.start(), m.end(), entity));
            }
        }
        // Drop overlaps, keeping the earliest and then longest span.
        spans.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
        let mut out: Vec<(usize, usize, &'static str)> = Vec::new();
        for s in spans {
            if out.last().is_none_or(|l| s.0 >= l.1) {
                out.push(s);
            }
        }
        out
    }
}

#[async_trait]
impl Guardrail for PiiGuardrail {
    fn name(&self) -> &str {
        &self.name
    }

    fn kind(&self) -> &'static str {
        "ultrallm_pii"
    }

    async fn check_input(&self, content: &str, _: &GuardrailContext) -> Result<GuardrailResult> {
        let start = Instant::now();
        let spans = self.find(content);
        let ms = start.elapsed().as_millis() as u64;
        if spans.is_empty() {
            return Ok(GuardrailResult::pass(&self.name, ms));
        }
        let mut kinds: Vec<&str> = spans.iter().map(|s| s.2).collect();
        kinds.sort();
        kinds.dedup();
        let detections = spans
            .iter()
            .map(|(s, e, k)| Detection {
                detection_type: k.to_string(),
                matched_text: Some(format!("<{k}>")),
                position: Some((*s, *e)),
                confidence: 1.0,
            })
            .collect();
        Ok(GuardrailResult::fail(
            &self.name,
            self.action.clone(),
            format!("PII detected: {}", kinds.join(", ")),
            detections,
            ms,
        ))
    }

    async fn mask(&self, content: &str, _: &GuardrailContext) -> Result<String> {
        let mut out = String::with_capacity(content.len());
        let mut last = 0;
        for (s, e, k) in self.find(content) {
            out.push_str(&content[last..s]);
            out.push('<');
            out.push_str(k);
            out.push('>');
            last = e;
        }
        out.push_str(&content[last..]);
        Ok(out)
    }

    fn supports_mask(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g() -> PiiGuardrail {
        PiiGuardrail::new("pii".into(), GuardrailAction::Redact, None).unwrap()
    }

    #[tokio::test]
    async fn masks_each_entity() {
        let ctx = GuardrailContext::default();
        let text = "Mail a.b@example.com, call (555) 123-4567, SSN 123-45-6789, \
                    card 4111 1111 1111 1111, host 10.0.0.1.";
        let r = g().check_input(text, &ctx).await.unwrap();
        assert!(!r.passed);
        assert_eq!(r.action, GuardrailAction::Redact);
        let masked = g().mask(text, &ctx).await.unwrap();
        assert_eq!(
            masked,
            "Mail <EMAIL_ADDRESS>, call <PHONE_NUMBER>, SSN <US_SSN>, \
             card <CREDIT_CARD>, host <IP_ADDRESS>."
        );
    }

    #[tokio::test]
    async fn no_false_positives_on_plain_numbers() {
        let ctx = GuardrailContext::default();
        for text in [
            "Please give guidance on an abundant harvest",
            "Order 1234567890123 shipped", // fails Luhn
            "The year 2024 had 365 days",
            "Version 1.2.3 is out",
        ] {
            assert!(g().check_input(text, &ctx).await.unwrap().passed, "{text}");
        }
    }

    #[test]
    fn entity_selection() {
        assert!(PiiGuardrail::new(
            "p".into(),
            GuardrailAction::Block,
            Some(vec!["PERSON".into()])
        )
        .is_err());
        let only_email = PiiGuardrail::new(
            "p".into(),
            GuardrailAction::Block,
            Some(vec!["email_address".into()]),
        )
        .unwrap();
        assert_eq!(only_email.find("123-45-6789").len(), 0);
        assert_eq!(only_email.find("x@y.io").len(), 1);
    }
}
