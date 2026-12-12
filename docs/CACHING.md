# Response Caching

UltraLLM can cache chat completion responses so that an identical request is answered
without calling the provider. This page describes what the server does today; the
`src/proxy/cache/` module also contains backends that are not yet wired into the server
(see [Library-only components](#library-only-components)).

## What is cached

- **Endpoints:** non-streaming `POST /v1/chat/completions`, and non-streaming
  `POST /v1/responses` and `POST /v1/messages` (which are translated to chat completions
  first, so they share entries with identical chat requests). Streaming requests and all
  other endpoints (`/v1/completions`, embeddings, ...) bypass the cache.
- **Key:** SHA-256 over the requested model name, the full `messages` array and these
  parameters when present: `temperature`, `max_tokens`, `top_p`, `frequency_penalty`,
  `presence_penalty`, `stop`, `n`, `seed`. Keys look like `ultrallm:chat:<hex>`
  (`src/proxy/cache/key.rs`).
- **Exact match only.** There is no semantic (similarity) matching in the server.
- The key does not include the caller's user, team or API key, so cached responses are
  shared by everyone who sends the same request to the same model.

On a cache hit the response is returned immediately and the remaining pipeline stages
(budget check and update, cost calculation, callbacks, request logging, webhooks, output
guardrails) are skipped (`src/proxy/pipeline/mod.rs`, `ShortCircuit`).

## Configuration

```yaml
caching:
  cache_type: memory      # memory | redis | disk; anything else disables caching
  default_ttl: 300        # seconds, default 300
  redis:                  # required when cache_type: redis
    url: redis://localhost:6379
```

These are the only keys the server reads (`CachingConfig` in
`src/proxy/config/features.rs`, consumed in `src/proxy/server/init.rs`). Other keys are
ignored, including `semantic_caching`, `redis.db`, `redis.pool_size`, and LiteLLM's
`litellm_settings.cache` / `cache_params`. `router_settings.caching_groups` is parsed but
not used.

If no `caching:` block is present the cache is off, except with `ultrallm server --dev`,
whose built-in config uses `cache_type: memory`.

Setting the `REDIS_URL` environment variable switches caching to Redis with that URL
(creating a `caching` block with a 300 s TTL if none exists).

If the backend fails to initialize (for example Redis is unreachable at startup) the
server logs `Failed to initialize cache manager` and runs without a cache.

### Backends

| `cache_type` | Behaviour |
|--------------|-----------|
| `memory` | In-process `DashMap`, capped at 1,000 entries (not configurable); expired entries are dropped and then the least-recently-accessed entry is evicted when full. Not shared between instances; lost on restart. |
| `redis` | `SET ... EX ttl` on the given URL; shared between instances. Requires the `cache-redis` Cargo feature (included in the default `full` build). |
| `disk` | JSON files under `/tmp/ultrallm_cache` with an hourly cleanup task. The directory is not configurable from YAML. |
| `s3`, `qdrant` | Accepted, but initialization fails (no S3 config is passed; Qdrant needs an embedding provider), so the server runs without a cache. |

## Per-request controls

Parsed from request headers (`src/proxy/pipeline/context.rs`):

| Header | Effect |
|--------|--------|
| `Cache-Control: no-cache` | Skip the cache lookup (the response is still stored) |
| `Cache-Control: no-store` | Do not store the response |
| `Cache-Control: max-age=N` | Store with a TTL of `N` seconds |
| `x-cache-ttl: N` / `x-litellm-cache-ttl: N` | Same as `max-age` (used when `max-age` is absent) |

Cache hits are not marked in the response; there is no `x-cache` header.

## Admin endpoints

- `GET /cache/ping` returns `{status, cache_type, connected}`, where `connected` means a
  cache manager was created at startup (no round-trip to Redis is made).
- `POST /cache/delete` is a stub: it reports success but does not delete anything.

There is no cache statistics endpoint. The admin UI calls `/admin/cache/stats`, which does
not exist ([#8](https://github.com/goodput-dev/ultrallm/issues/8)). No cache Prometheus
metrics are emitted. Set `RUST_LOG=ultrallm::proxy::pipeline=debug` to see cache
hit/write log lines.

## Library-only components

The following live in `src/proxy/cache/` and are public in the crate, but the server never
constructs them, so no configuration enables them:

- `SemanticCache` (in-memory embedding similarity cache, default threshold 0.95) with
  embedding providers `SimpleEmbeddingProvider` (hash-based, for tests),
  `OpenAIEmbeddingProvider`, `CohereEmbeddingProvider`, `VoyageEmbeddingProvider` and
  `OllamaEmbeddingProvider`.
- `RedisSemanticCache` (RediSearch vector index, `cache-redis` feature) and
  `QdrantSemanticCache` (`cache-qdrant` feature).
- `S3Cache`, and `LocalEmbeddingProvider` / `HybridEmbeddingProvider` (ONNX models,
  `local-embeddings` feature).

Semantic caching in the server is on the roadmap (see [../ROADMAP.md](../ROADMAP.md)).

Note that builds without the default feature set currently fail to compile
([#8](https://github.com/goodput-dev/ultrallm/issues/8)).

Known bugs in this area are tracked in [#16](https://github.com/goodput-dev/ultrallm/issues/16).
