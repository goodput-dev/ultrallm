//! Error types and conversion for Python exceptions

use pyo3::create_exception;
use pyo3::exceptions::PyException;
use pyo3::prelude::*;

// Define custom exception classes
create_exception!(
    _ultrallm,
    ProviderError,
    PyException,
    "Error from LLM provider"
);
create_exception!(
    _ultrallm,
    AuthenticationError,
    PyException,
    "Authentication failed"
);
create_exception!(
    _ultrallm,
    RateLimitError,
    PyException,
    "Rate limit exceeded"
);
create_exception!(
    _ultrallm,
    ModelNotFoundError,
    PyException,
    "Model not found"
);

/// Convert anyhow::Error to appropriate Python exception
pub fn anyhow_to_py_err(err: anyhow::Error) -> PyErr {
    let msg = err.to_string();
    let msg_lower = msg.to_lowercase();

    if msg_lower.contains("401")
        || msg_lower.contains("unauthorized")
        || msg_lower.contains("authentication")
        || msg_lower.contains("invalid api key")
    {
        AuthenticationError::new_err(msg)
    } else if msg_lower.contains("429") || msg_lower.contains("rate limit") {
        RateLimitError::new_err(msg)
    } else if msg_lower.contains("model not found") || msg_lower.contains("unknown model") {
        ModelNotFoundError::new_err(msg)
    } else {
        ProviderError::new_err(msg)
    }
}

/// Convert a Result<T, anyhow::Error> to PyResult<T>
pub fn into_py_result<T>(result: anyhow::Result<T>) -> PyResult<T> {
    result.map_err(anyhow_to_py_err)
}
