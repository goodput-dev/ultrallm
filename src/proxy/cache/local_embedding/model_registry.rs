//! Model registry for supported local embedding models

use std::collections::HashMap;

/// Pooling strategy for converting token embeddings to sentence embeddings
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoolingStrategy {
    /// Average of all token embeddings (most common)
    Mean,
    /// Use [CLS] token embedding
    Cls,
    /// Max pooling across tokens
    Max,
}

/// Metadata for supported local embedding models
#[derive(Debug, Clone)]
pub struct LocalModelInfo {
    /// Model name (identifier)
    pub name: &'static str,
    /// HuggingFace repository ID
    pub hf_repo_id: &'static str,
    /// ONNX model file name
    pub onnx_file: &'static str,
    /// Tokenizer file name
    pub tokenizer_file: &'static str,
    /// Embedding dimension
    pub dimension: usize,
    /// Maximum sequence length
    pub max_sequence_length: usize,
    /// Pooling strategy to use
    pub pooling_strategy: PoolingStrategy,
    /// Whether to normalize embeddings
    pub normalize_embeddings: bool,
    /// Approximate model size in MB
    pub model_size_mb: u32,
}

/// Registry of supported embedding models
pub struct ModelRegistry;

impl ModelRegistry {
    /// Get all supported models
    pub fn supported_models() -> HashMap<&'static str, LocalModelInfo> {
        let mut models = HashMap::new();

        models.insert(
            "all-MiniLM-L6-v2",
            LocalModelInfo {
                name: "all-MiniLM-L6-v2",
                hf_repo_id: "sentence-transformers/all-MiniLM-L6-v2",
                onnx_file: "model.onnx",
                tokenizer_file: "tokenizer.json",
                dimension: 384,
                max_sequence_length: 256,
                pooling_strategy: PoolingStrategy::Mean,
                normalize_embeddings: true,
                model_size_mb: 22,
            },
        );

        models.insert(
            "bge-small-en-v1.5",
            LocalModelInfo {
                name: "bge-small-en-v1.5",
                hf_repo_id: "BAAI/bge-small-en-v1.5",
                onnx_file: "model.onnx",
                tokenizer_file: "tokenizer.json",
                dimension: 384,
                max_sequence_length: 512,
                pooling_strategy: PoolingStrategy::Cls,
                normalize_embeddings: true,
                model_size_mb: 33,
            },
        );

        models.insert(
            "gte-small",
            LocalModelInfo {
                name: "gte-small",
                hf_repo_id: "thenlper/gte-small",
                onnx_file: "model.onnx",
                tokenizer_file: "tokenizer.json",
                dimension: 384,
                max_sequence_length: 512,
                pooling_strategy: PoolingStrategy::Mean,
                normalize_embeddings: true,
                model_size_mb: 33,
            },
        );

        models.insert(
            "e5-small-v2",
            LocalModelInfo {
                name: "e5-small-v2",
                hf_repo_id: "intfloat/e5-small-v2",
                onnx_file: "model.onnx",
                tokenizer_file: "tokenizer.json",
                dimension: 384,
                max_sequence_length: 512,
                pooling_strategy: PoolingStrategy::Mean,
                normalize_embeddings: true,
                model_size_mb: 33,
            },
        );

        // Alternative small models
        models.insert(
            "paraphrase-MiniLM-L6-v2",
            LocalModelInfo {
                name: "paraphrase-MiniLM-L6-v2",
                hf_repo_id: "sentence-transformers/paraphrase-MiniLM-L6-v2",
                onnx_file: "model.onnx",
                tokenizer_file: "tokenizer.json",
                dimension: 384,
                max_sequence_length: 256,
                pooling_strategy: PoolingStrategy::Mean,
                normalize_embeddings: true,
                model_size_mb: 22,
            },
        );

        models
    }

    /// Get a specific model by name
    pub fn get_model(name: &str) -> Option<LocalModelInfo> {
        Self::supported_models().get(name).cloned()
    }

    /// Get the default model
    pub fn default_model() -> LocalModelInfo {
        Self::get_model("all-MiniLM-L6-v2").unwrap()
    }

    /// List all supported model names
    pub fn list_models() -> Vec<&'static str> {
        Self::supported_models().keys().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_supported_models() {
        let models = ModelRegistry::supported_models();
        assert!(models.contains_key("all-MiniLM-L6-v2"));
        assert!(models.contains_key("bge-small-en-v1.5"));
        assert!(models.contains_key("gte-small"));
    }

    #[test]
    fn test_get_model() {
        let model = ModelRegistry::get_model("all-MiniLM-L6-v2").unwrap();
        assert_eq!(model.dimension, 384);
        assert_eq!(model.max_sequence_length, 256);
    }

    #[test]
    fn test_default_model() {
        let model = ModelRegistry::default_model();
        assert_eq!(model.name, "all-MiniLM-L6-v2");
    }
}
