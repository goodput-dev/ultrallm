//! Semantic auto-routing: a router alias (`model: "auto"`, or any configured name) is
//! resolved per request to one of several named routes by embedding similarity.
//!
//! The config is LiteLLM's semantic auto-router
//! (<https://docs.litellm.ai/docs/proxy/auto_routing_semantic>, read 2026-12-19): a
//! `model_list` entry whose `litellm_params.model` is `auto_router/<name>`, with
//! `auto_router_config_path` (a `router.json`) or `auto_router_config` (inline),
//! `auto_router_default_model` and `auto_router_embedding_model`. Each route has a
//! `name`, a `description`, example `utterances` and a `score_threshold`.
//!
//! ultrallm adds, in the spirit of Plano's routing preferences:
//!
//! - `models`: an ordered pool per route. The first model serves the request; the rest are
//!   its fallbacks, tried in order on 429s, timeouts and 5xx (before the first model's own
//!   configured `fallbacks`). Without `models` the route's `name` is the model, as in
//!   LiteLLM.
//! - `when`: a metadata condition (ultrallm's [`ConditionalStrategy`]). A route whose
//!   condition holds is chosen without an embedding call, ahead of semantic matching.
//! - a router-wide `score_threshold` (default 0.5) for routes without their own.
//! - a route with no `utterances` is matched on its `description`.
//!
//! Matching: the newest user message (its text, cut to `auto_router_max_input_chars`,
//! default 2000) is embedded with the embedding deployment; the route of the single most
//! similar utterance wins if that cosine similarity is at least the route's threshold.
//! Otherwise, or when there is no user text or the embedding call fails, the request goes
//! to `auto_router_default_model`.

use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

use crate::proxy::cache::semantic::{cosine_similarity, EmbeddingProvider};
use crate::proxy::config::ModelConfig;

use super::strategy::{
    ConditionalStrategy, QueryExpression, QueryValue, RequestContext, RoutingCondition,
    SimpleStrategy,
};

/// `litellm_params.model` prefix that marks an auto-router entry.
pub const AUTO_ROUTER_PREFIX: &str = "auto_router/";

/// Threshold for routes that set none (LiteLLM's examples use 0.5).
pub const DEFAULT_SCORE_THRESHOLD: f32 = 0.5;

/// LiteLLM's default for `auto_router_max_input_chars`.
pub const DEFAULT_MAX_INPUT_CHARS: usize = 2000;

/// Most query embeddings kept per router (cleared when full).
const QUERY_CACHE_ENTRIES: usize = 4096;

/// Whether a deployment is an auto-router entry rather than a model.
pub fn is_auto_router(model: &ModelConfig) -> bool {
    model.litellm_params.model.starts_with(AUTO_ROUTER_PREFIX)
}

/// The routes file (`router.json`) or inline `auto_router_config`.
#[derive(Debug, Clone, Deserialize, Default)]
pub struct AutoRouterConfig {
    #[serde(default)]
    pub routes: Vec<RouteSpec>,
    /// Threshold for routes without their own (ultrallm).
    #[serde(default)]
    pub score_threshold: Option<f32>,
    /// LiteLLM's encoder fields. ultrallm always embeds with `auto_router_embedding_model`.
    #[serde(default)]
    pub encoder_type: Option<String>,
    #[serde(default)]
    pub encoder_name: Option<String>,
}

/// One route.
#[derive(Debug, Clone, Deserialize)]
pub struct RouteSpec {
    /// Route name; the target model when `models` is not set (LiteLLM).
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub utterances: Vec<String>,
    #[serde(default)]
    pub score_threshold: Option<f32>,
    /// Ordered model pool: primary first, then fallbacks (ultrallm).
    #[serde(default)]
    pub models: Vec<String>,
    /// Metadata condition that selects this route outright (ultrallm).
    #[serde(default)]
    pub when: Option<Condition>,
}

impl RouteSpec {
    /// The route's model pool, primary first.
    pub fn pool(&self) -> Vec<String> {
        if self.models.is_empty() {
            vec![self.name.clone()]
        } else {
            self.models.clone()
        }
    }

    /// Texts embedded for this route: its utterances, else its description.
    fn texts(&self) -> Vec<String> {
        if !self.utterances.is_empty() {
            return self.utterances.clone();
        }
        self.description
            .iter()
            .filter(|d| !d.trim().is_empty())
            .cloned()
            .collect()
    }
}

