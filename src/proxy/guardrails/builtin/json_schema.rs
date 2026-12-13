//! `ultrallm_json_schema`: checks that the text is JSON valid against `schema`.
//! Meant for `post_call`, to enforce structured output.
//!
//! It implements a subset of JSON Schema, checked when the config loads (an
//! unsupported keyword is a config error, never silently ignored):
//! `type` (string or list), `properties`, `required`, `additionalProperties` (bool or
//! schema), `items`, `enum`, `const`, `minLength`, `maxLength`, `pattern`, `minimum`,
//! `maximum`, `minItems`, `maxItems`. Annotation keywords (`$schema`, `$id`, `title`,
//! `description`, `default`, `examples`, `$comment`) are accepted and ignored.
//! `$ref`, `oneOf`/`anyOf`/`allOf`, `format` and the rest are not supported.

use anyhow::{bail, Result};
use async_trait::async_trait;
use regex::Regex;
use serde_json::Value;
use std::time::Instant;

use super::super::{Detection, Guardrail, GuardrailAction, GuardrailContext, GuardrailResult};

const VALIDATION_KEYWORDS: &[&str] = &[
    "type",
    "properties",
    "required",
    "additionalProperties",
    "items",
    "enum",
    "const",
    "minLength",
    "maxLength",
    "pattern",
    "minimum",
    "maximum",
    "minItems",
    "maxItems",
];
const ANNOTATIONS: &[&str] = &[
    "$schema",
    "$id",
    "title",
    "description",
    "default",
    "examples",
    "$comment",
];

