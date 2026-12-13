# Response Caching

UltraLLM can answer a chat completion from a cache instead of calling the provider. It
supports exact-match caching (in-memory, Redis, disk, S3) and semantic caching, where a
prompt that is *similar* to a cached one gets the cached answer (in-memory, Redis Stack,
Qdrant). This page describes what the server does today.

## What is cached

<<<<<<< HEAD
- **Endpoint:** `POST /v1/chat/completions`, streaming and non-streaming. Other endpoints
  (`/v1/completions`, `/v1/embeddings`, `/v1/messages`, `/v1/responses`, audio, images,
  rerank, ...) are not cached, whatever `supported_call_types` says (a startup warning
  lists the call types that are not cached).
- **Streaming:** a streaming request is answered from the cache with a replayed SSE stream
  (`chat.completion.chunk` events: role, content and tool calls in one chunk, then the
  `finish_reason`, then `usage` when `stream_options.include_usage` is set, then
  `[DONE]`). A stream that finishes normally is rebuilt into a chat completion and
  stored, so later streaming and non-streaming requests can use it. A stream that is
  cut off (upstream error or client disconnect) is not stored. Streaming and
  non-streaming requests share entries.
- **Cache hits** return the stored response unchanged (same `id`, `created` and
  `usage`). They are logged and reported to callbacks, webhooks and plugins with a cost of
  0, and the provider is not called. Budgets are checked before the cache lookup, so a
  caller over budget is refused even when the answer is cached. Spend is not recorded for
  hits.
=======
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
>>>>>>> origin/main

## Configuration

Two forms are accepted. When both are present, `litellm_settings` wins and a warning says
so.

### LiteLLM form (`litellm_settings.cache`)

As documented at <https://docs.litellm.ai/docs/proxy/caching>:

```yaml
litellm_settings:
  cache: true
  cache_params:
    type: redis            # local (default) | redis | redis-semantic | qdrant-semantic | s3 | disk
    host: localhost        # or url: redis://...; or REDIS_URL / REDIS_HOST / REDIS_PORT / REDIS_PASSWORD
    port: 6379
    password: os.environ/REDIS_PASSWORD
    namespace: my-app      # prefix for every key
    ttl: 600               # seconds (default 300)
    mode: default_on       # or default_off: cache only requests that send cache: {"use-cache": true}
    supported_call_types: ["acompletion", "completion"]
```

`cache_params` keys that are read:

| Key | Used for |
|-----|----------|
| `type` | Backend, see below. `valkey-semantic`, `gcs` and `azure-blob` are rejected at startup. |
| `mode` | `default_on` (default) or `default_off` |
| `ttl`, `default_in_memory_ttl` (local), `default_in_redis_ttl` (redis, redis-semantic) | Entry TTL in seconds; default 300 |
| `namespace` | Key prefix |
| `exact_cache_scope` | `key` (default) or `team`; see [Who shares entries](#who-shares-entries) |
| `max_messages` | Requests with more messages bypass the cache |
| `supported_call_types` | Must include `completion` or `acompletion`, otherwise nothing is cached (with a warning) |
| `host`, `port`, `password`, `username`, `url` (alias `redis_url`), `ssl` | Redis connection |
| `similarity_threshold` | Required for the semantic types; cosine similarity from 0 to 1 |
| `redis_semantic_cache_embedding_model`, `redis_semantic_cache_index_name` | `redis-semantic` |
| `qdrant_api_base`, `qdrant_api_key`, `qdrant_collection_name`, `qdrant_semantic_cache_embedding_model`, `qdrant_semantic_cache_vector_size` | `qdrant-semantic` |
| `s3_bucket_name`, `s3_region_name`, `s3_endpoint_url`, `s3_aws_access_key_id`, `s3_aws_secret_access_key`, `s3_aws_session_token`, `s3_path` | `s3` |
| `disk_cache_dir` | `disk` |

Any other `cache_params` key is listed in a startup warning as ignored (for example
`redis_startup_nodes`, `qdrant_quantization_config`, `semantic_cache_scope`, `s3_use_ssl`).
`cache_params` without `cache: true` is ignored with a warning.

### ultrallm form (`caching:`)

```yaml
caching:
  cache_type: memory        # memory | redis | disk | none
  default_ttl: 300
  namespace: my-app         # optional
  max_entries: 1000         # memory backends
  disk_cache_dir: /var/cache/ultrallm   # disk (default /tmp/ultrallm_cache)
  redis:
    url: redis://localhost:6379         # or REDIS_URL
  semantic_caching: false   # true: similarity matching (memory or redis)
  embedding_model: embed    # model_name used to embed prompts (semantic only)
  similarity_threshold: 0.8 # semantic only, default 0.8
```

`s3` and `qdrant` are configured with the LiteLLM form only. An unknown `cache_type` is an
error. `REDIS_URL` supplies the URL for `cache_type: redis` when `redis.url` is not set; it
does not turn caching on (it used to switch any `caching:` section to Redis). In an
env-only deployment (`ProxyConfig::from_env`, no config file), `REDIS_URL` still enables a
Redis cache.

### Failure behaviour

Configuration errors and unreachable backends stop the server at startup with a message
naming the problem: an unknown type, a semantic cache without `similarity_threshold` or
whose embedding model is not a `model_name` in `model_list`, S3 without a bucket or
credentials, S3 rejecting a probe request, Redis or Qdrant not answering, Redis without
the search module for `redis-semantic`. The server never falls back to running uncached
silently. Errors at request time (a backend going away later, an embedding call failing)
are logged as warnings and the request is served uncached.

## Backends

| Type | Behaviour |
|------|-----------|
| `local` / `memory` | In-process, `max_entries` cap (default 1,000; least recently accessed entry evicted). Not shared between instances; lost on restart. |
| `redis` | `SET ... EX ttl`; shared between instances. Needs the `cache-redis` Cargo feature (in the default `full` build). Redis Cluster (`redis_startup_nodes`) is not supported. |
| `disk` | JSON files under `disk_cache_dir` (default `/tmp/ultrallm_cache`) with an hourly cleanup task. |
| `s3` | One JSON object per entry at `<s3_path>/<sha256(key)>.json`, with the TTL checked on read (expired objects are deleted when read; add a bucket lifecycle rule to remove the rest). Path-style URLs on `s3_endpoint_url` (MinIO, R2, ...), virtual-hosted style on AWS. Requests are signed with SigV4 using static credentials from `cache_params` or `AWS_ACCESS_KEY_ID` / `AWS_SECRET_ACCESS_KEY` / `AWS_SESSION_TOKEN`; instance profiles, SSO and `~/.aws` config are not read. At startup a GET of a probe object must return 200 or 404. |
| `redis-semantic` | Redis with the search module (Redis Stack, or Redis 8). Entries are hashes under `<namespace or "ultrallm">:semantic:` indexed by a RediSearch HNSW cosine index (`redis_semantic_cache_index_name`, default `ultrallm_semantic_cache`) created on first use with the embedding's dimension; TTLs are Redis TTLs. |
| `qdrant-semantic` | Qdrant over its REST API (`qdrant_api_base`, e.g. `http://localhost:6333`; `api-key` header from `qdrant_api_key` / `QDRANT_API_KEY`). The collection is created on first use (cosine distance, size `qdrant_semantic_cache_vector_size` or the embedding's length) with a keyword index on `scope`. Expired points are filtered out on search but stay in the collection until overwritten. |
| `memory` + `semantic_caching: true` | In-process vectors, linear scan per scope; for single instances and tests. |

## Cache keys

The exact-match key is a SHA-256 over the requested model name (or its group in
`router_settings.caching_groups`, given as LiteLLM's list of model-name lists or as a
`model_name: group` map), the full
`messages` array and **every** request parameter except `stream`, `stream_options`,
`metadata`, `litellm_metadata`, `cache`, `tags`, `timeout`, `request_timeout`,
`stream_timeout`, `num_retries`, `max_retries` and `extra_headers`. So `tools`,
`tool_choice`, `response_format`, `seed`, `n`, `user`, `temperature` and so on all give
separate entries. (Note: until per-parameter passthrough lands, the chat endpoints only
read `temperature`, `max_tokens`, `top_p`, `frequency_penalty`, `presence_penalty`,
`stop`, `tools` and `tool_choice` from the request; other parameters are neither sent
upstream nor part of the key.)

Full keys look like `[namespace:]ultrallm:chat:<sha256>:<partition>` and are returned in
the `x-litellm-cache-key` response header on every cached-path response (hits and
misses), for use with `POST /cache/delete`.

### Who shares entries

Entries are partitioned by caller, as in LiteLLM's `exact_cache_scope`:

- `key` (default): a digest of the API key with its user, team and organisation. Two
  different keys never share entries. The master key has its own partition; JWT user
  sessions are partitioned by user.
- `team`: callers in the same team share entries; callers without a team fall back to
  their key partition.

### Semantic matching

A semantic cache first narrows the search to a *scope*: a digest of the model (or caching
group), every parameter (as above), the structure of the conversation with all text
blanked out (roles, number of messages, names, tool calls, tool-call ids, images), the
namespace and the caller partition. Within that scope, the prompt text (`role: text` per
message, one per line) is embedded and compared by cosine similarity; the closest entry
at or above `similarity_threshold` is served. So a semantic hit never crosses models,
parameters, tools, callers or conversation shapes; only the wording differs.

Prompts are embedded by sending an embeddings request for the configured embedding model
through the gateway's own router (the model must be a `model_name` in `model_list`; it
gets the router's retries and fallbacks). One embedding call is made per cached-path
request, and its vector is reused to store the answer on a miss. If the embedding call
fails or times out (30 s), the request bypasses the cache. LiteLLM's
`semantic_cache_scope: end_user` is not supported, but the `user` parameter is part of
the scope anyway.

## Per-request controls

From the request body (LiteLLM's `cache` object), which overrides the headers:

```json
{"model": "gpt-4o", "messages": [...],
 "cache": {"no-cache": true, "no-store": true, "ttl": 600, "s-maxage": 60,
           "namespace": "my-app", "use-cache": true}}
```

| Control | Effect |
|---------|--------|
| `no-cache` | Skip the lookup (the fresh response is still stored) |
| `no-store` | Do not store the response |
| `ttl` | TTL for storing this response, in seconds |
| `s-maxage` (alias `s-max-age`) | Only accept a cached response at most this many seconds old |
| `namespace` | Use this namespace for the request's key instead of the configured one |
| `use-cache` | `true` opts in under `mode: default_off`; `false` bypasses the cache |

The `cache` object is never sent upstream. Headers (`src/proxy/pipeline/context.rs`):

| Header | Effect |
|--------|--------|
| `Cache-Control: no-cache` | Same as `no-cache` |
| `Cache-Control: no-store` | Same as `no-store` |
| `Cache-Control: max-age=N` | Same as `ttl` |
| `x-cache-ttl: N` / `x-litellm-cache-ttl: N` | Same as `ttl` (used when `max-age` is absent) |

LiteLLM's per-key `allowed_cache_controls` is not supported: every caller can use every
control.

## Admin endpoints

- `GET /cache/ping` round-trips to the backend and returns `{status, cache_type,
  connected}` (`status` is `healthy`, `unhealthy` or `disabled`).
- `POST /cache/delete` with `{"keys": ["<x-litellm-cache-key value>", ...]}` deletes those
  entries and returns how many existed. Flushing the whole cache is not supported (an
  empty `keys` list is a 400). `/cache/flushall` and `/cache/redis/info` do not exist.

There is no cache statistics endpoint and no cache Prometheus metric
(`litellm_cache_hits_metric` etc.). Set `RUST_LOG=ultrallm::proxy=debug` to see cache
lookup and store log lines.

## Library-only components

`src/proxy/cache/semantic/` also contains a standalone `SemanticCache` with direct
embedding providers (`OpenAIEmbeddingProvider`, `CohereEmbeddingProvider`,
`VoyageEmbeddingProvider`, `OllamaEmbeddingProvider`, hash-based
`SimpleEmbeddingProvider`) and `local_embedding` (ONNX models, `local-embeddings`
feature). The server does not use them: its semantic cache embeds through the router.

Known bugs in this area are tracked in [#16](https://github.com/goodput-dev/ultrallm/issues/16).
