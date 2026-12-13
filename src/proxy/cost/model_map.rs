//! Model cost and context-window map.
//!
//! The map is LiteLLM's `model_prices_and_context_window.json` (MIT, see
//! `data/README.md`), embedded at compile time and parsed once on first use.
//! Models it does not list fall back to UltraLLM's older `data/pricing.json`.
//!
//! # Lookup
//!
//! Costs are keyed off the **deployment** model (`litellm_params.model`, for example
//! `openai/gpt-4o`, `bedrock/anthropic.claude-3-5-sonnet-20240620-v1:0`,
//! `vertex_ai/gemini-2.5-pro`), never the user-facing `model_name`. [`ModelCostMap::lookup`]
//! tries, in order:
//!
//! 1. the model string exactly (`azure/gpt-4o`, `gemini/gemini-2.5-pro`, `gpt-4o`);
//! 2. `<provider_hint>/<model>` when a provider hint (`custom_llm_provider`) is given;
//! 3. the model with its leading `provider/` segments stripped one at a time
//!    (`openai/gpt-4o` -> `gpt-4o`, `bedrock/converse/anthropic.claude-…` ->
//!    `anthropic.claude-…`), accepted only when the entry's `litellm_provider` belongs to
//!    the same provider family, so `together_ai/foo` is never priced as OpenAI's `foo`.
//!
//! # Pricing precedence
//!
//! Per field: per-deployment `litellm_params` (`input_cost_per_token`, …) > the
//! deployment's `model_info` costs > the map > `data/pricing.json`. A model with no
//! price anywhere costs 0 and logs a warning once; no rate is ever invented.

use anyhow::{anyhow, Result};
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use crate::proxy::config::ModelConfig;

/// The embedded LiteLLM map (see `data/README.md` for the pinned commit).
const EMBEDDED_MAP_JSON: &str = include_str!("../../../data/model_prices_and_context_window.json");

/// Output tokens assumed by [`estimate_request_cost`] when the request sets neither
/// `max_tokens` nor `max_completion_tokens` (capped at the model's `max_output_tokens`).
pub const DEFAULT_ESTIMATED_OUTPUT_TOKENS: u32 = 1024;

/// One model's entry in the cost map. Only the fields UltraLLM uses are kept; every
/// `supports_*` boolean is kept in [`ModelCostEntry::supports`].
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ModelCostEntry {
    /// The map key this entry was found under.
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub litellm_provider: Option<String>,
    /// `chat`, `completion`, `embedding`, `image_generation`, `audio_transcription`,
    /// `audio_speech`, `moderation`, `rerank`, ...
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_input_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_cost_per_token: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_cost_per_token: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_read_input_token_cost: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_creation_input_token_cost: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_cost_per_reasoning_token: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_cost_per_second: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_cost_per_second: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_cost_per_character: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_cost_per_image: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_cost_per_pixel: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_cost_per_pixel: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_vector_size: Option<u64>,
    /// `supports_function_calling`, `supports_vision`, ... as in the map.
    #[serde(flatten)]
    pub supports: BTreeMap<String, bool>,
}