/// Checks that a schema only uses supported keywords.
pub fn check_schema_supported(schema: &Value, path: &str) -> Result<()> {
    let Value::Object(obj) = schema else {
        if schema.is_boolean() {
            return Ok(());
        }
        bail!("schema at {path} is not an object");
    };
    for (k, v) in obj {
        if ANNOTATIONS.contains(&k.as_str()) {
            continue;
        }
        if !VALIDATION_KEYWORDS.contains(&k.as_str()) {
            bail!(
                "schema keyword `{k}` at {path} is not supported by ultrallm_json_schema \
                 (supported: {})",
                VALIDATION_KEYWORDS.join(", ")
            );
        }
        match k.as_str() {
            "properties" => {
                let Value::Object(props) = v else {
                    bail!("`properties` at {path} must be an object");
                };
                for (name, sub) in props {
                    check_schema_supported(sub, &format!("{path}/properties/{name}"))?;
                }
            }
            "items" | "additionalProperties" => check_schema_supported(v, &format!("{path}/{k}"))?,
            "pattern" => {
                let p = v.as_str().unwrap_or_default();
                Regex::new(p).map_err(|e| anyhow::anyhow!("bad `pattern` at {path}: {e}"))?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn type_matches(t: &str, v: &Value) -> bool {
    match t {
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "boolean" => v.is_boolean(),
        "null" => v.is_null(),
        "number" => v.is_number(),
        "integer" => {
            v.as_i64().is_some()
                || v.as_u64().is_some()
                || v.as_f64().is_some_and(|f| f.fract() == 0.0)
        }
        _ => false,
    }
}

/// Validates `v` against `schema`; returns the first error.
pub fn validate(schema: &Value, v: &Value, path: &str) -> std::result::Result<(), String> {
    let obj = match schema {
        Value::Bool(true) => return Ok(()),
        Value::Bool(false) => return Err(format!("{path}: no value is allowed")),
        Value::Object(o) => o,
        _ => return Ok(()),
    };
    if let Some(t) = obj.get("type") {
        let ok = match t {
            Value::String(s) => type_matches(s, v),
            Value::Array(ts) => ts
                .iter()
                .filter_map(Value::as_str)
                .any(|s| type_matches(s, v)),
            _ => true,
        };
        if !ok {
            return Err(format!("{path}: expected type {t}"));
        }
    }
    if let Some(Value::Array(options)) = obj.get("enum") {
        if !options.contains(v) {
            return Err(format!("{path}: value is not one of the allowed values"));
        }
    }
    if let Some(c) = obj.get("const") {
        if c != v {
            return Err(format!("{path}: value must be {c}"));
        }
    }
    if let Value::String(s) = v {
        let n = s.chars().count() as u64;
        if obj
            .get("minLength")
            .and_then(Value::as_u64)
            .is_some_and(|m| n < m)
        {
            return Err(format!("{path}: string is shorter than minLength"));
        }
        if obj
            .get("maxLength")
            .and_then(Value::as_u64)
            .is_some_and(|m| n > m)
        {
            return Err(format!("{path}: string is longer than maxLength"));
        }
        if let Some(p) = obj.get("pattern").and_then(Value::as_str) {
            if !Regex::new(p).map(|r| r.is_match(s)).unwrap_or(false) {
                return Err(format!("{path}: string does not match pattern"));
            }
        }
    }
    if let Some(n) = v.as_f64() {
        if obj
            .get("minimum")
            .and_then(Value::as_f64)
            .is_some_and(|m| n < m)
        {
            return Err(format!("{path}: number is below minimum"));
        }
        if obj
            .get("maximum")
            .and_then(Value::as_f64)
            .is_some_and(|m| n > m)
        {
            return Err(format!("{path}: number is above maximum"));
        }
    }
    if let Value::Array(items) = v {
        let n = items.len() as u64;
        if obj
            .get("minItems")
            .and_then(Value::as_u64)
            .is_some_and(|m| n < m)
        {
            return Err(format!("{path}: fewer than minItems items"));
        }
        if obj
            .get("maxItems")
            .and_then(Value::as_u64)
            .is_some_and(|m| n > m)
        {
            return Err(format!("{path}: more than maxItems items"));
        }
        if let Some(item_schema) = obj.get("items") {
            for (i, item) in items.iter().enumerate() {
                validate(item_schema, item, &format!("{path}/{i}"))?;
            }
        }
    }
    if let Value::Object(map) = v {
        if let Some(Value::Array(req)) = obj.get("required") {
            for r in req.iter().filter_map(Value::as_str) {
                if !map.contains_key(r) {
                    return Err(format!("{path}: missing required property `{r}`"));
                }
            }
        }
        let props = obj.get("properties").and_then(Value::as_object);
        for (k, val) in map {
            match props.and_then(|p| p.get(k)) {
                Some(sub) => validate(sub, val, &format!("{path}/{k}"))?,
                None => {
                    if let Some(extra) = obj.get("additionalProperties") {
                        validate(extra, val, &format!("{path}/{k}"))
                            .map_err(|_| format!("{path}: property `{k}` is not allowed"))?;
                    }
                }
            }
        }
    }
    Ok(())
}

pub struct JsonSchemaGuardrail {
    name: String,
    action: GuardrailAction,
    schema: Value,
}

impl JsonSchemaGuardrail {
    pub fn new(name: String, action: GuardrailAction, schema: Value) -> Result<Self> {
        if schema.is_null() {
            bail!("guardrail {name}: ultrallm_json_schema needs a `schema`");
        }
        check_schema_supported(&schema, "#")
            .map_err(|e| anyhow::anyhow!("guardrail {name}: {e}"))?;
        Ok(Self {
            name,
            action,
            schema,
        })
    }
}

/// Strips a surrounding Markdown code fence (```json ... ```), which models often add.
fn strip_fence(s: &str) -> &str {
    let t = s.trim();
    if let Some(rest) = t.strip_prefix("```") {
        let rest = rest.trim_start_matches(|c: char| c.is_ascii_alphanumeric());
        if let Some(body) = rest.trim_end().strip_suffix("```") {
            return body.trim();
        }
    }
    t
}

#[async_trait]
impl Guardrail for JsonSchemaGuardrail {
    fn name(&self) -> &str {
        &self.name
    }

    fn kind(&self) -> &'static str {
        "ultrallm_json_schema"
    }

    async fn check_input(&self, content: &str, _: &GuardrailContext) -> Result<GuardrailResult> {
        let start = Instant::now();
        let outcome = serde_json::from_str::<Value>(strip_fence(content))
            .map_err(|e| format!("not valid JSON: {e}"))
            .and_then(|v| validate(&self.schema, &v, "#"));
        let ms = start.elapsed().as_millis() as u64;
        match outcome {
            Ok(()) => Ok(GuardrailResult::pass(&self.name, ms)),
            Err(e) => Ok(GuardrailResult::fail(
                &self.name,
                self.action.clone(),
                format!("JSON schema validation failed: {e}"),
                vec![Detection {
                    detection_type: "json_schema".into(),
                    matched_text: None,
                    position: None,
                    confidence: 1.0,
                }],
                ms,
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn schema() -> Value {
        json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "type": "object",
            "required": ["name", "age"],
            "additionalProperties": false,
            "properties": {
                "name": {"type": "string", "minLength": 1},
                "age": {"type": "integer", "minimum": 0},
                "tags": {"type": "array", "items": {"enum": ["a", "b"]}, "maxItems": 2}
            }
        })
    }

    #[tokio::test]
    async fn validates_against_schema() {
        let g = JsonSchemaGuardrail::new("j".into(), GuardrailAction::Block, schema()).unwrap();
        let ctx = GuardrailContext::default();
        let ok = |s: &'static str| {
            let g = &g;
            let ctx = &ctx;
            async move { g.check_input(s, ctx).await.unwrap().passed }
        };
        assert!(ok(r#"{"name": "x", "age": 3, "tags": ["a"]}"#).await);
        assert!(ok("```json\n{\"name\": \"x\", \"age\": 3}\n```").await);
        assert!(!ok(r#"{"name": "x"}"#).await); // missing age
        assert!(!ok(r#"{"name": "x", "age": -1}"#).await);
        assert!(!ok(r#"{"name": "x", "age": 1.5}"#).await);
        assert!(!ok(r#"{"name": "x", "age": 1, "extra": 1}"#).await);
        assert!(!ok(r#"{"name": "x", "age": 1, "tags": ["c"]}"#).await);
        assert!(!ok("not json").await);
    }

    #[test]
    fn unsupported_keywords_rejected() {
        assert!(JsonSchemaGuardrail::new(
            "j".into(),
            GuardrailAction::Block,
            json!({"oneOf": [{"type": "string"}]})
        )
        .is_err());
        assert!(JsonSchemaGuardrail::new(
            "j".into(),
            GuardrailAction::Block,
            json!({"properties": {"a": {"$ref": "#/x"}}})
        )
        .is_err());
        assert!(JsonSchemaGuardrail::new("j".into(), GuardrailAction::Block, Value::Null).is_err());
    }
}
