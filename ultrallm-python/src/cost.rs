//! Cost calculation for LLM requests

use pyo3::prelude::*;
use pyo3::types::PyDict;
use std::sync::{Arc, OnceLock};
use tokio::runtime::Runtime;

/// Get or create a tokio runtime for sync operations
fn get_runtime() -> Arc<Runtime> {
    static RUNTIME: OnceLock<Arc<Runtime>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            Arc::new(
                tokio::runtime::Builder::new_multi_thread()
                    .enable_all()
                    .build()
                    .expect("Failed to create tokio runtime"),
            )
        })
        .clone()
}

/// Lazily initialized cost calculator
static COST_CALCULATOR: OnceLock<Result<ultrallm::proxy::cost::CostCalculator, String>> =
    OnceLock::new();

fn get_cost_calculator() -> PyResult<&'static ultrallm::proxy::cost::CostCalculator> {
    let result = COST_CALCULATOR.get_or_init(|| {
        let runtime = get_runtime();
        runtime
            .block_on(async { ultrallm::proxy::cost::CostCalculator::new().await })
            .map_err(|e| e.to_string())
    });

    match result {
        Ok(calc) => Ok(calc),
        Err(e) => Err(pyo3::exceptions::PyRuntimeError::new_err(e.clone())),
    }
}

/// Cost calculator for LLM requests
///
/// Uses UltraLLM's built-in pricing database (800+ models) to calculate costs.
#[pyclass]
pub struct CostCalculator {
    runtime: Arc<Runtime>,
}

#[pymethods]
impl CostCalculator {
    /// Create a new cost calculator
    #[new]
    fn new() -> Self {
        Self {
            runtime: get_runtime(),
        }
    }

    /// Calculate cost for a completion
    ///
    /// # Arguments
    /// * `model` - Model identifier (e.g., "gpt-4", "claude-3-opus")
    /// * `provider` - Provider name (e.g., "openai", "anthropic")
    /// * `input_tokens` - Number of input/prompt tokens
    /// * `output_tokens` - Number of output/completion tokens
    ///
    /// # Returns
    /// Cost in USD
    #[pyo3(signature = (model, provider, input_tokens, output_tokens))]
    fn calculate_cost(
        &self,
        model: &str,
        provider: &str,
        input_tokens: u32,
        output_tokens: u32,
    ) -> PyResult<f64> {
        let inner = get_cost_calculator()?;
        let runtime = self.runtime.clone();

        let model = model.to_string();
        let provider = provider.to_string();

        let result = runtime.block_on(async {
            inner
                .calculate_cost(&model, &provider, input_tokens, output_tokens, None)
                .await
        });

        match result {
            Ok(cost_result) => Ok(cost_result.total_cost),
            Err(e) => Err(pyo3::exceptions::PyValueError::new_err(e.to_string())),
        }
    }

    /// Get pricing information for a model by calculating cost for 1M tokens
    ///
    /// # Arguments
    /// * `model` - Model identifier
    /// * `provider` - Provider name
    ///
    /// # Returns
    /// Dict with input_cost_per_million, output_cost_per_million, or None if not found
    #[pyo3(signature = (model, provider))]
    fn get_model_pricing(
        &self,
        py: Python<'_>,
        model: &str,
        provider: &str,
    ) -> PyResult<Option<Py<PyAny>>> {
        let inner = get_cost_calculator()?;
        let runtime = self.runtime.clone();

        let model = model.to_string();
        let provider = provider.to_string();

        // Calculate cost for 1M input tokens and 1M output tokens to derive pricing
        let result = runtime.block_on(async {
            inner
                .calculate_cost(&model, &provider, 1_000_000, 0, None)
                .await
        });

        match result {
            Ok(input_cost_result) => {
                let output_result = runtime.block_on(async {
                    inner
                        .calculate_cost(&model, &provider, 0, 1_000_000, None)
                        .await
                });

                match output_result {
                    Ok(output_cost_result) => {
                        let dict = PyDict::new(py);
                        dict.set_item("input_cost_per_million", input_cost_result.total_cost)?;
                        dict.set_item("output_cost_per_million", output_cost_result.total_cost)?;
                        Ok(Some(dict.into()))
                    }
                    Err(_) => Ok(None),
                }
            }
            Err(_) => Ok(None),
        }
    }

    /// Estimate token count for text
    ///
    /// Uses a simple estimation (4 characters per token on average).
    /// For accurate counts, use a proper tokenizer.
    ///
    /// # Arguments
    /// * `text` - Text to estimate tokens for
    ///
    /// # Returns
    /// Estimated token count
    fn estimate_tokens(&self, text: &str) -> u32 {
        // Simple estimation: ~4 characters per token on average
        (text.len() as f64 / 4.0).ceil() as u32
    }

    fn __repr__(&self) -> String {
        "CostCalculator()".to_string()
    }
}

impl Default for CostCalculator {
    fn default() -> Self {
        Self::new()
    }
}
