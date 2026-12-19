# Migrating from LiteLLM

UltraLLM exposes an OpenAI-compatible API and reads LiteLLM-style config, so most
proxy-only deployments can switch by changing the base URL. This page lists what carries
over and what doesn't.

## Why

LiteLLM is a large Python dependency tree that is installed into production, which makes
its supply chain hard to attest. UltraLLM is a single Rust binary:

- The tag-triggered release workflow (`.github/workflows/release.yml`) signs builds with
  cosign and adds an SBOM and SLSA provenance. See [PROVENANCE.md](PROVENANCE.md).
- `ultrallm doctor --config config.yaml` checks a config for weak secrets, missing TLS,
  wildcard CORS and SSRF-prone `api_base` values. See [HARDENING.md](HARDENING.md).
- `--offline` and `--fips` modes are covered in [AIRGAP.md](AIRGAP.md) and
  [FIPS.md](FIPS.md).
- Tamper-evident audit lineage is part of the enterprise build and needs a license. See
  [AUDIT_LINEAGE.md](AUDIT_LINEAGE.md).

## Steps

```bash
# 1. Reuse your LiteLLM config (read the caveats below first)
cp litellm_config.yaml config.yaml

# 2. Build and run
cargo build --release
export JWT_SECRET="$(openssl rand -base64 32)"   # required for stable API keys
./target/release/ultrallm server --config config.yaml   # listens on port 4000

# 3. Point clients at the new base URL (same port as LiteLLM's default)
```

No container image is published yet. To run in Docker, build the image locally:

```bash
docker build -t ultrallm .
docker run -p 4000:4000 \
  -v "$PWD/config.yaml:/home/ultrallm/config.yaml" \
  -e JWT_SECRET -e MASTER_KEY -e OPENAI_API_KEY \
  ultrallm server --config /home/ultrallm/config.yaml
```

## Config compatibility

These are read:

- `model_list` entries: `model_name`, `litellm_params` (`model`, `api_key`, `api_base`,
  `api_version`, AWS and Vertex fields, `rpm`/`tpm`, `weight`, timeouts), and `model_info`
- `general_settings.master_key` and `general_settings.database_url` (mapped onto the
  UltraLLM `auth` and `database` sections), plus `allowed_routes` and `admin_only_routes`
- `litellm_settings.turn_off_message_logging` (redacts messages in request logs) and
  `redact_user_api_key_info` (drops user and key IDs from callback payloads)
- `router_settings.routing_strategy`: `simple-shuffle` (the default, weighted by `weight`,
  `rpm` or `tpm`), `least-busy`, `usage-based-routing(-v2)` and `latency-based-routing`,
  with LiteLLM's semantics; per-deployment `rpm`/`tpm`, `order`, wildcard deployments and
  `model_info.id`
- Retries, cooldowns and fallbacks as in LiteLLM: 429/timeouts/5xx retried, other 4xx not;
  `cooldown_time` (default 5 s) and `allowed_fails`; context-window and content-policy
  fallbacks chosen by the error
- `fallbacks` in LiteLLM's list-of-maps form (`[{"gpt-4": ["gpt-3.5-turbo"]}]`) and
  `default_fallbacks` as a flat list, in either `litellm_settings` or `router_settings`
  (`router_settings` wins when both set a model)
- `num_retries`, `request_timeout`, `allowed_fails`, `cooldown_time`, `retry_policy`
  (`RateLimitErrorRetries` and the other per-exception keys) and `allowed_fails_policy`
- `model_group_alias`, including `{model: ..., hidden: true}`; hidden aliases resolve but
  are not listed by `/v1/models`
- `os.environ/VAR` (resolved after YAML parsing; an unset variable becomes null, as in
  LiteLLM, and is logged), plus `${VAR}` and `${VAR:-default}`
- `environment_variables:` (exported before references resolve) and `include:` (paths
  relative to the config file)
