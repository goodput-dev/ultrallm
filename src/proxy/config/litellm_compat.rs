//! Loading LiteLLM-format config files unchanged.
//!
//! A LiteLLM `config.yaml` is parsed into a YAML value tree first, and these steps run on
//! the tree before it is turned into a [`ProxyConfig`](super::ProxyConfig):
//!
//! 1. `include:` files are merged in (paths relative to the including file).
//! 2. `environment_variables:` are exported into the process environment.
//! 3. `os.environ/NAME` and `${NAME}` / `${NAME:-default}` references are resolved in
//!    every string value. A whole-value `os.environ/NAME` whose variable is unset becomes
//!    `null` with a warning, as in LiteLLM; an unset `${NAME}` without a default is an
//!    error.
//! 4. LiteLLM shapes are normalised onto the fields ultrallm reads: fallbacks given as a
//!    list of one-key maps, `default_fallbacks` as a flat list, `context_window_fallbacks` /
//!    `content_policy_fallbacks` in `litellm_settings` or `router_settings`,
//!    `model_group_alias` targets given as `{model, hidden}`, `num_retries` /
//!    `request_timeout` from `litellm_settings`, `tags` inside `litellm_params`, and
//!    `retry_policy` / `allowed_fails_policy` given as LiteLLM's per-exception maps.
//! 5. Keys ultrallm does not act on are listed in one warning per section, so nothing in
//!    a migrated config is ignored silently.

use anyhow::{anyhow, Context, Result};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Maximum depth of nested `include:` files.
const MAX_INCLUDE_DEPTH: usize = 8;

/// Parse YAML text into a value tree, merge `include:` files relative to `base_dir`, apply
/// `environment_variables`, resolve env references, normalise LiteLLM shapes and warn about
/// unsupported keys. Returns the tree ready for `serde_json::from_value`.
pub fn load_tree(yaml: &str, base_dir: Option<&Path>) -> Result<Value> {
    let mut tree = parse_yaml(yaml)?;
    merge_includes(&mut tree, base_dir, 0)?;
    apply_environment_variables(&mut tree)?;
    resolve_env_refs(&mut tree, None)?;
    normalize(&mut tree)?;
    for warning in unsupported_key_warnings(&tree) {
        tracing::warn!("{warning}");
    }
    Ok(tree)
}

fn parse_yaml(yaml: &str) -> Result<Value> {
    let tree: Value = serde_saphyr::from_str(yaml).context("config is not valid YAML")?;
    match tree {
        Value::Object(_) => Ok(tree),
        Value::Null => Err(anyhow!("config file is empty")),
        _ => Err(anyhow!(
            "config file must be a YAML mapping at the top level"
        )),
    }
}

// ---------------------------------------------------------------------------------------
// include:
// ---------------------------------------------------------------------------------------

fn merge_includes(tree: &mut Value, base_dir: Option<&Path>, depth: usize) -> Result<()> {
    let Some(obj) = tree.as_object_mut() else {
        return Ok(());
    };
    let Some(includes) = obj.remove("include") else {
        return Ok(());
    };
    if depth >= MAX_INCLUDE_DEPTH {
        return Err(anyhow!(
            "config include: nested deeper than {MAX_INCLUDE_DEPTH} levels"
        ));
    }
    let files: Vec<String> = match includes {
        Value::String(s) => vec![s],
        Value::Array(items) => items
            .into_iter()
            .map(|v| match v {
                Value::String(s) => Ok(s),
                other => Err(anyhow!(
                    "config include: entries must be paths, got {other}"
                )),
            })
            .collect::<Result<_>>()?,
        Value::Null => Vec::new(),
        other => {
            return Err(anyhow!(
                "config include: must be a list of paths, got {other}"
            ))
        }
    };
    for file in files {
        let path = resolve_path(base_dir, &file);
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("config include: cannot read {}", path.display()))?;
        let mut included = parse_yaml(&text)
            .with_context(|| format!("config include: {} is not valid", path.display()))?;
        merge_includes(&mut included, path.parent(), depth + 1)?;
        merge_into(obj, included, &path)?;
    }
    Ok(())
}