/// A route condition in config:
///
/// ```yaml
/// when: {field: metadata.tier, eq: premium}
/// when: {any: [{field: tags, in: [batch, offline]}, {field: params.max_tokens, gt: 4000}]}
/// when: {all: [...]}   # and
/// when: {not: {...}}
/// ```
///
/// Fields: `metadata.<key>`, `params.<key>` (request parameters), `user.id`,
/// `api_key.id`, `tags` (any request tag matches) and `model`.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum Condition {
    All { all: Vec<Condition> },
    Any { any: Vec<Condition> },
    Not { not: Box<Condition> },
    Field(FieldCondition),
}

/// Tests on one field; all that are set must hold.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldCondition {
    pub field: String,
    #[serde(default)]
    pub eq: Option<Value>,
    #[serde(default)]
    pub ne: Option<Value>,
    #[serde(default, rename = "in")]
    pub in_: Option<Vec<Value>>,
    #[serde(default)]
    pub not_in: Option<Vec<Value>>,
    #[serde(default)]
    pub regex: Option<String>,
    #[serde(default)]
    pub gt: Option<f64>,
    #[serde(default)]
    pub gte: Option<f64>,
    #[serde(default)]
    pub lt: Option<f64>,
    #[serde(default)]
    pub lte: Option<f64>,
}

fn query_value(v: &Value) -> Result<QueryValue> {
    Ok(match v {
        Value::String(s) => QueryValue::String(s.clone()),
        Value::Bool(b) => QueryValue::Bool(*b),
        Value::Number(n) => QueryValue::Number(n.as_f64().unwrap_or_default()),
        other => bail!("condition values must be strings, numbers or booleans, got {other}"),
    })
}

impl Condition {
    /// Compile to a [`QueryExpression`].
    pub fn to_query(&self) -> Result<QueryExpression> {
        Ok(match self {
            Condition::All { all } => {
                QueryExpression::And(all.iter().map(Self::to_query).collect::<Result<_>>()?)
            }
            Condition::Any { any } => {
                QueryExpression::Or(any.iter().map(Self::to_query).collect::<Result<_>>()?)
            }
            Condition::Not { not } => QueryExpression::Not(Box::new(not.to_query()?)),
            Condition::Field(f) => {
                let field = f.field.clone();
                let mut tests = Vec::new();
                if let Some(v) = &f.eq {
                    tests.push(QueryExpression::Eq {
                        field: field.clone(),
                        value: query_value(v)?,
                    });
                }
                if let Some(v) = &f.ne {
                    tests.push(QueryExpression::Ne {
                        field: field.clone(),
                        value: query_value(v)?,
                    });
                }
                if let Some(vs) = &f.in_ {
                    tests.push(QueryExpression::In {
                        field: field.clone(),
                        values: vs.iter().map(query_value).collect::<Result<_>>()?,
                    });
                }
                if let Some(vs) = &f.not_in {
                    tests.push(QueryExpression::NotIn {
                        field: field.clone(),
                        values: vs.iter().map(query_value).collect::<Result<_>>()?,
                    });
                }
                if let Some(p) = &f.regex {
                    regex::Regex::new(p).with_context(|| format!("invalid regex '{p}'"))?;
                    tests.push(QueryExpression::Regex {
                        field: field.clone(),
                        pattern: p.clone(),
                    });
                }
                if let Some(value) = f.gt {
                    tests.push(QueryExpression::Gt {
                        field: field.clone(),
                        value,
                    });
                }
                if let Some(value) = f.gte {
                    tests.push(QueryExpression::Gte {
                        field: field.clone(),
                        value,
                    });
                }
                if let Some(value) = f.lt {
                    tests.push(QueryExpression::Lt {
                        field: field.clone(),
                        value,
                    });
                }
                if let Some(value) = f.lte {
                    tests.push(QueryExpression::Lte {
                        field: field.clone(),
                        value,
                    });
                }
                match tests.len() {
                    0 => bail!(
                        "condition on '{}' has no test (eq, ne, in, not_in, regex, gt, gte, lt, lte)",
                        f.field
                    ),
                    1 => tests.remove(0),
                    _ => QueryExpression::And(tests),
                }
            }
        })
    }
}

