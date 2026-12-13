//! `ultrallm_regex`: user-supplied patterns. Each match fails the check; with
//! `action: mask` the matches are replaced with `<NAME>` (the pattern's name).
//!
//! ```yaml
//! litellm_params:
//!   guardrail: ultrallm_regex
//!   mode: pre_call
//!   action: mask            # or block (default)
//!   patterns:
//!     - name: AWS_KEY
//!       pattern: "AKIA[0-9A-Z]{16}"
//!     - "internal-[0-9]+"    # a bare string is named REGEX_<index>
//! ```

use anyhow::{anyhow, bail, Result};
use async_trait::async_trait;
use regex::Regex;
use serde_json::Value;
use std::time::Instant;

use super::super::{Detection, Guardrail, GuardrailAction, GuardrailContext, GuardrailResult};

pub struct RegexGuardrail {
    name: String,
    action: GuardrailAction,
    patterns: Vec<(String, Regex)>,
}

impl RegexGuardrail {
    pub fn new(
        name: String,
        action: GuardrailAction,
        patterns: Vec<(String, String)>,
    ) -> Result<Self> {
        if patterns.is_empty() {
            bail!("guardrail {name}: ultrallm_regex needs at least one entry in `patterns`");
        }
        let compiled = patterns
            .into_iter()
            .map(|(n, p)| {
                Regex::new(&p)
                    .map(|r| (n.clone(), r))
                    .map_err(|e| anyhow!("guardrail {name}: pattern {n} does not compile: {e}"))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            name,
            action,
            patterns: compiled,
        })
    }

    /// Parses the `patterns` config value: a list of `{name, pattern}` objects,
    /// `[name, pattern]` pairs or bare pattern strings.
    pub fn parse_patterns(value: Option<&Value>) -> Result<Vec<(String, String)>> {
        let Some(Value::Array(items)) = value else {
            bail!("ultrallm_regex: `patterns` must be a list");
        };
        items
            .iter()
            .enumerate()
            .map(|(i, item)| match item {
                Value::String(p) => Ok((format!("REGEX_{i}"), p.clone())),
                Value::Array(pair) if pair.len() == 2 => Ok((
                    pair[0].as_str().unwrap_or_default().to_string(),
                    pair[1]
                        .as_str()
                        .ok_or_else(|| anyhow!("ultrallm_regex: pattern {i} is not a string"))?
                        .to_string(),
                )),
                Value::Object(o) => Ok((
                    o.get("name")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("REGEX_{i}")),
                    o.get("pattern")
                        .and_then(Value::as_str)
                        .ok_or_else(|| anyhow!("ultrallm_regex: pattern {i} has no `pattern`"))?
                        .to_string(),
                )),
                _ => Err(anyhow!(
                    "ultrallm_regex: pattern {i} has an unsupported shape"
                )),
            })
            .collect()
    }
}

#[async_trait]
impl Guardrail for RegexGuardrail {
    fn name(&self) -> &str {
        &self.name
    }

    fn kind(&self) -> &'static str {
        "ultrallm_regex"
    }

    async fn check_input(&self, content: &str, _: &GuardrailContext) -> Result<GuardrailResult> {
        let start = Instant::now();
        let detections: Vec<Detection> = self
            .patterns
            .iter()
            .flat_map(|(n, re)| {
                re.find_iter(content).map(move |m| Detection {
                    detection_type: n.clone(),
                    matched_text: Some(format!("<{n}>")),
                    position: Some((m.start(), m.end())),
                    confidence: 1.0,
                })
            })
            .collect();
        let ms = start.elapsed().as_millis() as u64;
        if detections.is_empty() {
            return Ok(GuardrailResult::pass(&self.name, ms));
        }
        let mut names: Vec<&str> = detections
            .iter()
            .map(|d| d.detection_type.as_str())
            .collect();
        names.sort();
        names.dedup();
        let msg = format!("Matched pattern(s): {}", names.join(", "));
        Ok(GuardrailResult::fail(
            &self.name,
            self.action.clone(),
            msg,
            detections,
            ms,
        ))
    }

    async fn mask(&self, content: &str, _: &GuardrailContext) -> Result<String> {
        let mut out = content.to_string();
        for (n, re) in &self.patterns {
            out = re.replace_all(&out, format!("<{n}>").as_str()).into_owned();
        }
        Ok(out)
    }

    fn supports_mask(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn matches_and_masks() {
        let pats = RegexGuardrail::parse_patterns(Some(&json!([
            {"name": "AWS_KEY", "pattern": "AKIA[0-9A-Z]{16}"},
            "internal-[0-9]+"
        ])))
        .unwrap();
        let g = RegexGuardrail::new("r".into(), GuardrailAction::Redact, pats).unwrap();
        let ctx = GuardrailContext::default();
        let text = "key AKIAABCDEFGHIJKLMNOP on internal-42";
        assert!(!g.check_input(text, &ctx).await.unwrap().passed);
        assert_eq!(
            g.mask(text, &ctx).await.unwrap(),
            "key <AWS_KEY> on <REGEX_1>"
        );
        assert!(g.check_input("nothing here", &ctx).await.unwrap().passed);
    }

    #[test]
    fn bad_config_rejected() {
        assert!(RegexGuardrail::parse_patterns(None).is_err());
        assert!(RegexGuardrail::new("r".into(), GuardrailAction::Block, vec![]).is_err());
        assert!(RegexGuardrail::new(
            "r".into(),
            GuardrailAction::Block,
            vec![("x".into(), "(".into())]
        )
        .is_err());
    }
}
