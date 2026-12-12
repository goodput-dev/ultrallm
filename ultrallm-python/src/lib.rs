//! UltraLLM Python Bindings
//!
//! High-performance LLM provider access for 35+ providers from Python.

use pyo3::prelude::*;

mod completion;
mod cost;
mod error;
mod provider;
mod router;
mod streaming;
mod types;

use cost::CostCalculator;
use error::{AuthenticationError, ModelNotFoundError, ProviderError, RateLimitError};
use provider::Provider;
use router::{ModelDeployment, RouteResult, Router, RouterStats};
use streaming::{StreamChunk, StreamingResponse};
use types::{
    Choice, CompletionResponse, EmbeddingData, EmbeddingResponse, EmbeddingUsage, Message, Usage,
};

/// UltraLLM Python module
#[pymodule]
fn _ultrallm(m: &Bound<'_, PyModule>) -> PyResult<()> {
    // Core completion functions
    m.add_function(wrap_pyfunction!(completion::completion, m)?)?;
    m.add_function(wrap_pyfunction!(completion::acompletion, m)?)?;
    m.add_function(wrap_pyfunction!(completion::embedding, m)?)?;
    m.add_function(wrap_pyfunction!(completion::aembedding, m)?)?;

    // Provider class
    m.add_class::<Provider>()?;

    // Response types
    m.add_class::<CompletionResponse>()?;
    m.add_class::<Choice>()?;
    m.add_class::<Message>()?;
    m.add_class::<Usage>()?;

    // Embedding types
    m.add_class::<EmbeddingResponse>()?;
    m.add_class::<EmbeddingData>()?;
    m.add_class::<EmbeddingUsage>()?;

    // Streaming types
    m.add_class::<StreamingResponse>()?;
    m.add_class::<StreamChunk>()?;

    // Cost calculator
    m.add_class::<CostCalculator>()?;

    // Router classes
    m.add_class::<Router>()?;
    m.add_class::<ModelDeployment>()?;
    m.add_class::<RouteResult>()?;
    m.add_class::<RouterStats>()?;

    // Exception types
    m.add("ProviderError", m.py().get_type::<ProviderError>())?;
    m.add(
        "AuthenticationError",
        m.py().get_type::<AuthenticationError>(),
    )?;
    m.add("RateLimitError", m.py().get_type::<RateLimitError>())?;
    m.add(
        "ModelNotFoundError",
        m.py().get_type::<ModelNotFoundError>(),
    )?;

    Ok(())
}
