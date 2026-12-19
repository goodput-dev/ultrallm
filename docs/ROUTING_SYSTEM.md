# Model Routing

Every LLM request names a `model`. The router (`src/proxy/router/`) looks up all
`model_list` entries with that `model_name` (the "deployments"), drops deployments whose
circuit breaker is open, picks one with the configured strategy, and calls it with
retries and fallbacks.

The router is used by `/v1/chat/completions` (streaming and non-streaming),
`/v1/completions`, `/v1/embeddings` and `/v1/rerank`.

## Load balancing across deployments

List the same `model_name` more than once to get multiple deployments:

```yaml
model_list:
  - model_name: gpt-4o
    litellm_params:
      model: openai/gpt-4o
      api_key: os.environ/OPENAI_API_KEY_A
  - model_name: gpt-4o
    litellm_params:
      model: azure/gpt-4o
      api_key: os.environ/AZURE_API_KEY
      api_base: https://my-resource.openai.azure.com

router_settings:
  routing_strategy: round_robin
```

A deployment is identified internally as `<model_name>:<litellm_params.model>:<api_base or "default">`.

Known issue: the OpenAI provider ignores the deployment's `litellm_params.model` and
always sends `gpt-4o-mini` upstream
([#5](https://github.com/goodput-dev/ultrallm/issues/5)).

## Strategies

Set with `router_settings.routing_strategy`. If `router_settings` is omitted entirely the
server uses `simple-shuffle` (random); if `router_settings` is present without
`routing_strategy` it uses `simple`. Unknown names log a warning and fall back to `simple`.

| Name(s) | Behaviour |
|---------|-----------|
| `simple` | Always the first healthy deployment, in `model_list` order. |
| `random`, `shuffle`, `simple-shuffle` | Uniformly random healthy deployment. |
| `round_robin`, `load_balancing`, `least-busy` | Rotates through healthy deployments using one counter shared by all models, so per-model rotation is only even when a single model gets the traffic. `least-busy` is an alias; it does not track in-flight requests. |
| `weighted`, `usage-based-routing` | Weighted random. Weights can only be set from Rust (`WeightedStrategy::set_weight`); with no weights set (always the case in the server) it is uniformly random. `usage-based-routing` does not look at usage. |
| `lowest_cost` | Picks the deployment with the lowest estimated cost (assumes 500 output tokens). See limitations. |
| `latency`, `lowest_latency`, `latency-based-routing` | Picks the deployment with the lowest EWMA latency from a `LatencyTracker`. See limitations. |
| `adaptive` | Weighted score: 0.4 latency + 0.3 cost + 0.3 failure rate, lowest wins. See limitations. |
| `semantic`, `intent`, `intent-based` | Not available in the server: logs a warning and uses `adaptive`. See [SEMANTIC_ROUTING.md](SEMANTIC_ROUTING.md). |

### Strategy limitations

- **Latency and adaptive have no data.** The server never records request latencies into
  the `LatencyTracker` that these strategies read (only the health checker is updated).
  In practice `latency` always picks the first deployment, and `adaptive` ranks only on
  estimated cost.
- **Cost estimates are per requested model, not per deployment.** `lowest_cost` and
  `adaptive` price every deployment using the requested `model_name` plus the provider
  prefix of `litellm_params.model`, so deployments of the same model behind the same
  provider always tie (and the first one wins). Pre-request cost estimates are also
  imprecise ([#6](https://github.com/goodput-dev/ultrallm/issues/6)).
- `ConditionalStrategy` (rule-based routing on request metadata) exists in
  `src/proxy/router/strategy/conditional.rs` but cannot be selected from config.

## Retries and fallbacks

```yaml
router_settings:
  retry_policy:
    max_retries: 3        # attempts per model, default 3
    backoff_factor: 2.0   # default 2.0
    max_backoff: 60       # seconds, default 60
  fallbacks: [gpt-4o-mini, claude-3-5-haiku]
```

- `max_retries` is the total number of attempts per model (3 means up to 3 calls, not
  1 + 3). Between attempts the router sleeps `backoff_factor ^ attempt` seconds, truncated
  to an integer and capped at `max_backoff` (2 s, 4 s, ... with the defaults).
- After all attempts on the requested model fail, each model in `fallbacks` is tried in
  order with the same retry policy. `fallbacks` is a single flat list applied to every
  model; LiteLLM's per-model `[{model: [fallbacks]}]` form is not supported.
- Any error is retried, including 4xx errors from the provider.
- `model_group_alias` (`{alias: model_name}`) is applied before lookup.

## Health and circuit breaking

Each attempt records success or failure (with latency) for the chosen deployment. A
deployment's circuit opens when, over its lifetime, it has at least 10 requests and a
success rate below 50%. Open deployments are skipped; if every deployment of a model is
unhealthy, the strategy chooses among all of them. After `router_settings.cooldown_time`
seconds (default 30) the circuit moves to half-open.

Health data is in memory, per instance, and visible at `GET /health/deployments` (admin
credentials). A deployment the router has put in cooldown shows `is_healthy: false`,
`in_cooldown: true` and `cooldown_remaining_secs`.

Limitations:

- A half-open deployment is still reported unhealthy and is skipped while any other
  deployment is healthy, so in practice it only receives traffic again when all
  deployments are unhealthy.
- Counters are cumulative and never decay, so the success-rate thresholds are computed
  over all traffic since startup.

### Background health checks

```yaml
general_settings:
  background_health_checks: true
  health_check_interval: 60   # seconds, default 60
```

Every interval the server sends `GET <api_base>/health` to each deployment that has an
`api_base` (a 2xx or 404 counts as success). Results are currently recorded under the
bare `model_name` rather than the deployment ID the router uses, so they show up in
`/health/deployments` but do not affect routing.

## Settings that are parsed but not used

These `router_settings` keys are accepted for LiteLLM compatibility but have no effect:
`timeout`, `num_retries`, `allowed_fails`, `allowed_fails_policy`,
`health_check_interval` (use the `general_settings` key above), `redis_host`,
`redis_port`, `redis_password`, `redis_db`, `content_policy_fallbacks`,
`context_window_fallbacks`, `enable_tag_filtering`, `caching_groups`, `client_ttl`,
`semantic_routing`.

Tag-based routing (`tags` on deployments plus `enable_tag_filtering`) is implemented in
`ModelRouter::route_request_with_tags` but no endpoint calls it, so request tags are
ignored. Wiring these in is on the roadmap (see [../ROADMAP.md](../ROADMAP.md)).

## Rust API

```rust
use ultrallm::proxy::router::ModelRouter;

let router = ModelRouter::new(models, router_settings, Some(cost_service));
let (response, route) = router
    .execute_with_retries("gpt-4o", Some(1000), |provider| async move {
        provider.chat_completion(/* ... */).await
    })
    .await?;
println!("served by {}", route.deployment_id);
```

Custom strategies implement `ultrallm::proxy::router::strategy::RoutingStrategy`
(`select_deployment`, `name`) and can be registered in a `StrategyRegistry`; `ModelRouter`
itself only builds strategies by name.

Known bugs in this area are tracked in [#16](https://github.com/goodput-dev/ultrallm/issues/16).
