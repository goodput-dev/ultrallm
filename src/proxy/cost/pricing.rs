//! Legacy pricing table (`data/pricing.json`).
//!
//! UltraLLM's original hand-maintained table of 19 models. The LiteLLM model cost map
//! (see [`super::model_map`]) supersedes it; these entries are only used for models
//! the map does not list (for example retired models).

use serde::Deserialize;
use std::collections::BTreeMap;

use super::model_map::ModelCostEntry;

/// One row of `data/pricing.json`.
#[derive(Debug, Clone, Deserialize)]
struct LegacyPricing {
    model: String,
    provider: String,
    input_cost_per_token: f64,
    output_cost_per_token: f64,
    context_window: u64,
    max_output_tokens: Option<u64>,
    #[serde(default)]
    supports_function_calling: bool,
    #[serde(default)]
    supports_vision: bool,
}

/// The legacy table as cost-map entries (mode `chat`), keyed by bare model name.
pub fn legacy_entries() -> Vec<ModelCostEntry> {
    let rows: Vec<LegacyPricing> =
        match serde_json::from_str(include_str!("../../../data/pricing.json")) {
            Ok(rows) => rows,
            Err(e) => {
                tracing::error!("data/pricing.json does not parse: {e}");
                return Vec::new();
            }
        };
    rows.into_iter()
        .map(|r| {
            let mut supports = BTreeMap::new();
            supports.insert(
                "supports_function_calling".to_string(),
                r.supports_function_calling,
            );
            supports.insert("supports_vision".to_string(), r.supports_vision);
            ModelCostEntry {
                key: r.model,
                litellm_provider: Some(r.provider),
                mode: Some("chat".into()),
                max_input_tokens: Some(r.context_window),
                max_output_tokens: r.max_output_tokens,
                input_cost_per_token: Some(r.input_cost_per_token),
                output_cost_per_token: Some(r.output_cost_per_token),
                supports,
                ..Default::default()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_table_parses() {
        let entries = legacy_entries();
        assert_eq!(entries.len(), 19);
        assert!(entries
            .iter()
            .all(|e| e.input_cost_per_token.unwrap() > 0.0 && e.litellm_provider.is_some()));
    }
}
