//! Common types for Python bindings

use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};
use serde::{Deserialize, Serialize};

/// A chat message
#[pyclass]
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Message {
    #[pyo3(get, set)]
    pub role: String,
    #[pyo3(get, set)]
    pub content: String,
    #[pyo3(get, set)]
    pub name: Option<String>,
}

#[pymethods]
impl Message {
    #[new]
    #[pyo3(signature = (role, content, name=None))]
    fn new(role: String, content: String, name: Option<String>) -> Self {
        Self {
            role,
            content,
            name,
        }
    }

    fn __repr__(&self) -> String {
        let content_preview = if self.content.len() > 50 {
            format!("{}...", &self.content[..50])
        } else {
            self.content.clone()
        };
        format!(
            "Message(role='{}', content='{}')",
            self.role, content_preview
        )
    }

    fn to_dict<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let dict = PyDict::new(py);
        dict.set_item("role", &self.role)?;
        dict.set_item("content", &self.content)?;
        if let Some(ref name) = self.name {
            dict.set_item("name", name)?;
        }
        Ok(dict)
    }
}

/// Token usage information
#[pyclass]
#[derive(Clone, Debug, Default)]
pub struct Usage {
    #[pyo3(get, set)]
    pub prompt_tokens: u32,
    #[pyo3(get, set)]
    pub completion_tokens: u32,
    #[pyo3(get, set)]
    pub total_tokens: u32,
}

#[pymethods]
impl Usage {
    #[new]
    #[pyo3(signature = (prompt_tokens=0, completion_tokens=0, total_tokens=None))]
    fn new(prompt_tokens: u32, completion_tokens: u32, total_tokens: Option<u32>) -> Self {
        Self {
            prompt_tokens,
            completion_tokens,
            total_tokens: total_tokens.unwrap_or(prompt_tokens + completion_tokens),
        }
    }

    fn __repr__(&self) -> String {
        format!(
            "Usage(prompt_tokens={}, completion_tokens={}, total_tokens={})",
            self.prompt_tokens, self.completion_tokens, self.total_tokens
        )
    }
}

/// A completion choice
#[pyclass]
#[derive(Clone, Debug)]
pub struct Choice {
    #[pyo3(get, set)]
    pub index: u32,
    #[pyo3(get, set)]
    pub message: Message,
    #[pyo3(get, set)]
    pub finish_reason: Option<String>,
}

#[pymethods]
impl Choice {
    #[new]
    #[pyo3(signature = (index, message, finish_reason=None))]
    fn new(index: u32, message: Message, finish_reason: Option<String>) -> Self {
        Self {
            index,
            message,
            finish_reason,
        }
    }

    fn __repr__(&self) -> String {
        format!(
            "Choice(index={}, finish_reason={:?})",
            self.index, self.finish_reason
        )
    }
}

/// Completion response from an LLM provider
#[pyclass]
#[derive(Clone, Debug)]
pub struct CompletionResponse {
    #[pyo3(get, set)]
    pub id: String,
    #[pyo3(get, set)]
    pub model: String,
    #[pyo3(get, set)]
    pub choices: Vec<Choice>,
    #[pyo3(get, set)]
    pub usage: Usage,
    #[pyo3(get, set)]
    pub created: u64,
}

#[pymethods]
impl CompletionResponse {
    #[new]
    #[pyo3(signature = (id, model, choices, usage, created=0))]
    fn new(id: String, model: String, choices: Vec<Choice>, usage: Usage, created: u64) -> Self {
        Self {
            id,
            model,
            choices,
            usage,
            created,
        }
    }

    fn __repr__(&self) -> String {
        format!(
            "CompletionResponse(id='{}', model='{}', choices={}, usage={})",
            self.id,
            self.model,
            self.choices.len(),
            self.usage.__repr__()
        )
    }

    /// Get the first choice's message content
    fn get_content(&self) -> Option<String> {
        self.choices.first().map(|c| c.message.content.clone())
    }
}

/// Single embedding data point
#[pyclass]
#[derive(Clone, Debug)]
pub struct EmbeddingData {
    #[pyo3(get, set)]
    pub object: String,
    #[pyo3(get, set)]
    pub index: u32,
    #[pyo3(get, set)]
    pub embedding: Vec<f64>,
}

#[pymethods]
impl EmbeddingData {
    #[new]
    #[pyo3(signature = (index, embedding, object="embedding".to_string()))]
    fn new(index: u32, embedding: Vec<f64>, object: String) -> Self {
        Self {
            object,
            index,
            embedding,
        }
    }

