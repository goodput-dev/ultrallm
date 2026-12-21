# LiteLLM parity matrix

This page compares ultrallm with LiteLLM's proxy and Python SDK, row by row. Each ultrallm
status was checked against ultrallm's **code** (and tests where they exist), not its docs.

- **LiteLLM side:** docs.litellm.ai and github.com/BerriAI/litellm `main` at
  [`2d8c9ccc`](https://github.com/BerriAI/litellm/tree/2d8c9cccdf2b6ee1a0608c8106452a3ec0fe5c26),
  both read on 2026-12-12. Rows marked **[ENT]** are features LiteLLM sells under its
  enterprise licence (code under `litellm/enterprise/`, or gated by a licence check).
- **ultrallm side:** the `v0.1.0` column is the released v0.1.0 (`main` at 5021169). The
  `now` column is the current `main`, and is updated by every PR that changes a row.
- **Status:** **present** works as LiteLLM users expect; **partial** exists with the
  limitation noted; **missing** is not implemented. Missing and partial rows link the
  issue that tracks them.

LiteLLM has grown well past a proxy (fleet control plane, skills hub, policy engine, video
and container APIs, an auto-router and its own Rust gateway). Those are listed at the end as
out of scope rather than as missing rows.

## Endpoints

| LiteLLM | v0.1.0 | now | Notes |
|---|---|---|---|
| `POST /v1/chat/completions` (+ streaming) | present | present | Provider coverage is tracked separately below |
| `POST /v1/completions` | present | present | Converted to and from chat for providers without a completions API |
| `POST /v1/embeddings` | partial | present | Sent to the deployment's provider with its own model; every non-proxy parameter forwarded |
| `POST /v1/images/generations` | partial | present | Routed through `model_list` (OpenAI, Azure, OpenAI-compatible) with retries and fallbacks; upstream errors keep their status |
| `POST /v1/images/edits` | missing | missing | |
| `POST /v1/audio/transcriptions`, `/v1/audio/speech` | partial | present | Routed like images; audio bytes and transcription formats passed through |
| `POST /v1/audio/translations` | partial | partial | Not in LiteLLM; routed like transcriptions |
| `POST /v1/rerank` | partial | present | Cohere v2, Voyage, Jina, Together; `/rerank` and `/v2/rerank` aliases |
| `POST /v1/moderations` | partial | partial | Runs the configured guardrails, not a provider's moderation model ([#43](https://github.com/goodput-dev/ultrallm/issues/43)) |
| `POST /v1/responses` (+ get, delete, input_items) | missing | partial | Translated to chat and run through the full pipeline, streaming included; stateless, so `previous_response_id` is a 400 and stored-response routes return 404 |
| `POST /v1/messages` (Anthropic) | missing | present | Translated to chat and run through the full pipeline, streaming included |
| `/v1/files` | present | present | Stored by the gateway; not forwarded to provider file APIs |
| `/v1/batches` | partial | partial | Executed locally by re-sending each line through the gateway with the master key, so spend isn't attributed to the caller; not forwarded to provider batch APIs |
| `/v1/fine_tuning/jobs` | missing | missing | ([#44](https://github.com/goodput-dev/ultrallm/issues/44)) |
| `/v1/realtime` (WebSocket) | missing | missing | ([#44](https://github.com/goodput-dev/ultrallm/issues/44)) |
| Assistants, threads, vector stores | missing | missing | OpenAI is shutting down Assistants on 2026-08-26 |
| OCR, search, RAG, videos | missing | missing | |
| `GET /v1/models` | present | present | |
| Azure-style `/openai/deployments/{model}/...` aliases | missing | missing | |
| Provider pass-through (`/openai/*`, `/anthropic/*`, `/vertex_ai/*`, `/bedrock/*`, `/gemini/*`, `/cohere/*`, ...) | missing | partial | `/openai`, `/anthropic`, `/gemini`, `/cohere`, `/mistral`; credentials from a `use_in_pass_through` deployment or env; no Vertex or Bedrock; no budgets or guardrails on this traffic |
| Custom `general_settings.pass_through_endpoints` | partial | present | Served at the configured path; `auth` defaults to true (LiteLLM defaults to false) |

## Providers

Rows cover the providers LiteLLM users hit first. ultrallm has about 50 provider modules
in total. Each row marked present is tested against wiremock mocks of the provider's
documented wire format, and the main ones also against a real
[simllm](https://github.com/goodput-dev/simllm) server in CI
(`tests/simllm_conformance_test.rs`).

| Provider (LiteLLM prefix) | v0.1.0 | now | Notes |
|---|---|---|---|
| OpenAI (`openai/`) | partial | present | Deployment model sent upstream (fixes #5); `api_base`, `organization`, `timeout`, extra headers |
| OpenAI-compatible (`openai/` + `api_base`) | partial | present | Also `custom_openai/` and `custom_llm_provider: openai` |
| Azure OpenAI (`azure/`) | partial | present | `api_version` (default `2025-02-01-preview`), `api-key` or Entra ID token, `AZURE_*` env |
| Anthropic (`anthropic/`) | present | present | Messages API with tools, images and streaming; LiteLLM-style `api_base` |
| Bedrock (`bedrock/`) | missing | partial | Converse and ConverseStream with SigV4 or Bedrock API keys; Titan and Cohere embeddings; `invoke/` is non-streaming and Anthropic-only ([#48](https://github.com/goodput-dev/ultrallm/issues/48)) |
| Vertex AI (`vertex_ai/`) | partial | partial | Service-account and authorized-user credentials, Gemini and Claude, embeddings; no GCE metadata-server auth ([#48](https://github.com/goodput-dev/ultrallm/issues/48)) |
| Gemini (`gemini/`) | partial | present | Through Google's OpenAI-compatible endpoint; `GEMINI_API_KEY` |
| Groq, Mistral, DeepSeek, xAI, Fireworks, OpenRouter, Together | partial | present | Honour `api_base` and the vendor's key variable |
| Cohere (`cohere/`) | partial | present | Cohere v2 chat, streaming, embed and rerank; `cohere_chat/` prefix |
| Ollama (`ollama/`, `ollama_chat/`) | partial | partial | Both prefixes use `/api/chat` (LiteLLM's `ollama/` uses `/api/generate`) |
| vLLM (`hosted_vllm/`, `vllm/`) | partial | present | `api_base`, `HOSTED_VLLM_API_BASE` |
| Provider API keys from env (`OPENAI_API_KEY`, ...) when `api_key` is omitted | missing | present | LiteLLM's variable names, including AWS, Vertex and Azure |
| All OpenAI request params forwarded (`response_format`, `seed`, `n`, `logprobs`, ...) | partial | present | Streaming and non-streaming; proxy-only keys are stripped; `drop_params` is not implemented ([#48](https://github.com/goodput-dev/ultrallm/issues/48)) |
| Upstream HTTP status preserved in errors | missing | present | 4xx pass through, 5xx stay 5xx, timeouts are 408, in the OpenAI error shape |

## Model cost map

| LiteLLM | v0.1.0 | now | Notes |
|---|---|---|---|
| `model_prices_and_context_window.json` (7,500 entries, MIT) | partial | present | Imported with attribution and pinned; `scripts/sync-model-prices.sh` updates it |
| Per-deployment `input_cost_per_token` / `output_cost_per_token` | missing | present | `litellm_params` over `model_info` over the map |
| Cost of cached input tokens | missing | present | OpenAI, Anthropic and Responses usage shapes |
| Pre-request cost estimate | partial | present | From the map, the deployment's prices and `max_tokens` (fixes #6's flat rate) |
| `/model/info`, `/v1/model/info`, `/model_group/info` | missing | present | Credentials redacted |
| Sync script for the map | missing | present | |

## Router

| LiteLLM | v0.1.0 | now | Notes |
|---|---|---|---|
| `simple-shuffle` | partial | present | Default strategy; weighted by `weight`, else `rpm`, else `tpm` |
| `least-busy` | partial | present | Fewest in-flight requests |
| `usage-based-routing`(-v2) | partial | present | Fewest tokens this minute, within each deployment's `rpm`/`tpm`; per process (no Redis sharing) |
| `latency-based-routing` | partial | present | Lowest moving-average latency; untried deployments first |
| `cost-based-routing` | missing | present | `lowest_cost` prices each deployment's own model (fixes #16) |
| `fallbacks` (list of `{model: [fallbacks]}`) | partial | present | Per-model lists, from `litellm_settings` or `router_settings` |
| `default_fallbacks` | partial | present | Used for any model without its own entry |
| `context_window_fallbacks`, `content_policy_fallbacks` | missing | present | Chosen by the error: context-length errors and content-policy refusals; detected from provider status and wording |
| `num_retries`, `retry_policy` | partial | present | 429, timeouts and 5xx are retried (on another deployment when there is one); other 4xx are not; per-exception counts apply; `Retry-After` is honoured |
| `allowed_fails`, `cooldown_time` | partial | present | Default 3 fails a minute and 5 s; 429/401/404/408 cool down at once; a group's only deployment never cools down; `disable_cooldowns` |
| `allowed_fails_policy` | missing | missing | Parses; not applied ([#46](https://github.com/goodput-dev/ultrallm/issues/46)) |
| `timeout`, `stream_timeout` | partial | partial | `timeout` bounds each attempt (408); `stream_timeout` bounds the time to the first byte of a stream ([#46](https://github.com/goodput-dev/ultrallm/issues/46)) |
| Tag routing (`tags`, `enable_tag_filtering`) | partial | present | Requests send tags in the body (`tags`, `metadata.tags`) or the `x-litellm-tags` / `x-ultrallm-tags` header. Plain tags match any (all with `tag_filtering_match_any: false`), `&tag` is required, `!tag` excludes, and the `default` pool serves untagged or unmatched requests. Not yet: `tag_regex`, key/team tags, per-group `model_info.enable_tag_filtering` ([#46](https://github.com/goodput-dev/ultrallm/issues/46)) |
| Per-deployment `rpm` / `tpm` | missing | present | Deployments at their limit for the minute are skipped; 429 when all are |
| `order` (deployment priority) | missing | present | Lowest `order` among available deployments |
| `model_group_alias` | partial | present | String and `{model, hidden}` forms; hidden aliases are left out of `/v1/models` |
| Wildcard deployments (`model_name: "*"`, `openai/*`) | missing | present | The matched part replaces `*` in `litellm_params.model` |
| Semantic auto-router (`model: auto_router/<name>`) | missing | present | LiteLLM's [semantic auto-router](https://docs.litellm.ai/docs/proxy/auto_routing_semantic) (read 2026-12-19; LiteLLM now marks it deprecated in favour of its complexity router). Keys: `auto_router_config_path` or inline `auto_router_config`, `auto_router_default_model`, `auto_router_embedding_model`, `auto_router_max_input_chars`; routes with `name`, `description`, `utterances`, `score_threshold`. ultrallm adds an ordered `models` pool per route (primary, then fallbacks), `when` metadata conditions, and the `x-ultrallm-route*` headers. `encoder_type`/`encoder_name` are ignored: embeddings always come from `auto_router_embedding_model` |
| `max_parallel_requests` (per deployment) | missing | missing | Per key and team: see below |
| Team-based routing **[ENT]** | missing | missing | |

## Keys, teams, orgs, users, budgets and rate limits

| LiteLLM | v0.1.0 | now | Notes |
|---|---|---|---|
| Virtual keys with allowed models | missing | present | v0.1.0 stored `allowed_models` but never checked it. Now `models` on keys, teams and organisations are enforced on every LLM request |
| Key `max_budget` / `budget_duration` | missing | present | 402 once spend reaches the budget (LiteLLM's default status is 422); spend resets each `budget_duration` |
| Key `tpm_limit` | missing | present | Tokens counted from the response `usage`, per minute |
| Key `rpm_limit`, `max_parallel_requests` | partial | present | No default limit; 429 with `retry-after` |
| Per-model limits on a key (`model_rpm_limit`, `model_tpm_limit`) | missing | present | Also on teams |
| Team budgets and TPM/RPM limits | missing | present | Set with `/team/new` and `/team/update` |
| Organisation budgets **[ENT]** | missing | present | Applies to keys of the organisation and of its teams |
| User budgets | present | present | `/user/new` / `/user/update` limits, and `/admin/budgets` |
| Customer / end-user budgets | missing | missing | ([#47](https://github.com/goodput-dev/ultrallm/issues/47)) |
| `/budget/*` | missing | missing | ultrallm has `/admin/budgets` instead |
| `x-ratelimit-*` response headers | missing | present | `x-ratelimit-{limit,remaining}-{requests,tokens}`; limits are per process (no Redis sharing) |
| Spend recorded per request | partial | present | Added to the key, team, organisation and user when the request is logged |

## Admin API paths

| LiteLLM | v0.1.0 | now | Notes |
|---|---|---|---|
| `/key/generate` | partial | present | LiteLLM's body; `user_id` optional (matched by id, email or username, created if missing) |
| `/key/info`, `/key/list` | partial | present | |
| `/key/update`, `/key/delete` | partial | present | Keys by secret or token id; delete by `keys` or `key_aliases` |
| `/key/block`, `/key/unblock` | missing | present | |
| `/key/regenerate` **[ENT]** | missing | missing | ([#47](https://github.com/goodput-dev/ultrallm/issues/47)) |
| `/team/*` | missing | partial | `new`, `update`, `delete`, `info`, `list`, `member_add`, `member_delete`, `block`, `unblock`; not `/team/model/*`, callbacks or per-member budgets. Teams without `organization_id` go in a `default` organisation |
| `/organization/*` **[ENT]** | missing | partial | `new`, `update`, `delete`, `info`, `list`; not members |
| `/user/new`, `/user/info`, `/user/list` | partial | present | LiteLLM's body; `auto_create_key` |
| `/user/update`, `/user/delete` | partial | present | |
| `/customer/*`, `/end_user/*` | missing | missing | |
| `/model/new`, `/model/update`, `/model/delete` | missing | missing | Models come from the config file only |
| `/spend/keys`, `/spend/users`, `/global/spend`, `/global/spend/{keys,teams}` | missing | present | |
| `/spend/logs`, `/spend/tags`, other `/global/spend/*` | missing | missing | ([#47](https://github.com/goodput-dev/ultrallm/issues/47)) |
| `/health`, `/health/liveliness`, `/health/readiness` | present | present | |
| `/cache/ping` | present | present | |
| `/cache/delete` | partial | present | |
| `/guardrails/list` | missing | present | |
| `/routes` | missing | missing | |
| Admin auth on all of the above | present | present | Fixed in #21 |

## Caching

| LiteLLM | v0.1.0 | now | Notes |
|---|---|---|---|
| In-memory exact cache (`local`) | partial | present | Chat, streaming included; the key covers every parameter and the caller |
| Redis exact cache | partial | present | No Redis Cluster ([#49](https://github.com/goodput-dev/ultrallm/issues/49)) |
| Disk cache | partial | present | |
| S3 / GCS / Azure Blob cache | missing | partial | S3 works; GCS and Azure Blob missing ([#49](https://github.com/goodput-dev/ultrallm/issues/49)) |
| Redis / Qdrant semantic cache | missing | present | Embeddings from a `model_list` deployment |
| `litellm_settings.cache` / `cache_params` | missing | present | Misconfiguration stops startup |
| Per-request `cache: {no-cache, ttl, namespace}` | partial | present | Also `no-store`, `s-maxage`, `use-cache` |

## Callbacks and logging

| LiteLLM | v0.1.0 | now | Notes |
|---|---|---|---|
| `success_callback` / `failure_callback` / `callbacks` | missing | partial | Drive `otel`, `lmstore`, `langfuse` and `prometheus` for chat, completions, embeddings and rerank (not yet for images, audio, Responses, Messages or pass-through); other names get one startup warning |
| OpenTelemetry (`otel`) | missing | present | OTLP/HTTP traces with GenAI semantic conventions; no gRPC, OTLP metrics or logs |
| Langfuse | partial | present | Through `success_callback` with `LANGFUSE_*` env, or `callbacks.langfuse` |
| LMStore (`lmstore` callback) | missing | present | OTLP preset to `LMSTORE_ENDPOINT` |
| Datadog | partial | partial | Through `callbacks.datadog` |
| Sentry | partial | partial | Through `callbacks.sentry` |
| LangSmith | missing | missing | Config parsed, never started |
| Prometheus | partial | partial | LiteLLM's request, failure, token, spend, latency, TTFT and deployment metrics with fewer labels; no budget, rate-limit or cache metrics |
| S3 / GCS bucket logging | partial | partial | ultrallm's `bucket_logging` section |
| Helicone, Arize/Phoenix, Braintrust, Lunary, MLflow, Opik, Logfire, PostHog, ... | missing | missing | |
| Generic webhook | present | present | ultrallm webhooks |
| Message redaction (`turn_off_message_logging`) | present | present | |

## Guardrails

| LiteLLM | v0.1.0 | now | Notes |
|---|---|---|---|
| `guardrails:` config (`guardrail`, `mode`, `default_on`) | missing | present | Nothing runs unless configured; unknown types stop startup (LiteLLM ignores them) |
| `pre_call` | partial | present | |
| `post_call`, `during_call`, `logging_only` | missing | partial | No `post_call` on streaming responses ([#43](https://github.com/goodput-dev/ultrallm/issues/43)) |
| Per-request `guardrails: [...]` | missing | present | Top-level or in `metadata` |
| Presidio PII | missing | present | Tested against a mock of the documented API |
| Lakera, OpenAI moderation, Azure content safety | partial | present | `lakera_v2`, `openai_moderation`, `azure/text_moderations`; tested against mocks |
| Bedrock, Aporia, Guardrails AI, Pangea, Lasso, Noma, ... | missing | missing | ([#43](https://github.com/goodput-dev/ultrallm/issues/43)) |
| `/guardrails/list` | missing | present | |

## Other platform features

| LiteLLM | v0.1.0 | now | Notes |
|---|---|---|---|
| Prompt management (`prompts:`, dotprompt, ...) | missing | missing | ([#44](https://github.com/goodput-dev/ultrallm/issues/44)) |
| MCP gateway (`mcp_servers`, `/mcp`) | missing | missing | ([#40](https://github.com/goodput-dev/ultrallm/issues/40)) |
| A2A agent gateway | missing | missing | ([#41](https://github.com/goodput-dev/ultrallm/issues/41)) |
| SSO (OIDC, SAML) | present | present | LiteLLM charges beyond 5 users **[ENT]** |
| SCIM v2 **[ENT]** | missing | missing | ([#42](https://github.com/goodput-dev/ultrallm/issues/42)) |
| Audit logs **[ENT]** | partial | partial | ultrallm's enterprise build has signed audit lineage for chat completions |
| Admin UI | partial | partial | Vue UI: dashboard, users, keys, teams, organisations, budgets, logs, spend, models, cache, webhooks, playground; Models and Cache pages call missing endpoints ([#8](https://github.com/goodput-dev/ultrallm/issues/8)) |

## Config file compatibility

| LiteLLM | v0.1.0 | now | Notes |
|---|---|---|---|
| `model_list` with `model_name`, `litellm_params`, `model_info` | present | present | |
| `os.environ/VAR` | partial | present | Resolved after YAML parsing, so any value is safe; an unset variable becomes null, as in LiteLLM, with a warning |
| `environment_variables:` | missing | present | Exported before `os.environ/` references resolve |
| `include:` | missing | present | Paths relative to the config file; lists are appended, maps merged |
| `litellm_settings` | partial | partial | See the router and callback rows |
| `router_settings` | partial | partial | LiteLLM's shapes parse; see the router rows for what is applied |
| `general_settings` | partial | partial | `master_key`, `database_url`, `allowed_routes`, `admin_only_routes` |
| Unsupported keys reported | missing | present | A startup warning names each key ultrallm does not act on |

## Python SDK compatibility

| LiteLLM | v0.1.0 | now | Notes |
|---|---|---|---|
| Use the gateway from the `openai` SDK | present | present | Change `base_url` and `api_key` |
| Use the gateway from the `litellm` SDK (`litellm_proxy/` provider) | present | present | It is an OpenAI-compatible endpoint |
| `ultrallm.completion()` / `acompletion()` / `Router` drop-ins | missing | partial | The Python binding builds in CI again (#2), but `completion()` still ignores `api_base` ([#7](https://github.com/goodput-dev/ultrallm/issues/7)) and it is not published |

## Out of scope

LiteLLM features with no planned ultrallm equivalent: fleet and data-plane control,
Skills Hub, Claude Code plugin marketplace, AI Hub, the policy engine, artifacts, workflows,
memory, evals, CloudZero and Vantage cost exports, projects **[ENT]**, and LiteLLM's
complexity router (`auto_router/complexity_router`). Its older semantic auto-router is
supported (see Routing).