fn resolve_path(base_dir: Option<&Path>, file: &str) -> PathBuf {
    let p = Path::new(file);
    match base_dir {
        Some(dir) if p.is_relative() => dir.join(p),
        _ => p.to_path_buf(),
    }
}

/// Merge an included file into the main tree: lists are appended, mappings merged key by
/// key, and a scalar set in both places is an error (LiteLLM refuses duplicates too).
fn merge_into(target: &mut Map<String, Value>, included: Value, path: &Path) -> Result<()> {
    let Value::Object(incl) = included else {
        return Ok(());
    };
    for (key, value) in incl {
        match (target.get_mut(&key), value) {
            (None, v) => {
                target.insert(key, v);
            }
            (Some(Value::Array(existing)), Value::Array(more)) => existing.extend(more),
            (Some(Value::Object(existing)), Value::Object(more)) => {
                for (k, v) in more {
                    if existing.contains_key(&k) {
                        return Err(anyhow!(
                            "config include: {}.{} is set both in the main config and in {}",
                            key,
                            k,
                            path.display()
                        ));
                    }
                    existing.insert(k, v);
                }
            }
            (Some(_), _) => {
                return Err(anyhow!(
                    "config include: {} is set both in the main config and in {}",
                    key,
                    path.display()
                ))
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------
// environment_variables: and env references
// ---------------------------------------------------------------------------------------

fn apply_environment_variables(tree: &mut Value) -> Result<()> {
    let Some(vars) = tree.get_mut("environment_variables") else {
        return Ok(());
    };
    // References inside environment_variables are resolved first, so one variable can be
    // built from another that is already set in the process.
    resolve_env_refs(vars, None)?;
    let Some(map) = vars.as_object() else {
        return Err(anyhow!("environment_variables must be a mapping"));
    };
    for (name, value) in map {
        let text = match value {
            Value::Null => continue,
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        // Set before any server task is spawned: config loading happens at startup.
        std::env::set_var(name, text);
    }
    Ok(())
}

const OS_ENVIRON: &str = "os.environ/";

fn shell_ref_regex() -> &'static regex::Regex {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(r"\$\{([A-Za-z_][A-Za-z0-9_]*)(?::-([^}]*))?\}").expect("valid regex")
    })
}

fn os_environ_regex() -> &'static regex::Regex {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"os\.environ/([A-Za-z_][A-Za-z0-9_]*)").expect("valid"))
}

/// Resolve env references in every string of the tree. `key` is the mapping key the value
/// sits under; it decides whether a resolved whole-value reference may become a number.
fn resolve_env_refs(value: &mut Value, key: Option<&str>) -> Result<()> {
    match value {
        Value::String(s) => {
            if let Some(resolved) = resolve_string(s, key)? {
                *value = resolved;
            }
        }
        Value::Array(items) => {
            for item in items {
                resolve_env_refs(item, key)?;
            }
        }
        Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                resolve_env_refs(v, Some(k))?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// Returns `Some(new value)` when the string contained a reference.
fn resolve_string(s: &str, key: Option<&str>) -> Result<Option<Value>> {
    // Whole-value os.environ/NAME: LiteLLM semantics, unset -> null.
    if let Some(name) = s.strip_prefix(OS_ENVIRON) {
        if is_env_name(name) {
            return Ok(Some(match std::env::var(name) {
                Ok(v) => typed_scalar(v, key),
                Err(_) => {
                    tracing::warn!(
                        "config: os.environ/{name} is not set; {} is left empty",
                        key.unwrap_or("value")
                    );
                    Value::Null
                }
            }));
        }
    }

    let whole_shell_ref = shell_ref_regex()
        .find(s)
        .is_some_and(|m| m.start() == 0 && m.end() == s.len());
    let has_os_environ = os_environ_regex().is_match(s);
    if !has_os_environ && !shell_ref_regex().is_match(s) {
        return Ok(None);
    }

    // Inline os.environ/NAME inside a longer string: unset -> empty, with a warning.
    let after_os = os_environ_regex().replace_all(s, |caps: &regex::Captures| {
        std::env::var(&caps[1]).unwrap_or_else(|_| {
            tracing::warn!(
                "config: os.environ/{} is not set; using an empty string",
                &caps[1]
            );
            String::new()
        })
    });

    let mut err = None;
    let after_shell = shell_ref_regex().replace_all(&after_os, |caps: &regex::Captures| {
        match (std::env::var(&caps[1]), caps.get(2)) {
            (Ok(v), _) => v,
            (Err(_), Some(default)) => default.as_str().to_string(),
            (Err(_), None) => {
                err.get_or_insert_with(|| {
                    anyhow!(
                        "Environment variable {} not found (referenced as ${{{}}})",
                        &caps[1],
                        &caps[1]
                    )
                });
                String::new()
            }
        }
    });
    if let Some(e) = err {
        return Err(e);
    }
    let resolved = after_shell.into_owned();
    Ok(Some(if whole_shell_ref {
        typed_scalar(resolved, key)
    } else {
        Value::String(resolved)
    }))
}

fn is_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A value that came wholly from the environment is typed like a YAML scalar would be
/// (so `port: os.environ/REDIS_PORT` is a number), except under keys that always hold text
/// (keys, tokens, secrets, URLs, names, versions, ids), which stay strings even when the
/// variable happens to be all digits.
fn typed_scalar(text: String, key: Option<&str>) -> Value {
    if key.is_some_and(is_text_key) {
        return Value::String(text);
    }
    let t = text.trim();
    if let Ok(i) = t.parse::<i64>() {
        return Value::from(i);
    }
    if let Ok(f) = t.parse::<f64>() {
        if f.is_finite() {
            return Value::from(f);
        }
    }
    match t {
        "true" | "True" | "TRUE" => Value::Bool(true),
        "false" | "False" | "FALSE" => Value::Bool(false),
        _ => Value::String(text),
    }
}

fn is_text_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    [
        "key",
        "token",
        "secret",
        "password",
        "base",
        "url",
        "uri",
        "version",
        "project",
        "location",
        "region",
        "name",
        "id",
        "host",
        "model",
        "credentials",
        "dsn",
        "org",
        "user",
        "path",
        "endpoint",
        "account",
        "deployment",
        "namespace",
        "salt",
        "cert",
    ]
    .iter()
    .any(|part| k.contains(part))
}

// ---------------------------------------------------------------------------------------
// Normalising LiteLLM shapes
// ---------------------------------------------------------------------------------------

fn normalize(tree: &mut Value) -> Result<()> {
    let root = tree.as_object_mut().expect("checked in parse_yaml");

    // Move routing-related litellm_settings into router_settings (router_settings wins).
    let mut from_litellm = Map::new();
    if let Some(Value::Object(ls)) = root.get_mut("litellm_settings") {
        for key in [
            "fallbacks",
            "default_fallbacks",
            "context_window_fallbacks",
            "content_policy_fallbacks",
            "model_group_alias",
        ] {
            if let Some(v) = ls.remove(key) {
                from_litellm.insert(key.to_string(), v);
            }
        }
        for key in [
            "num_retries",
            "request_timeout",
            "allowed_fails",
            "cooldown_time",
        ] {
            if let Some(v) = ls.get(key) {
                if !v.is_null() {
                    from_litellm.insert(key.to_string(), v.clone());
                }
            }
        }
    }

    let rs_entry = root
        .entry("router_settings")
        .or_insert_with(|| Value::Object(Map::new()));
    if rs_entry.is_null() {
        *rs_entry = Value::Object(Map::new());
    }
    let rs = rs_entry
        .as_object_mut()
        .ok_or_else(|| anyhow!("router_settings must be a mapping"))?;

    let mut fallbacks = FallbackRules::default();
    let mut ctx_fallbacks = FallbackRules::default();
    let mut policy_fallbacks = FallbackRules::default();
    // litellm_settings first, then router_settings so router_settings overrides.
    for (src_name, src) in [
        ("litellm_settings", &from_litellm),
        ("router_settings", &*rs),
    ] {
        if let Some(v) = src.get("fallbacks") {
            fallbacks.absorb(v, &format!("{src_name}.fallbacks"), true)?;
        }
        if let Some(v) = src.get("default_fallbacks") {
            fallbacks.absorb_default(v, &format!("{src_name}.default_fallbacks"))?;
        }
        if let Some(v) = src.get("context_window_fallbacks") {
            ctx_fallbacks.absorb(v, &format!("{src_name}.context_window_fallbacks"), false)?;
        }
        if let Some(v) = src.get("content_policy_fallbacks") {
            policy_fallbacks.absorb(v, &format!("{src_name}.content_policy_fallbacks"), false)?;
        }
    }
    rs.insert("fallbacks".into(), fallbacks.per_model_value());
    rs.insert(
        "default_fallbacks".into(),
        Value::Array(fallbacks.default.into_iter().map(Value::String).collect()),
    );
    rs.insert(
        "context_window_fallbacks".into(),
        ctx_fallbacks.per_model_value(),
    );
    rs.insert(
        "content_policy_fallbacks".into(),
        policy_fallbacks.per_model_value(),
    );

    if !rs.contains_key("num_retries") {
        if let Some(v) = from_litellm.get("num_retries") {
            rs.insert("num_retries".into(), v.clone());
        }
    }
    if !rs.contains_key("timeout") {
        if let Some(v) = from_litellm.get("request_timeout") {
            rs.insert("timeout".into(), v.clone());
        }
    }
    for key in ["allowed_fails", "cooldown_time"] {
        if !rs.contains_key(key) {
            if let Some(v) = from_litellm.get(key) {
                rs.insert(key.into(), v.clone());
            }
        }
    }

    // model_group_alias from litellm_settings, merged under router_settings' own entries.
    if let Some(Value::Object(from_ls)) = from_litellm.get("model_group_alias") {
        let entry = rs
            .entry("model_group_alias")
            .or_insert_with(|| Value::Object(Map::new()));
        if entry.is_null() {
            *entry = Value::Object(Map::new());
        }
        if let Value::Object(target) = entry {
            for (alias, to) in from_ls {
                target.entry(alias.clone()).or_insert_with(|| to.clone());
            }
        }
    }

    // model_group_alias: {"alias": "target"} or {"alias": {"model": "target", "hidden": true}}
    if let Some(Value::Object(aliases)) = rs.get_mut("model_group_alias") {
        let mut hidden = Vec::new();
        for (alias, target) in aliases.iter_mut() {
            if let Value::Object(obj) = target {
                let model = obj
                    .get("model")
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        anyhow!("router_settings.model_group_alias.{alias} needs a `model`")
                    })?
                    .to_string();
                if obj.get("hidden").and_then(Value::as_bool).unwrap_or(false) {
                    hidden.push(Value::String(alias.clone()));
                }
                *target = Value::String(model);
            }
        }
        if !hidden.is_empty() {
            rs.insert("hidden_model_group_aliases".into(), Value::Array(hidden));
        }
    }

    // retry_policy: LiteLLM's {"RateLimitErrorRetries": 3, ...} map is accepted as is;
    // the struct carries both shapes. Validate that values are numbers.
    for key in ["retry_policy", "allowed_fails_policy"] {
        if let Some(Value::Object(policy)) = rs.get(key) {
            for (k, v) in policy {
                if !(v.is_number() || v.is_null()) {
                    return Err(anyhow!("router_settings.{key}.{k} must be a number"));
                }
            }
        }
    }

    // model_list: tags inside litellm_params (LiteLLM) -> the entry's tags.
    if let Some(Value::Array(models)) = root.get_mut("model_list") {
        for entry in models.iter_mut() {
            let Some(entry) = entry.as_object_mut() else {
                continue;
            };
            let tags = entry
                .get("litellm_params")
                .and_then(|p| p.get("tags"))
                .cloned();
            if let Some(tags) = tags {
                if !entry.contains_key("tags") || entry["tags"].is_null() {
                    entry.insert("tags".into(), tags);
                }
            }
        }
    }
    Ok(())
}

