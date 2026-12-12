//! Local embedding provider using ONNX Runtime

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use ndarray::{Array1, Array2, ArrayView1};
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::Tensor;
use std::sync::{Arc, Mutex};
use tokenizers::Tokenizer;

use super::{
    config::LocalEmbeddingConfig,
    model_cache::{ModelCache, ModelFiles},
    model_registry::{LocalModelInfo, ModelRegistry},
};
use crate::proxy::cache::semantic::{Embedding, EmbeddingProvider};

/// Local embedding provider using ONNX Runtime
pub struct LocalEmbeddingProvider {
    config: LocalEmbeddingConfig,
    model_info: LocalModelInfo,
    session: Arc<Mutex<Session>>,
    tokenizer: Arc<Tokenizer>,
}

impl LocalEmbeddingProvider {
    /// Create a new local embedding provider
    pub async fn new(config: LocalEmbeddingConfig) -> Result<Self> {
        // Get model info from registry
        let model_info = ModelRegistry::get_model(&config.model_name).ok_or_else(|| {
            anyhow!(
                "Unknown model: {}. Supported models: {:?}",
                config.model_name,
                ModelRegistry::list_models()
            )
        })?;

        // Download model if needed
        let cache = ModelCache::new(config.get_cache_dir())?;
        let files = cache.get_model_files(&model_info).await?;

        // Initialize ONNX environment and session (blocking)
        let (session, tokenizer) = Self::load_model(&files, &config)?;

        tracing::info!(
            "Local embedding provider initialized: {} (dim={})",
            model_info.name,
            model_info.dimension
        );

        Ok(Self {
            config,
            model_info,
            session: Arc::new(Mutex::new(session)),
            tokenizer: Arc::new(tokenizer),
        })
    }

    /// Load model and tokenizer synchronously
    fn load_model(
        files: &ModelFiles,
        config: &LocalEmbeddingConfig,
    ) -> Result<(Session, Tokenizer)> {
        // Build ONNX session
        let session = Session::builder()
            .map_err(|e| anyhow!("Failed to create session builder: {}", e))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| anyhow!("Failed to set optimization level: {}", e))?
            .with_intra_threads(config.num_threads)
            .map_err(|e| anyhow!("Failed to set thread count: {}", e))?
            .commit_from_file(&files.onnx_path)
            .map_err(|e| anyhow!("Failed to load ONNX model: {}", e))?;

        // Load tokenizer
        let tokenizer = Tokenizer::from_file(&files.tokenizer_path)
            .map_err(|e| anyhow!("Failed to load tokenizer: {}", e))?;

        Ok((session, tokenizer))
    }

    /// Get model info
    pub fn model_info(&self) -> &LocalModelInfo {
        &self.model_info
    }
}