fn num(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn uint(v: Option<&Value>) -> Option<u64> {
    match v? {
        Value::Number(n) => n.as_u64().or_else(|| {
            n.as_f64()
                .filter(|f| *f >= 0.0 && f.is_finite())
                .map(|f| f as u64)
        }),
        _ => None,
    }
}

impl ModelCostEntry {
    /// Builds an entry from one JSON object of the map. Fields with unexpected types
    /// are ignored rather than failing the whole map.
    pub fn from_json(key: &str, obj: &Map<String, Value>) -> Self {
        let text = |k: &str| obj.get(k).and_then(Value::as_str).map(str::to_string);
        let supports = obj
            .iter()
            .filter(|(k, _)| k.starts_with("supports_"))
            .filter_map(|(k, v)| v.as_bool().map(|b| (k.clone(), b)))
            .collect();
        Self {
            key: key.to_string(),
            litellm_provider: text("litellm_provider"),
            mode: text("mode"),
            max_tokens: uint(obj.get("max_tokens")),
            max_input_tokens: uint(obj.get("max_input_tokens")),
            max_output_tokens: uint(obj.get("max_output_tokens")),
            input_cost_per_token: num(obj.get("input_cost_per_token")),
            output_cost_per_token: num(obj.get("output_cost_per_token")),
            cache_read_input_token_cost: num(obj.get("cache_read_input_token_cost")),
            cache_creation_input_token_cost: num(obj.get("cache_creation_input_token_cost")),
            output_cost_per_reasoning_token: num(obj.get("output_cost_per_reasoning_token")),
            input_cost_per_second: num(obj.get("input_cost_per_second")),
            output_cost_per_second: num(obj.get("output_cost_per_second")),
            input_cost_per_character: num(obj.get("input_cost_per_character")),
            output_cost_per_image: num(obj.get("output_cost_per_image")),
            input_cost_per_pixel: num(obj.get("input_cost_per_pixel")),
            output_cost_per_pixel: num(obj.get("output_cost_per_pixel")),
            output_vector_size: uint(obj.get("output_vector_size")),
            supports,
        }
    }

    /// Whether this entry carries any price at all.
    pub fn has_any_price(&self) -> bool {
        [
            self.input_cost_per_token,
            self.output_cost_per_token,
            self.input_cost_per_second,
            self.output_cost_per_second,
            self.input_cost_per_character,
            self.output_cost_per_image,
            self.input_cost_per_pixel,
            self.output_cost_per_pixel,
        ]
        .iter()
        .any(Option::is_some)
    }

    /// The map's `supports_<capability>` flag, if present.
    pub fn supports(&self, capability: &str) -> Option<bool> {
        let key = if capability.starts_with("supports_") {
            capability.to_string()
        } else {
            format!("supports_{capability}")
        };
        self.supports.get(&key).copied()
    }
}

/// Normalises a provider name (a model prefix or a `litellm_provider` value) to a family,
/// so `vertex_ai-language-models`, `vertex_ai` and `vertex` compare equal.
pub fn provider_family(provider: &str) -> String {
    let p = provider.trim().to_ascii_lowercase();
    if p.starts_with("vertex_ai") || p == "vertex" || p == "google_vertex" {
        return "vertex_ai".into();
    }
    if p.starts_with("bedrock") || p == "aws" || p == "aws_bedrock" {
        return "bedrock".into();
    }
    match p.as_str() {
        "azure" | "azure_openai" | "azure_text" => "azure".into(),
        "google" | "gemini" | "google_ai_studio" => "gemini".into(),
        "openai" | "text-completion-openai" | "custom_openai" | "openai_like" => "openai".into(),
        "cohere" | "cohere_chat" => "cohere".into(),
        "mistral" | "mistralai" => "mistral".into(),
        "together" | "together_ai" => "together_ai".into(),
        "fireworks" | "fireworks_ai" => "fireworks_ai".into(),
        "nvidia" | "nvidia_nim" => "nvidia_nim".into(),
        "hf" | "huggingface" => "huggingface".into(),
        "x-ai" | "xai" => "xai".into(),
        _ => p,
    }
}

/// The parsed cost map.
#[derive(Debug, Default)]
pub struct ModelCostMap {
    entries: HashMap<String, Arc<ModelCostEntry>>,
}

impl ModelCostMap {
    /// Parses a LiteLLM-format map (a JSON object keyed by model). The `sample_spec`
    /// documentation entry and non-object values are skipped.
    pub fn from_json(json: &str) -> Result<Self> {
        let value: Value =
            serde_json::from_str(json).map_err(|e| anyhow!("model cost map: {e}"))?;
        let obj = value
            .as_object()
            .ok_or_else(|| anyhow!("model cost map is not a JSON object"))?;
        let entries = obj
            .iter()
            .filter(|(k, _)| k.as_str() != "sample_spec")
            .filter_map(|(k, v)| {
                v.as_object()
                    .map(|o| (k.clone(), Arc::new(ModelCostEntry::from_json(k, o))))
            })
            .collect();
        Ok(Self { entries })
    }

    /// The embedded LiteLLM map plus the legacy `data/pricing.json` entries for models
    /// the map does not list. Parsed once.
    pub fn embedded() -> &'static ModelCostMap {
        static MAP: OnceLock<ModelCostMap> = OnceLock::new();
        MAP.get_or_init(|| {
            let mut map = ModelCostMap::from_json(EMBEDDED_MAP_JSON)
                .expect("embedded data/model_prices_and_context_window.json must parse");
            for entry in super::pricing::legacy_entries() {
                let bare = entry.key.clone();
                let keyed = entry
                    .litellm_provider
                    .as_deref()
                    .map(|p| format!("{p}/{bare}"));
                if map.entries.contains_key(&bare)
                    || keyed.as_ref().is_some_and(|k| map.entries.contains_key(k))
                {
                    continue;
                }
                let entry = Arc::new(entry);
                if let Some(k) = keyed {
                    map.entries.insert(k, entry.clone());
                }
                map.entries.insert(bare, entry);
            }
            map
        })
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entry stored under exactly `key`.
    pub fn get(&self, key: &str) -> Option<Arc<ModelCostEntry>> {
        self.entries.get(key).cloned()
    }

    /// Adds or replaces an entry (used by tests and runtime overrides).
    pub fn insert(&mut self, entry: ModelCostEntry) {
        self.entries.insert(entry.key.clone(), Arc::new(entry));
    }

    /// Looks up a deployment model. See the module docs for the order.
    pub fn lookup(&self, model: &str, provider_hint: Option<&str>) -> Option<Arc<ModelCostEntry>> {
        let model = model.trim();
        if model.is_empty() {
            return None;
        }
        let hint = provider_hint.filter(|h| !h.is_empty());
        if let Some(hint) = hint {
            // With a provider hint, `<hint>/<model>` wins, and a bare entry is only
            // used if it belongs to the hinted provider.
            if let Some(e) = self.entries.get(&format!("{hint}/{model}")) {
                return Some(e.clone());
            }
            if let Some(e) = self.entries.get(model) {
                if matches_family(e, hint) {
                    return Some(e.clone());
                }
            }
        } else if let Some(e) = self.entries.get(model) {
            return Some(e.clone());
        }
        let (prefix, mut rest) = model.split_once('/')?;
        let family = provider_hint.unwrap_or(prefix);
        loop {
            if let Some(e) = self.entries.get(rest) {
                if matches_family(e, family) || matches_family(e, prefix) {
                    return Some(e.clone());
                }
            }
            // e.g. vertex_ai/claude-… keys keep the provider prefix
            if let Some(e) = self.entries.get(&format!("{prefix}/{rest}")) {
                return Some(e.clone());
            }
            match rest.split_once('/') {
                Some((_, tail)) => rest = tail,
                None => return None,
            }
        }
    }

    /// Iterates over `(key, entry)` pairs.
    pub fn iter(&self) -> impl Iterator<Item = (&String, &Arc<ModelCostEntry>)> {
        self.entries.iter()
    }
}

fn matches_family(entry: &ModelCostEntry, provider: &str) -> bool {
    entry
        .litellm_provider
        .as_deref()
        .is_some_and(|p| provider_family(p) == provider_family(provider))
}

/// Per-deployment cost overrides, collected from a deployment's `litellm_params` and
/// `model_info`. Each field wins over the map for that field only.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CostOverrides {
    pub input_cost_per_token: Option<f64>,
    pub output_cost_per_token: Option<f64>,
    pub cache_read_input_token_cost: Option<f64>,
    pub cache_creation_input_token_cost: Option<f64>,
    /// Per-second pricing (LiteLLM `input_cost_per_second`): when set on the deployment,
    /// [`cost_for_response`] bills elapsed time instead of tokens.
    pub input_cost_per_second: Option<f64>,
    pub output_cost_per_second: Option<f64>,
    /// `custom_llm_provider`, used as a lookup hint.
    pub provider: Option<String>,
    /// `base_model` (LiteLLM uses it to price Azure deployments with custom names).
    pub base_model: Option<String>,
}

