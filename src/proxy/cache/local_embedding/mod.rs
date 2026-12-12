//! Local embedding provider using ONNX Runtime
//!
//! Provides low-latency embedding generation using local ML models.
//! Supports models like all-MiniLM-L6-v2, bge-small-en, gte-small.

pub mod config;
pub mod hybrid;
pub mod model_cache;
pub mod model_registry;
pub mod provider;

pub use config::LocalEmbeddingConfig;
pub use hybrid::{HybridEmbeddingProvider, HybridStrategy};
pub use model_cache::ModelCache;
pub use model_registry::{LocalModelInfo, ModelRegistry, PoolingStrategy};
pub use provider::LocalEmbeddingProvider;
