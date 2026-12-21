//! Request tags and tag-based routing, with LiteLLM's semantics
//! (<https://docs.litellm.ai/docs/proxy/tag_routing>, read 2026-12-19).
//!
//! A client sends tags in the body (`tags` or `metadata.tags`) or in the
//! `x-litellm-tags` / `x-ultrallm-tags` header (comma-separated). With
//! `router_settings.enable_tag_filtering: true` they choose among the deployments of a
//! model group:
//!
//! - a plain tag (`free`) keeps the deployments carrying it; with several plain tags a
//!   deployment needs any one of them (all of them when `tag_filtering_match_any: false`);
//! - `&tag` is required: deployments without it are dropped;
//! - `!tag` is negated: deployments carrying it are dropped;
//! - when no deployment carries a plain tag, the deployments tagged `default` serve the
//!   request; when there are none, the request fails;
//! - untagged requests go to the `default`-tagged deployments if there are any, else to
//!   all deployments.

use axum::http::HeaderMap;
use serde_json::Value;

use crate::proxy::config::ModelConfig;

/// Headers a client may send tags in, comma-separated.
pub const TAG_HEADERS: &[&str] = &["x-ultrallm-tags", "x-litellm-tags"];

/// The request's tags: body `tags`, body `metadata.tags` and the tag headers, in that
/// order, trimmed and without duplicates. A tag value may be a list of strings or one
/// comma-separated string.
pub fn request_tags(headers: &HeaderMap, body: &Value) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    let mut push = |raw: &str| {
        for t in raw.split(',') {
            let t = t.trim();
            if !t.is_empty() && !tags.iter().any(|x| x == t) {
                tags.push(t.to_string());
            }
        }
    };
    let from_value = |v: Option<&Value>, push: &mut dyn FnMut(&str)| match v {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).for_each(push),
        Some(Value::String(s)) => push(s),
        _ => {}
    };
    from_value(body.get("tags"), &mut push);
    from_value(body.get("metadata").and_then(|m| m.get("tags")), &mut push);
    for name in TAG_HEADERS {
        for value in headers.get_all(*name) {
            if let Ok(s) = value.to_str() {
                push(s);
            }
        }
    }
    tags
}

/// Why tag routing left no deployment for a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoTaggedDeployment(pub String);