impl CostOverrides {
    /// Collects overrides from a deployment: `litellm_params` first, then `model_info`.
    pub fn from_deployment(deployment: &ModelConfig) -> Self {
        let params = &deployment.litellm_params.additional_params;
        let p = |k: &str| num(params.get(k));
        let info = deployment.model_info.as_ref();
        let text = |k: &str| {
            params
                .get(k)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        Self {
            input_cost_per_token: p("input_cost_per_token")
                .or_else(|| info.and_then(|i| i.input_cost_per_token)),
            output_cost_per_token: p("output_cost_per_token")
                .or_else(|| info.and_then(|i| i.output_cost_per_token)),
            cache_read_input_token_cost: p("cache_read_input_token_cost"),
            cache_creation_input_token_cost: p("cache_creation_input_token_cost"),
            input_cost_per_second: p("input_cost_per_second"),
            output_cost_per_second: p("output_cost_per_second"),
            provider: text("custom_llm_provider"),
            base_model: text("base_model"),
        }
    }

    fn has_token_prices(&self) -> bool {
        self.input_cost_per_token.is_some() || self.output_cost_per_token.is_some()
    }
}

fn warned_unknown(model: &str) -> bool {
    static WARNED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    let set = WARNED.get_or_init(|| Mutex::new(HashSet::new()));
    match set.lock() {
        Ok(mut s) => !s.insert(model.to_string()),
        Err(_) => true,
    }
}

/// The map entry for a model (no overrides applied).
pub fn model_info(model: &str) -> Option<ModelCostEntry> {
    ModelCostMap::embedded()
        .lookup(model, None)
        .map(|e| (*e).clone())
}

/// The effective pricing for a deployment model: the map entry (looked up by
/// `base_model` first when set) with the overrides applied. `None`, with a one-time
/// warning, when neither the map nor the overrides price the model.
pub fn resolve_pricing(
    deployment_model: &str,
    overrides: &CostOverrides,
) -> Option<ModelCostEntry> {
    let map = ModelCostMap::embedded();
    let hint = overrides.provider.as_deref();
    let found = overrides
        .base_model
        .as_deref()
        .and_then(|b| map.lookup(b, hint))
        .or_else(|| map.lookup(deployment_model, hint));
    let mut entry = match found {
        Some(e) => (*e).clone(),
        None if overrides.has_token_prices()
            || overrides.input_cost_per_second.is_some()
            || overrides.output_cost_per_second.is_some() =>
        {
            ModelCostEntry {
                key: deployment_model.to_string(),
                ..Default::default()
            }
        }
        None => {
            if !warned_unknown(deployment_model) {
                tracing::warn!(
                    model = deployment_model,
                    "model not in the cost map and no input_cost_per_token/output_cost_per_token \
                     set on the deployment; its cost is recorded as 0"
                );
            }
            return None;
        }
    };
    if let Some(v) = overrides.input_cost_per_token {
        entry.input_cost_per_token = Some(v);
    }
    if let Some(v) = overrides.output_cost_per_token {
        entry.output_cost_per_token = Some(v);
    }
    if let Some(v) = overrides.cache_read_input_token_cost {
        entry.cache_read_input_token_cost = Some(v);
    }
    if let Some(v) = overrides.cache_creation_input_token_cost {
        entry.cache_creation_input_token_cost = Some(v);
    }
    if let Some(v) = overrides.input_cost_per_second {
        entry.input_cost_per_second = Some(v);
    }
    if let Some(v) = overrides.output_cost_per_second {
        entry.output_cost_per_second = Some(v);
    }
    Some(entry)
}

/// Token counts read from a usage object.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UsageTokens {
    /// Input tokens billed at the normal input rate (excludes cache reads and writes).
    pub uncached_input: u64,
    pub cache_read: u64,
    pub cache_creation: u64,
    /// All output tokens, including reasoning tokens.
    pub output: u64,
    pub reasoning: u64,
}