- `litellm_params.tags` (copied onto the deployment for tag routing)
- Provider settings in `litellm_params` (`api_base`, `api_version`, `organization`,
  `timeout`, `stream_timeout`, `extra_headers`, AWS, Vertex and Azure AD fields,
  `custom_llm_provider`) and LiteLLM's provider environment variables (`OPENAI_API_KEY`,
  `AZURE_API_BASE`, `AWS_REGION_NAME`, `GOOGLE_APPLICATION_CREDENTIALS`, ...) when a value
  is omitted. See [PROVIDERS.md](PROVIDERS.md)
- Model prices: LiteLLM's `model_prices_and_context_window.json` is built in, and
  `input_cost_per_token` / `output_cost_per_token` in `litellm_params` or `model_info`
  override it
- `litellm_settings.success_callback`, `failure_callback` and `callbacks` with `otel`,
  `langfuse`, `prometheus` and `lmstore` (see [TELEMETRY.md](TELEMETRY.md))
- `litellm_settings.cache` and `cache_params` (`local`, `redis`, `redis-semantic`,
  `qdrant-semantic`, `s3`, `disk`), and the per-request `cache` controls (see
  [CACHING.md](CACHING.md))
- The top-level `guardrails:` list (see [GUARDRAILS.md](GUARDRAILS.md))
- `general_settings.pass_through_endpoints` (see [PASS_THROUGH.md](PASS_THROUGH.md))

Keys that ultrallm does not act on are named in a warning at startup, so nothing is
silently ignored.

Caveats:

- `allowed_fails_policy` is parsed but not applied; `allowed_fails` applies to every error
  kind. `drop_params` is not implemented: unknown parameters are forwarded as they are.
- Router state (cooldowns, per-minute usage, latency) is per process; LiteLLM can share it
  through Redis.
- Callback names other than `otel`, `langfuse`, `prometheus` and `lmstore` get a startup
  warning. Datadog and Sentry are configured under the `callbacks:` section instead.
- A guardrail type ultrallm doesn't support stops startup; LiteLLM would ignore it.
- Custom pass-through endpoints require a proxy key unless `auth: false` is set (LiteLLM
  forwards them unauthenticated unless `auth: true`).
- The `ollama/` prefix uses Ollama's `/api/chat`, like `ollama_chat/` (LiteLLM uses
  `/api/generate` for `ollama/`).
- With no `database` section, the database defaults to in-memory SQLite (`sqlite::memory:`),
  so data is lost on restart. Set `DATABASE_URL` or `general_settings.database_url`.
- With no `JWT_SECRET`, a random secret is generated on every start, and API keys created
  under the old secret stop working after a restart.

## Environment variables

| LiteLLM | UltraLLM | Notes |
|---------|----------|-------|
| `LITELLM_MASTER_KEY` | `MASTER_KEY` | Both work (`ULTRALLM_MASTER_KEY` is a deprecated fallback) |
| `LITELLM_DATABASE_URL` | `DATABASE_URL` | Both work |
| `LITELLM_HOST` / `LITELLM_PORT` | `HOST` / `PORT` | Both work |
| `LITELLM_SALT_KEY` | `ULTRALLM_API_KEY_SECRET` | HMAC secret for hashing keys; derived from `JWT_SECRET` if unset |
| (none) | `JWT_SECRET` | Signs user tokens, 32+ characters |
| Provider keys | Same names | Referenced from config |

`LITELLM_SECRET_KEY` and `LITELLM_SALT_KEY` are not read.

## Endpoints

The `/key/*`, `/team/*`, `/organization/*`, `/user/*`, `/spend/*`, `/global/spend*` and
`/cache/delete` routes are management routes: they need the master key or an admin user's
credentials, and return `401` without credentials and `403` for non-admin keys.