/// How a request was routed by an auto-router.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchMethod {
    /// A route's utterance was similar enough.
    Semantic,
    /// A route's `when` condition held.
    Condition,
    /// Nothing matched (or the best score was under the threshold): the default model.
    Default,
}

impl MatchMethod {
    pub fn as_str(&self) -> &'static str {
        match self {
            MatchMethod::Semantic => "semantic",
            MatchMethod::Condition => "condition",
            MatchMethod::Default => "default",
        }
    }
}

/// The outcome of auto-routing one request.
#[derive(Debug, Clone, PartialEq)]
pub struct RouteMatch {
    /// The alias the client asked for (`model_name` of the auto-router entry).
    pub router: String,
    /// The matched route's name; `None` when the default model was used.
    pub route: Option<String>,
    /// Best cosine similarity seen, when an embedding was computed.
    pub score: Option<f32>,
    pub method: MatchMethod,
    /// Models to try, primary first.
    pub models: Vec<String>,
    /// Why the default was used, when it was (`below_threshold`, `no_user_text`, ...).
    pub reason: Option<String>,
}

impl RouteMatch {
    /// The route name for headers and logs (`default` for the default model).
    pub fn route_name(&self) -> &str {
        self.route.as_deref().unwrap_or("default")
    }

    /// Callback metadata (`ultrallm_router`, `ultrallm_route`, `ultrallm_route_method`,
    /// `ultrallm_route_score`).
    pub fn callback_metadata(&self) -> HashMap<String, Value> {
        let mut m = HashMap::from([
            (
                "ultrallm_router".to_string(),
                Value::from(self.router.clone()),
            ),
            ("ultrallm_route".to_string(), Value::from(self.route_name())),
            (
                "ultrallm_route_method".to_string(),
                Value::from(self.method.as_str()),
            ),
        ]);
        if let Some(score) = self.score {
            m.insert(
                "ultrallm_route_score".to_string(),
                Value::from(f64::from(score)),
            );
        }
        m
    }
}

/// Embedded utterances, one row per text.
struct Index {
    rows: Vec<(usize, Vec<f32>)>,
}

/// One configured auto-router.
pub struct AutoRouter {
    alias: String,
    routes: Vec<RouteSpec>,
    default_model: String,
    default_threshold: f32,
    max_input_chars: usize,
    conditions: Option<ConditionalStrategy>,
    embedder: Option<Arc<dyn EmbeddingProvider>>,
    index: RwLock<Option<Arc<Index>>>,
    queries: RwLock<HashMap<String, Vec<f32>>>,
}

impl std::fmt::Debug for AutoRouter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AutoRouter")
            .field("alias", &self.alias)
            .field("routes", &self.routes.len())
            .field("default_model", &self.default_model)
            .finish()
    }
}

fn string_param(entry: &ModelConfig, key: &str) -> Option<String> {
    entry
        .litellm_params
        .additional_params
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .filter(|s| !s.trim().is_empty())
}

