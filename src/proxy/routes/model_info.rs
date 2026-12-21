//! LiteLLM-compatible model information endpoints.
//!
//! - `GET /model/info` and `GET /v1/model/info`: one entry per configured deployment,
//!   `{model_name, litellm_params, model_info}`, where `model_info` merges the model cost
//!   map entry for the deployment's `litellm_params.model` with the deployment's own cost
//!   overrides. Optional `?litellm_model_id=<id>` filters to one deployment.
//! - `GET /model_group/info`: one entry per `model_name` (model group) with the
//!   group's providers, context window, prices, mode and `supports_*` flags.
//!   Optional `?model_group=<name>`.
//!
//! Custom keys a deployment sets under `model_info` (for example `region` or
//! `data_residency`) are returned in `model_info`, and the deployment's `tags` are
//! returned in `litellm_params.tags`, as in LiteLLM.
//!
//! Any valid credential may read these (as in LiteLLM). Credentials are never returned:
//! `api_key`, AWS keys and tokens, Vertex credentials and any other key/secret/password
//! field are dropped from `litellm_params` and from custom `model_info` keys (at any
//! depth), and `api_base` loses URL userinfo and query.

use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Json},
};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

use crate::proxy::config::ModelConfig;
use crate::proxy::cost::model_map::{provider_family, resolve_pricing, CostOverrides};
use crate::proxy::routes::ErrorResponse;
use crate::proxy::server::AppState;

/// Whether a `litellm_params` field holds a credential and must never be returned.
fn is_secret_field(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    k == "api_key"
        || k.ends_with("_key")
        || k.ends_with("_key_id")
        || k.ends_with("_token")
        || k.contains("secret")
        || k.contains("password")
        || k.contains("credential")
        || k == "authorization"
        || k == "headers"
        || k == "extra_headers"
}

fn sanitize_api_base(base: &str) -> String {
    match url::Url::parse(base) {
        Ok(mut u) => {
            let _ = u.set_username("");
            let _ = u.set_password(None);
            u.set_query(None);
            u.to_string().trim_end_matches('/').to_string()
        }
        Err(_) => "[unparseable api_base hidden]".to_string(),
    }
}

