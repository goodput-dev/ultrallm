# Semantic Routing

**Status: not available in the server.** Semantic (intent-based) routing exists as a Rust
component, `SemanticRoutingStrategy` in `src/proxy/router/semantic.rs`, but the proxy
never constructs it. Wiring it into request routing is on the roadmap (see
[../ROADMAP.md](../ROADMAP.md)).

What that means for configuration today:

- `router_settings.routing_strategy: semantic` (or `intent`, `intent-based`) logs a
  warning and uses the `adaptive` strategy instead (`src/proxy/router/strategy/mod.rs`).
  See [ROUTING_SYSTEM.md](ROUTING_SYSTEM.md).
- `router_settings.semantic_routing` is parsed (and must be well-formed, since
  `enabled` and `embedding.provider` / `embedding.model` are required fields) but is not
  used.
- There is no top-level `intents:` config and no `"model": "auto"`. A request is always
  routed among the deployments whose `model_name` equals the requested `model`.

## What the library component does

For Rust users who construct it themselves:

```rust
use std::sync::Arc;
use ultrallm::proxy::router::{semantic::default_intent_references,
    SemanticRoutingConfig, SemanticRoutingStrategy};
use ultrallm::proxy::router::strategy::{ExtendedRouteContext, SimpleStrategy};

let strategy = SemanticRoutingStrategy::new(
    embedding_provider,              // Arc<dyn EmbeddingProvider>
    SemanticRoutingConfig::default(),
    Arc::new(SimpleStrategy),        // fallback
);
strategy.initialize_intents(default_intent_references()).await?;

let intent = strategy.classify_intent("Write a binary search in Rust").await?;
let decision = strategy
    .select_deployment_with_context(&deployments, "my-model", None, &context)
    .await?;
```

- **Classification.** Each intent's example phrases are embedded and averaged; the
  request text is embedded and compared by cosine similarity. The best intent wins if its
  score is at least `default_threshold` (default 0.75), otherwise the result is
  `General`. Intents: `Code`, `Math`, `Creative`, `Factual`, `Conversation`,
  `DocumentAnalysis`, `Translation`, `Vision`, `General`; `default_intent_references()`
  provides examples for the first seven. Request embeddings are cached in memory for
  `cache_ttl_secs` (default 3600).
- **Selection.** `select_deployment_with_context` builds a candidate list from
  `intent_models[intent]` plus, if `use_complexity`, `complexity_models[complexity]`, and
  returns the first deployment whose `model_name` or `litellm_params.model` contains a
  candidate as a substring. If nothing matches, classification fails, or no request text
  is supplied, it uses the fallback strategy. It only chooses among the deployments it
  is given.
- The plain `RoutingStrategy::select_deployment` method has no request content and
  always delegates to the fallback strategy.

### Embedding providers

Any `EmbeddingProvider` from `src/proxy/cache/semantic/` (OpenAI, Cohere, Voyage,
Ollama, or the hash-based `SimpleEmbeddingProvider` for tests) can be used. With the
`local-embeddings` Cargo feature (in the default `full` build), `LocalEmbeddingProvider`
runs ONNX models downloaded from Hugging Face; the registry knows `all-MiniLM-L6-v2`,
`paraphrase-MiniLM-L6-v2`, `bge-small-en-v1.5`, `gte-small` and `e5-small-v2` (all
384-dimensional). `HybridEmbeddingProvider` combines a local and an API provider with
`LocalFirst`, `ApiFirst`, `Adaptive` or `LoadBalance` strategies.

### Known limitations of the component

- Complexity is always estimated from an empty string, so every request is classified
  as `Simple` and `complexity_models` for other levels are never used.
- `min_confidence` only filters the reported secondary intents; it does not affect the
  chosen intent. Per-intent `IntentReference::threshold` values are ignored in favour of
  `default_threshold`.
- Builds without the default feature set currently fail to compile because local
  embeddings are not fully feature-gated
  ([#8](https://github.com/goodput-dev/ultrallm/issues/8)).
