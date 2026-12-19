# Routing

Every request names a `model`. The router (`src/proxy/router/`) works in this order:

1. If `model` is a **router alias** (a `model_list` entry with `model: auto_router/...`),
   the request is matched to a route and `model` becomes that route's first model. See
   [SEMANTIC_ROUTING.md](SEMANTIC_ROUTING.md).
2. If the request names a **session** (`X-Model-Affinity` or `X-Session-Id`) that already
   has a deployment pinned, that deployment is preferred (see [Session affinity](#session-affinity)).
3. Otherwise the router takes the model group's **deployments** (every `model_list` entry
   with that `model_name`) and keeps only these:
   - those matching the request's tags (when tag filtering is on);
   - those not cooling down;
   - those under their `rpm`/`tpm` for the minute;
   - those with the lowest `order`.

   It then picks one of them with the routing strategy.
4. Failures are retried, deployments that keep failing are cooled down, and when the
   whole group fails the request moves on to its fallbacks.

This follows LiteLLM's router: the same config keys, defaults and error handling
(compared row by row in [LITELLM_PARITY.md](LITELLM_PARITY.md)).

The router serves `/v1/chat/completions` (streaming and not), `/v1/completions`,
`/v1/embeddings`, `/v1/rerank`, images and audio, and `/v1/responses` and `/v1/messages`
(translated to chat first). Auto-routing, request tags and session affinity apply to the
chat paths: `/v1/chat/completions`, `/v1/messages` and `/v1/responses`.

## Several deployments for one model

```yaml
model_list:
  - model_name: gpt-4o
    litellm_params:
      model: openai/gpt-4o
      api_key: os.environ/OPENAI_API_KEY
      rpm: 500
  - model_name: gpt-4o
    litellm_params:
      model: azure/gpt-4o
      api_base: https://my-resource.openai.azure.com
      api_key: os.environ/AZURE_API_KEY
      rpm: 100

router_settings:
  routing_strategy: simple-shuffle
```

These per-deployment keys go in `litellm_params`. `rpm` and `tpm` are also read at the top level of the entry.

| Key | Effect |
|---|---|
| `rpm`, `tpm` | Requests and tokens per minute. A deployment at its limit is skipped for the rest of the minute; when every deployment is, the request gets a `429` |
| `order` | Priority: only the available deployments with the lowest `order` are used |
| `weight` | Relative share for `simple-shuffle` |
| `timeout` | Seconds per attempt on this deployment (overrides `router_settings.timeout`) |

A deployment's id is `model_info.id` if set; otherwise it is built from the model name, provider model and `api_base`.

## Strategies

Set `router_settings.routing_strategy`. The default is `simple-shuffle`, as in LiteLLM.

| `routing_strategy` | Picks |
|---|---|
| `simple-shuffle` (also `shuffle`, `random`) | A random deployment, weighted by `weight`, else `rpm`, else `tpm`; uniform when none is set |
| `least-busy` | The fewest requests in flight |
| `usage-based-routing`, `usage-based-routing-v2` | The fewest tokens used this minute |
| `latency-based-routing` | The lowest moving-average latency; deployments without latency data first |
| `cost-based-routing` (also `lowest_cost`) | The cheapest deployment, priced from the model cost map by its own model |
| `simple` | The first deployment in `model_list` order |
| `round_robin` (also `load_balancing`) | The next deployment in turn |

`adaptive`, `latency`, `lowest_latency` and `weighted` are older ultrallm strategies that
still load. An unknown name logs a warning and uses `simple`. Ties are broken at random.
Load, latency and usage are counted per process; sharing them between replicas through
Redis is not implemented ([#45](https://github.com/goodput-dev/ultrallm/issues/45)).

## Request tags

With `router_settings.enable_tag_filtering: true`, request tags choose among a group's
deployments, with [LiteLLM's semantics](https://docs.litellm.ai/docs/proxy/tag_routing):

```yaml
model_list:
  - model_name: small
    litellm_params: {model: openai/gpt-4o-mini, api_key: os.environ/OPENAI_API_KEY}
    tags: [default]
  - model_name: small
    litellm_params: {model: groq/llama-3.1-8b-instant, api_key: os.environ/GROQ_API_KEY}
    tags: [batch, cheap]

router_settings:
  enable_tag_filtering: true
  # tag_filtering_match_any: false   # require every plain tag instead of any one
```

A client sends tags in any of these places. They are merged and duplicates are dropped.

- the body: `"tags": ["batch"]` or `"metadata": {"tags": ["batch"]}`. A list, or one comma-separated string.
- a header: `x-litellm-tags: batch,eu` or `x-ultrallm-tags: batch`.

| Tag | Meaning |
|---|---|
| `batch` | Deployments carrying it. With several plain tags, any one (all with `tag_filtering_match_any: false`) |
| `&gpu` | Required: deployments without it are dropped |
| `!eu` | Excluded: deployments with it are dropped |

When no deployment carries a plain tag, the deployments tagged `default` serve the request.
If none is tagged `default`, the request fails with `429` `no_deployments_with_tag_routing`;
it also fails that way when `&`/`!` leave nothing. Untagged requests go to the
`default`-tagged deployments if there are any, else to all of them.

The tags reach callbacks in `CallbackContext.tags` and OTel spans as `ultrallm.request.tags`.

Not supported yet: `tag_regex`, key and team tags, and per-group `model_info.enable_tag_filtering`
([#46](https://github.com/goodput-dev/ultrallm/issues/46)).

## Semantic auto-routing

A router alias such as `model: "auto"` sends each request to the route whose example
utterances are most similar to the user's message. Each route has an ordered model pool,
and a `default` model handles requests that match no route. See [SEMANTIC_ROUTING.md](SEMANTIC_ROUTING.md).

## Session affinity

A client that sends `X-Model-Affinity: <session id>` (or `X-Session-Id`, an alias)
stays on the deployment that first served the session, after
[Plano's model affinity](https://docs.planoai.dev/guides/llm_router.html):

```yaml
router_settings:
  session_affinity:          # on by default; clients opt in with the header
    enabled: true
    session_ttl_seconds: 600 # a pin lasts this long after its last use
    session_max_entries: 10000
    route_on_user_only: false
```

- A session is scoped to the caller's API key and to the `model` it asked for.
- The first successful request pins the deployment that served it. For a router alias, the
  matched route and its model pool are pinned too. Later requests prefer that deployment
  while it is available, whatever the strategy would pick.
- With `route_on_user_only: true`, each new user turn is routed afresh and re-pinned,
  but a request inside a tool loop stays on the pin. A tool loop means the last message is
  an OpenAI `role: tool` result or an Anthropic `tool_result` block. Agents keep one model
  for a whole tool loop, and the router can still change model between user turns.
- A pinned deployment that fails is handled like any other: retries, cooldowns and
  fallbacks. The deployment that then serves the request becomes the new pin.
- Pins live in memory, in an LRU per process. Sharing them through Redis is tracked in
  [#45](https://github.com/goodput-dev/ultrallm/issues/45).

The response header `x-ultrallm-affinity` says what happened. The same value is in the
OTel attribute `ultrallm.session.affinity` and in callback metadata as `ultrallm_affinity`.

- `new`: the session's first request.
- `pinned`: the pin was used.
- `repicked`: a new user turn was routed afresh.

## Aliases and wildcards

```yaml
model_list:
  - model_name: "openai/*"
    litellm_params:
      model: "openai/*"          # the matched part replaces *
      api_key: os.environ/OPENAI_API_KEY

router_settings:
  model_group_alias:
    smart: gpt-4o
    internal: {model: gpt-4o, hidden: true}   # routed, not listed by /v1/models
```

Exact `model_name` matches win over wildcards; `model_name: "*"` catches everything.

## Retries

```yaml
router_settings:
  num_retries: 2            # retries after the first attempt (default 2)
  timeout: 60               # seconds per attempt; a timeout is a 408
  retry_policy:             # optional per-error counts, LiteLLM's names
    RateLimitErrorRetries: 3
    InternalServerErrorRetries: 1
```

- `429`, timeouts and `5xx` are retried. Other `4xx` are not, and neither are
  context-window or content-policy errors, unless `retry_policy` gives them a count.
- A retry goes to an untried deployment of the group, without waiting, when there is one.
  Otherwise the router waits with exponential backoff, or for the provider's `Retry-After`.
  `retry_policy.backoff_factor` and `retry_policy.max_backoff` control the backoff
  (defaults 0.5 s and 10 s).

## Cooldowns

```yaml
router_settings:
  allowed_fails: 3          # failures per minute before a cooldown (default 3)
  cooldown_time: 5          # seconds (default 5)
  # disable_cooldowns: true
```

- `429`, `401`, `404` and timeouts cool a deployment down at once. Other failures count
  towards `allowed_fails`.
- Errors caused by the request (`400`, context window, content policy) never cool a
  deployment down. A group's only deployment is never cooled down.
- `allowed_fails_policy` parses but is not applied ([#46](https://github.com/goodput-dev/ultrallm/issues/46)).

## Fallbacks

```yaml
router_settings:
  fallbacks:
    - gpt-4o: [gpt-4o-mini, claude-sonnet]
  default_fallbacks: [gpt-4o-mini]
  context_window_fallbacks:
    - gpt-4o-mini: [gpt-4o]
  content_policy_fallbacks:
    - gpt-4o: [claude-sonnet]
  max_fallbacks: 5
```

When every attempt on a group fails, the error decides which list is used:

- context-length errors use `context_window_fallbacks`;
- content-policy refusals use `content_policy_fallbacks`;
- other errors use `fallbacks`, or `default_fallbacks` for a model without its own entry;
- other `400`s never fall back.

For an auto-routed request, the rest of the route's model pool comes before the first
model's own `fallbacks`.

## Health

`GET /health/deployments` returns each deployment's request counts, success rate, average
latency and circuit state, from a separate health tracker. A deployment in a router
cooldown can still show as healthy there ([#16](https://github.com/goodput-dev/ultrallm/issues/16)).
`general_settings.background_health_checks: true` adds periodic `GET <api_base>/health`
probes.

## Errors

| Situation | Response |
|---|---|
| No deployment of that name | `404` |
| Every deployment is cooling down, at its limit, or excluded by tags | `429` |
| All attempts and fallbacks failed | The last upstream error, with its status |

## Rust API

```rust
use ultrallm::proxy::router::{ModelRouter, RouteOptions};

let router = ModelRouter::new(models, router_settings, Some(cost_service));
let options = RouteOptions { tags: vec!["batch".into()], ..Default::default() };
let (response, route) = router
    .execute_with_options("gpt-4o", Some(1000), &options, |provider| async move {
        provider.chat_completion(messages, params).await
    })
    .await?;
println!("served by {}", route.deployment_id);
```

`execute_with_retries(model, tokens, f)` is the same call with no options.

## Not supported yet

- `stream_timeout` bounds only the time to a stream's first byte, and
  `enable_pre_call_checks` and `provider_budget_config` are not implemented
  ([#46](https://github.com/goodput-dev/ultrallm/issues/46)).
- `max_parallel_requests` per deployment. It works per key and team.
- Router state (load, cooldowns, session pins) shared between replicas
  ([#45](https://github.com/goodput-dev/ultrallm/issues/45)).