    fn __repr__(&self) -> String {
        format!(
            "EmbeddingData(index={}, dimensions={})",
            self.index,
            self.embedding.len()
        )
    }
}

/// Usage information for embeddings
#[pyclass]
#[derive(Clone, Debug, Default)]
pub struct EmbeddingUsage {
    #[pyo3(get, set)]
    pub prompt_tokens: u32,
    #[pyo3(get, set)]
    pub total_tokens: u32,
}

#[pymethods]
impl EmbeddingUsage {
    #[new]
    #[pyo3(signature = (prompt_tokens=0, total_tokens=None))]
    fn new(prompt_tokens: u32, total_tokens: Option<u32>) -> Self {
        Self {
            prompt_tokens,
            total_tokens: total_tokens.unwrap_or(prompt_tokens),
        }
    }

    fn __repr__(&self) -> String {
        format!(
            "EmbeddingUsage(prompt_tokens={}, total_tokens={})",
            self.prompt_tokens, self.total_tokens
        )
    }
}

/// Embedding response from an LLM provider
#[pyclass]
#[derive(Clone, Debug)]
pub struct EmbeddingResponse {
    #[pyo3(get, set)]
    pub object: String,
    #[pyo3(get, set)]
    pub data: Vec<EmbeddingData>,
    #[pyo3(get, set)]
    pub model: String,
    #[pyo3(get, set)]
    pub usage: EmbeddingUsage,
}

#[pymethods]
impl EmbeddingResponse {
    #[new]
    #[pyo3(signature = (data, model, usage, object="list".to_string()))]
    fn new(data: Vec<EmbeddingData>, model: String, usage: EmbeddingUsage, object: String) -> Self {
        Self {
            object,
            data,
            model,
            usage,
        }
    }

    fn __repr__(&self) -> String {
        format!(
            "EmbeddingResponse(model='{}', embeddings={}, usage={})",
            self.model,
            self.data.len(),
            self.usage.__repr__()
        )
    }
}

/// Convert Python list of message dicts to Vec<serde_json::Value>
pub fn py_list_to_messages(
    _py: Python<'_>,
    messages: &Bound<'_, PyList>,
) -> anyhow::Result<Vec<serde_json::Value>> {
    let mut result = Vec::new();
    for item in messages.iter() {
        let dict: Bound<'_, PyDict> = item
            .cast()
            .map_err(|e| anyhow::anyhow!("Expected dict, got: {}", e))?
            .clone();
        let mut msg = serde_json::Map::new();

        for (key, value) in dict.iter() {
            let key_str: String = key.extract().map_err(|e| anyhow::anyhow!("{}", e))?;
            let value_json = py_any_to_json(_py, &value)?;
            msg.insert(key_str, value_json);
        }
        result.push(serde_json::Value::Object(msg));
    }
    Ok(result)
}

/// Convert Python object to serde_json::Value
pub fn py_to_json(_py: Python<'_>, obj: &Bound<'_, PyAny>) -> anyhow::Result<serde_json::Value> {
    py_any_to_json(_py, obj)
}

/// Internal helper to convert PyAny to JSON
fn py_any_to_json(_py: Python<'_>, obj: &Bound<'_, PyAny>) -> anyhow::Result<serde_json::Value> {
    if obj.is_none() {
        Ok(serde_json::Value::Null)
    } else if let Ok(b) = obj.extract::<bool>() {
        Ok(serde_json::Value::Bool(b))
    } else if let Ok(i) = obj.extract::<i64>() {
        Ok(serde_json::Value::Number(i.into()))
    } else if let Ok(f) = obj.extract::<f64>() {
        Ok(serde_json::json!(f))
    } else if let Ok(s) = obj.extract::<String>() {
        Ok(serde_json::Value::String(s))
    } else if let Ok(list) = obj.cast::<PyList>() {
        let arr: Vec<serde_json::Value> = list
            .iter()
            .map(|item| py_any_to_json(_py, &item))
            .collect::<anyhow::Result<_>>()?;
        Ok(serde_json::Value::Array(arr))
    } else if let Ok(dict) = obj.cast::<PyDict>() {
        let mut map = serde_json::Map::new();
        for (k, v) in dict.iter() {
            let key: String = k.extract()?;
            let value = py_any_to_json(_py, &v)?;
            map.insert(key, value);
        }
        Ok(serde_json::Value::Object(map))
    } else {
        // Try to convert to string as fallback
        let str_obj = obj.str()?;
        let s: String = str_obj.extract()?;
        Ok(serde_json::Value::String(s))
    }
}