/// Fallback rules gathered from the LiteLLM shapes.
#[derive(Default)]
struct FallbackRules {
    per_model: Vec<(String, Vec<String>)>,
    default: Vec<String>,
}

impl FallbackRules {
    fn set(&mut self, model: String, targets: Vec<String>) {
        if let Some(slot) = self.per_model.iter_mut().find(|(m, _)| *m == model) {
            slot.1 = targets;
        } else {
            self.per_model.push((model, targets));
        }
    }

    /// Accepts `[{"gpt-4": ["a", "b"]}, ...]`, `{"gpt-4": ["a"]}` and, when `flat_is_default`,
    /// a flat `["a", "b"]` (an older ultrallm shape, applied to every model).
    fn absorb(&mut self, v: &Value, what: &str, flat_is_default: bool) -> Result<()> {
        match v {
            Value::Null => Ok(()),
            Value::Object(map) => {
                for (model, targets) in map {
                    self.set(model.clone(), string_list(targets, what)?);
                }
                Ok(())
            }
            Value::Array(items) => {
                if items.iter().all(Value::is_string) {
                    if flat_is_default {
                        if !items.is_empty() {
                            tracing::warn!(
                                "config: {what} is a flat list; treating it as default_fallbacks \
                                 (LiteLLM's form is a list of {{model: [fallbacks]}} maps)"
                            );
                        }
                        self.default = string_list(v, what)?;
                        return Ok(());
                    }
                    return Err(anyhow!(
                        "{what} must map models to fallbacks, e.g. [{{\"gpt-4\": [\"gpt-4o\"]}}]"
                    ));
                }
                for item in items {
                    match item {
                        Value::Object(map) => {
                            for (model, targets) in map {
                                self.set(model.clone(), string_list(targets, what)?);
                            }
                        }
                        other => {
                            let msg = format!(
                                "{what}: each entry must be a {{model: [fallbacks]}} map, got {other}"
                            );
                            return Err(anyhow!(msg));
                        }
                    }
                }
                Ok(())
            }
            other => Err(anyhow!("{what} has an unsupported shape: {other}")),
        }
    }

