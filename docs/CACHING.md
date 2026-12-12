# Caching System

UltraLLM provides a comprehensive caching system to reduce costs, improve latency, and handle rate limits. The system supports multiple backends including semantic caching with embedding-based similarity matching.

## Overview

The caching system offers:

- **Multiple Backends**: In-memory LRU, Redis, and semantic caching
- **Intelligent Key Generation**: Content-aware cache keys
- **TTL Management**: Configurable expiration times
- **Cost Savings**: Avoid duplicate API calls for identical requests
- **Semantic Matching**: Find similar (not just identical) requests

## Cache Backends

### 1. In-Memory LRU Cache

Fast, zero-latency caching for development and single-instance deployments.

**Use Case**: Development, single-instance production

**Configuration**:
```yaml
caching:
  cache_type: "memory"
  default_ttl: 300  # 5 minutes
```

**Characteristics**:
- Zero network latency
- Limited by instance memory
- Not shared between instances
- Lost on restart

### 2. Redis Cache

Distributed caching for multi-instance deployments.

**Use Case**: Production, Kubernetes, multi-region

**Configuration**:
```yaml
caching:
  cache_type: "redis"
  redis:
    url: "redis://redis:6379"
    pool_size: 10
    ttl: 3600  # 1 hour
  default_ttl: 300
```

**Characteristics**:
- Shared across instances
- Persistent (survives restarts)
- Supports clustering
- Requires Redis infrastructure

### 3. Semantic Cache

Find similar requests using embedding-based similarity matching.

**Use Case**: Reducing costs for similar but not identical requests

**Configuration**:
```yaml
caching:
  cache_type: "memory"  # or "redis"
  semantic_caching: true
  semantic:
    enabled: true
    similarity_threshold: 0.95  # 95% similarity required
    embedding_provider: "openai"
    embedding_model: "text-embedding-3-small"
    max_entries: 10000
```

## Cache Key Generation

Cache keys are generated based on request content to ensure accurate matching:

```rust
// Cache key components:
// - Model name
// - Messages content (hashed)
// - Temperature
// - Max tokens
// - Other relevant parameters

let cache_key = CacheKeyGenerator::generate(
    "gpt-4",
    &messages,
    Some(0.7),  // temperature
    Some(1000), // max_tokens
);
// Result: "gpt-4:sha256:abc123:0.7:1000"
```

### Key Generation Options

```yaml
caching:
  key_generation:
    include_model: true
    include_temperature: true
    include_max_tokens: true
    include_system_prompt: true
    # Exclude user-specific data for shared caching
    exclude_user_id: true
```

## Semantic Caching

Semantic caching uses embeddings to find similar requests, even when the exact wording differs.

### How It Works

1. **Request arrives**: Generate embedding for the request content
2. **Similarity search**: Find cached entries with similar embeddings
3. **Threshold check**: Return cached response if similarity >= threshold
4. **Cache miss**: Forward to provider and cache the response

### Example

```
Request 1: "What is the capital of France?"
→ Cached with embedding [0.1, 0.2, 0.3, ...]

Request 2: "What's France's capital city?"
→ Embedding similarity: 0.97 (> 0.95 threshold)
→ Cache HIT - returns cached response

Request 3: "What is the population of Paris?"
→ Embedding similarity: 0.72 (< 0.95 threshold)
→ Cache MISS - forwards to provider
```

### Embedding Providers

#### OpenAI Embeddings (Recommended)

```yaml
caching:
  semantic:
    embedding_provider: "openai"
    embedding_model: "text-embedding-3-small"
    embedding_dimensions: 1536
```

**Models**:
- `text-embedding-3-small`: Fast, cost-effective (1536 dims)
- `text-embedding-3-large`: Higher quality (3072 dims)
- `text-embedding-ada-002`: Legacy model

#### Simple Hash Embeddings (Development)

For development/testing without external API calls:

```yaml
caching:
  semantic:
    embedding_provider: "simple"
    embedding_dimensions: 256
```

**Note**: Simple embeddings use hash-based pseudo-embeddings. Not suitable for production semantic matching.

### Similarity Threshold Tuning

| Threshold | Behavior | Use Case |
|-----------|----------|----------|
| 0.99 | Near-exact match only | High precision required |
| 0.95 | Similar questions match | General use (recommended) |
| 0.90 | Broader matching | Cost optimization focus |
| 0.85 | Very broad matching | Aggressive caching |

**Recommendation**: Start with 0.95 and adjust based on false positive rate.

## Usage Examples

### Basic Cache Operations

```rust
use ultrallm::proxy::cache::{CacheKeyGenerator, MemoryCache, CacheBackend};

// Create cache
let cache = MemoryCache::new(10_000, 300);

// Generate cache key
let key = CacheKeyGenerator::generate(
    "gpt-4",
    &messages,
    Some(0.7),
    Some(1000),
);

// Check cache
if let Some(cached) = cache.get(&key).await? {
    return Ok(cached.response);
}

// Cache miss - call provider
let response = provider.chat_completion(request).await?;

// Store in cache
cache.set(&key, CachedResponse {
    response: response.clone(),
    cached_at: Utc::now(),
    model: "gpt-4".to_string(),
    provider: "openai".to_string(),
    cost: Some(0.03),
}).await?;
```

### Semantic Cache Operations