fn u64_at(v: &Value, path: &[&str]) -> Option<u64> {
    let mut cur = v;
    for p in path {
        cur = cur.get(*p)?;
    }
    uint(Some(cur))
}

impl UsageTokens {
    /// Reads an OpenAI-shaped usage object (`prompt_tokens` includes cached tokens,
    /// reported in `prompt_tokens_details.cached_tokens` and/or
    /// `cache_read_input_tokens` / `cache_creation_input_tokens`) or an Anthropic
    /// Messages usage object (`input_tokens` excludes cache reads and writes).
    pub fn from_usage(usage: &Value) -> Self {
        let cache_read = u64_at(usage, &["prompt_tokens_details", "cached_tokens"])
            .or_else(|| u64_at(usage, &["cache_read_input_tokens"]))
            .unwrap_or(0);
        let cache_creation = u64_at(usage, &["prompt_tokens_details", "cache_creation_tokens"])
            .or_else(|| u64_at(usage, &["cache_creation_input_tokens"]))
            .unwrap_or(0);
        let reasoning =
            u64_at(usage, &["completion_tokens_details", "reasoning_tokens"]).unwrap_or(0);
        if let Some(prompt) = u64_at(usage, &["prompt_tokens"]) {
            Self {
                uncached_input: prompt.saturating_sub(cache_read + cache_creation),
                cache_read,
                cache_creation,
                output: u64_at(usage, &["completion_tokens"]).unwrap_or(0),
                reasoning,
            }
        } else {
            // Anthropic Messages (and Responses API `input_tokens`/`output_tokens`).
            let input = u64_at(usage, &["input_tokens"]).unwrap_or(0);
            let responses_cached =
                u64_at(usage, &["input_tokens_details", "cached_tokens"]).unwrap_or(0);
            let reasoning =
                u64_at(usage, &["output_tokens_details", "reasoning_tokens"]).unwrap_or(reasoning);
            if responses_cached > 0 {
                // Responses API: input_tokens includes cached tokens.
                Self {
                    uncached_input: input.saturating_sub(responses_cached),
                    cache_read: responses_cached,
                    cache_creation: 0,
                    output: u64_at(usage, &["output_tokens"]).unwrap_or(0),
                    reasoning,
                }
            } else {
                Self {
                    uncached_input: input,
                    cache_read,
                    cache_creation,
                    output: u64_at(usage, &["output_tokens"]).unwrap_or(0),
                    reasoning,
                }
            }
        }
    }
}

/// An itemised cost in USD.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct CostBreakdown {
    pub input_cost: f64,
    pub cache_read_cost: f64,
    pub cache_creation_cost: f64,
    pub output_cost: f64,
    pub reasoning_cost: f64,
    pub total: f64,
    /// The map key used, `None` when the model was unpriced (all costs 0).
    pub matched_key: Option<String>,
}

/// Prices token counts with an already-resolved entry.
pub fn price_tokens(entry: &ModelCostEntry, t: &UsageTokens) -> CostBreakdown {
    let input_rate = entry.input_cost_per_token.unwrap_or(0.0);
    let output_rate = entry.output_cost_per_token.unwrap_or(0.0);
    let input_cost = t.uncached_input as f64 * input_rate;
    let cache_read_cost =
        t.cache_read as f64 * entry.cache_read_input_token_cost.unwrap_or(input_rate);
    let cache_creation_cost =
        t.cache_creation as f64 * entry.cache_creation_input_token_cost.unwrap_or(input_rate);
    let (output_cost, reasoning_cost) = match entry.output_cost_per_reasoning_token {
        Some(r) => {
            let reasoning = t.reasoning.min(t.output);
            (
                (t.output - reasoning) as f64 * output_rate,
                reasoning as f64 * r,
            )
        }
        None => (t.output as f64 * output_rate, 0.0),
    };
    CostBreakdown {
        input_cost,
        cache_read_cost,
        cache_creation_cost,
        output_cost,
        reasoning_cost,
        total: input_cost + cache_read_cost + cache_creation_cost + output_cost + reasoning_cost,
        matched_key: Some(entry.key.clone()),
    }
}

/// Itemised cost of a chat/completion/embedding response's `usage` object.
pub fn breakdown_for_usage(
    deployment_model: &str,
    usage: &Value,
    overrides: &CostOverrides,
) -> CostBreakdown {
    match resolve_pricing(deployment_model, overrides) {
        Some(entry) => price_tokens(&entry, &UsageTokens::from_usage(usage)),
        None => CostBreakdown::default(),
    }
}

/// Cost in USD of a response's `usage` object for a deployment model. 0 for unknown models.
pub fn cost_for_usage(deployment_model: &str, usage: &Value, overrides: &CostOverrides) -> f64 {
    breakdown_for_usage(deployment_model, usage, overrides).total
}

