//! Model download and cache management

use anyhow::{Context, Result};
use hf_hub::{api::sync::Api, Repo, RepoType};
use std::path::PathBuf;

use super::model_registry::LocalModelInfo;

/// Downloaded model files
#[derive(Debug, Clone)]
pub struct ModelFiles {
    /// Path to the ONNX model file
    pub onnx_path: PathBuf,
    /// Path to the tokenizer file
    pub tokenizer_path: PathBuf,
}

/// Manages downloading and caching of ONNX models from HuggingFace
pub struct ModelCache {
    cache_dir: PathBuf,
    hf_api: Api,
}

impl ModelCache {
    /// Create a new model cache manager
    pub fn new(cache_dir: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&cache_dir).context("Failed to create model cache directory")?;

        let hf_api = Api::new().context("Failed to initialize HuggingFace API")?;

        Ok(Self { cache_dir, hf_api })
    }

    /// Get paths to model files, downloading if necessary
    pub async fn get_model_files(&self, model_info: &LocalModelInfo) -> Result<ModelFiles> {
        let model_dir = self.cache_dir.join(model_info.name);
        let onnx_path = model_dir.join(model_info.onnx_file);
        let tokenizer_path = model_dir.join(model_info.tokenizer_file);

        // Check if already cached
        if onnx_path.exists() && tokenizer_path.exists() {
            tracing::debug!("Using cached model: {}", model_info.name);
            return Ok(ModelFiles {
                onnx_path,
                tokenizer_path,
            });
        }

        // Download from HuggingFace
        tracing::info!(
            "Downloading model: {} ({}MB)",
            model_info.name,
            model_info.model_size_mb
        );

        // Clone data for spawn_blocking
        let repo_id = model_info.hf_repo_id.to_string();
        let onnx_file = model_info.onnx_file.to_string();
        let tokenizer_file = model_info.tokenizer_file.to_string();
        let cache_dir = model_dir.clone();
        let hf_api = self.hf_api.clone();

        let files = tokio::task::spawn_blocking(move || -> Result<ModelFiles> {
            std::fs::create_dir_all(&cache_dir).context("Failed to create model directory")?;

            let repo = hf_api.repo(Repo::new(repo_id.clone(), RepoType::Model));

            // Try to download ONNX model
            let onnx_downloaded = repo
                .get(&onnx_file)
                .or_else(|_| {
                    // Try alternative path for ONNX models
                    repo.get(&format!("onnx/{}", onnx_file))
                })
                .context("Failed to download ONNX model")?;

            let onnx_dest = cache_dir.join(&onnx_file);
            std::fs::copy(&onnx_downloaded, &onnx_dest).context("Failed to copy ONNX model")?;

            // Download tokenizer
            let tokenizer_downloaded = repo
                .get(&tokenizer_file)
                .context("Failed to download tokenizer")?;

            let tokenizer_dest = cache_dir.join(&tokenizer_file);
            std::fs::copy(&tokenizer_downloaded, &tokenizer_dest)
                .context("Failed to copy tokenizer")?;

            Ok(ModelFiles {
                onnx_path: onnx_dest,
                tokenizer_path: tokenizer_dest,
            })
        })
        .await
        .context("Task join error")??;

        tracing::info!("Model {} downloaded successfully", model_info.name);
        Ok(files)
    }

    /// Check if a model is cached
    pub fn is_cached(&self, model_info: &LocalModelInfo) -> bool {
        let model_dir = self.cache_dir.join(model_info.name);
        model_dir.join(model_info.onnx_file).exists()
            && model_dir.join(model_info.tokenizer_file).exists()
    }

    /// Clear cache for a specific model
    pub fn clear_model(&self, model_name: &str) -> Result<()> {
        let model_dir = self.cache_dir.join(model_name);
        if model_dir.exists() {
            std::fs::remove_dir_all(&model_dir).context("Failed to remove model directory")?;
        }
        Ok(())
    }

    /// Clear entire model cache
    pub fn clear_all(&self) -> Result<()> {
        if self.cache_dir.exists() {
            std::fs::remove_dir_all(&self.cache_dir).context("Failed to clear cache")?;
            std::fs::create_dir_all(&self.cache_dir)
                .context("Failed to recreate cache directory")?;
        }
        Ok(())
    }

    /// Get the cache directory path
    pub fn cache_dir(&self) -> &PathBuf {
        &self.cache_dir
    }

    /// List cached models
    pub fn list_cached_models(&self) -> Result<Vec<String>> {
        let mut models = Vec::new();
        if self.cache_dir.exists() {
            for entry in std::fs::read_dir(&self.cache_dir)? {
                let entry = entry?;
                if entry.file_type()?.is_dir() {
                    if let Some(name) = entry.file_name().to_str() {
                        models.push(name.to_string());
                    }
                }
            }
        }
        Ok(models)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn test_model_cache_new() {
        let temp_dir = tempdir().unwrap();
        let cache = ModelCache::new(temp_dir.path().to_path_buf());
        assert!(cache.is_ok());
    }

    #[test]
    fn test_is_cached_false() {
        let temp_dir = tempdir().unwrap();
        let cache = ModelCache::new(temp_dir.path().to_path_buf()).unwrap();
        let model_info = super::super::model_registry::ModelRegistry::default_model();
        assert!(!cache.is_cached(&model_info));
    }
}
