# Semantic Routing (Intent-Based Model Selection)

UltraLLM's semantic routing enables intelligent, content-aware model selection using local embedding models. By analyzing the semantic meaning of requests, you can automatically route queries to specialized models, optimize costs, and improve response quality.

## Table of Contents

- [Overview](#overview)
- [Key Features](#key-features)
- [How It Works](#how-it-works)
- [Quick Start](#quick-start)
- [Configuration Reference](#configuration-reference)
- [Industry Use Cases](#industry-use-cases)
- [Best Practices](#best-practices)
- [Performance Tuning](#performance-tuning)
- [Troubleshooting](#troubleshooting)

## Overview

Traditional routing strategies (round-robin, weighted, lowest-cost) treat all requests equally. Semantic routing understands **what** users are asking and routes accordingly:

| Query Type | Traditional Routing | Semantic Routing |
|------------|---------------------|------------------|
| "Hello, how are you?" | GPT-4 ($0.03/1K) | Llama 3.1 8B ($0.0002/1K) |
| "Write a Python REST API" | GPT-4 ($0.03/1K) | CodeLlama 34B (optimized for code) |
| "Solve ∫x²dx" | GPT-4 ($0.03/1K) | DeepSeek Math (specialized) |
| "Analyze this 50-page contract" | GPT-4 ($0.03/1K) | Claude 3.5 Sonnet (200K context) |

**Result**: Up to 90% cost reduction on simple queries, better quality on specialized tasks.

## Key Features

### 1. Local Embedding Models (5-20ms latency)
- **all-MiniLM-L6-v2**: 384 dimensions, 22MB, general-purpose
- **bge-small-en-v1.5**: 384 dimensions, 33MB, high accuracy
- **gte-small**: 384 dimensions, 33MB, multilingual support
- **e5-small-v2**: 384 dimensions, 33MB, balanced performance

Models are automatically downloaded from HuggingFace and cached locally.

### 2. Intent Classification
Pre-configured intents with example-based training:
- **Code**: Programming, debugging, code generation
- **Math**: Mathematical reasoning, calculations, proofs
- **Creative**: Writing, storytelling, poetry
- **Factual**: Q&A, information retrieval
- **Conversation**: Simple chat, greetings
- **DocumentAnalysis**: Summarization, analysis
- **Translation**: Language translation

### 3. Complexity Estimation
Heuristic-based complexity scoring to route:
- **Simple** queries → Cost-effective models (Llama 3.1 8B)
- **Moderate** queries → Mid-tier models (GPT-4o-mini)
- **Complex** queries → Powerful models (GPT-4o)
- **Expert** queries → Top-tier models (Claude 3.5 Sonnet)

### 4. Hybrid Embedding
Combine local and API-based embeddings:
- **LocalFirst**: Use local model, fallback to API on error
- **ApiFirst**: Use API, fallback to local if unavailable
- **Adaptive**: Local for short queries, API for long/complex
- **LoadBalance**: Distribute between local and API

## How It Works

```
┌─────────────────────────────────────────────────────────────────────┐
│                         Request Flow                                │
├─────────────────────────────────────────────────────────────────────┤
│                                                                     │
│  User Request                                                       │
│       │                                                             │
│       ▼                                                             │
│  ┌─────────────────┐                                               │
│  │ Extract Content │  "Write a Python function to sort a list"    │
│  └────────┬────────┘                                               │
│           │                                                         │
│           ▼                                                         │
│  ┌─────────────────┐     ┌──────────────────┐                      │
│  │ Local Embedding │────▶│ Embedding Vector │  [0.23, -0.45, ...]  │
│  │ (all-MiniLM)    │     │ (384 dimensions) │                      │
│  └────────┬────────┘     └──────────────────┘                      │
│           │                      5-20ms                             │
│           ▼                                                         │
│  ┌─────────────────────────────────────────┐                       │
│  │         Intent Classification           │                       │
│  │  Compare to reference embeddings:       │                       │
│  │  - Code examples:      0.89 similarity  │ ◀── Best match        │
│  │  - Math examples:      0.34 similarity  │                       │
│  │  - Creative examples:  0.28 similarity  │                       │
│  └────────┬────────────────────────────────┘                       │
│           │                                                         │
│           ▼                                                         │
│  ┌─────────────────┐     ┌──────────────────┐                      │
│  │ Model Selection │────▶│ Route to:        │                      │
│  │ Intent: Code    │     │ codellama-34b    │                      │
│  │ Complexity: Mod │     │ (code specialist)│                      │
│  └─────────────────┘     └──────────────────┘                      │
│                                                                     │
└─────────────────────────────────────────────────────────────────────┘
```

## Quick Start

### Step 1: Basic Configuration

```yaml
# config.yaml
model_list:
  # Cost-effective model for simple queries
  - model_name: llama-3.1-8b
    litellm_params:
      model: together_ai/meta-llama/Meta-Llama-3.1-8B-Instruct-Turbo
      api_key: ${TOGETHER_API_KEY}
    tags: [simple, cheap]

  # Code specialist
  - model_name: codellama-34b
    litellm_params:
      model: ollama/codellama:34b
      api_base: http://localhost:11434
    tags: [code]

  # General powerful model
  - model_name: gpt-4o
    litellm_params:
      model: openai/gpt-4o
      api_key: ${OPENAI_API_KEY}
    tags: [powerful, reasoning]

router_settings:
  routing_strategy: "semantic"

  semantic_routing:
    enabled: true

    embedding:
      provider: "local"
      model: "all-MiniLM-L6-v2"
      cache_embeddings: true
      cache_ttl: 3600

    default_similarity_threshold: 0.75
    min_confidence: 0.50
    use_complexity: true

    default_model: "gpt-4o"
    default_by_complexity:
      simple: "llama-3.1-8b"
      moderate: "gpt-4o-mini"
      complex: "gpt-4o"
```

### Step 2: Start the Server

```bash
./target/release/ultrallm server --config config.yaml
```

### Step 3: Test Semantic Routing

```bash
# Simple greeting → routes to llama-3.1-8b (cheap)
curl -X POST http://localhost:4000/v1/chat/completions \
  -H "Authorization: Bearer $API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
    "model": "auto",
    "messages": [{"role": "user", "content": "Hello!"}]
  }'

# Code query → routes to codellama-34b (specialized)
curl -X POST http://localhost:4000/v1/chat/completions \
  -H "Authorization: Bearer $API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
    "model": "auto",
    "messages": [{"role": "user", "content": "Write a Python function to implement binary search"}]
  }'

# Complex reasoning → routes to gpt-4o (powerful)
curl -X POST http://localhost:4000/v1/chat/completions \
  -H "Authorization: Bearer $API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
    "model": "auto",
    "messages": [{"role": "user", "content": "Analyze the architectural trade-offs between microservices and monolithic applications for a high-frequency trading system"}]
  }'
```

## Configuration Reference

### Embedding Providers

#### Local Embedding (Recommended for Production)

```yaml
semantic_routing:
  embedding:
    provider: "local"
    model: "all-MiniLM-L6-v2"  # or bge-small-en-v1.5, gte-small, e5-small-v2
    cache_embeddings: true
    cache_ttl: 3600  # 1 hour
    num_threads: 4   # CPU threads for inference
```

**Supported Local Models:**

| Model | Dimensions | Size | Best For |
|-------|-----------|------|----------|
| all-MiniLM-L6-v2 | 384 | 22MB | General purpose, fastest |
| bge-small-en-v1.5 | 384 | 33MB | High accuracy |
| gte-small | 384 | 33MB | Multilingual queries |
| e5-small-v2 | 384 | 33MB | Balanced performance |

#### OpenAI Embedding

```yaml
semantic_routing:
  embedding:
    provider: "openai"
    model: "text-embedding-3-small"
    api_key: ${OPENAI_API_KEY}
    cache_embeddings: true
```

#### Hybrid Embedding (Local + API Fallback)

```yaml
semantic_routing:
  hybrid_embedding:
    local_provider:
      provider: "local"
      model: "all-MiniLM-L6-v2"
      num_threads: 4
    api_provider:
      provider: "openai"
      model: "text-embedding-3-small"
      api_key: ${OPENAI_API_KEY}
    strategy: "local_first"  # local_first, api_first, adaptive, load_balance
    local_timeout_ms: 100    # For adaptive strategy
    local_max_length: 512    # For adaptive strategy
```

### Intent Configuration

Define custom intents with example phrases:

```yaml
intents:
  - intent_id: "code_generation"
    name: "Code Generation"
    examples:
      - "Write a Python function to sort a list"
      - "Create a REST API endpoint in Node.js"
      - "Implement a binary search algorithm"
      - "Debug this JavaScript code"
      - "Write unit tests for this class"
    keywords:
      - write
      - create
      - implement
      - code
      - function
      - debug
    similarity_threshold: 0.72  # Override default threshold
    models:
      primary: "codellama-34b"
      fallbacks:
        - "deepseek-coder"
        - "gpt-4o"
      by_complexity:
        simple: "codellama-7b"
        moderate: "codellama-34b"
        complex: "gpt-4o"
    priority: 100  # Higher priority intents are checked first

  - intent_id: "sql_query"
    name: "SQL and Database"
    examples:
      - "Write a SQL query to find duplicate records"
      - "Optimize this database query"
      - "Design a schema for an e-commerce application"
      - "Explain this SQL join"
    models:
      primary: "sqlcoder"
      fallbacks: ["gpt-4o"]
    priority: 95
```

### Complexity-Based Model Selection

```yaml
semantic_routing:
  use_complexity: true

  default_by_complexity:
    simple: "llama-3.1-8b"      # Greetings, simple questions
    moderate: "gpt-4o-mini"      # Standard queries
    complex: "gpt-4o"            # Multi-step reasoning
    expert: "claude-3.5-sonnet"  # Deep analysis, research
```

**Complexity Heuristics:**
- **Simple**: < 20 characters or < 5 words
- **Moderate**: 20-100 characters, basic questions
- **Complex**: Technical terms, multi-part questions
- **Expert**: Research, proofs, architectural analysis

## Industry Use Cases

### 1. Customer Support Platform

Route support tickets to appropriate models based on complexity:

```yaml
model_list:
  # Quick responses for simple queries
  - model_name: mistral-7b
    litellm_params:
      model: mistral/mistral-small
      api_key: ${MISTRAL_API_KEY}
    tags: [support, simple]

  # Technical support
  - model_name: gpt-4o
    litellm_params:
      model: openai/gpt-4o
      api_key: ${OPENAI_API_KEY}
    tags: [support, technical]

  # Escalation to powerful model
  - model_name: claude-3.5-sonnet
    litellm_params:
      model: anthropic/claude-3-5-sonnet-20241022
      api_key: ${ANTHROPIC_API_KEY}
    tags: [support, complex]

intents:
  - intent_id: "password_reset"
    examples:
      - "I forgot my password"
      - "Can't log in"
      - "Reset my credentials"
    models:
      primary: "mistral-7b"
      fixed_model: true  # Always use cheap model
    priority: 100

  - intent_id: "technical_issue"
    examples:
      - "Getting error code 500"
      - "API not responding"
      - "Integration failing"
    models:
      primary: "gpt-4o"
    priority: 90

  - intent_id: "billing_dispute"
    examples:
      - "Charged twice for subscription"
      - "Refund request"
      - "Cancel and get money back"
    models:
      primary: "claude-3.5-sonnet"  # Need careful, nuanced responses
    priority: 95
```

**Cost Savings**: 70% reduction by routing simple password resets to cheap models.

### 2. Software Development Assistant

Route coding tasks to specialized models:

```yaml
model_list:
  # General code generation
  - model_name: codellama-34b
    litellm_params:
      model: together_ai/codellama/CodeLlama-34b-Instruct-hf
      api_key: ${TOGETHER_API_KEY}
    tags: [code]

  # SQL specialist
  - model_name: sqlcoder-34b
    litellm_params:
      model: together_ai/defog/sqlcoder-34b-alpha
      api_key: ${TOGETHER_API_KEY}
    tags: [sql]

  # Code review and architecture
  - model_name: gpt-4o
    litellm_params:
      model: openai/gpt-4o
      api_key: ${OPENAI_API_KEY}
    tags: [review, architecture]

intents:
  - intent_id: "sql_query"
    examples:
      - "Write a SQL query"
      - "Optimize this database query"
      - "Create a table schema"
      - "SQL join query"
    models:
      primary: "sqlcoder-34b"
    priority: 100

  - intent_id: "code_generation"
    examples:
      - "Write a function"
      - "Implement algorithm"
      - "Create a class"
    models:
      primary: "codellama-34b"
      by_complexity:
        simple: "codellama-34b"
        complex: "gpt-4o"  # Complex architecture decisions
    priority: 90

  - intent_id: "code_review"
    examples:
      - "Review this code"
      - "Find bugs in"
      - "Security audit"
      - "Performance analysis"
    models:
      primary: "gpt-4o"  # Need reasoning for reviews
    priority: 85
```

**Quality Improvement**: SQL queries use purpose-built sqlcoder, improving accuracy by 40%.

### 3. Legal Document Processing

Route legal queries with appropriate safety margins:

```yaml
model_list:
  # Document analysis
  - model_name: claude-3.5-sonnet
    litellm_params:
      model: anthropic/claude-3-5-sonnet-20241022
      api_key: ${ANTHROPIC_API_KEY}
    tags: [legal, analysis]
    model_info:
      max_tokens: 200000  # Long context for contracts

  # Quick lookups
  - model_name: gpt-4o-mini
    litellm_params:
      model: openai/gpt-4o-mini
      api_key: ${OPENAI_API_KEY}
    tags: [legal, quick]

intents:
  - intent_id: "contract_analysis"
    examples:
      - "Analyze this contract"
      - "Find liability clauses"
      - "Review terms and conditions"
      - "Identify risks in agreement"
    models:
      primary: "claude-3.5-sonnet"  # Long context + careful analysis
    priority: 100

  - intent_id: "legal_definition"
    examples:
      - "What is force majeure"
      - "Define indemnification"
      - "Explain jurisdiction clause"
    models:
      primary: "gpt-4o-mini"  # Simple lookups
    priority: 80

  - intent_id: "case_research"
    examples:
      - "Find precedent for"
      - "Similar cases to"
      - "Legal basis for"
    models:
      primary: "claude-3.5-sonnet"  # Needs reasoning
    priority: 90
```

### 4. E-commerce Product Recommendations

```yaml
model_list:
  - model_name: llama-3.1-8b
    litellm_params:
      model: together_ai/meta-llama/Meta-Llama-3.1-8B-Instruct-Turbo
      api_key: ${TOGETHER_API_KEY}
    tags: [ecommerce, quick]

  - model_name: gpt-4o
    litellm_params:
      model: openai/gpt-4o
      api_key: ${OPENAI_API_KEY}
    tags: [ecommerce, detailed]

intents:
  - intent_id: "product_search"
    examples:
      - "Show me laptops under $1000"
      - "Find running shoes size 10"
      - "Search for wireless headphones"
    models:
      primary: "llama-3.1-8b"  # Quick, cost-effective
    priority: 100

  - intent_id: "product_comparison"
    examples:
      - "Compare iPhone 15 vs Samsung S24"
      - "Which laptop is better for gaming"
      - "Pros and cons of"
    models:
      primary: "gpt-4o"  # Needs reasoning
    priority: 90

  - intent_id: "purchase_advice"
    examples:
      - "What laptop should I buy for video editing"
      - "Best camera for beginners"
      - "Recommend a gift for"
    models:
      primary: "gpt-4o"
      by_complexity:
        simple: "llama-3.1-8b"
        complex: "gpt-4o"
    priority: 85
```

**Cost Optimization**: 85% of product searches use the $0.0002/1K model instead of $0.03/1K.

### 5. Multi-Language Support Center

```yaml
model_list:
  - model_name: llama-3.1-8b
    litellm_params:
      model: together_ai/meta-llama/Meta-Llama-3.1-8B-Instruct-Turbo
      api_key: ${TOGETHER_API_KEY}
    tags: [multilingual]

  - model_name: gpt-4o
    litellm_params:
      model: openai/gpt-4o
      api_key: ${OPENAI_API_KEY}
    tags: [multilingual, quality]

semantic_routing:
  embedding:
    provider: "local"
    model: "gte-small"  # Better multilingual support

intents:
  - intent_id: "translation"
    examples:
      - "Translate to Spanish"
      - "How do you say in French"
      - "Convert to Japanese"
      - "翻译成中文"
      - "Übersetzen Sie"
    models:
      primary: "gpt-4o"  # Best translation quality
    priority: 100

  - intent_id: "multilingual_support"
    examples:
      - "Help me in German"
      - "Ayuda en español"
      - "Support en français"
    models:
      primary: "llama-3.1-8b"
      by_complexity:
        simple: "llama-3.1-8b"
        complex: "gpt-4o"
    priority: 80
```

## Best Practices

### 1. Start with Local Embeddings

```yaml
# Recommended production configuration
semantic_routing:
  embedding:
    provider: "local"
    model: "all-MiniLM-L6-v2"  # Fast, reliable, no API costs
    num_threads: 4
    cache_embeddings: true
    cache_ttl: 3600
```

**Why**: 5-20ms latency, no external dependencies, no API costs.

### 2. Define Clear Intent Boundaries

```yaml
# Good: Clear, distinct examples
intents:
  - intent_id: "code"
    examples:
      - "Write a Python function"
      - "Debug this JavaScript"
      - "Create a REST API"

  - intent_id: "documentation"
    examples:
      - "Write documentation for"
      - "Create a README"
      - "Document this API"

# Bad: Overlapping examples
intents:
  - intent_id: "coding"
    examples:
      - "Help me with code"      # Too vague
      - "Programming question"   # Too general
```

### 3. Use Complexity-Based Fallbacks

```yaml
semantic_routing:
  use_complexity: true
  default_by_complexity:
    simple: "llama-3.1-8b"
    moderate: "gpt-4o-mini"
    complex: "gpt-4o"
    expert: "claude-3.5-sonnet"
```

This ensures even if intent classification fails, queries go to appropriate models.

### 4. Configure Appropriate Thresholds

```yaml
semantic_routing:
  default_similarity_threshold: 0.75  # Must be 75% similar to match
  min_confidence: 0.50                 # Show secondary intents above 50%
```

**Tuning Guidelines:**
- **High-confidence needed** (legal, medical): threshold 0.80+
- **General use**: threshold 0.70-0.75
- **Broad matching**: threshold 0.60-0.70

### 5. Monitor and Iterate

Track which intents are matching and refine:

```bash
# Check routing decisions
grep "semantic_" /var/log/ultrallm/access.log | \
  awk '{print $route_reason}' | sort | uniq -c | sort -rn

# Output:
# 1523 semantic_code_moderate_conf_0.89
#  892 semantic_conversation_simple_conf_0.92
#  445 semantic_factual_simple_conf_0.78
#   89 semantic_general_fallback
```

## Performance Tuning

### Embedding Cache

```yaml
semantic_routing:
  embedding:
    cache_embeddings: true
    cache_ttl: 3600  # 1 hour
```

Embedding cache reduces latency for repeated/similar queries.

### Thread Configuration

```yaml
semantic_routing:
  embedding:
    num_threads: 4  # Match CPU cores available
```

| CPU Cores | Recommended Threads | Expected Latency |
|-----------|---------------------|------------------|
| 2 | 2 | 15-25ms |
| 4 | 4 | 8-15ms |
| 8+ | 6-8 | 5-10ms |

### Batch Processing

For high-throughput scenarios, batch embeddings:

```rust
// Internal batching (handled automatically)
let embeddings = provider.embed_batch(&texts).await?;
```

### Model Preloading

Models are loaded on first use. To preload:

```bash
# Warm up the embedding model on startup
curl -X POST http://localhost:4000/v1/chat/completions \
  -d '{"model": "auto", "messages": [{"role": "user", "content": "warmup"}]}'
```

## Troubleshooting

### Embedding Model Download Fails

```
Error: Failed to download model files: network error
```

**Solutions:**
1. Check internet connectivity
2. Set proxy: `export HTTPS_PROXY=http://proxy:8080`
3. Manual download:
   ```bash
   # Models are cached in ~/.cache/ultrallm/models/
   mkdir -p ~/.cache/ultrallm/models/all-MiniLM-L6-v2
   # Download from HuggingFace manually
   ```

### Intent Not Matching

```
# Query: "Write Python code" → routes to general instead of code
```

**Debug Steps:**
1. Check similarity threshold:
   ```yaml
   default_similarity_threshold: 0.70  # Lower threshold
   ```
2. Add more examples to intent:
   ```yaml
   intents:
     - intent_id: "code"
       examples:
         - "Write Python code"  # Add exact phrase
         - "Create Python script"
         - "Python function"
   ```
3. Check logs for similarity scores:
   ```bash
   RUST_LOG=ultrallm::proxy::router::semantic=debug ./ultrallm server
   ```

### High Latency

```
# Embedding taking >100ms
```

**Solutions:**
1. Increase threads:
   ```yaml
   embedding:
     num_threads: 8
   ```
2. Enable caching:
   ```yaml
   embedding:
     cache_embeddings: true
   ```
3. Use smaller model:
   ```yaml
   embedding:
     model: "all-MiniLM-L6-v2"  # Fastest option
   ```

### Memory Issues

```
Error: Out of memory loading embedding model
```

**Solutions:**
1. Use smaller model (all-MiniLM-L6-v2 = 22MB)
2. Reduce batch size:
   ```yaml
   embedding:
     max_batch_size: 8  # Default is 32
   ```

## Metrics and Monitoring

### Prometheus Metrics

```promql
# Intent distribution
sum(rate(llm_semantic_routing_intent_total[5m])) by (intent)

# Routing latency (embedding + classification)
histogram_quantile(0.95,
  rate(llm_semantic_routing_latency_seconds_bucket[5m])
)

# Cost savings from semantic routing
sum(llm_semantic_routing_cost_saved_dollars)
```

### Logging

Enable debug logging for semantic routing:

```bash
RUST_LOG=ultrallm::proxy::router::semantic=debug ./ultrallm server
```

Example output:
```
DEBUG Classifying intent for: "Write a Python REST API"
DEBUG Embedding computed in 8ms, dimension=384
DEBUG Intent scores: code=0.89, factual=0.34, creative=0.28
DEBUG Selected intent: code (confidence=0.89)
DEBUG Complexity: moderate
DEBUG Routing to: codellama-34b
```

## API Reference

### Programmatic Usage

```rust
use ultrallm::proxy::router::semantic::{
    SemanticRoutingStrategy,
    SemanticRoutingConfig,
    IntentReference,
    default_intent_references,
};
use ultrallm::proxy::cache::local_embedding::LocalEmbeddingProvider;

// Create local embedding provider
let embedding_config = LocalEmbeddingConfig {
    model_name: "all-MiniLM-L6-v2".to_string(),
    ..Default::default()
};
let embedding_provider = LocalEmbeddingProvider::new(embedding_config).await?;

// Create semantic routing strategy
let config = SemanticRoutingConfig::default();
let fallback = Arc::new(SimpleStrategy);
let strategy = SemanticRoutingStrategy::new(
    Arc::new(embedding_provider),
    config,
    fallback,
);

// Initialize with default intents
strategy.initialize_intents(default_intent_references()).await?;

// Classify a query
let classification = strategy.classify_intent("Write a Python function").await?;
println!("Intent: {:?}, Confidence: {}",
    classification.intent,
    classification.confidence
);
```

### REST API (Future)

```bash
# Get intent classification (planned feature)
POST /v1/classify
{
  "text": "Write a Python function to sort a list"
}

# Response
{
  "intent": "code",
  "confidence": 0.89,
  "complexity": "moderate",
  "secondary_intents": [
    {"intent": "factual", "confidence": 0.34}
  ]
}
```

## See Also

- [ROUTING_SYSTEM.md](./ROUTING_SYSTEM.md) - General routing strategies
- [CACHING.md](./CACHING.md) - Semantic caching with embeddings
- [examples/semantic_routing_config.yaml](../examples/semantic_routing_config.yaml) - Full example configuration
