//! Embedding provider implementations
//!
//! Contains all embedding provider implementations (OpenAI, Voyage, Cohere, Ollama, Simple)
//! and the factory for creating them.

use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use super::{Embedding, EmbeddingProvider};

/// Simple in-memory embedding provider using random projections
/// This is a placeholder - in production, use a real embedding model
pub struct SimpleEmbeddingProvider {
    dimension: usize,
}

impl SimpleEmbeddingProvider {
    pub fn new(dimension: usize) -> Self {
        Self { dimension }
    }
}

impl Default for SimpleEmbeddingProvider {
    fn default() -> Self {
        Self::new(384) // Common embedding dimension
    }
}

#[async_trait]
impl EmbeddingProvider for SimpleEmbeddingProvider {
    async fn embed(&self, text: &str) -> Result<Embedding> {
        // Simple hash-based embedding for demonstration
        // In production, replace with actual embedding model (OpenAI, Voyage, etc.)
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};

        let mut embedding = vec![0.0f32; self.dimension];

        // Create deterministic pseudo-embedding from text
        for (i, chunk) in text.chars().collect::<Vec<_>>().chunks(3).enumerate() {
            let mut hasher = DefaultHasher::new();
            chunk.iter().for_each(|c| c.hash(&mut hasher));
            i.hash(&mut hasher);
            let hash = hasher.finish();

            // Map hash to embedding values
            let idx = (hash as usize) % self.dimension;
            let value = ((hash % 1000) as f32 / 1000.0) * 2.0 - 1.0; // [-1, 1]
            embedding[idx] += value;
        }

        // Normalize the embedding
        let magnitude: f32 = embedding.iter().map(|x| x * x).sum::<f32>().sqrt();
        if magnitude > 0.0 {
            for x in &mut embedding {
                *x /= magnitude;
            }
        }

        Ok(embedding)
    }

    fn dimension(&self) -> usize {
        self.dimension
    }

    fn name(&self) -> &str {
        "simple_hash"
    }
}

/// OpenAI embedding provider
pub struct OpenAIEmbeddingProvider {
    client: reqwest::Client,
    api_key: String,
    model: String,
    dimension: usize,
}

impl OpenAIEmbeddingProvider {
    pub fn new(api_key: String, model: Option<String>) -> Self {
        let model = model.unwrap_or_else(|| "text-embedding-3-small".to_string());
        let dimension = match model.as_str() {
            "text-embedding-3-small" => 1536,
            "text-embedding-3-large" => 3072,
            "text-embedding-ada-002" => 1536,
            _ => 1536,
        };

        Self {
            client: reqwest::Client::new(),
            api_key,
            model,
            dimension,
        }
    }
}

#[async_trait]
impl EmbeddingProvider for OpenAIEmbeddingProvider {
    async fn embed(&self, text: &str) -> Result<Embedding> {
        #[derive(Serialize)]
        struct EmbeddingRequest {
            model: String,
            input: String,
        }

        #[derive(Deserialize)]
        struct EmbeddingResponse {
            data: Vec<EmbeddingData>,
        }

        #[derive(Deserialize)]
        struct EmbeddingData {
            embedding: Vec<f32>,
        }

        let request = EmbeddingRequest {
            model: self.model.clone(),
            input: text.to_string(),
        };

        let response = self
            .client
            .post("https://api.openai.com/v1/embeddings")
            .header("Authorization", format!("Bearer {}", self.api_key))
            .json(&request)
            .send()
            .await?
            .json::<EmbeddingResponse>()
            .await?;

        response
            .data
            .into_iter()
            .next()
            .map(|d| d.embedding)
            .ok_or_else(|| anyhow::anyhow!("No embedding returned"))
    }

    fn dimension(&self) -> usize {
        self.dimension
    }

    fn name(&self) -> &str {
        "openai"
    }
}

/// Voyage AI embedding provider
pub struct VoyageEmbeddingProvider {
    client: reqwest::Client,
    api_key: String,
    model: String,
    dimension: usize,
}