/// Run embedding inference in a blocking context
fn run_inference_blocking(
    session: &mut Session,
    tokenizer: &Tokenizer,
    model_info: &LocalModelInfo,
    texts: &[String],
) -> Result<Vec<Embedding>> {
    let max_length = model_info.max_sequence_length;

    // Tokenize
    let encodings = tokenizer
        .encode_batch(texts.to_vec(), true)
        .map_err(|e| anyhow!("Tokenization failed: {}", e))?;

    let batch_size = encodings.len();
    let seq_length = encodings
        .iter()
        .map(|e| e.get_ids().len())
        .max()
        .unwrap_or(0)
        .min(max_length);

    // Prepare padded input tensors
    let mut input_ids = vec![0i64; batch_size * seq_length];
    let mut attention_mask = vec![0i64; batch_size * seq_length];
    let mut token_type_ids = vec![0i64; batch_size * seq_length];

    for (i, encoding) in encodings.iter().enumerate() {
        let ids = encoding.get_ids();
        let mask = encoding.get_attention_mask();
        let types = encoding.get_type_ids();

        let len = ids.len().min(seq_length);
        for j in 0..len {
            input_ids[i * seq_length + j] = ids[j] as i64;
            attention_mask[i * seq_length + j] = mask[j] as i64;
            token_type_ids[i * seq_length + j] = types[j] as i64;
        }
    }

    // Create ONNX tensors - use raw data with shape for i64
    let input_ids_tensor =
        Tensor::<i64>::from_array(([batch_size, seq_length], input_ids.into_boxed_slice()))
            .map_err(|e| anyhow!("Failed to create input_ids tensor: {}", e))?;
    let attention_mask_tensor = Tensor::<i64>::from_array((
        [batch_size, seq_length],
        attention_mask.clone().into_boxed_slice(),
    ))
    .map_err(|e| anyhow!("Failed to create attention_mask tensor: {}", e))?;
    let token_type_ids_tensor =
        Tensor::<i64>::from_array(([batch_size, seq_length], token_type_ids.into_boxed_slice()))
            .map_err(|e| anyhow!("Failed to create token_type_ids tensor: {}", e))?;

    // Run inference
    let outputs = session
        .run(ort::inputs![
            "input_ids" => input_ids_tensor,
            "attention_mask" => attention_mask_tensor,
            "token_type_ids" => token_type_ids_tensor,
        ])
        .map_err(|e| anyhow!("Inference failed: {}", e))?;

    // Get output - try common output names and convert to owned array
    let output_array: ndarray::ArrayD<f32> = if let Some(output) = outputs.get("last_hidden_state")
    {
        output
            .try_extract_array::<f32>()
            .map_err(|e| anyhow!("Failed to extract last_hidden_state: {}", e))?
            .to_owned()
    } else if let Some(output) = outputs.get("output") {
        output
            .try_extract_array::<f32>()
            .map_err(|e| anyhow!("Failed to extract output: {}", e))?
            .to_owned()
    } else if let Some(output) = outputs.get("sentence_embedding") {
        output
            .try_extract_array::<f32>()
            .map_err(|e| anyhow!("Failed to extract sentence_embedding: {}", e))?
            .to_owned()
    } else {
        // Get first output
        let (_, first_output) = outputs
            .iter()
            .next()
            .ok_or_else(|| anyhow!("No output from model"))?;
        first_output
            .try_extract_array::<f32>()
            .map_err(|e| anyhow!("Failed to extract first output: {}", e))?
            .to_owned()
    };

    // Handle output and pool
    let hidden_dim = model_info.dimension;
    let mut pooled: Array2<f32> = if output_array.ndim() == 2 {
        output_array.into_dimensionality::<ndarray::Ix2>()?
    } else {
        // Pool 3D output using mean pooling
        let hidden_states = output_array.into_dimensionality::<ndarray::Ix3>()?;

        let mut result = Array2::<f32>::zeros((batch_size, hidden_dim));

        for b in 0..batch_size {
            let mut sum = Array1::<f32>::zeros(hidden_dim);
            let mut count = 0f32;
            for s in 0..seq_length {
                if attention_mask[b * seq_length + s] == 1 {
                    for h in 0..hidden_dim {
                        sum[h] += hidden_states[[b, s, h]];
                    }
                    count += 1.0;
                }
            }
            if count > 0.0 {
                for h in 0..hidden_dim {
                    result[[b, h]] = sum[h] / count;
                }
            }
        }
        result
    };

    // Normalize if needed
    if model_info.normalize_embeddings {
        for mut row in pooled.rows_mut() {
            let norm: f32 = row.iter().map(|x| x * x).sum::<f32>().sqrt();
            if norm > 0.0 {
                row.mapv_inplace(|x| x / norm);
            }
        }
    }

    // Convert to Vec<Vec<f32>>
    let results: Vec<Embedding> = pooled
        .rows()
        .into_iter()
        .map(|row: ArrayView1<f32>| row.to_vec())
        .collect();
    Ok(results)
}

#[async_trait]
impl EmbeddingProvider for LocalEmbeddingProvider {
    async fn embed(&self, text: &str) -> Result<Embedding> {
        let texts = vec![text.to_string()];
        let embeddings = self.embed_batch(&texts).await?;
        embeddings
            .into_iter()
            .next()
            .ok_or_else(|| anyhow!("No embedding returned"))
    }

    async fn embed_batch(&self, texts: &[String]) -> Result<Vec<Embedding>> {
        if texts.is_empty() {
            return Ok(vec![]);
        }

        // Process in batches
        let max_batch = self.config.max_batch_size;
        let mut all_embeddings = Vec::with_capacity(texts.len());

        for chunk in texts.chunks(max_batch) {
            let chunk_texts: Vec<String> = chunk.to_vec();
            let session = self.session.clone();
            let tokenizer = self.tokenizer.clone();
            let model_info = self.model_info.clone();

            // Run inference in blocking thread
            let embeddings = tokio::task::spawn_blocking(move || -> Result<Vec<Embedding>> {
                let mut session_guard = session
                    .lock()
                    .map_err(|e| anyhow!("Session lock poisoned: {}", e))?;
                run_inference_blocking(&mut session_guard, &tokenizer, &model_info, &chunk_texts)
            })
            .await
            .context("Task join error")??;

            all_embeddings.extend(embeddings);
        }

        Ok(all_embeddings)
    }

    fn dimension(&self) -> usize {
        self.model_info.dimension
    }

    fn name(&self) -> &str {
        self.model_info.name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_model_registry() {
        let model = ModelRegistry::get_model("all-MiniLM-L6-v2").unwrap();
        assert_eq!(model.dimension, 384);
    }
}