    /// `default_fallbacks`: LiteLLM's flat list, or the older ultrallm `[[model, [fbs]]]`.
    fn absorb_default(&mut self, v: &Value, what: &str) -> Result<()> {
        match v {
            Value::Null => Ok(()),
            Value::Array(items) if items.iter().all(Value::is_string) => {
                self.default = string_list(v, what)?;
                Ok(())
            }
            Value::Array(items) => {
                for item in items {
                    match item.as_array().map(Vec::as_slice) {
                        Some([Value::String(model), targets]) => {
                            self.set(model.clone(), string_list(targets, what)?);
                        }
                        _ => {
                            return Err(anyhow!(
                                "{what} must be a list of model names, e.g. [\"gpt-4o-mini\"]"
                            ))
                        }
                    }
                }
                Ok(())
            }
            other => Err(anyhow!("{what} must be a list of model names, got {other}")),
        }
    }

    fn per_model_value(&self) -> Value {
        Value::Object(
            self.per_model
                .iter()
                .map(|(m, t)| {
                    (
                        m.clone(),
                        Value::Array(t.iter().cloned().map(Value::String).collect()),
                    )
                })
                .collect(),
        )
    }
}

fn string_list(v: &Value, what: &str) -> Result<Vec<String>> {
    match v {
        Value::String(s) => Ok(vec![s.clone()]),
        Value::Array(items) => items
            .iter()
            .map(|i| {
                i.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| anyhow!("{what}: fallback targets must be model names"))
            })
            .collect(),
        _ => Err(anyhow!(
            "{what}: fallback targets must be a list of model names"
        )),
    }
}

