//! `ultrallm_max_length`: fails when the checked text is longer than `max_chars`
//! characters (Unicode scalar values, summed over all text segments of the request).

use anyhow::Result;
use async_trait::async_trait;
use std::time::Instant;

use super::super::{Detection, Guardrail, GuardrailAction, GuardrailContext, GuardrailResult};

pub struct MaxLengthGuardrail {
    name: String,
    action: GuardrailAction,
    max_chars: usize,
}

impl MaxLengthGuardrail {
    pub fn new(name: String, action: GuardrailAction, max_chars: usize) -> Self {
        Self {
            name,
            action,
            max_chars,
        }
    }
}

#[async_trait]
impl Guardrail for MaxLengthGuardrail {
    fn name(&self) -> &str {
        &self.name
    }

    fn kind(&self) -> &'static str {
        "ultrallm_max_length"
    }

    async fn check_input(&self, content: &str, _: &GuardrailContext) -> Result<GuardrailResult> {
        let start = Instant::now();
        let len = content.chars().count();
        let ms = start.elapsed().as_millis() as u64;
        if len <= self.max_chars {
            return Ok(GuardrailResult::pass(&self.name, ms));
        }
        Ok(GuardrailResult::fail(
            &self.name,
            self.action.clone(),
            format!(
                "Content length {len} exceeds the limit of {} characters",
                self.max_chars
            ),
            vec![Detection {
                detection_type: "max_length".into(),
                matched_text: None,
                position: None,
                confidence: 1.0,
            }],
            ms,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn limit() {
        let g = MaxLengthGuardrail::new("m".into(), GuardrailAction::Block, 5);
        let ctx = GuardrailContext::default();
        assert!(g.check_input("héllo", &ctx).await.unwrap().passed);
        assert!(!g.check_input("héllo!", &ctx).await.unwrap().passed);
    }
}