/// Like [`cost_for_usage`], but when the deployment sets `input_cost_per_second` /
/// `output_cost_per_second` and the response time is known, bills the elapsed time
/// instead of tokens (LiteLLM's behaviour for per-second-priced deployments).
pub fn cost_for_response(
    deployment_model: &str,
    usage: &Value,
    response_seconds: Option<f64>,
    overrides: &CostOverrides,
) -> f64 {
    if let Some(secs) = response_seconds {
        let per_sec = overrides.input_cost_per_second.unwrap_or(0.0)
            + overrides.output_cost_per_second.unwrap_or(0.0);
        if per_sec > 0.0 {
            return per_sec * secs.max(0.0);
        }
    }
    cost_for_usage(deployment_model, usage, overrides)
}

/// Embedding cost: input tokens at `input_cost_per_token`.
pub fn embedding_cost(deployment_model: &str, input_tokens: u64, overrides: &CostOverrides) -> f64 {
    resolve_pricing(deployment_model, overrides)
        .and_then(|e| e.input_cost_per_token)
        .map(|r| r * input_tokens as f64)
        .unwrap_or(0.0)
}

fn parse_size(size: &str) -> Option<(u64, u64)> {
    let (w, h) = size.trim().split_once(['x', 'X'])?;
    Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
}

/// Image generation cost for `n` images. Tries the map's size/quality-specific keys
/// (`hd/1024-x-1024/dall-e-3`, `1024-x-1024/dall-e-3`, also under the deployment's
/// provider prefix), then the model's own `output_cost_per_image`, then per-pixel
/// pricing (`output_cost_per_pixel`/`input_cost_per_pixel` × width × height). 0 when
/// the map has no per-image or per-pixel price (token-priced image models such as
/// `gpt-image-1` are priced from `usage` with [`cost_for_usage`]).
pub fn image_cost(
    deployment_model: &str,
    n: u32,
    size: Option<&str>,
    quality: Option<&str>,
    overrides: &CostOverrides,
) -> f64 {
    let map = ModelCostMap::embedded();
    let n = n.max(1) as f64;
    let (prefix, bare) = match deployment_model.split_once('/') {
        Some((p, b)) => (Some(p), b),
        None => (None, deployment_model),
    };
    let mut candidates = Vec::new();
    if let Some(sz) = size {
        let sz = sz.replace(['x', 'X'], "-x-");
        let quality = quality.unwrap_or("standard");
        for q in [Some(quality), None] {
            let key = match q {
                Some(q) => format!("{q}/{sz}/{bare}"),
                None => format!("{sz}/{bare}"),
            };
            if let Some(p) = prefix {
                candidates.push(format!("{p}/{key}"));
            }
            candidates.push(key);
        }
    }
    let pixels = size.and_then(parse_size).map(|(w, h)| (w * h) as f64);
    let price = |e: &ModelCostEntry| -> Option<f64> {
        if let Some(c) = e.output_cost_per_image {
            return Some(c);
        }
        let per_px = e
            .output_cost_per_pixel
            .filter(|c| *c > 0.0)
            .or(e.input_cost_per_pixel.filter(|c| *c > 0.0))?;
        Some(per_px * pixels?)
    };
    for key in &candidates {
        if let Some(c) = map.get(key).as_deref().and_then(price) {
            return c * n;
        }
    }
    resolve_pricing(deployment_model, overrides)
        .as_ref()
        .and_then(price)
        .map(|c| c * n)
        .unwrap_or(0.0)
}

/// Audio transcription/translation cost: `input_cost_per_second` × audio seconds.
pub fn transcription_cost(deployment_model: &str, seconds: f64, overrides: &CostOverrides) -> f64 {
    resolve_pricing(deployment_model, overrides)
        .and_then(|e| e.input_cost_per_second)
        .map(|r| r * seconds.max(0.0))
        .unwrap_or(0.0)
}

/// Text-to-speech cost: `input_cost_per_character` × characters of input text.
pub fn speech_cost(deployment_model: &str, characters: u64, overrides: &CostOverrides) -> f64 {
    resolve_pricing(deployment_model, overrides)
        .and_then(|e| e.input_cost_per_character)
        .map(|r| r * characters as f64)
        .unwrap_or(0.0)
}

/// Pre-request estimate: `prompt_tokens` × input price + output tokens × output price,
/// where output tokens are `max_output_tokens` (the request's `max_tokens` or
/// `max_completion_tokens`) or, when unset, [`DEFAULT_ESTIMATED_OUTPUT_TOKENS`] capped at
/// the model's `max_output_tokens`. 0 for unknown models.
pub fn estimate_request_cost(
    deployment_model: &str,
    prompt_tokens: u64,
    max_output_tokens: Option<u64>,
    overrides: &CostOverrides,
) -> f64 {
    let Some(entry) = resolve_pricing(deployment_model, overrides) else {
        return 0.0;
    };
    let output = max_output_tokens.unwrap_or_else(|| {
        let default = DEFAULT_ESTIMATED_OUTPUT_TOKENS as u64;
        entry.max_output_tokens.map_or(default, |m| m.min(default))
    });
    prompt_tokens as f64 * entry.input_cost_per_token.unwrap_or(0.0)
        + output as f64 * entry.output_cost_per_token.unwrap_or(0.0)
}