impl AutoRouter {
    /// Build from a `model_list` entry. `embedder` embeds with the entry's
    /// `auto_router_embedding_model` (built by the caller, usually through the router);
    /// `None` is allowed only when every route uses `when` alone.
    pub fn from_entry(
        entry: &ModelConfig,
        embedder: impl FnOnce(&str) -> Arc<dyn EmbeddingProvider>,
    ) -> Result<Self> {
        let alias = entry.model_name.clone();
        let params = &entry.litellm_params.additional_params;
        let config: AutoRouterConfig = if let Some(inline) = params.get("auto_router_config") {
            match inline {
                Value::String(s) => serde_json::from_str(s)
                    .or_else(|_| serde_saphyr::from_str(s))
                    .with_context(|| {
                        format!("auto-router '{alias}': invalid auto_router_config")
                    })?,
                other => serde_json::from_value(other.clone()).with_context(|| {
                    format!("auto-router '{alias}': invalid auto_router_config")
                })?,
            }
        } else if let Some(path) = string_param(entry, "auto_router_config_path") {
            let text = std::fs::read_to_string(&path)
                .with_context(|| format!("auto-router '{alias}': cannot read {path}"))?;
            serde_json::from_str(&text)
                .or_else(|_| serde_saphyr::from_str(&text))
                .with_context(|| format!("auto-router '{alias}': invalid routes file {path}"))?
        } else {
            bail!("auto-router '{alias}' needs auto_router_config_path or auto_router_config");
        };
        let default_model = string_param(entry, "auto_router_default_model")
            .ok_or_else(|| anyhow!("auto-router '{alias}' needs auto_router_default_model"))?;
        let max_input_chars = params
            .get("auto_router_max_input_chars")
            .and_then(Value::as_u64)
            .map(|n| n as usize)
            .unwrap_or(DEFAULT_MAX_INPUT_CHARS);
        if config.routes.is_empty() {
            bail!("auto-router '{alias}' has no routes");
        }

        let mut conditions = Vec::new();
        for (i, route) in config.routes.iter().enumerate() {
            if let Some(when) = &route.when {
                let query = when
                    .to_query()
                    .with_context(|| format!("auto-router '{alias}', route '{}'", route.name))?;
                conditions.push(RoutingCondition {
                    query,
                    target_model: Some(route.name.clone()),
                    target_strategy: None,
                    // Earlier routes win.
                    priority: -(i as i32),
                });
            }
            if route.when.is_none() && route.texts().is_empty() {
                bail!(
                    "auto-router '{alias}', route '{}': needs utterances, a description or `when`",
                    route.name
                );
            }
        }
        let semantic = config.routes.iter().any(|r| !r.texts().is_empty());
        let embedder = match string_param(entry, "auto_router_embedding_model") {
            Some(model) => Some(embedder(&model)),
            None if semantic => {
                bail!("auto-router '{alias}' needs auto_router_embedding_model")
            }
            None => None,
        };
        let conditions = (!conditions.is_empty())
            .then(|| ConditionalStrategy::new(conditions, Arc::new(SimpleStrategy)));

        Ok(Self {
            alias,
            default_threshold: config.score_threshold.unwrap_or(DEFAULT_SCORE_THRESHOLD),
            routes: config.routes,
            default_model,
            max_input_chars,
            conditions,
            embedder,
            index: RwLock::new(None),
            queries: RwLock::new(HashMap::new()),
        })
    }

    pub fn alias(&self) -> &str {
        &self.alias
    }

    pub fn routes(&self) -> &[RouteSpec] {
        &self.routes
    }

    pub fn default_model(&self) -> &str {
        &self.default_model
    }

    /// Every model the router can send to (route pools and the default).
    pub fn target_models(&self) -> Vec<String> {
        let mut out: Vec<String> = self.routes.iter().flat_map(RouteSpec::pool).collect();
        out.push(self.default_model.clone());
        out.dedup();
        out
    }

    fn default_match(&self, score: Option<f32>, reason: &str) -> RouteMatch {
        RouteMatch {
            router: self.alias.clone(),
            route: None,
            score,
            method: MatchMethod::Default,
            models: vec![self.default_model.clone()],
            reason: Some(reason.to_string()),
        }
    }

    /// Embed every route's texts once (retried on the next request if it fails).
    async fn index(&self, embedder: &Arc<dyn EmbeddingProvider>) -> Result<Arc<Index>> {
        if let Some(index) = self.index.read().await.as_ref() {
            return Ok(index.clone());
        }
        let mut slot = self.index.write().await;
        if let Some(index) = slot.as_ref() {
            return Ok(index.clone());
        }
        let mut owners = Vec::new();
        let mut texts = Vec::new();
        for (i, route) in self.routes.iter().enumerate() {
            for t in route.texts() {
                owners.push(i);
                texts.push(t);
            }
        }
        let vectors = embedder.embed_batch(&texts).await?;
        if vectors.len() != texts.len() {
            bail!(
                "embedding model returned {} vectors for {} utterances",
                vectors.len(),
                texts.len()
            );
        }
        let index = Arc::new(Index {
            rows: owners.into_iter().zip(vectors).collect(),
        });
        *slot = Some(index.clone());
        Ok(index)
    }

    async fn embed_query(
        &self,
        embedder: &Arc<dyn EmbeddingProvider>,
        text: &str,
    ) -> Result<Vec<f32>> {
        if let Some(v) = self.queries.read().await.get(text) {
            return Ok(v.clone());
        }
        let v = embedder.embed(text).await?;
        let mut cache = self.queries.write().await;
        if cache.len() >= QUERY_CACHE_ENTRIES {
            cache.clear();
        }
        cache.insert(text.to_string(), v.clone());
        Ok(v)
    }