/// `v` with every object key that looks like a credential removed, at any depth.
fn strip_secrets(v: Value) -> Value {
    match v {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .filter(|(k, _)| !is_secret_field(k))
                .map(|(k, v)| (k, strip_secrets(v)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.into_iter().map(strip_secrets).collect()),
        other => other,
    }
}

/// `litellm_params` with credentials removed. The deployment's `tags` are added to
/// `tags` (LiteLLM keeps deployment tags in `litellm_params`).
pub fn redacted_litellm_params(deployment: &ModelConfig) -> Value {
    let mut out = Map::new();
    if let Ok(Value::Object(params)) = serde_json::to_value(&deployment.litellm_params) {
        for (k, v) in params {
            if v.is_null() || is_secret_field(&k) {
                continue;
            }
            if k == "api_base" {
                if let Some(s) = v.as_str() {
                    out.insert(k, Value::String(sanitize_api_base(s)));
                }
                continue;
            }
            out.insert(k, strip_secrets(v));
        }
    }
    if let Some(tags) = deployment.tags.as_ref().filter(|t| !t.is_empty()) {
        let mut merged: Vec<Value> = match out.remove("tags") {
            Some(Value::Array(existing)) => existing,
            Some(Value::String(s)) => s
                .split(',')
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(|t| Value::String(t.to_string()))
                .collect(),
            _ => Vec::new(),
        };
        for t in tags {
            let t = Value::String(t.clone());
            if !merged.contains(&t) {
                merged.push(t);
            }
        }
        out.insert("tags".into(), Value::Array(merged));
    }
    Value::Object(out)
}

/// A stable id for a deployment (sha256 of `model_name:model:api_base`, the router's
/// deployment key), like LiteLLM's hashed `model_info.id`.
pub fn deployment_model_id(deployment: &ModelConfig) -> String {
    let key = format!(
        "{}:{}:{}",
        deployment.model_name,
        deployment.litellm_params.model,
        deployment
            .litellm_params
            .api_base
            .as_deref()
            .unwrap_or("default")
    );
    hex::encode(Sha256::digest(key.as_bytes()))
}

fn provider_of(deployment: &ModelConfig, mapped: Option<&str>) -> Option<String> {
    let overrides = CostOverrides::from_deployment(deployment);
    if let Some(p) = overrides.provider {
        return Some(p);
    }
    if let Some((prefix, _)) = deployment.litellm_params.model.split_once('/') {
        return Some(prefix.to_string());
    }
    mapped.map(str::to_string)
}

/// `model_info` for one deployment: the cost map entry (with per-deployment overrides
/// applied) plus `id`, and any non-null fields set in the deployment's own `model_info`,
/// including custom keys (credential-like custom keys are dropped).
pub fn deployment_model_info(deployment: &ModelConfig) -> Value {
    let pricing = resolve_pricing(
        &deployment.litellm_params.model,
        &CostOverrides::from_deployment(deployment),
    );
    let mut info = match pricing.as_ref().map(serde_json::to_value) {
        Some(Ok(Value::Object(m))) => m,
        _ => Map::new(),
    };
    info.remove("key");
    let provider = provider_of(
        deployment,
        pricing.as_ref().and_then(|p| p.litellm_provider.as_deref()),
    );
    info.insert(
        "litellm_provider".into(),
        provider.map(Value::String).unwrap_or(Value::Null),
    );
    info.insert(
        "key".into(),
        pricing
            .as_ref()
            .map(|p| Value::String(p.key.clone()))
            .unwrap_or(Value::Null),
    );
    for field in [
        "max_input_tokens",
        "max_output_tokens",
        "input_cost_per_token",
        "output_cost_per_token",
        "mode",
    ] {
        info.entry(field).or_insert(Value::Null);
    }
    if let Some(own) = deployment.model_info.as_ref() {
        // Custom keys first, so a known field of the same name wins.
        for (k, v) in &own.extra {
            if !v.is_null() && !is_secret_field(k) {
                info.insert(k.clone(), strip_secrets(v.clone()));
            }
        }
        let known = crate::proxy::config::ModelInfo {
            extra: Default::default(),
            ..own.clone()
        };
        if let Ok(Value::Object(fields)) = serde_json::to_value(&known) {
            for (k, v) in fields {
                if !v.is_null() {
                    info.insert(k, v);
                }
            }
        }
    }
    info.insert("id".into(), Value::String(deployment_model_id(deployment)));
    Value::Object(info)
}

#[derive(Debug, Deserialize)]
pub struct ModelInfoQuery {
    pub litellm_model_id: Option<String>,
}

/// `GET /model/info`, `GET /v1/model/info`
pub async fn model_info(
    State(state): State<AppState>,
    Query(q): Query<ModelInfoQuery>,
) -> impl IntoResponse {
    let data: Vec<Value> = state
        .router
        .models()
        .iter()
        .filter(|d| {
            q.litellm_model_id
                .as_deref()
                .is_none_or(|id| deployment_model_id(d) == id)
        })
        .map(|d| {
            json!({
                "model_name": d.model_name,
                "litellm_params": redacted_litellm_params(d),
                "model_info": deployment_model_info(d),
            })
        })
        .collect();
    if q.litellm_model_id.is_some() && data.is_empty() {
        let err = ErrorResponse::new(
            "model_not_found",
            "NOT_FOUND",
            "No deployment with that litellm_model_id",
        );
        return (StatusCode::NOT_FOUND, Json(err)).into_response();
    }
    Json(json!({ "data": data })).into_response()
}

#[derive(Debug, Deserialize)]
pub struct ModelGroupInfoQuery {
    pub model_group: Option<String>,
}

fn as_u64(v: Option<&Value>) -> Option<u64> {
    v.and_then(Value::as_u64)
}

fn as_f64(v: Option<&Value>) -> Option<f64> {
    v.and_then(Value::as_f64)
}

/// `GET /model_group/info`
pub async fn model_group_info(
    State(state): State<AppState>,
    Query(q): Query<ModelGroupInfoQuery>,
) -> impl IntoResponse {
    let mut groups: BTreeMap<String, Vec<&ModelConfig>> = BTreeMap::new();
    for d in state.router.models() {
        if q.model_group.as_deref().is_none_or(|g| g == d.model_name) {
            groups.entry(d.model_name.clone()).or_default().push(d);
        }
    }
    let data: Vec<Value> = groups
        .into_iter()
        .map(|(name, deployments)| group_info(&name, &deployments))
        .collect();
    Json(json!({ "data": data })).into_response()
}

/// Summary of one model group. Context limits are the smallest across deployments (what
/// every deployment can serve); prices are the highest (a conservative upper bound);
/// a `supports_*` flag is true only if every deployment supports it.
pub fn group_info(name: &str, deployments: &[&ModelConfig]) -> Value {
    let infos: Vec<Value> = deployments
        .iter()
        .map(|d| deployment_model_info(d))
        .collect::<Vec<Value>>();
    let mut providers: Vec<String> = infos
        .iter()
        .filter_map(|i| i.get("litellm_provider").and_then(Value::as_str))
        .map(provider_family)
        .collect();
    providers.sort();
    providers.dedup();

    let min_u = |f: &str| infos.iter().filter_map(|i| as_u64(i.get(f))).min();
    let max_f = |f: &str| {
        infos
            .iter()
            .filter_map(|i| as_f64(i.get(f)))
            .fold(None, |acc: Option<f64>, x| {
                Some(acc.map_or(x, |a| a.max(x)))
            })
    };
    let mode = infos
        .iter()
        .find_map(|i| i.get("mode").and_then(Value::as_str))
        .unwrap_or("chat");

    let mut out = Map::new();
    out.insert("model_group".into(), json!(name));
    out.insert("providers".into(), json!(providers));
    out.insert("max_input_tokens".into(), json!(min_u("max_input_tokens")));
    out.insert(
        "max_output_tokens".into(),
        json!(min_u("max_output_tokens")),
    );
    out.insert(
        "input_cost_per_token".into(),
        json!(max_f("input_cost_per_token")),
    );
    out.insert(
        "output_cost_per_token".into(),
        json!(max_f("output_cost_per_token")),
    );
    out.insert("mode".into(), json!(mode));
    let tpm: Option<u32> = deployments
        .iter()
        .filter_map(|d| d.tpm.or(d.litellm_params.tpm))
        .reduce(|a, b| a.saturating_add(b));
    let rpm: Option<u32> = deployments
        .iter()
        .filter_map(|d| d.rpm.or(d.litellm_params.rpm))
        .reduce(|a, b| a.saturating_add(b));
    out.insert("tpm".into(), json!(tpm));
    out.insert("rpm".into(), json!(rpm));

    let mut flags: BTreeMap<String, bool> = BTreeMap::new();
    for key in [
        "supports_parallel_function_calling",
        "supports_vision",
        "supports_web_search",
        "supports_reasoning",
        "supports_function_calling",
    ] {
        flags.insert(key.to_string(), true);
    }
    for i in &infos {
        if let Some(obj) = i.as_object() {
            for (k, v) in obj.iter().filter(|(k, _)| k.starts_with("supports_")) {
                if v.is_boolean() {
                    flags.entry(k.clone()).or_insert(true);
                }
            }
        }
    }
    for (k, all) in flags.iter_mut() {
        *all = !infos.is_empty()
            && infos
                .iter()
                .all(|i| i.get(k).and_then(Value::as_bool).unwrap_or(false));
    }
    for (k, v) in flags {
        out.insert(k, json!(v));
    }
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxy::config::LiteLLMParams;

    fn dep(name: &str, model: &str) -> ModelConfig {
        let mut additional_params = std::collections::HashMap::new();
        additional_params.insert(
            "vertex_credentials".into(),
            json!("{\"private_key\":\"x\"}"),
        );
        additional_params.insert("azure_ad_token".into(), json!("tok"));
        additional_params.insert("max_tokens".into(), json!(77));
        ModelConfig {
            model_name: name.into(),
            litellm_params: LiteLLMParams {
                model: model.into(),
                api_key: Some("sk-secret".into()),
                api_base: Some("https://user:pass@example.com/v1?key=abc".into()),
                aws_access_key_id: Some("AKIA".into()),
                aws_secret_access_key: Some("shh".into()),
                aws_session_token: Some("sess".into()),
                additional_params,
                ..Default::default()
            },
            model_info: None,
            rpm: Some(10),
            tpm: None,
            tags: None,
        }
    }

    #[test]
    fn secrets_never_returned() {
        let d = dep("gpt", "openai/gpt-4o");
        let p = redacted_litellm_params(&d);
        let s = p.to_string();
        for secret in [
            "sk-secret",
            "AKIA",
            "shh",
            "sess",
            "private_key",
            "tok\"",
            "pass",
            "abc",
        ] {
            assert!(!s.contains(secret), "a redacted value leaked");
        }
        assert_eq!(p["model"], "openai/gpt-4o");
        assert_eq!(p["api_base"], "https://example.com/v1");
        assert_eq!(p["max_tokens"], 77);
    }

    #[test]
    fn deployment_info_comes_from_map() {
        let d = dep("gpt", "openai/gpt-4o");
        let info = deployment_model_info(&d);
        let e = crate::proxy::cost::model_map::model_info("gpt-4o").unwrap();
        assert_eq!(info["input_cost_per_token"], json!(e.input_cost_per_token));
        assert_eq!(info["max_input_tokens"], json!(e.max_input_tokens));
        assert_eq!(info["mode"], "chat");
        assert_eq!(info["litellm_provider"], "openai");
        assert_eq!(info["supports_vision"], true);
        assert_eq!(info["id"].as_str().unwrap().len(), 64);

        let unknown = deployment_model_info(&dep("x", "acme/unknown-model"));
        assert!(unknown["input_cost_per_token"].is_null());
        assert_eq!(unknown["litellm_provider"], "acme");
    }

    #[test]
    fn custom_model_info_and_tags_returned_without_secrets() {
        let mut d = dep("gpt", "openai/gpt-4o");
        let info: crate::proxy::config::ModelInfo = serde_json::from_value(json!({
            "max_tokens": 100,
            "region": "eu-west-1",
            "data_residency": "eu",
            "compliance": {"tier": "gold", "signing_secret": "hunter2", "nested_api_key": "k1"},
            "owner_password": "pw",
            "vendor_token": "vt",
        }))
        .unwrap();
        assert_eq!(info.extra["region"], "eu-west-1");
        d.model_info = Some(info);
        d.tags = Some(vec!["eu".into(), "prod".into()]);
        d.litellm_params
            .additional_params
            .insert("tags".into(), json!(["prod", "fast"]));

        let mi = deployment_model_info(&d);
        assert_eq!(mi["region"], "eu-west-1");
        assert_eq!(mi["data_residency"], "eu");
        assert_eq!(mi["max_tokens"], 100);
        assert_eq!(mi["compliance"]["tier"], "gold");
        let s = mi.to_string();
        for leaked in [
            "hunter2",
            "k1",
            "\"pw\"",
            "\"vt\"",
            "owner_password",
            "vendor_token",
        ] {
            assert!(!s.contains(leaked), "{leaked} leaked from model_info");
        }

        let p = redacted_litellm_params(&d);
        assert_eq!(p["tags"], json!(["prod", "fast", "eu"]));
    }

    #[test]
    fn group_summary() {
        let a = dep("chat", "openai/gpt-4o");
        let b = dep("chat", "openai/gpt-4o-mini");
        let g = group_info("chat", &[&a, &b]);
        let big = crate::proxy::cost::model_map::model_info("gpt-4o").unwrap();
        assert_eq!(g["model_group"], "chat");
        assert_eq!(g["providers"], json!(["openai"]));
        assert_eq!(g["input_cost_per_token"], json!(big.input_cost_per_token));
        assert_eq!(g["rpm"], 20);
        assert_eq!(g["mode"], "chat");
        assert_eq!(g["supports_function_calling"], true);
    }
}