```rust
use ultrallm::proxy::cache::semantic::{SemanticCache, SemanticCacheConfig, OpenAIEmbeddingProvider};

// Configure semantic cache
let config = SemanticCacheConfig {
    similarity_threshold: 0.95,
    max_entries: 10_000,
    ttl_seconds: 3600,
};

// Create with OpenAI embeddings
let embedding_provider = OpenAIEmbeddingProvider::new(
    api_key,
    "text-embedding-3-small",
);

let semantic_cache = SemanticCache::new(
    config,
    Box::new(embedding_provider),
);

// Search for similar cached responses
let query = "What is machine learning?";
if let Some((entry, similarity)) = semantic_cache.find_similar(query).await? {
    println!("Found match with {:.2}% similarity", similarity * 100.0);
    return Ok(entry.response);
}

// Cache new entry
semantic_cache.store(query, response).await?;
```

### Cache Statistics

```rust
// Get cache stats
let stats = cache.stats().await;
println!("Hits: {}, Misses: {}", stats.hits, stats.misses);
println!("Hit ratio: {:.2}%", stats.hit_ratio() * 100.0);
println!("Entries: {}/{}", stats.entries, stats.max_entries);

// For semantic cache
let semantic_stats = semantic_cache.stats().await;
println!("Semantic hits: {}", semantic_stats.semantic_hits);
println!("Avg similarity: {:.3}", semantic_stats.avg_similarity);
```

## Configuration Reference

### Full Configuration Example

```yaml
caching:
  # Backend type: memory, redis
  cache_type: "redis"

  # Redis configuration
  redis:
    url: "redis://redis-cluster:6379"
    pool_size: 20
    ttl: 3600
    cluster_mode: true

  # Default TTL for all caches
  default_ttl: 300

  # Enable semantic caching
  semantic_caching: true

  # Semantic cache configuration
  semantic:
    enabled: true
    similarity_threshold: 0.95
    embedding_provider: "openai"
    embedding_model: "text-embedding-3-small"
    embedding_dimensions: 1536
    max_entries: 50000
    ttl_seconds: 7200

  # Cache key configuration
  key_generation:
    include_model: true
    include_temperature: true
    include_max_tokens: true
    include_system_prompt: true
    exclude_user_id: false
```

### Environment Variables

| Variable | Description | Default |
|----------|-------------|---------|
| `CACHE_TYPE` | Cache backend | `memory` |
| `REDIS_URL` | Redis connection URL | - |
| `CACHE_TTL` | Default TTL seconds | `300` |
| `SEMANTIC_CACHE_ENABLED` | Enable semantic cache | `false` |
| `SEMANTIC_THRESHOLD` | Similarity threshold | `0.95` |

## Cache Invalidation

### Manual Invalidation

```rust
// Invalidate specific key
cache.delete(&key).await?;

// Invalidate by pattern (Redis only)
cache.delete_pattern("gpt-4:*").await?;

// Clear all cache
cache.clear().await?;
```

### Automatic Invalidation

- **TTL Expiration**: Entries automatically expire
- **LRU Eviction**: Oldest entries removed when capacity reached
- **Model Updates**: Invalidate when model versions change

## Performance Considerations

### Memory Cache

```yaml
caching:
  cache_type: "memory"
  memory:
    max_entries: 10000      # Limit entries
    max_memory_mb: 512      # Memory limit
    eviction_policy: "lru"  # LRU eviction
```

### Redis Cache

```yaml
caching:
  redis:
    pool_size: 20           # Connection pool
    timeout_ms: 100         # Connection timeout
    retry_attempts: 3       # Retry on failure
```

### Semantic Cache

```yaml
caching:
  semantic:
    batch_embeddings: true  # Batch embedding requests
    cache_embeddings: true  # Cache computed embeddings
    max_concurrent: 10      # Max concurrent embedding calls
```

## Monitoring

### Prometheus Metrics

```promql
# Cache hit ratio
sum(rate(cache_hits_total[5m])) /
(sum(rate(cache_hits_total[5m])) + sum(rate(cache_misses_total[5m])))

# Cache size
cache_entries_total

# Semantic cache similarity distribution
histogram_quantile(0.95, semantic_cache_similarity_bucket)

# Cost savings from cache
sum(increase(cache_cost_saved_total[1h]))
```

### Logging

```bash
# Enable cache debug logging
RUST_LOG=ultrallm::proxy::cache=debug ./ultrallm server
```

## Best Practices

1. **Start with In-Memory Cache**:
   - Use for development and single-instance deployments
   - Migrate to Redis when scaling horizontally

2. **Tune Semantic Threshold**:
   - Monitor false positive rate
   - Adjust threshold based on use case requirements
   - Consider per-model thresholds for different accuracy needs

3. **Set Appropriate TTL**:
   - Short TTL (5-15 min) for dynamic content
   - Long TTL (1-24 hours) for stable responses
   - Consider model update frequency

4. **Monitor Cache Effectiveness**:
   - Track hit ratio over time
   - Calculate cost savings
   - Alert on low hit ratios

5. **Handle Cache Failures Gracefully**:
   - Fall back to provider on cache errors
   - Don't fail requests due to cache issues
   - Log cache errors for debugging

## Troubleshooting

### Low Hit Ratio

- Check cache key generation settings
- Verify TTL is appropriate
- Consider enabling semantic caching

### High Memory Usage

- Reduce max entries
- Lower TTL
- Enable eviction policies

### Slow Semantic Search

- Reduce max entries for semantic cache
- Use smaller embedding model
- Enable embedding caching

### Cache Inconsistency

- Verify all instances share same Redis
- Check clock synchronization
- Review cache key generation
