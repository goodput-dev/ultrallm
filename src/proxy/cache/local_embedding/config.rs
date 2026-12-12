//! Configuration for local embedding provider

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Configuration for local embedding provider
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalEmbeddingConfig {
    /// Model name (from registry)
    /// Options: "all-MiniLM-L6-v2", "bge-small-en-v1.5", "gte-small", "e5-small-v2"
    #[serde(default = "default_model_name")]
    pub model_name: String,

    /// Custom model path (overrides model_name if set)
    #[serde(default)]
    pub model_path: Option<PathBuf>,

    /// Cache directory for downloaded models
    /// Defaults to ~/.cache/ultrallm/models
    #[serde(default)]
    pub cache_dir: Option<PathBuf>,

    /// Maximum batch size for inference
    #[serde(default = "default_batch_size")]
    pub max_batch_size: usize,

    /// Number of threads for ONNX inference
    #[serde(default = "default_num_threads")]
    pub num_threads: usize,

    /// Use GPU if available (CUDA/CoreML)
    #[serde(default)]
    pub use_gpu: bool,

    /// Preload model on initialization (vs lazy loading)
    #[serde(default = "default_preload")]
    pub preload: bool,
}

fn default_model_name() -> String {
    "all-MiniLM-L6-v2".to_string()
}

fn default_batch_size() -> usize {
    32
}

fn default_num_threads() -> usize {
    4
}

fn default_preload() -> bool {
    true
}

impl Default for LocalEmbeddingConfig {
    fn default() -> Self {
        Self {
            model_name: default_model_name(),
            model_path: None,
            cache_dir: None,
            max_batch_size: default_batch_size(),
            num_threads: default_num_threads(),
            use_gpu: false,
            preload: default_preload(),
        }
    }
}

impl LocalEmbeddingConfig {
    /// Get the effective cache directory
    pub fn get_cache_dir(&self) -> PathBuf {
        self.cache_dir.clone().unwrap_or_else(|| {
            dirs::cache_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join("ultrallm")
                .join("models")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_config() {
        let config = LocalEmbeddingConfig::default();
        assert_eq!(config.model_name, "all-MiniLM-L6-v2");
        assert_eq!(config.max_batch_size, 32);
        assert_eq!(config.num_threads, 4);
        assert!(!config.use_gpu);
        assert!(config.preload);
    }

    #[test]
    fn test_cache_dir() {
        let config = LocalEmbeddingConfig::default();
        let cache_dir = config.get_cache_dir();
        assert!(cache_dir.to_string_lossy().contains("ultrallm"));
    }
}