| Endpoint | Status |
|----------|--------|
| `POST /v1/chat/completions`, `/v1/completions`, `/v1/embeddings`, `/v1/rerank`, `/v1/moderations` | Supported |
| `GET /v1/models` | Supported |
| `/v1/images/generations`, `/v1/audio/*` | Routed to the deployment's provider |
| `/v1/files`, `/v1/batches` | Stored and run by the gateway, not forwarded to provider file or batch APIs |
| `POST /v1/messages`, `POST /v1/responses` | Supported, streaming included. `/v1/responses` is stateless: `previous_response_id` is rejected and stored-response routes return 404 |
| `/rerank`, `/v2/rerank` | Aliases of `/v1/rerank` |
| `/openai/*`, `/anthropic/*`, `/gemini/*`, `/cohere/*`, `/mistral/*` | Provider pass-through (see [PASS_THROUGH.md](PASS_THROUGH.md)) |
| `GET /model/info`, `/v1/model/info`, `/model_group/info` | Supported; credentials redacted |
| `GET /guardrails/list` | Supported |
| `GET /health/liveliness`, `/health/readiness` | Supported; no credentials needed |
| `GET /health/services`, `/health/deployments` | Admin only |
| `GET /cache/ping` | Admin only |
| `POST /cache/delete` | Admin only (see [CACHING](CACHING.md)) |
| `/key/generate`, `/key/update`, `/key/delete`, `/key/info`, `/key/list`, `/key/block`, `/key/unblock` | LiteLLM bodies and responses. `user_id` may be an ultrallm user id, an email or a username; a user is created when none matches |
| `/team/new`, `/team/update`, `/team/delete`, `/team/info`, `/team/list`, `/team/member_add`, `/team/member_delete`, `/team/block`, `/team/unblock` | LiteLLM bodies. Ids are UUIDs chosen by ultrallm (a `team_id` in `/team/new` is ignored); teams without `organization_id` are put in a `default` organisation |
| `/organization/new`, `/organization/update`, `/organization/delete`, `/organization/info`, `/organization/list` | LiteLLM bodies (enterprise-only in LiteLLM) |
| `/user/new`, `/user/update`, `/user/delete`, `/user/info`, `/user/list` | LiteLLM bodies; `user_role: proxy_admin` makes an admin |
| `/spend/keys`, `/spend/users`, `/global/spend`, `/global/spend/keys`, `/global/spend/teams` | Supported |

Budgets and limits (`max_budget`, `budget_duration`, `tpm_limit`, `rpm_limit`,
`max_parallel_requests`, `models`, `model_rpm_limit`, `model_tpm_limit`, `blocked`) work on
keys, teams, organisations and users as in LiteLLM, with two differences: a spent budget
returns `402` (LiteLLM: `422`), and counters are per gateway process (LiteLLM can share them
through Redis). There is no default per-key rate limit.

## Callbacks and plugins

LiteLLM Python callbacks map onto Rhai plugin hooks. These require the `plugins` feature
(on in the default build) and `plugins.enabled: true`:

| LiteLLM | UltraLLM hook |
|---------|---------------|
| `success_callback` | `on_response` |
| `failure_callback` | `on_error` |
| `pre_call_callback` | `on_request` |
| (always, at end) | `on_complete` |

On `/v1/chat/completions`, these hooks only observe: what a hook returns is discarded, so
a plugin can't rewrite the request or response there. See
[PLUGIN_QUICKSTART.md](PLUGIN_QUICKSTART.md) and [PLUGIN_SYSTEM.md](PLUGIN_SYSTEM.md).

## Known gaps

- MCP, A2A, SCIM, prompt management, realtime, fine-tuning and assistants are not
  implemented ([#40](https://github.com/goodput-dev/ultrallm/issues/40)-[#44](https://github.com/goodput-dev/ultrallm/issues/44)).
- `/spend/logs`, `/key/regenerate`, `/team/model/*`, `/customer/*` and `/budget/*` are not
  implemented.

## More

- [LiteLLM parity matrix](LITELLM_PARITY.md): every LiteLLM feature area, row by row
- [Virtual keys and budgets](VIRTUAL_KEYS.md)
- [Routing](ROUTING_SYSTEM.md)
- [Roadmap](../ROADMAP.md)

Known bugs in this area are tracked in [#17](https://github.com/goodput-dev/ultrallm/issues/17).