    /// Route one request. Never fails: problems fall back to the default model.
    pub async fn route(&self, messages: &Value, context: &RequestContext) -> RouteMatch {
        if let Some(conditions) = &self.conditions {
            if let Some(hit) = conditions.evaluate(context) {
                let name = hit.target_model.clone().unwrap_or_default();
                if let Some(route) = self.routes.iter().find(|r| r.name == name) {
                    return RouteMatch {
                        router: self.alias.clone(),
                        route: Some(route.name.clone()),
                        score: None,
                        method: MatchMethod::Condition,
                        models: route.pool(),
                        reason: None,
                    };
                }
            }
        }
        let Some(embedder) = &self.embedder else {
            return self.default_match(None, "no_condition_matched");
        };
        let Some(text) = last_user_text(messages, self.max_input_chars) else {
            return self.default_match(None, "no_user_text");
        };
        let index = match self.index(embedder).await {
            Ok(i) => i,
            Err(e) => {
                tracing::warn!("auto-router '{}': cannot embed routes: {e:#}", self.alias);
                return self.default_match(None, "embedding_error");
            }
        };
        let query = match self.embed_query(embedder, &text).await {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("auto-router '{}': cannot embed request: {e:#}", self.alias);
                return self.default_match(None, "embedding_error");
            }
        };
        let best = index
            .rows
            .iter()
            .map(|(i, v)| (*i, cosine_similarity(&query, v)))
            .fold(None, |best: Option<(usize, f32)>, (i, s)| match best {
                Some((_, b)) if b >= s => best,
                _ => Some((i, s)),
            });
        let Some((i, score)) = best else {
            return self.default_match(None, "no_routes");
        };
        let route = &self.routes[i];
        let threshold = route.score_threshold.unwrap_or(self.default_threshold);
        if score >= threshold {
            RouteMatch {
                router: self.alias.clone(),
                route: Some(route.name.clone()),
                score: Some(score),
                method: MatchMethod::Semantic,
                models: route.pool(),
                reason: None,
            }
        } else {
            self.default_match(Some(score), "below_threshold")
        }
    }
}