// ---------------------------------------------------------------------------------------
// Unsupported-key warnings
// ---------------------------------------------------------------------------------------

/// Top-level sections ultrallm reads.
const TOP_LEVEL: &[&str] = &[
    "model_list",
    "litellm_settings",
    "general_settings",
    "router_settings",
    "guardrails",
    "callbacks",
    "bucket_logging",
    "secrets",
    "environment_variables",
    "database",
    "ultrallm_database",
    "server",
    "ultrallm_server",
    "auth",
    "ultrallm_auth",
    "metrics",
    "caching",
    "webhooks",
    "rate_limiting",
    "plugins",
    "ultrallm_plugins",
    "sso",
    "ultrallm_sso",
    "security",
    "ultrallm_security",
];

/// `litellm_settings` keys that change ultrallm's behaviour.
const LITELLM_SETTINGS: &[&str] = &[
    "num_retries",
    "request_timeout",
    "success_callback",
    "failure_callback",
    "callbacks",
    "turn_off_message_logging",
    "redact_user_api_key_info",
    "allowed_fails",
    "cooldown_time",
    // Read by crate::proxy::cache::settings, which reports unsupported cache_params keys.
    "cache",
    "cache_params",
];

/// `router_settings` keys that change ultrallm's behaviour.
const ROUTER_SETTINGS: &[&str] = &[
    "routing_strategy",
    "fallbacks",
    "default_fallbacks",
    "context_window_fallbacks",
    "content_policy_fallbacks",
    "num_retries",
    "timeout",
    "retry_policy",
    "allowed_fails",
    "allowed_fails_policy",
    "cooldown_time",
    "disable_cooldowns",
    "max_fallbacks",
    "model_group_alias",
    "hidden_model_group_aliases",
    "enable_tag_filtering",
    "tag_filtering_match_any",
    "session_affinity",
    "health_check_interval",
    "caching_groups",
];