impl VoyageEmbeddingProvider {
    pub fn new(api_key: String, model: Option<String>) -> Self {
        let model = model.unwrap_or_else(|| "voyage-2".to_string());
        let dimension = match model.as_str() {
            "voyage-large-2" => 1536,
            "voyage-2" => 1024,
            "voyage-code-2" => 1536,
            "voyage-lite-02-instruct" => 1024,
            _ => 1024,
        };

        Self {
            client: reqwest::Client::new(),
            api_key,
            model,
            dimension,
        }
    }
}

#[async_trait]
impl EmbeddingProvider for VoyageEmbeddingProvider {
    async fn embed(&self, text: &str) -> Result<Embedding> {
        #[derive(Serialize)]
        struct VoyageRequest {
            model: String,
            input: Vec<String>,
        }

        #[derive(Deserialize)]
        struct VoyageResponse {
            data: Vec<VoyageEmbedding>,
        }

        #[derive(Deserialize)]
        struct VoyageEmbedding {
            embedding: Vec<f32>,
        }

        let request = VoyageRequest {
            model: self.model.clone(),
            input: vec![text.to_string()],
        };

        let response = self
            .client
            .post("https://api.voyageai.com/v1/embeddings")
            .header("Authorization", format!("Bearer {}", self.api_key))
            .json(&request)
            .send()
            .await?
            .json::<VoyageResponse>()
            .await?;

        response
            .data
            .into_iter()
            .next()
            .map(|d| d.embedding)
            .ok_or_else(|| anyhow::anyhow!("No embedding returned from Voyage"))
    }

    fn dimension(&self) -> usize {
        self.dimension
    }

    fn name(&self) -> &str {
        "voyage"
    }
}

/// Cohere embedding provider
pub struct CohereEmbeddingProvider {
    client: reqwest::Client,
    api_key: String,
    model: String,
    dimension: usize,
}

impl CohereEmbeddingProvider {
    pub fn new(api_key: String, model: Option<String>) -> Self {
        let model = model.unwrap_or_else(|| "embed-english-v3.0".to_string());
        let dimension = match model.as_str() {
            "embed-english-v3.0" => 1024,
            "embed-multilingual-v3.0" => 1024,
            "embed-english-light-v3.0" => 384,
            "embed-multilingual-light-v3.0" => 384,
            "embed-english-v2.0" => 4096,
            _ => 1024,
        };

        Self {
            client: reqwest::Client::new(),
            api_key,
            model,
            dimension,
        }
    }
}

#[async_trait]
impl EmbeddingProvider for CohereEmbeddingProvider {
    async fn embed(&self, text: &str) -> Result<Embedding> {
        #[derive(Serialize)]
        struct CohereRequest {
            model: String,
            texts: Vec<String>,
            input_type: String,
        }

        #[derive(Deserialize)]
        struct CohereResponse {
            embeddings: Vec<Vec<f32>>,
        }

        let request = CohereRequest {
            model: self.model.clone(),
            texts: vec![text.to_string()],
            input_type: "search_query".to_string(),
        };

        let response = self
            .client
            .post("https://api.cohere.ai/v1/embed")
            .header("Authorization", format!("Bearer {}", self.api_key))
            .json(&request)
            .send()
            .await?
            .json::<CohereResponse>()
            .await?;

        response
            .embeddings
            .into_iter()
            .next()
            .ok_or_else(|| anyhow::anyhow!("No embedding returned from Cohere"))
    }

    fn dimension(&self) -> usize {
        self.dimension
    }

    fn name(&self) -> &str {
        "cohere"
    }
}

/// Ollama embedding provider (local inference)
pub struct OllamaEmbeddingProvider {
    client: reqwest::Client,
    base_url: String,
    model: String,
    dimension: usize,
}

impl OllamaEmbeddingProvider {
    pub fn new(base_url: Option<String>, model: Option<String>) -> Self {
        let model = model.unwrap_or_else(|| "nomic-embed-text".to_string());
        let dimension = match model.as_str() {
            "nomic-embed-text" => 768,
            "mxbai-embed-large" => 1024,
            "all-minilm" => 384,
            "snowflake-arctic-embed" => 1024,
            _ => 768,
        };

        Self {
            client: reqwest::Client::new(),
            base_url: base_url.unwrap_or_else(|| "http://localhost:11434".to_string()),
            model,
            dimension,
        }
    }
}

