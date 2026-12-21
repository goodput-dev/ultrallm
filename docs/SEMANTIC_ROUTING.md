# Semantic auto-routing

A **router alias** lets a client send `"model": "auto"` (or any name you choose). The
gateway then picks the model per request:

- it compares the newest user message with each route's example utterances;
- the most similar route wins if it clears that route's threshold;
- otherwise the request goes to a default model.

Each route has an ordered pool of models. The first one serves the request and the rest
are its fallbacks.

The config uses the shape of LiteLLM's [semantic auto-router](https://docs.litellm.ai/docs/proxy/auto_routing_semantic)
(read 2026-12-19; LiteLLM now marks it deprecated in favour of its complexity router).
A LiteLLM `router.json` works unchanged. ultrallm adds three things after
[Plano's routing preferences](https://docs.planoai.dev/guides/llm_router.html):

- ordered model pools per route;
- metadata conditions that pick a route without an embedding call;
- response headers that name the decision.

A full, runnable example is [`examples/auto_router_config.yaml`](../examples/auto_router_config.yaml).

## Config

```yaml
model_list:
  - model_name: embedder                  # any embedding deployment
    litellm_params: {model: openai/text-embedding-3-small, api_key: os.environ/OPENAI_API_KEY}
  - model_name: coder
    litellm_params: {model: anthropic/claude-sonnet-4-5, api_key: os.environ/ANTHROPIC_API_KEY}
  - model_name: coder-backup
    litellm_params: {model: openai/gpt-4o, api_key: os.environ/OPENAI_API_KEY}
  - model_name: small
    litellm_params: {model: openai/gpt-4o-mini, api_key: os.environ/OPENAI_API_KEY}

  - model_name: auto                      # the alias clients send
    litellm_params:
      model: auto_router/support          # marks an auto-router
      auto_router_default_model: small
      auto_router_embedding_model: embedder
      # auto_router_max_input_chars: 2000
      auto_router_config:                 # or auto_router_config_path: router.json
        score_threshold: 0.5              # for routes without their own
        routes:
          - name: coding
            description: write, explain or fix code
            utterances:
              - write a python function to parse json
              - fix this bug in my rust code
            score_threshold: 0.6
            models: [coder, coder-backup]
          - name: enterprise
            when: {field: metadata.tier, eq: enterprise}
            models: [coder]
```

| Key (`litellm_params`) | Meaning |
|---|---|
| `model: auto_router/<name>` | Marks the entry as an auto-router. Its `model_name` is the alias |
| `auto_router_config_path` | A routes file: LiteLLM's `router.json`, or the same in YAML |
| `auto_router_config` | The routes inline, instead of a file |
| `auto_router_default_model` | Required. Used when no route matches |
| `auto_router_embedding_model` | A `model_list` embedding deployment. It is called through the router, so its retries and fallbacks apply. Required unless every route uses only `when` |
| `auto_router_max_input_chars` | The user text is cut to this many characters before embedding (default 2000) |

| Route key | Meaning |
|---|---|
| `name` | The route's name, reported in headers and logs. Without `models` it is also the model, as in LiteLLM |
| `utterances` | Example requests for this route |
| `description` | Matched instead when a route has no `utterances` |
| `score_threshold` | The lowest similarity that selects this route. Defaults to the router-wide `score_threshold`, then 0.5 |
| `models` | ultrallm. An ordered pool: the first model serves; the rest are tried in order on `429`, timeouts and `5xx`, before the first model's own `fallbacks` |
| `when` | ultrallm. A condition on request metadata that selects the route outright |

LiteLLM's `encoder_type` and `encoder_name` are accepted but ignored: the embedding model
is always `auto_router_embedding_model`. `function_schemas`, `llm` and `metadata` on a
route are ignored too.

## How a request is matched

1. **Conditions.** Routes with a `when` are checked in config order, and the first that
   holds wins, with no embedding call.
2. **Similarity.**
   - The newest user message is embedded: its text, or the text parts of a content list.
   - Every utterance of every route is embedded once, in one batch, when the first request
     arrives.
   - The route holding the single most similar utterance (cosine similarity) wins if the
     score is at least that route's threshold.
   - Request embeddings are cached in memory.
3. **Default.** Otherwise the request goes to `auto_router_default_model`. This also
   happens when there is no user text, or when the embedding call fails. If the routes
   could not be embedded, the next request tries again.

The chosen route's first model then goes through normal routing: tags, cooldowns, limits,
the strategy, retries and fallbacks. Budgets, the cache and spend all use the chosen model.
`/v1/models` lists the alias.

### Conditions (`when`)

```yaml
when: {field: metadata.tier, eq: enterprise}
when: {field: tags, in: [batch, offline]}                     # any request tag
when: {field: params.max_tokens, gte: 4000}
when: {any: [{field: user.id, in: [...]}, {all: [..., {not: {...}}]}]}
```

| Item | Values |
|---|---|
| Fields | `metadata.<key>` (the request's `metadata`), `params.<key>` (request parameters such as `max_tokens` or `user`), `user.id` and `api_key.id` (the authenticated caller), `tags` (matches when any request tag matches), `model` |
| Tests | `eq`, `ne`, `in`, `not_in`, `regex`, `gt`, `gte`, `lt`, `lte`. Several tests on one field must all hold |
| Combinators | `all`, `any`, `not` |

Conditions compile to `ConditionalStrategy` (`src/proxy/router/strategy/conditional.rs`).

## What the client sees

| Response header | Value |
|---|---|
| `x-ultrallm-route` | The matched route's name, or `default` |
| `x-ultrallm-route-method` | `semantic`, `condition` or `default` |
| `x-ultrallm-route-score` | The best similarity seen, to four decimals; absent for conditions |

The same decision is reported in two more places:

- **OTel span attributes:** `ultrallm.router`, `ultrallm.route.name`,
  `ultrallm.route.method` and `ultrallm.route.score`.
- **Callback metadata:** `ultrallm_router`, `ultrallm_route`, `ultrallm_route_method` and
  `ultrallm_route_score`.

The response's `model` is the upstream model that answered.

With [session affinity](ROUTING_SYSTEM.md#session-affinity), a session keeps its matched
route and deployment. `route_on_user_only: true` re-matches only on new user turns, never
inside a tool loop.

## Choosing thresholds

Similarity scores depend on the embedding model. Send a few representative prompts and
read `x-ultrallm-route-score`, then set each route's `score_threshold` between the scores
of prompts that should and should not match. Prompts that share words with an utterance
score higher with every embedding model, but how much higher varies.

## Limitations

- One embedding call per new user text (cached), so the first request of a conversation
  pays one embedding round trip.
- Only the newest user message is used, as in LiteLLM.
- LiteLLM's complexity router (`auto_router/complexity_router`) is not implemented.