/// The output-token limit a chat request sets: `max_completion_tokens`, else `max_tokens`.
pub fn requested_max_output_tokens(params: &HashMap<String, Value>) -> Option<u64> {
    uint(params.get("max_completion_tokens")).or_else(|| uint(params.get("max_tokens")))
}

/// Conservative estimate for a model group: the highest estimate across the group's
/// deployments (the router may pick any of them). When no deployment is named
/// `model_name`, `model_name` itself is treated as the deployment model.
pub fn estimate_for_model_group(
    deployments: &[ModelConfig],
    model_name: &str,
    prompt_tokens: u64,
    max_output_tokens: Option<u64>,
) -> f64 {
    let mut best: Option<f64> = None;
    for d in deployments.iter().filter(|d| d.model_name == model_name) {
        let c = estimate_request_cost(
            &d.litellm_params.model,
            prompt_tokens,
            max_output_tokens,
            &CostOverrides::from_deployment(d),
        );
        best = Some(best.map_or(c, |b: f64| b.max(c)));
    }
    best.unwrap_or_else(|| {
        estimate_request_cost(
            model_name,
            prompt_tokens,
            max_output_tokens,
            &CostOverrides::default(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxy::config::{LiteLLMParams, ModelInfo};
    use serde_json::json;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-12_f64.max(b.abs() * 1e-9)
    }

    fn deployment(model: &str, extra: Value, info: Option<ModelInfo>) -> ModelConfig {
        let additional_params = extra
            .as_object()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .collect();
        ModelConfig {
            model_name: "my-group".into(),
            litellm_params: LiteLLMParams {
                model: model.into(),
                additional_params,
                ..Default::default()
            },
            model_info: info,
            rpm: None,
            tpm: None,
            tags: None,
        }
    }

    #[test]
    fn embedded_map_parses_with_expected_entries() {
        let map = ModelCostMap::embedded();
        assert!(map.len() > 1000, "map has {} entries", map.len());
        let gpt4o = map.get("gpt-4o").expect("gpt-4o");
        assert_eq!(gpt4o.litellm_provider.as_deref(), Some("openai"));
        assert_eq!(gpt4o.mode.as_deref(), Some("chat"));
        assert!(gpt4o.input_cost_per_token.unwrap() > 0.0);
        assert!(gpt4o.output_cost_per_token.unwrap() > gpt4o.input_cost_per_token.unwrap());
        assert!(gpt4o.max_input_tokens.unwrap() >= 128_000);
        assert_eq!(gpt4o.supports("vision"), Some(true));
        assert!(gpt4o.cache_read_input_token_cost.is_some());
        let emb = map.get("text-embedding-3-small").expect("embedding model");
        assert_eq!(emb.mode.as_deref(), Some("embedding"));
        assert!(map.get("sample_spec").is_none());
        // Legacy fallback for a model the LiteLLM map no longer lists.
        let legacy = map.lookup("anthropic/claude-3-5-sonnet-20241022", None);
        assert!(legacy.is_some());
    }

    #[test]
    fn data_readme_carries_attribution() {
        // The file the crate embeds is the one data/README.md describes.
        let readme = include_str!("../../../data/README.md");
        assert!(readme.contains("- Commit: `"));
        assert!(readme.contains("MIT License"));
        assert!(readme.contains("Copyright (c) 2023 Berri AI"));
    }

    #[test]
    fn lookup_strips_provider_prefix_with_family_check() {
        let map = ModelCostMap::embedded();
        assert_eq!(map.lookup("openai/gpt-4o", None).unwrap().key, "gpt-4o");
        assert_eq!(map.lookup("gpt-4o", None).unwrap().key, "gpt-4o");
        assert_eq!(
            map.lookup("azure/gpt-4o", None).unwrap().key,
            "azure/gpt-4o"
        );
        let bedrock = map
            .lookup("bedrock/anthropic.claude-3-5-sonnet-20240620-v1:0", None)
            .unwrap();
        assert_eq!(bedrock.key, "anthropic.claude-3-5-sonnet-20240620-v1:0");
        let converse = map
            .lookup(
                "bedrock/converse/anthropic.claude-3-5-sonnet-20240620-v1:0",
                None,
            )
            .unwrap();
        assert_eq!(converse.key, "anthropic.claude-3-5-sonnet-20240620-v1:0");
        assert_eq!(
            map.lookup("vertex_ai/claude-3-5-sonnet@20240620", None)
                .unwrap()
                .key,
            "vertex_ai/claude-3-5-sonnet@20240620"
        );
        assert_eq!(
            map.lookup("anthropic/claude-sonnet-4-5", None).unwrap().key,
            "claude-sonnet-4-5"
        );
        // Provider hint (custom_llm_provider) for a bare model name.
        assert_eq!(
            map.lookup("gemini-2.5-pro", Some("gemini")).unwrap().key,
            "gemini/gemini-2.5-pro"
        );
        // A hint from another provider does not borrow the bare entry.
        assert!(map.lookup("gpt-4o", Some("hosted_vllm")).is_none());
        assert_eq!(map.lookup("gpt-4o", Some("openai")).unwrap().key, "gpt-4o");
        // A different provider's model of the same name is not borrowed.
        assert!(map.lookup("together_ai/gpt-4o", None).is_none());
        assert!(map.lookup("my-company/internal-model", None).is_none());
        assert!(map.lookup("", None).is_none());
    }

    #[test]
    fn provider_families() {
        assert_eq!(provider_family("vertex_ai-language-models"), "vertex_ai");
        assert_eq!(provider_family("bedrock_converse"), "bedrock");
        assert_eq!(provider_family("azure_openai"), "azure");
        assert_eq!(provider_family("text-completion-openai"), "openai");
        assert_eq!(provider_family("Groq"), "groq");
    }

    #[test]
    fn deployment_model_priced_from_map() {
        let usage = json!({"prompt_tokens": 1000, "completion_tokens": 500});
        let e = model_info("gpt-4o").unwrap();
        let expected =
            1000.0 * e.input_cost_per_token.unwrap() + 500.0 * e.output_cost_per_token.unwrap();
        let cost = cost_for_usage("openai/gpt-4o", &usage, &CostOverrides::default());
        assert!(approx(cost, expected), "{cost} vs {expected}");
    }

    #[test]
    fn overrides_take_precedence_per_field() {
        let usage = json!({"prompt_tokens": 1000, "completion_tokens": 1000});
        let map_out = model_info("gpt-4o").unwrap().output_cost_per_token.unwrap();

        // litellm_params override on input only: output still from the map.
        let d = deployment("openai/gpt-4o", json!({"input_cost_per_token": 0.5}), None);
        let o = CostOverrides::from_deployment(&d);
        assert!(approx(
            cost_for_usage(&d.litellm_params.model, &usage, &o),
            500.0 + 1000.0 * map_out
        ));

        // model_info costs apply when litellm_params has none ...
        let info = ModelInfo {
            max_tokens: None,
            input_cost_per_token: Some(0.25),
            output_cost_per_token: Some(0.75),
            supports_streaming: None,
            supports_function_calling: None,
            supports_vision: None,
            ..Default::default()
        };
        let d = deployment("openai/gpt-4o", json!({}), Some(info.clone()));
        let o = CostOverrides::from_deployment(&d);
        assert!(approx(cost_for_usage("openai/gpt-4o", &usage, &o), 1000.0));

        // ... and litellm_params beats model_info.
        let d = deployment(
            "openai/gpt-4o",
            json!({"input_cost_per_token": "0.5", "output_cost_per_token": 1.0}),
            Some(info),
        );
        let o = CostOverrides::from_deployment(&d);
        assert!(approx(cost_for_usage("openai/gpt-4o", &usage, &o), 1500.0));

        // A model the map does not know is priced from overrides alone.
        let d = deployment(
            "hosted_vllm/my-llama",
            json!({"input_cost_per_token": 0.001, "output_cost_per_token": 0.002}),
            None,
        );
        let o = CostOverrides::from_deployment(&d);
        assert!(approx(
            cost_for_usage("hosted_vllm/my-llama", &usage, &o),
            3.0
        ));
    }

    #[test]
    fn unknown_model_costs_zero() {
        let usage = json!({"prompt_tokens": 1000, "completion_tokens": 1000});
        let b = breakdown_for_usage("acme/no-such-model", &usage, &CostOverrides::default());
        assert_eq!(b.total, 0.0);
        assert!(b.matched_key.is_none());
        // Second call hits the warn-once path.
        assert_eq!(
            cost_for_usage("acme/no-such-model", &usage, &CostOverrides::default()),
            0.0
        );
        assert_eq!(
            estimate_request_cost("acme/no-such-model", 10, Some(10), &Default::default()),
            0.0
        );
    }

    #[test]
    fn openai_cached_tokens_use_cache_read_price() {
        let e = model_info("gpt-4o").unwrap();
        let (i, o, c) = (
            e.input_cost_per_token.unwrap(),
            e.output_cost_per_token.unwrap(),
            e.cache_read_input_token_cost.unwrap(),
        );
        let usage = json!({
            "prompt_tokens": 1000, "completion_tokens": 100,
            "prompt_tokens_details": {"cached_tokens": 600}
        });
        let b = breakdown_for_usage("gpt-4o", &usage, &CostOverrides::default());
        assert!(approx(b.input_cost, 400.0 * i));
        assert!(approx(b.cache_read_cost, 600.0 * c));
        assert!(approx(b.total, 400.0 * i + 600.0 * c + 100.0 * o));
        assert!(
            b.total
                < cost_for_usage(
                    "gpt-4o",
                    &json!({"prompt_tokens": 1000, "completion_tokens": 100}),
                    &CostOverrides::default()
                )
        );
    }

    #[test]
    fn anthropic_cache_fields_priced() {
        let e = model_info("claude-sonnet-4-5").unwrap();
        let (i, o) = (
            e.input_cost_per_token.unwrap(),
            e.output_cost_per_token.unwrap(),
        );
        let (cr, cw) = (
            e.cache_read_input_token_cost.unwrap(),
            e.cache_creation_input_token_cost.unwrap(),
        );
        let expected = 10.0 * i + 100.0 * cr + 20.0 * cw + 5.0 * o;
        // Native Anthropic usage: input_tokens excludes cache tokens.
        let native = json!({"input_tokens": 10, "output_tokens": 5,
            "cache_read_input_tokens": 100, "cache_creation_input_tokens": 20});
        let c = cost_for_usage("anthropic/claude-sonnet-4-5", &native, &Default::default());
        assert!(approx(c, expected), "{c} vs {expected}");
        // The same usage after UltraLLM's OpenAI translation (prompt_tokens includes them).
        let translated = crate::providers::anthropic::anthropic_usage_to_openai(&native);
        let c = cost_for_usage(
            "anthropic/claude-sonnet-4-5",
            &translated,
            &Default::default(),
        );
        assert!(approx(c, expected), "{c} vs {expected}");
    }

    #[test]
    fn reasoning_tokens_use_reasoning_rate_when_listed() {
        let mut entry = ModelCostEntry {
            key: "r".into(),
            input_cost_per_token: Some(1.0),
            output_cost_per_token: Some(2.0),
            output_cost_per_reasoning_token: Some(3.0),
            ..Default::default()
        };
        let usage = json!({"prompt_tokens": 1, "completion_tokens": 10,
            "completion_tokens_details": {"reasoning_tokens": 4}});
        let t = UsageTokens::from_usage(&usage);
        assert_eq!(price_tokens(&entry, &t).total, 1.0 + 6.0 * 2.0 + 4.0 * 3.0);
        entry.output_cost_per_reasoning_token = None;
        assert_eq!(price_tokens(&entry, &t).total, 1.0 + 10.0 * 2.0);
    }

    #[test]
    fn embeddings_images_audio() {
        let emb = model_info("text-embedding-3-small").unwrap();
        assert!(approx(
            embedding_cost("openai/text-embedding-3-small", 1000, &Default::default()),
            1000.0 * emb.input_cost_per_token.unwrap()
        ));

        let whisper = model_info("whisper-1").unwrap();
        assert!(approx(
            transcription_cost("whisper-1", 60.0, &Default::default()),
            60.0 * whisper.input_cost_per_second.unwrap()
        ));

        let tts = model_info("tts-1").unwrap();
        assert!(approx(
            speech_cost("openai/tts-1", 100, &Default::default()),
            100.0 * tts.input_cost_per_character.unwrap()
        ));

        // Per-image price on the model entry.
        let aiml = ModelCostMap::embedded().get("aiml/dall-e-3").unwrap();
        assert!(approx(
            image_cost("aiml/dall-e-3", 2, None, None, &Default::default()),
            2.0 * aiml.output_cost_per_image.unwrap()
        ));
        // Size/quality keyed, per-pixel price (azure/hd/1024-x-1024/dall-e-3).
        let hd = ModelCostMap::embedded()
            .get("azure/hd/1024-x-1024/dall-e-3")
            .unwrap();
        let px = hd
            .input_cost_per_pixel
            .or(hd.output_cost_per_pixel)
            .unwrap();
        assert!(approx(
            image_cost(
                "azure/dall-e-3",
                1,
                Some("1024x1024"),
                Some("hd"),
                &Default::default()
            ),
            px * 1024.0 * 1024.0
        ));
        assert_eq!(
            image_cost("acme/unknown-image", 1, None, None, &Default::default()),
            0.0
        );
    }

    #[test]
    fn per_second_deployment_pricing() {
        let o = CostOverrides {
            input_cost_per_second: Some(0.01),
            ..Default::default()
        };
        let usage = json!({"prompt_tokens": 1000, "completion_tokens": 1000});
        assert!(approx(
            cost_for_response("sagemaker/my-endpoint", &usage, Some(2.5), &o),
            0.025
        ));
        // Without a duration it falls back to tokens, which are unpriced here.
        assert_eq!(
            cost_for_response("sagemaker/my-endpoint", &usage, None, &o),
            0.0
        );
    }

    #[test]
    fn estimate_uses_map_and_max_tokens() {
        let e = model_info("gpt-4o").unwrap();
        let (i, o) = (
            e.input_cost_per_token.unwrap(),
            e.output_cost_per_token.unwrap(),
        );
        assert!(approx(
            estimate_request_cost("gpt-4o", 100, Some(50), &Default::default()),
            100.0 * i + 50.0 * o
        ));
        assert!(approx(
            estimate_request_cost("gpt-4o", 100, None, &Default::default()),
            100.0 * i + DEFAULT_ESTIMATED_OUTPUT_TOKENS as f64 * o
        ));
        let mut params = HashMap::new();
        params.insert("max_tokens".to_string(), json!(10));
        assert_eq!(requested_max_output_tokens(&params), Some(10));
        params.insert("max_completion_tokens".to_string(), json!(20));
        assert_eq!(requested_max_output_tokens(&params), Some(20));

        // Group estimate takes the most expensive deployment.
        let cheap = deployment("openai/gpt-4o-mini", json!({}), None);
        let dear = deployment("openai/gpt-4o", json!({}), None);
        let group = estimate_for_model_group(&[cheap, dear], "my-group", 100, Some(50));
        assert!(approx(group, 100.0 * i + 50.0 * o));
        // A name with no deployment is looked up directly.
        assert!(approx(
            estimate_for_model_group(&[], "gpt-4o", 100, Some(50)),
            100.0 * i + 50.0 * o
        ));
    }
}
