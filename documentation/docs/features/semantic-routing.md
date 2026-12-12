# Semantic Routing

UltraLLM provides intelligent intent-based routing using local embedding models to automatically select the best model for each request.

## Overview

Semantic routing analyzes the content of each request and routes it to the most appropriate model:

- **Code queries** → CodeLlama, DeepSeek Coder
- **Math problems** → DeepSeek Math
- **Creative writing** → Claude
- **Simple chat** → Cost-effective models (Llama 3.1 8B)
- **Complex reasoning** → Powerful models (GPT-4o, Claude)

## Quick Start

```yaml
router_settings:
  routing_strategy: "semantic"

  semantic_routing:
    enabled: true

    embedding:
      provider: "local"
      model: "all-MiniLM-L6-v2"

    default_model: "gpt-4o-mini"
    default_by_complexity:
      simple: "llama-3.1-8b"
      moderate: "gpt-4o-mini"
      complex: "gpt-4o"

intents:
  - intent_id: "code_generation"
    name: "Code Generation"
    examples:
      - "Write a Python function to sort a list"
      - "Create a REST API endpoint"
      - "Debug this JavaScript code"
    models:
      primary: "codellama-34b"
      fallbacks: ["deepseek-coder", "gpt-4o"]
    priority: 100
```

## Embedding Providers

### Local Embeddings (Recommended)

Low-latency classification (~5-20ms) using ONNX models:

```yaml
embedding:
  provider: "local"
  model: "all-MiniLM-L6-v2"  # 22MB, fast
  cache_embeddings: true
  num_threads: 4
```

Supported models:

| Model | Dimensions | Size | Use Case |
|-------|-----------|------|----------|
| all-MiniLM-L6-v2 | 384 | 22MB | Fast, general purpose |
| bge-small-en-v1.5 | 384 | 33MB | High accuracy |
| gte-small | 384 | 33MB | Good multilingual |

### Hybrid Embeddings

Combine local speed with API accuracy:

```yaml
hybrid_embedding:
  local_provider:
    provider: "local"
    model: "all-MiniLM-L6-v2"
  api_provider:
    provider: "openai"
    model: "text-embedding-3-small"
    api_key: ${OPENAI_API_KEY}
  strategy: "local_first"  # or "adaptive"
  local_timeout_ms: 100
```

### API-Based Embeddings

For highest accuracy when latency is less critical:

```yaml
embedding:
  provider: "openai"
  model: "text-embedding-3-small"
  api_key: ${OPENAI_API_KEY}
```

## Intent Configuration

### Basic Intent

```yaml
intents:
  - intent_id: "math_reasoning"
    name: "Mathematical Reasoning"
    examples:
      - "Solve this calculus problem"
      - "Calculate the integral of x squared"
      - "Prove that sqrt(2) is irrational"
    models:
      primary: "deepseek-math"
      fallbacks: ["gpt-4o"]
    priority: 90
```

### Intent with Keywords and Complexity

```yaml
intents:
  - intent_id: "code_generation"
    name: "Code Generation"
    examples:
      - "Write a Python function"
      - "Create an API endpoint"
    keywords:
      - write
      - create
      - implement
      - code
      - debug
    similarity_threshold: 0.72
    models:
      primary: "codellama-34b"
      fallbacks: ["gpt-4o"]
      by_complexity:
        simple: "codellama-7b"
        moderate: "codellama-34b"
        complex: "gpt-4o"
    priority: 100
```

### Fixed-Model Intent

For simple queries that should always use cheap models:

```yaml
intents:
  - intent_id: "simple_chat"
    name: "Simple Conversation"
    examples: ["Hello", "Hi there", "Thanks!", "Bye"]
    similarity_threshold: 0.65
    models:
      primary: "llama-3.1-8b"
      fixed_model: true  # Never upgrade to expensive model
    priority: 10
```

## Complexity Detection

Enable complexity-based routing for cost optimization:

```yaml
semantic_routing:
  use_complexity: true

  default_by_complexity:
    simple: "llama-3.1-8b"      # Short, simple queries
    moderate: "gpt-4o-mini"      # Medium complexity
    complex: "gpt-4o"            # Multi-step reasoning
    expert: "claude-3.5-sonnet"  # Highest complexity
```

## Best Practices

1. **Start with local embeddings** - Use `all-MiniLM-L6-v2` for low latency
2. **Provide diverse examples** - 5-10 examples per intent
3. **Use keywords sparingly** - Keywords boost matching but can cause false positives
4. **Set appropriate thresholds** - Start with 0.75, tune based on metrics
5. **Monitor intent matching** - Use Prometheus metrics to track classification accuracy

## Monitoring

Prometheus metrics for semantic routing:

- `ultrallm_semantic_routing_intent_classifications_total` - Classification counts by intent
- `ultrallm_semantic_routing_embedding_latency_seconds` - Embedding generation time
- `ultrallm_semantic_routing_confidence_score` - Histogram of confidence scores

## Example: Full Configuration

See `examples/semantic_routing_config.yaml` for a complete working example with:

- Multiple model deployments with tags
- Local embedding configuration
- 5 intent definitions (code, math, creative, simple chat, factual Q&A)
- Complexity-based routing
- Fallback configuration

## More Information

For detailed documentation including industry use cases and architecture details, see:

- [Semantic Routing Guide](../../../docs/SEMANTIC_ROUTING.md)
- [Routing System Overview](../../../docs/ROUTING_SYSTEM.md)
- [Routing configuration](../configuration/routing.md)
- [Cost Tracking](cost-tracking.md) — complexity-based routing is a cost-optimization lever
- [Caching](caching.md) — semantic caching reuses the same local embedding stack
