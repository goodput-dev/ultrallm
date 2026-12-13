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
| `POST /v1/embeddings` | partial | partial | OpenAI always sends `text-embedding-ada-002` upstream |
| `POST /v1/images/generations` | partial | partial | Always calls `api.openai.com` with `OPENAI_API_KEY`, ignoring `model_list` ([#19](https://github.com/goodput-dev/ultrallm/issues/19)) |
| `POST /v1/images/edits` | missing | missing | |
| `POST /v1/audio/transcriptions`, `/v1/audio/speech` | partial | partial | Always `api.openai.com`, like images |
| `POST /v1/audio/translations` | partial | partial | Not in LiteLLM; ultrallm has it (OpenAI only) |
| `POST /v1/rerank` | partial | partial | Cohere uses the v1 API; no `/rerank` or `/v2/rerank` alias |
| `POST /v1/moderations` | partial | partial | Runs the built-in guardrails, not a provider's moderation model |
| `POST /v1/responses` (+ get, delete, input_items) | missing | missing | Exists only in the embeddable library ([#8](https://github.com/goodput-dev/ultrallm/issues/8)) |
| `POST /v1/messages` (Anthropic) | missing | missing | Embeddable library only ([#8](https://github.com/goodput-dev/ultrallm/issues/8)) |
| `/v1/files` | present | present | Stored by the gateway; not forwarded to provider file APIs |
| `/v1/batches` | partial | partial | Executed locally by re-sending each line through the gateway with the master key, so spend isn't attributed to the caller; not forwarded to provider batch APIs |
| `/v1/fine_tuning/jobs` | missing | missing | |
| `/v1/realtime` (WebSocket) | missing | missing | |
| Assistants, threads, vector stores | missing | missing | OpenAI is shutting down Assistants on 2026-08-26 |
| OCR, search, RAG, videos | missing | missing | |
| `GET /v1/models` | present | present | |
| Azure-style `/openai/deployments/{model}/...` aliases | missing | missing | |
| Provider pass-through (`/openai/*`, `/anthropic/*`, `/vertex_ai/*`, `/bedrock/*`, `/gemini/*`, `/cohere/*`, ...) | missing | missing | |
| Custom `general_settings.pass_through_endpoints` | partial | partial | Mounted under `/passthrough/<path>` instead of `<path>`; the sub-path route uses axum 0.7 wildcard syntax, which axum 0.8 rejects at startup |

## Providers

Rows cover the providers LiteLLM users hit first. ultrallm has about 50 provider modules
in total.

| Provider (LiteLLM prefix) | v0.1.0 | now | Notes |
|---|---|---|---|
| OpenAI (`openai/`) | partial | partial | Upstream always receives `gpt-4o-mini` ([#5](https://github.com/goodput-dev/ultrallm/issues/5)); 30 s client timeout |
| OpenAI-compatible (`openai/` + `api_base`) | partial | partial | Same model bug |
| Azure OpenAI (`azure/`) | partial | partial | `api_version` from `litellm_params` never reaches the provider; no `AZURE_*` env defaults |
| Anthropic (`anthropic/`) | present | present | Messages API translation with tools, images and streaming |
| Bedrock (`bedrock/`) | missing | missing | Requests are not SigV4-signed, so every call fails; `aws_*` params aren't passed |
| Vertex AI (`vertex_ai/`) | partial | partial | Needs a static access token as `api_key`; `vertex_project`/`vertex_location`/`vertex_credentials` aren't passed |
| Gemini (`gemini/`) | partial | partial | Through Google's OpenAI-compatible endpoint; `GEMINI_API_KEY` default not read |
| Groq, Mistral, DeepSeek, xAI, Fireworks, OpenRouter, Together | partial | partial | Work against the vendor's default URL only: `api_base` is ignored |
| Cohere (`cohere/`) | partial | partial | Cohere v1 chat API |
| Ollama (`ollama/`, `ollama_chat/`) | partial | partial | `ollama_chat/` prefix not recognised |
| vLLM (`hosted_vllm/`, `vllm/`) | partial | partial | `api_base` is ignored; `hosted_vllm/` prefix not recognised |
| Provider API keys from env (`OPENAI_API_KEY`, ...) when `api_key` is omitted | missing | missing | Deployments without `api_key` fail to build |
| All OpenAI request params forwarded (`response_format`, `seed`, `n`, `logprobs`, ...) | partial | partial | Non-streaming requests drop every parameter the request struct doesn't name |
| Upstream HTTP status preserved in errors | missing | missing | Provider errors become 500 |

## Model cost map

| LiteLLM | v0.1.0 | now | Notes |
|---|---|---|---|
| `model_prices_and_context_window.json` (7,500 entries, MIT) | partial | partial | ultrallm compiles in its own 19-entry table |
| Per-deployment `input_cost_per_token` / `output_cost_per_token` | missing | missing | |
| Cost of cached input tokens | missing | missing | |
| Pre-request cost estimate | partial | partial | Flat $0.03 per 1K output tokens ([#6](https://github.com/goodput-dev/ultrallm/issues/6)) |
| `/model/info`, `/v1/model/info`, `/model_group/info` | missing | missing | |
| Sync script for the map | missing | missing | |

## Router

| LiteLLM | v0.1.0 | now | Notes |
|---|---|---|---|
| `simple-shuffle` | partial | present | Default strategy; weighted by `weight`, else `rpm`, else `tpm` |
| `least-busy` | partial | present | Fewest in-flight requests |
| `usage-based-routing`(-v2) | partial | present | Fewest tokens this minute, within each deployment's `rpm`/`tpm`; per process (no Redis sharing) |
| `latency-based-routing` | partial | present | Lowest moving-average latency; untried deployments first |
| `cost-based-routing` | missing | missing | ultrallm's `lowest_cost` prices the model group name, not the deployment |
| `fallbacks` (list of `{model: [fallbacks]}`) | partial | present | Per-model lists, from `litellm_settings` or `router_settings` |
| `default_fallbacks` | partial | present | Used for any model without its own entry |
| `context_window_fallbacks`, `content_policy_fallbacks` | missing | present | Chosen by the error: context-length errors and content-policy refusals; detected from provider status and wording |
| `num_retries`, `retry_policy` | partial | present | 429, timeouts and 5xx are retried (on another deployment when there is one); other 4xx are not; per-exception counts apply; `Retry-After` is honoured |
| `allowed_fails`, `cooldown_time` | partial | present | Default 3 fails a minute and 5 s; 429/401/404/408 cool down at once; a group's only deployment never cools down; `disable_cooldowns` |
| `allowed_fails_policy` | missing | missing | Parses; not applied |
| `timeout`, `stream_timeout` | partial | partial | `timeout` (router or deployment) bounds each attempt; `stream_timeout` is not used |
| Tag routing (`tags`, `enable_tag_filtering`) | partial | partial | `litellm_params.tags` and the `default` tag work in the router; requests can't send tags yet |
| Per-deployment `rpm` / `tpm` | missing | present | Deployments at their limit for the minute are skipped; 429 when all are |
| `order` (deployment priority) | missing | present | Lowest `order` among available deployments |
| `model_group_alias` | partial | present | String and `{model, hidden}` forms; hidden aliases are left out of `/v1/models` |
| Wildcard deployments (`model_name: "*"`, `openai/*`) | missing | present | The matched part replaces `*` in `litellm_params.model` |
| `max_parallel_requests` (per deployment) | missing | missing | Per key and team: see below |
| Team-based routing **[ENT]** | missing | missing | |

## Keys, teams, orgs, users, budgets and rate limits

| LiteLLM | v0.1.0 | now | Notes |
|---|---|---|---|
| Virtual keys with allowed models | present | present | |
| Key `max_budget` / `budget_duration` | missing | missing | Stored, never enforced ([#6](https://github.com/goodput-dev/ultrallm/issues/6)) |
| Key `tpm_limit` | missing | missing | |
| Key `rpm_limit` | partial | partial | Enforced, but every key defaults to 60 RPM and the master key to 1,000 RPM |
| Per-model limits on a key (`model_rpm_limit`, `model_tpm_limit`) | missing | missing | |
| Team budgets and TPM/RPM limits | missing | missing | `/admin/budgets` accepts team budgets but never checks them ([#17](https://github.com/goodput-dev/ultrallm/issues/17)) |
| Organisation budgets **[ENT]** | missing | missing | Same as teams |
| User budgets | present | present | Through `/admin/budgets` |
| Customer / end-user budgets | missing | missing | |
| `/budget/*` | missing | missing | ultrallm has `/admin/budgets` instead |
| `x-ratelimit-*` response headers | missing | missing | |
| Spend recorded per request | partial | partial | Request logs have cost; spend analytics stay empty ([#6](https://github.com/goodput-dev/ultrallm/issues/6)) |

## Admin API paths

| LiteLLM | v0.1.0 | now | Notes |
|---|---|---|---|
| `/key/generate` | partial | partial | ultrallm's body (`key_name`, `user_id` required), not LiteLLM's |
| `/key/info`, `/key/list` | partial | partial | `/key/info` lists all keys; no `/key/list` |
| `/key/update`, `/key/delete` | partial | partial | Update only toggles `is_active`; delete always fails ([#17](https://github.com/goodput-dev/ultrallm/issues/17)) |
| `/key/regenerate` **[ENT]**, `/key/block` | missing | missing | |
| `/team/*` | missing | missing | ultrallm has `/v1/organizations/{id}/teams` and `/v1/teams/{id}` instead; the master key can't create them ([#8](https://github.com/goodput-dev/ultrallm/issues/8)) |
| `/organization/*` **[ENT]** | missing | missing | ultrallm has `/v1/organizations` |
| `/user/new`, `/user/info` | partial | partial | ultrallm's body |
| `/user/update`, `/user/delete` | partial | partial | Always fail ([#17](https://github.com/goodput-dev/ultrallm/issues/17)) |
| `/customer/*`, `/end_user/*` | missing | missing | |
| `/model/new`, `/model/update`, `/model/delete` | missing | missing | Models come from the config file only |
| `/spend/logs`, `/spend/keys`, `/spend/users`, `/spend/tags`, `/global/spend/*` | missing | missing | ultrallm has `/spend/analytics`, which is empty |
| `/health`, `/health/liveliness`, `/health/readiness` | present | present | |
| `/cache/ping` | present | present | |
| `/cache/delete` | partial | partial | Returns success without deleting |
| `/guardrails/list` | missing | missing | |
| `/routes` | missing | missing | |
| Admin auth on all of the above | present | present | Fixed in #21 |

## Caching

| LiteLLM | v0.1.0 | now | Notes |
|---|---|---|---|
| In-memory exact cache (`local`) | partial | partial | Non-streaming chat only; the key ignores tools and the caller ([#16](https://github.com/goodput-dev/ultrallm/issues/16)) |
| Redis exact cache | partial | partial | Same limits |
| Disk cache | partial | partial | Same limits |
| S3 / GCS / Azure Blob cache | missing | missing | The `s3` backend fails to initialise, and the server then runs uncached |
| Redis / Qdrant semantic cache | missing | missing | Code exists, not wired into the server |
| `litellm_settings.cache` / `cache_params` | missing | missing | Parsed, ignored; ultrallm reads its own `caching:` section |
| Per-request `cache: {no-cache, ttl, namespace}` | partial | partial | TTL via `x-litellm-cache-ttl` header only |

## Callbacks and logging

| LiteLLM | v0.1.0 | now | Notes |
|---|---|---|---|
| `success_callback` / `failure_callback` / `callbacks` | missing | missing | Parsed, ignored ([#17](https://github.com/goodput-dev/ultrallm/issues/17)) |
| OpenTelemetry (`otel`) | missing | missing | Config parsed, exporter never started |
| Langfuse | partial | partial | Through ultrallm's `callbacks.langfuse`, not `success_callback` |
| Datadog | partial | partial | Through `callbacks.datadog` |
| Sentry | partial | partial | Through `callbacks.sentry` |
| LangSmith | missing | missing | Config parsed, never started |
| Prometheus | partial | partial | `/metrics` has HTTP metrics only; no token, spend or deployment metrics |
| S3 / GCS bucket logging | partial | partial | ultrallm's `bucket_logging` section |
| Helicone, Arize/Phoenix, Braintrust, Lunary, MLflow, Opik, Logfire, PostHog, ... | missing | missing | |
| Generic webhook | present | present | ultrallm webhooks |
| Message redaction (`turn_off_message_logging`) | present | present | |

## Guardrails

| LiteLLM | v0.1.0 | now | Notes |
|---|---|---|---|
| `guardrails:` config (`guardrail`, `mode`, `default_on`) | missing | missing | Parsed, never read; built-in checks are always on and block ordinary prompts ([#15](https://github.com/goodput-dev/ultrallm/issues/15)) |
| `pre_call` | partial | partial | Always on, not configurable |
| `post_call`, `during_call`, `logging_only` | missing | missing | |
| Per-request `guardrails: [...]` | missing | missing | |
| Presidio PII | missing | missing | ultrallm has a regex PII check instead |
| Lakera, OpenAI moderation, Azure content safety | partial | partial | Clients exist; nothing can enable them |
| Bedrock, Aporia, Guardrails AI, Pangea, Lasso, Noma, ... | missing | missing | |
| `/guardrails/list` | missing | missing | |

## Other platform features

| LiteLLM | v0.1.0 | now | Notes |
|---|---|---|---|
| Prompt management (`prompts:`, dotprompt, ...) | missing | missing | |
| MCP gateway (`mcp_servers`, `/mcp`) | missing | missing | |
| A2A agent gateway | missing | missing | |
| SSO (OIDC, SAML) | present | present | LiteLLM charges beyond 5 users **[ENT]** |
| SCIM v2 **[ENT]** | missing | missing | |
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
| `ultrallm.completion()` / `acompletion()` / `Router` drop-ins | missing | missing | The Python binding doesn't compile against the current crate ([#2](https://github.com/goodput-dev/ultrallm/issues/2), [#7](https://github.com/goodput-dev/ultrallm/issues/7)) |

## Out of scope

LiteLLM features with no planned ultrallm equivalent: fleet and data-plane control,
Skills Hub, Claude Code plugin marketplace, AI Hub, the policy engine, artifacts, workflows,
memory, evals, CloudZero and Vantage cost exports, projects **[ENT]**, and LiteLLM's own
auto/complexity router (Goodput's routing lives in route-switch).
