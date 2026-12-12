# Router Settings

The `router_settings` section controls how UltraLLM distributes requests across the
deployments in `model_list`, plus fallbacks, retries, cooldowns, and distributed state.
The format is LiteLLM-compatible.

## Basic Configuration

```yaml
router_settings:
  routing_strategy: "simple-shuffle"
  fallbacks:
    - "gpt-3.5-turbo"
  num_retries: 3
  timeout: 600          # per-request timeout in seconds
```

## Routing Strategies

`routing_strategy` selects how a deployment is chosen when a model name maps to more than
one entry in `model_list`. The following values are recognized (defaults to `simple`):

| Strategy | Aliases | Behavior |
|----------|---------|----------|
| `simple` | — | First available deployment (default) |
| `simple-shuffle` | `shuffle`, `random` | Random deployment |
| `round_robin` | `load_balancing`, `least-busy` | Even rotation across deployments |
| `weighted` | `usage-based-routing` | Weighted selection using `litellm_params.weight` |
| `latency-based-routing` | `latency`, `lowest_latency` | Routes to the lowest-latency deployment |
| `lowest_cost` | — | Routes to the cheapest deployment (uses the built-in pricing DB) |
| `adaptive` | — | Combines latency and cost signals dynamically |

```yaml
router_settings:
  routing_strategy: "latency-based-routing"
```

### Weighted load balancing

Weights are set per deployment in `litellm_params.weight`:

```yaml
router_settings:
  routing_strategy: "weighted"

model_list:
  - model_name: "gpt-4"
    litellm_params:
      model: "openai/gpt-4"
      api_key: "${OPENAI_API_KEY}"
      weight: 0.7
  - model_name: "gpt-4"
    litellm_params:
      model: "azure/gpt-4"
      api_key: "${AZURE_API_KEY}"
      weight: 0.3
```

### Semantic routing

Content/intent-based routing using an embedding model is configured under
`router_settings.semantic_routing`:

```yaml
router_settings:
  routing_strategy: "simple"
  semantic_routing:
    enabled: true
    embedding:
      provider: "local"          # local | openai | ollama | voyage | cohere
      model: "all-MiniLM-L6-v2"
    default_model: "gpt-4o-mini"
    min_confidence: 0.6
    default_similarity_threshold: 0.5
```

See the dedicated [Semantic Routing](../features/semantic-routing.md) guide for the full
schema (intents, hybrid embeddings, complexity-based selection).

## Fallbacks

Fallback models are tried in order when the primary fails:

```yaml
router_settings:
  fallbacks:
    - "gpt-4"
    - "claude-3-sonnet"
    - "gpt-3.5-turbo"
```

Specialized fallback maps are also supported:

```yaml
router_settings:
  # Fall back when the provider returns a content-policy violation
  content_policy_fallbacks:
    gpt-4: ["claude-3-sonnet"]

  # Fall back when the input exceeds the model's context window
  context_window_fallbacks:
    gpt-3.5-turbo: ["gpt-4-turbo"]
```

## Retries

```yaml
router_settings:
  num_retries: 3

  # Exponential-backoff policy
  retry_policy:
    max_retries: 3
    backoff_factor: 2.0
    max_backoff: 30          # seconds

  # Per-error-type retry counts
  allowed_fails_policy:
    rate_limit_error: 3
    timeout_error: 2
    api_error: 1
    auth_error: 0
```

## Cooldown (Circuit Breaking)

Deployments that exceed `allowed_fails` are put into cooldown for `cooldown_time` seconds
before being retried:

```yaml
router_settings:
  allowed_fails: 3          # Failures before cooldown
  cooldown_time: 30         # Seconds in cooldown
  health_check_interval: 60 # Background deployment health checks (seconds)
```

## Model Group Aliasing

Route requests for one model name to another:

```yaml
router_settings:
  model_group_alias:
    "gpt-4-turbo": "gpt-4"
```

## Tag-Based Filtering

Tag deployments and let clients request a subset:

```yaml
router_settings:
  enable_tag_filtering: true

model_list:
  - model_name: "gpt-4"
    litellm_params:
      model: "openai/gpt-4"
      api_key: "${OPENAI_API_KEY}"
    tags: ["production", "us-region"]
  - model_name: "gpt-4"
    litellm_params:
      model: "azure/gpt-4"
      api_key: "${AZURE_API_KEY}"
    tags: ["production", "eu-region"]
```

Clients pass tags via request metadata:

```bash
curl -X POST http://localhost:4000/v1/chat/completions \
  -H "Authorization: Bearer $API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
    "model": "gpt-4",
    "messages": [{"role": "user", "content": "Hello"}],
    "metadata": {"tags": ["production", "eu-region"]}
  }'
```

If no tagged deployment matches, the router falls back to all available deployments.

## Caching Groups

Share cache entries between equivalent models:

```yaml
router_settings:
  caching_groups:
    gpt-4: "gpt4-family"
    gpt-4-turbo: "gpt4-family"
    gpt-4o: "gpt4-family"
```

## Distributed State (Redis)

For multi-instance deployments, share cooldown/usage state via Redis:

```yaml
router_settings:
  redis_host: "redis.internal"
  redis_port: 6379
  redis_password: "${REDIS_PASSWORD}"
  redis_db: 0
  client_ttl: 300          # HTTP client connection TTL (seconds)
```

## Example: High Availability

```yaml
router_settings:
  routing_strategy: "latency-based-routing"
  fallbacks:
    - "gpt-4-backup"
    - "claude-3-sonnet"
  num_retries: 3
  allowed_fails: 3
  cooldown_time: 30

model_list:
  - model_name: "gpt-4"
    litellm_params:
      model: "openai/gpt-4"
      api_key: "${OPENAI_API_KEY}"

  - model_name: "gpt-4-backup"
    litellm_params:
      model: "azure/gpt-4-east"
      api_key: "${AZURE_API_KEY}"
      api_base: "${AZURE_ENDPOINT_EAST}"

  - model_name: "claude-3-sonnet"
    litellm_params:
      model: "anthropic/claude-3-sonnet-20240229"
      api_key: "${ANTHROPIC_API_KEY}"
```