/// Choose the deployments of one model group for a request's tags (see the module docs).
pub fn filter_by_tags(
    deployments: Vec<ModelConfig>,
    request_tags: &[String],
    match_any: bool,
) -> Result<Vec<ModelConfig>, NoTaggedDeployment> {
    let carries = |d: &ModelConfig, tag: &str| {
        d.tags
            .as_ref()
            .is_some_and(|tags| tags.iter().any(|t| t == tag))
    };
    let mut plain = Vec::new();
    let mut required = Vec::new();
    let mut negated = Vec::new();
    for t in request_tags {
        if let Some(rest) = t.strip_prefix('!') {
            negated.push(rest);
        } else if let Some(rest) = t.strip_prefix('&') {
            required.push(rest);
        } else {
            plain.push(t.as_str());
        }
    }

    let pool: Vec<ModelConfig> = deployments
        .into_iter()
        .filter(|d| !negated.iter().any(|t| carries(d, t)))
        .filter(|d| required.iter().all(|t| carries(d, t)))
        .collect();
    if pool.is_empty() {
        return Err(NoTaggedDeployment(format!(
            "no_deployments_with_tag_routing: no deployment satisfies tags {request_tags:?}"
        )));
    }

    let defaults = || -> Vec<ModelConfig> {
        pool.iter()
            .filter(|d| carries(d, "default"))
            .cloned()
            .collect()
    };

    if plain.is_empty() {
        // Untagged (or only `&`/`!` constraints): the default pool, else everything left.
        if !required.is_empty() {
            return Ok(pool);
        }
        let d = defaults();
        return Ok(if d.is_empty() { pool } else { d });
    }

    let matched: Vec<ModelConfig> = pool
        .iter()
        .filter(|d| {
            if match_any {
                plain.iter().any(|t| carries(d, t))
            } else {
                plain.iter().all(|t| carries(d, t))
            }
        })
        .cloned()
        .collect();
    if !matched.is_empty() {
        return Ok(matched);
    }
    let d = defaults();
    if !d.is_empty() {
        return Ok(d);
    }
    Err(NoTaggedDeployment(format!(
        "no_deployments_with_tag_routing: no deployment is tagged {plain:?} and none is \
         tagged \"default\""
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxy::config::{LiteLLMParams, ModelInfo};
    use serde_json::json;

    fn d(id: &str, tags: &[&str]) -> ModelConfig {
        ModelConfig {
            model_name: "gpt".into(),
            litellm_params: LiteLLMParams {
                model: "openai/gpt-4o".into(),
                ..Default::default()
            },
            model_info: Some(ModelInfo {
                id: Some(id.into()),
                ..Default::default()
            }),
            rpm: None,
            tpm: None,
            tags: (!tags.is_empty()).then(|| tags.iter().map(|t| t.to_string()).collect()),
        }
    }

    fn ids(r: Result<Vec<ModelConfig>, NoTaggedDeployment>) -> Vec<String> {
        r.expect("deployments")
            .iter()
            .map(|d| d.model_info.as_ref().unwrap().id.clone().unwrap())
            .collect()
    }

    fn tags(t: &[&str]) -> Vec<String> {
        t.iter().map(|s| s.to_string()).collect()
    }

    fn pool() -> Vec<ModelConfig> {
        vec![
            d("free", &["free"]),
            d("paid", &["paid", "provider:anthropic"]),
            d("dflt", &["default"]),
            d("plain", &[]),
        ]
    }

    #[test]
    fn tags_come_from_body_metadata_and_headers() {
        let mut headers = HeaderMap::new();
        headers.insert("x-litellm-tags", "free, team-a".parse().unwrap());
        headers.insert("x-ultrallm-tags", "&reasoning".parse().unwrap());
        let body = json!({"tags": ["free", "batch"], "metadata": {"tags": "eu"}});
        assert_eq!(
            request_tags(&headers, &body),
            tags(&["free", "batch", "eu", "&reasoning", "team-a"])
        );
        assert!(request_tags(&HeaderMap::new(), &json!({})).is_empty());
    }

    #[test]
    fn plain_tags_match_any_then_default_then_error() {
        assert_eq!(
            ids(filter_by_tags(pool(), &tags(&["free"]), true)),
            ["free"]
        );
        assert_eq!(
            ids(filter_by_tags(pool(), &tags(&["free", "paid"]), true)),
            ["free", "paid"]
        );
        assert_eq!(
            ids(filter_by_tags(pool(), &tags(&["nope"]), true)),
            ["dflt"]
        );
        let no_default: Vec<_> = pool()
            .into_iter()
            .filter(|d| d.tags.as_ref().is_none_or(|t| t[0] != "default"))
            .collect();
        let err = filter_by_tags(no_default, &tags(&["nope"]), true).unwrap_err();
        assert!(err.0.starts_with("no_deployments_with_tag_routing"));
    }

    #[test]
    fn match_all_when_match_any_is_off() {
        assert_eq!(
            ids(filter_by_tags(
                pool(),
                &tags(&["paid", "provider:anthropic"]),
                false
            )),
            ["paid"]
        );
        assert_eq!(
            ids(filter_by_tags(pool(), &tags(&["paid", "free"]), false)),
            ["dflt"]
        );
    }

    #[test]
    fn untagged_requests_use_the_default_pool_else_all() {
        assert_eq!(ids(filter_by_tags(pool(), &[], true)), ["dflt"]);
        let no_default = vec![d("a", &["free"]), d("b", &[])];
        assert_eq!(ids(filter_by_tags(no_default, &[], true)), ["a", "b"]);
    }

    #[test]
    fn negated_and_required_tags() {
        assert_eq!(
            ids(filter_by_tags(
                pool(),
                &tags(&["!provider:anthropic"]),
                true
            )),
            ["dflt"]
        );
        assert_eq!(
            ids(filter_by_tags(
                pool(),
                &tags(&["&provider:anthropic"]),
                true
            )),
            ["paid"]
        );
        assert_eq!(
            ids(filter_by_tags(pool(), &tags(&["free", "!free"]), true)),
            ["dflt"]
        );
        let err = filter_by_tags(pool(), &tags(&["&gpu"]), true).unwrap_err();
        assert!(err.0.contains("no_deployments_with_tag_routing"));
    }
}
