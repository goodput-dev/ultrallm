# Caching

UltraLLM provides multiple caching strategies to cut cost and latency by avoiding duplicate provider calls. Caching is part of the free, open-source core.

## Cache Backends

Select a backend with `cache_type`. The TTL set in `default_ttl` (seconds) applies unless a backend overrides it.

### In-Memory LRU

Fast, zero-latency caching for development and single-instance deployments. Not shared between instances; lost on restart.

```yaml
caching:
  cache_type: "memory"
  default_ttl: 300   # 5 minutes
```

### Redis

Distributed caching for multi-instance / production deployments. Shared across instances and survives restarts.

```yaml
caching:
  cache_type: "redis"
  redis:
    url: "redis://localhost:6379"
    pool_size: 10
    db: 0
  default_ttl: 3600   # 1 hour
```

### Semantic Caching

Match *similar* (not just identical) requests using embedding-based similarity. Enable it on top of a `memory` or `redis` backend with `semantic_caching: true`.

```yaml
caching:
  cache_type: "redis"
  semantic_caching: true
  semantic:
    enabled: true
    similarity_threshold: 0.95            # 95% similarity required for a hit
    embedding_provider: "openai"          # or "simple" (hash-based, dev only)
    embedding_model: "text-embedding-3-small"
    embedding_dimensions: 1536
    max_entries: 10000
```

## How Caching Works

### Cache Keys

Keys are derived from request content so only equivalent requests collide:

- Model name
- Messages content (hashed)
- Temperature
- Max tokens
- Other relevant parameters

### Cache Hit / Miss

- **Hit** — the cached response is returned immediately; no provider call is made.
- **Miss** — the request is forwarded to the provider, and the response is cached with the configured TTL.

### Semantic Matching

1. The incoming request is embedded.
2. Cached entries with similar embeddings are found via similarity search.
3. If the best match's similarity ≥ `similarity_threshold`, the cached response is returned.
4. Otherwise it is a miss — the request is forwarded and cached.

```
Request 1: "What is the capital of France?"     → cached
Request 2: "What's France's capital city?"      → similarity 0.97 ≥ 0.95 → HIT
Request 3: "What is the population of Paris?"    → similarity 0.72 < 0.95 → MISS
```

## Embedding Providers (Semantic Cache)

| Provider | Notes |
|----------|-------|
| `openai` | Recommended. `text-embedding-3-small` (1536 dims) is fast and cheap; `text-embedding-3-large` (3072 dims) is higher quality. |
| `simple` | Hash-based pseudo-embeddings for local development only — not suitable for real semantic matching. |

### Similarity Threshold Tuning

| Threshold | Behavior | Use case |
|-----------|----------|----------|
| 0.99 | Near-exact match only | High precision |
| 0.95 | Similar questions match | General use (recommended) |
| 0.90 | Broader matching | Cost optimization |
| 0.85 | Very broad matching | Aggressive caching |

Start at 0.95 and adjust based on your false-positive rate.

## Full Configuration Reference

```yaml
caching:
  # Backend: memory | redis
  cache_type: "redis"

  redis:
    url: "${REDIS_URL}"
    pool_size: 20
    db: 0

  # Default TTL (seconds) for cached entries
  default_ttl: 300

  # Enable semantic matching on top of the backend
  semantic_caching: true
  semantic:
    enabled: true
    similarity_threshold: 0.95
    embedding_provider: "openai"
    embedding_model: "text-embedding-3-small"
    embedding_dimensions: 1536
    max_entries: 50000
    ttl_seconds: 7200
```

### LiteLLM-Compatible Configuration

Existing LiteLLM caching configs work as-is via `litellm_settings`:

```yaml
litellm_settings:
  cache: true
  cache_params:
    type: "redis-semantic"        # redis | redis-semantic | s3 | memory
    ttl: 3600
    host: "localhost"
    port: 6379
    similarity_threshold: 0.95
    redis_semantic_cache_embedding_model: "text-embedding-3-small"
```

### Environment Variables

| Variable | Description | Default |
|----------|-------------|---------|
| `CACHE_TYPE` | Cache backend | `memory` |
| `REDIS_URL` | Redis connection URL | — |
| `CACHE_TTL` | Default TTL (seconds) | `300` |
| `SEMANTIC_CACHE_ENABLED` | Enable semantic cache | `false` |
| `SEMANTIC_THRESHOLD` | Similarity threshold | `0.95` |

## Monitoring

Cache effectiveness is exported to Prometheus (see [Telemetry](telemetry.md)):

```promql
# Cache hit ratio
sum(rate(ultrallm_cache_hits_total[5m])) /
(sum(rate(ultrallm_cache_hits_total[5m])) + sum(rate(ultrallm_cache_misses_total[5m])))

# Current cache size
ultrallm_cache_size
```

Enable cache debug logging:

```bash
RUST_LOG=ultrallm::proxy::cache=debug ./ultrallm server
```

## Best Practices

1. **Use Redis in production** — the in-memory cache is per-instance and lost on restart.
2. **Set appropriate TTLs** — short (5–15 min) for dynamic content, longer (1–24 h) for stable responses.
3. **Mind non-deterministic params** — high temperature can make cached responses unrepresentative.
4. **Fail gracefully** — UltraLLM falls back to the provider on cache errors rather than failing the request.
5. **Consider semantic caching** — for conversational AI with varied phrasing.
6. **Monitor hit ratio** — low ratios usually mean key generation or TTL needs tuning.

## See Also

- [Caching reference](../../../docs/CACHING.md) — full backend and tuning details
- [Cost Tracking](cost-tracking.md) — caching reduces tracked spend