/// Text of the newest user message (string content, or the text parts of a content
/// list), trimmed and cut to `max_chars` characters.
pub fn last_user_text(messages: &Value, max_chars: usize) -> Option<String> {
    let msg = messages
        .as_array()?
        .iter()
        .rev()
        .find(|m| m.get("role").and_then(Value::as_str) == Some("user"))?;
    let text = match msg.get("content")? {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|p| match p {
                Value::String(s) => Some(s.as_str()),
                _ if p.get("type").and_then(Value::as_str) == Some("text") => {
                    p.get("text").and_then(Value::as_str)
                }
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => return None,
    };
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    Some(text.chars().take(max_chars).collect())
}

/// Every auto-router in the config, by alias.
#[derive(Default)]
pub struct AutoRouters {
    by_alias: HashMap<String, Arc<AutoRouter>>,
}

impl AutoRouters {
    /// Build every `auto_router/...` entry of `model_list`.
    pub fn from_model_list(
        model_list: &[ModelConfig],
        embedder: impl Fn(&str) -> Arc<dyn EmbeddingProvider>,
    ) -> Result<Self> {
        let mut by_alias = HashMap::new();
        for entry in model_list.iter().filter(|m| is_auto_router(m)) {
            let router = AutoRouter::from_entry(entry, &embedder)?;
            tracing::info!(
                "Auto-router '{}': {} route(s), default model '{}'",
                router.alias,
                router.routes.len(),
                router.default_model
            );
            by_alias.insert(router.alias.clone(), Arc::new(router));
        }
        Ok(Self { by_alias })
    }

    pub fn get(&self, alias: &str) -> Option<Arc<AutoRouter>> {
        self.by_alias.get(alias).cloned()
    }

    pub fn is_empty(&self) -> bool {
        self.by_alias.is_empty()
    }

    pub fn aliases(&self) -> impl Iterator<Item = &str> {
        self.by_alias.keys().map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxy::config::LiteLLMParams;
    use async_trait::async_trait;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Bag-of-words embedder over a tiny vocabulary, counting calls.
    struct Words {
        calls: AtomicUsize,
        fail: bool,
    }

    const VOCAB: &[&str] = &[
        "code", "python", "function", "bug", "poem", "story", "write", "invoice", "refund",
        "billing",
    ];

    #[async_trait]
    impl EmbeddingProvider for Words {
        async fn embed(&self, text: &str) -> Result<Vec<f32>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.fail {
                bail!("embedding service down");
            }
            let lower = text.to_lowercase();
            let mut v: Vec<f32> = VOCAB
                .iter()
                .map(|w| if lower.contains(w) { 1.0 } else { 0.0 })
                .collect();
            v.push(0.05);
            Ok(v)
        }
        fn dimension(&self) -> usize {
            VOCAB.len() + 1
        }
        fn name(&self) -> &str {
            "words"
        }
    }

    fn entry(params: Value) -> ModelConfig {
        let mut p = json!({"model": "auto_router/support"});
        p.as_object_mut()
            .unwrap()
            .extend(params.as_object().unwrap().clone());
        ModelConfig {
            model_name: "auto".into(),
            litellm_params: serde_json::from_value::<LiteLLMParams>(p).unwrap(),
            model_info: None,
            rpm: None,
            tpm: None,
            tags: None,
        }
    }

    fn router(fail: bool) -> (AutoRouter, Arc<Words>) {
        let words = Arc::new(Words {
            calls: AtomicUsize::new(0),
            fail,
        });
        let w = words.clone();
        let r = AutoRouter::from_entry(
            &entry(json!({
                "auto_router_default_model": "small",
                "auto_router_embedding_model": "embedder",
                "auto_router_config": {
                    "routes": [
                        {"name": "coding", "description": "write and fix code",
                         "utterances": ["write a python function", "fix this bug in my code"],
                         "score_threshold": 0.6, "models": ["coder-large", "coder-small"]},
                        {"name": "creative", "utterances": ["write a poem", "tell me a story"]},
                        {"name": "billing", "description": "refund and invoice questions"},
                        {"name": "vip", "when": {"field": "metadata.tier", "eq": "vip"},
                         "models": ["frontier"]}
                    ]
                }
            })),
            |_| w.clone() as Arc<dyn EmbeddingProvider>,
        )
        .unwrap();
        (r, words)
    }

    fn user(text: &str) -> Value {
        json!([{"role": "system", "content": "be nice"}, {"role": "user", "content": text}])
    }

    #[tokio::test]
    async fn matches_the_most_similar_route_with_its_pool() {
        let (r, _) = router(false);
        let m = r
            .route(
                &user("please fix the bug in my python code"),
                &RequestContext::default(),
            )
            .await;
        assert_eq!(m.route.as_deref(), Some("coding"));
        assert_eq!(m.method, MatchMethod::Semantic);
        assert_eq!(m.models, ["coder-large", "coder-small"]);
        assert!(m.score.unwrap() >= 0.6);

        // LiteLLM shape: the route name is the model.
        let m = r
            .route(&user("write a poem"), &RequestContext::default())
            .await;
        assert_eq!(m.route.as_deref(), Some("creative"));
        assert_eq!(m.models, ["creative"]);

        // A route without utterances matches on its description.
        let m = r
            .route(
                &user("where is my refund for this invoice"),
                &RequestContext::default(),
            )
            .await;
        assert_eq!(m.route.as_deref(), Some("billing"));
    }

    #[tokio::test]
    async fn below_threshold_goes_to_the_default_model() {
        let (r, _) = router(false);
        let m = r
            .route(&user("what's the weather like"), &RequestContext::default())
            .await;
        assert_eq!(m.method, MatchMethod::Default);
        assert_eq!(m.models, ["small"]);
        assert_eq!(m.reason.as_deref(), Some("below_threshold"));
        assert!(m.score.is_some());
    }

    #[tokio::test]
    async fn conditions_win_without_an_embedding_call() {
        let (r, words) = router(false);
        let ctx = RequestContext {
            metadata: HashMap::from([("tier".to_string(), json!("vip"))]),
            ..Default::default()
        };
        let m = r.route(&user("write a poem"), &ctx).await;
        assert_eq!(m.route.as_deref(), Some("vip"));
        assert_eq!(m.method, MatchMethod::Condition);
        assert_eq!(m.models, ["frontier"]);
        assert_eq!(words.calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn utterances_are_embedded_once_and_queries_cached() {
        let (r, words) = router(false);
        for _ in 0..3 {
            r.route(&user("write a poem"), &RequestContext::default())
                .await;
        }
        // 2 + 2 utterances + 1 description, then one query embedding.
        assert_eq!(words.calls.load(Ordering::SeqCst), 6);
    }

    #[tokio::test]
    async fn embedding_errors_and_missing_text_fall_back_to_default() {
        let (r, _) = router(true);
        let m = r
            .route(&user("write a poem"), &RequestContext::default())
            .await;
        assert_eq!(m.models, ["small"]);
        assert_eq!(m.reason.as_deref(), Some("embedding_error"));

        let (r, _) = router(false);
        let m = r
            .route(
                &json!([{"role": "assistant", "content": "hi"}]),
                &RequestContext::default(),
            )
            .await;
        assert_eq!(m.reason.as_deref(), Some("no_user_text"));
    }

    #[test]
    fn last_user_text_reads_parts_and_truncates() {
        let msgs = json!([
            {"role": "user", "content": "old"},
            {"role": "assistant", "content": "x"},
            {"role": "user", "content": [{"type": "text", "text": "héllo"},
                                         {"type": "image_url", "image_url": {"url": "u"}},
                                         {"type": "text", "text": "world"}]}
        ]);
        assert_eq!(last_user_text(&msgs, 100).as_deref(), Some("héllo\nworld"));
        assert_eq!(last_user_text(&msgs, 3).as_deref(), Some("hél"));
    }

    #[test]
    fn config_errors_are_reported() {
        let none = |_: &str| -> Arc<dyn EmbeddingProvider> { unreachable!() };
        let err =
            AutoRouter::from_entry(&entry(json!({"auto_router_config": {"routes": []}})), none)
                .unwrap_err();
        assert!(
            err.to_string().contains("auto_router_default_model")
                || err.to_string().contains("no routes")
        );
        let err = AutoRouter::from_entry(
            &entry(json!({
                "auto_router_default_model": "small",
                "auto_router_config": {"routes": [{"name": "a", "utterances": ["x"]}]}
            })),
            none,
        )
        .unwrap_err();
        assert!(err.to_string().contains("auto_router_embedding_model"));
        let err = AutoRouter::from_entry(
            &entry(json!({
                "auto_router_default_model": "small",
                "auto_router_config": {"routes": [{"name": "a", "when": {"field": "metadata.x"}}]}
            })),
            none,
        )
        .unwrap_err();
        assert!(format!("{err:#}").contains("no test"));
    }

    #[tokio::test]
    async fn reads_litellm_router_json_from_a_path() {
        // LiteLLM's router.json shape, with its unused fields.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("router.json");
        std::fs::write(
            &path,
            r#"{"encoder_type": "openai", "encoder_name": "text-embedding-3-large",
                "routes": [{"name": "litellm-gpt-4.1", "utterances": ["write some python code"],
                            "description": "coding assistant", "function_schemas": null,
                            "llm": null, "score_threshold": 0.5, "metadata": {}}]}"#,
        )
        .unwrap();
        let words: Arc<dyn EmbeddingProvider> = Arc::new(Words {
            calls: AtomicUsize::new(0),
            fail: false,
        });
        let r = AutoRouter::from_entry(
            &entry(json!({
                "auto_router_config_path": path.to_str().unwrap(),
                "auto_router_default_model": "gpt-4o-mini",
                "auto_router_embedding_model": "custom-text-embedding-model",
            })),
            |model| {
                assert_eq!(model, "custom-text-embedding-model");
                words.clone()
            },
        )
        .unwrap();
        let m = r
            .route(&user("python code please"), &RequestContext::default())
            .await;
        assert_eq!(m.models, ["litellm-gpt-4.1"]);
        assert_eq!(r.target_models(), ["litellm-gpt-4.1", "gpt-4o-mini"]);
    }

    #[test]
    fn conditions_compile_from_yaml() {
        let c: Condition = serde_saphyr::from_str(
            "any: [{field: tags, in: [batch]}, {all: [{field: params.max_tokens, gt: 4000}, {not: {field: user.id, eq: bob}}]}]",
        )
        .unwrap();
        let q = c.to_query().unwrap();
        let mut ctx = RequestContext {
            tags: vec!["batch".into()],
            ..Default::default()
        };
        assert!(q.evaluate(&ctx));
        ctx.tags.clear();
        ctx.params.insert("max_tokens".into(), json!(5000));
        assert!(q.evaluate(&ctx));
        ctx.user_id = Some("bob".into());
        assert!(!q.evaluate(&ctx));
    }
}