/// `general_settings` keys that change ultrallm's behaviour.
const GENERAL_SETTINGS: &[&str] = &[
    "master_key",
    "database_url",
    "database_connection_pool_limit",
    "database_connection_timeout",
    "allowed_routes",
    "admin_only_routes",
    "pass_through_endpoints",
    "max_request_size_mb",
    "completion_model",
    "embedding_model",
    "moderation_model",
    "image_generation_model",
    "background_health_checks",
    "health_check_interval",
];

/// One warning per section listing the keys present in the config that ultrallm parses but
/// does not act on, or does not know at all.
pub fn unsupported_key_warnings(tree: &Value) -> Vec<String> {
    let mut warnings = Vec::new();
    let Some(root) = tree.as_object() else {
        return warnings;
    };
    let unknown_top: BTreeSet<&str> = root
        .keys()
        .map(String::as_str)
        .filter(|k| !TOP_LEVEL.contains(k))
        .collect();
    if !unknown_top.is_empty() {
        warnings.push(format!(
            "config: top-level keys not supported by ultrallm are ignored: {}",
            unknown_top.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
    for (section, known) in [
        ("litellm_settings", LITELLM_SETTINGS),
        ("router_settings", ROUTER_SETTINGS),
        ("general_settings", GENERAL_SETTINGS),
    ] {
        if let Some(Value::Object(map)) = root.get(section) {
            let ignored: BTreeSet<&str> = map
                .iter()
                .filter(|(k, v)| !known.contains(&k.as_str()) && !v.is_null())
                .map(|(k, _)| k.as_str())
                .collect();
            if !ignored.is_empty() {
                warnings.push(format!(
                    "config: {section} keys not supported by ultrallm are ignored: {}",
                    ignored.into_iter().collect::<Vec<_>>().join(", ")
                ));
            }
        }
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tree(yaml: &str) -> Value {
        load_tree(yaml, None).expect("loads")
    }

    #[test]
    fn os_environ_whole_value_resolves_and_unset_is_null() {
        std::env::set_var("ULTRALLM_CFGTEST_KEY", "sk-from-env");
        std::env::remove_var("ULTRALLM_CFGTEST_MISSING");
        let t = tree(
            "model_list:\n  - model_name: m\n    litellm_params:\n      model: openai/gpt-4o\n      api_key: os.environ/ULTRALLM_CFGTEST_KEY\n      api_base: os.environ/ULTRALLM_CFGTEST_MISSING\n",
        );
        let p = &t["model_list"][0]["litellm_params"];
        assert_eq!(p["api_key"], "sk-from-env");
        assert!(p["api_base"].is_null());
    }

    #[test]
    fn env_values_with_yaml_special_characters_survive() {
        std::env::set_var("ULTRALLM_CFGTEST_SPECIAL", "a#b: c'\"d");
        let t = tree("general_settings:\n  master_key: os.environ/ULTRALLM_CFGTEST_SPECIAL\n");
        assert_eq!(t["general_settings"]["master_key"], "a#b: c'\"d");
    }

    #[test]
    fn numeric_env_values_are_typed_except_under_text_keys() {
        std::env::set_var("ULTRALLM_CFGTEST_PORT", "6380");
        std::env::set_var("ULTRALLM_CFGTEST_DIGITS", "123456");
        let t = tree(
            "litellm_settings:\n  cache_params:\n    port: os.environ/ULTRALLM_CFGTEST_PORT\n    password: os.environ/ULTRALLM_CFGTEST_DIGITS\n",
        );
        assert_eq!(t["litellm_settings"]["cache_params"]["port"], json!(6380));
        assert_eq!(
            t["litellm_settings"]["cache_params"]["password"],
            json!("123456")
        );
    }

    #[test]
    fn shell_refs_with_defaults_and_inline() {
        std::env::set_var("ULTRALLM_CFGTEST_HOST", "example.internal");
        std::env::remove_var("ULTRALLM_CFGTEST_UNSET");
        let t = tree(
            "general_settings:\n  database_url: \"postgres://u@${ULTRALLM_CFGTEST_HOST}/db\"\n  max_request_size_mb: ${ULTRALLM_CFGTEST_UNSET:-12}\n",
        );
        assert_eq!(
            t["general_settings"]["database_url"],
            "postgres://u@example.internal/db"
        );
        assert_eq!(t["general_settings"]["max_request_size_mb"], json!(12));
        assert!(load_tree(
            "general_settings:\n  master_key: ${ULTRALLM_CFGTEST_UNSET}\n",
            None
        )
        .is_err());
    }

    #[test]
    fn commented_references_are_ignored() {
        std::env::remove_var("ULTRALLM_CFGTEST_UNSET");
        let t = tree("# api_key: ${ULTRALLM_CFGTEST_UNSET}\nmodel_list: []\n");
        assert_eq!(t["model_list"], json!([]));
    }

    #[test]
    fn litellm_fallback_shapes_are_normalised() {
        let t = tree(
            r#"
router_settings:
  fallbacks: [{"gpt-4": ["gpt-4o", "gpt-4o-mini"]}, {"claude": ["gpt-4o"]}]
  context_window_fallbacks: [{"gpt-4o-mini": ["gpt-4o"]}]
litellm_settings:
  default_fallbacks: ["gpt-4o-mini"]
  content_policy_fallbacks: [{"claude": ["gpt-4o"]}]
  num_retries: 4
  request_timeout: 90
"#,
        );
        let rs = &t["router_settings"];
        assert_eq!(rs["fallbacks"]["gpt-4"], json!(["gpt-4o", "gpt-4o-mini"]));
        assert_eq!(rs["fallbacks"]["claude"], json!(["gpt-4o"]));
        assert_eq!(rs["default_fallbacks"], json!(["gpt-4o-mini"]));
        assert_eq!(
            rs["context_window_fallbacks"]["gpt-4o-mini"],
            json!(["gpt-4o"])
        );
        assert_eq!(rs["content_policy_fallbacks"]["claude"], json!(["gpt-4o"]));
        assert_eq!(rs["num_retries"], json!(4));
        assert_eq!(rs["timeout"], json!(90));
        assert!(t["litellm_settings"].get("default_fallbacks").is_none());
    }

    #[test]
    fn router_settings_override_litellm_settings() {
        let t = tree(
            r#"
litellm_settings:
  fallbacks: [{"a": ["b"]}]
  num_retries: 1
router_settings:
  fallbacks: [{"a": ["c"]}]
  num_retries: 3
"#,
        );
        assert_eq!(t["router_settings"]["fallbacks"]["a"], json!(["c"]));
        assert_eq!(t["router_settings"]["num_retries"], json!(3));
    }

    #[test]
    fn flat_fallback_list_and_legacy_default_shape_still_load() {
        let t = tree("router_settings:\n  fallbacks: [\"gpt-4o-mini\"]\n");
        assert_eq!(
            t["router_settings"]["default_fallbacks"],
            json!(["gpt-4o-mini"])
        );
        let t = tree("litellm_settings:\n  default_fallbacks: [[\"gpt-4\", [\"gpt-4o\"]]]\n");
        assert_eq!(
            t["router_settings"]["fallbacks"]["gpt-4"],
            json!(["gpt-4o"])
        );
    }

    #[test]
    fn alias_objects_and_hidden_aliases() {
        let t = tree(
            r#"
router_settings:
  model_group_alias:
    gpt-4: gpt-4o
    secret: {"model": "gpt-4o", "hidden": true}
"#,
        );
        let rs = &t["router_settings"];
        assert_eq!(rs["model_group_alias"]["gpt-4"], "gpt-4o");
        assert_eq!(rs["model_group_alias"]["secret"], "gpt-4o");
        assert_eq!(rs["hidden_model_group_aliases"], json!(["secret"]));
    }

    #[test]
    fn tags_inside_litellm_params_reach_the_entry() {
        let t = tree(
            "model_list:\n  - model_name: m\n    litellm_params:\n      model: openai/x\n      tags: [\"free\"]\n",
        );
        assert_eq!(t["model_list"][0]["tags"], json!(["free"]));
    }

    #[test]
    fn includes_are_merged_relative_to_the_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("models.yaml"),
            "model_list:\n  - model_name: b\n    litellm_params:\n      model: openai/b\n",
        )
        .unwrap();
        let main = "include:\n  - models.yaml\nmodel_list:\n  - model_name: a\n    litellm_params:\n      model: openai/a\n";
        let t = load_tree(main, Some(dir.path())).unwrap();
        let names: Vec<_> = t["model_list"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["model_name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(names, ["a", "b"]);
        assert!(t.get("include").is_none());
    }

    #[test]
    fn environment_variables_section_is_exported() {
        std::env::remove_var("ULTRALLM_CFGTEST_EXPORTED");
        let t = tree(
            "environment_variables:\n  ULTRALLM_CFGTEST_EXPORTED: \"v1\"\ngeneral_settings:\n  master_key: os.environ/ULTRALLM_CFGTEST_EXPORTED\n",
        );
        assert_eq!(std::env::var("ULTRALLM_CFGTEST_EXPORTED").unwrap(), "v1");
        assert_eq!(t["general_settings"]["master_key"], "v1");
    }

    #[test]
    fn unsupported_keys_are_reported_per_section() {
        let t = tree(
            r#"
litellm_settings:
  drop_params: true
  success_callback: ["langfuse"]
router_settings:
  routing_strategy: simple-shuffle
  enable_pre_call_checks: true
general_settings:
  master_key: sk-x
  alerting: ["slack"]
mcp_servers: {}
"#,
        );
        let w = unsupported_key_warnings(&t);
        assert!(w
            .iter()
            .any(|w| w.contains("top-level") && w.contains("mcp_servers")));
        assert!(w
            .iter()
            .any(|w| w.contains("litellm_settings") && w.contains("drop_params")));
        assert!(w
            .iter()
            .any(|w| w.contains("router_settings") && w.contains("enable_pre_call_checks")));
        assert!(w
            .iter()
            .any(|w| w.contains("general_settings") && w.contains("alerting")));
        assert!(!w.iter().any(|w| w.contains("success_callback")));
    }

    #[test]
    fn bad_fallback_shapes_are_errors() {
        assert!(load_tree(
            "router_settings:\n  context_window_fallbacks: [\"x\"]\n",
            None
        )
        .is_err());
        assert!(load_tree("router_settings:\n  fallbacks: [1, 2]\n", None).is_err());
    }
}