#[async_trait]
impl EmbeddingProvider for OllamaEmbeddingProvider {
    async fn embed(&self, text: &str) -> Result<Embedding> {
        #[derive(Serialize)]
        struct OllamaRequest {
            model: String,
            prompt: String,
        }

        #[derive(Deserialize)]
        struct OllamaResponse {
            embedding: Vec<f32>,
        }

        let request = OllamaRequest {
            model: self.model.clone(),
            prompt: text.to_string(),
        };

        let response = self
            .client
            .post(format!("{}/api/embeddings", self.base_url))
            .json(&request)
            .send()
            .await?
            .json::<OllamaResponse>()
            .await?;

        Ok(response.embedding)
    }

    fn dimension(&self) -> usize {
        self.dimension
    }

    fn name(&self) -> &str {
        "ollama"
    }
}

/// Factory for creating embedding providers
pub struct EmbeddingProviderFactory;

impl EmbeddingProviderFactory {
    /// Create an embedding provider from configuration (sync providers only)
    pub fn create(
        provider_type: &str,
        api_key: Option<String>,
        model: Option<String>,
        base_url: Option<String>,
    ) -> Result<Arc<dyn EmbeddingProvider>> {
        match provider_type.to_lowercase().as_str() {
            "openai" => {
                let api_key = api_key
                    .ok_or_else(|| anyhow::anyhow!("API key required for OpenAI embeddings"))?;
                Ok(Arc::new(OpenAIEmbeddingProvider::new(api_key, model)))
            }
            "voyage" => {
                let api_key = api_key
                    .ok_or_else(|| anyhow::anyhow!("API key required for Voyage embeddings"))?;
                Ok(Arc::new(VoyageEmbeddingProvider::new(api_key, model)))
            }
            "cohere" => {
                let api_key = api_key
                    .ok_or_else(|| anyhow::anyhow!("API key required for Cohere embeddings"))?;
                Ok(Arc::new(CohereEmbeddingProvider::new(api_key, model)))
            }
            "ollama" => Ok(Arc::new(OllamaEmbeddingProvider::new(base_url, model))),
            "local" | "onnx" => {
                // Local embedding requires async initialization - use create_async instead
                Err(anyhow::anyhow!(
                    "Local embedding provider requires async initialization. Use create_async() instead."
                ))
            }
            _ => Ok(Arc::new(SimpleEmbeddingProvider::default())),
        }
    }

    /// Create an embedding provider from configuration (supports all providers including local)
    pub async fn create_async(
        provider_type: &str,
        api_key: Option<String>,
        model: Option<String>,
        base_url: Option<String>,
    ) -> Result<Arc<dyn EmbeddingProvider>> {
        #[cfg(feature = "local-embeddings")]
        use crate::proxy::cache::local_embedding::{
            HybridEmbeddingProvider, LocalEmbeddingConfig, LocalEmbeddingProvider,
        };

        match provider_type.to_lowercase().as_str() {
            #[cfg(not(feature = "local-embeddings"))]
            "local" | "onnx" | "hybrid" => Err(anyhow::anyhow!(
                "The '{}' embedding provider needs a build with the `local-embeddings` feature",
                provider_type
            )),
            #[cfg(feature = "local-embeddings")]
            "local" | "onnx" => {
                let config = LocalEmbeddingConfig {
                    model_name: model.unwrap_or_else(|| "all-MiniLM-L6-v2".to_string()),
                    ..Default::default()
                };
                let provider = LocalEmbeddingProvider::new(config).await?;
                Ok(Arc::new(provider))
            }
            #[cfg(feature = "local-embeddings")]
            "hybrid" => {
                // Create local provider
                let local_config = LocalEmbeddingConfig {
                    model_name: model
                        .clone()
                        .unwrap_or_else(|| "all-MiniLM-L6-v2".to_string()),
                    ..Default::default()
                };
                let local_provider = LocalEmbeddingProvider::new(local_config).await?;

                // Create API provider for fallback
                let api_provider = if let Some(key) = api_key {
                    Self::create("openai", Some(key), None, None)?
                } else {
                    Self::create("simple", None, None, None)?
                };

                let hybrid = HybridEmbeddingProvider::local_first(local_provider, api_provider);
                Ok(Arc::new(hybrid))
            }
            // For sync providers, delegate to sync factory
            _ => Self::create(provider_type, api_key, model, base_url),
        }
    }
}
