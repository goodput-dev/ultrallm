# Roadmap

What is planned for ultrallm, grouped by area. There are no dates: items land when they are ready, and each one links to its tracking issue where one exists. Everything listed in the [README](README.md) works today; everything here does not yet.

To propose an item or pick one up, open an issue or comment on the linked one.

## Correctness fixes first

These are bugs in features that already exist. They come before new features.

- **OpenAI-compatible deployments receive the configured model.** The OpenAI provider currently sends `gpt-4o-mini` upstream regardless of the deployment's `model` ([#5](https://github.com/goodput-dev/ultrallm/issues/5)).
- **Spend tracking from the request pipeline.** Enforce a key's own `max_budget`, record each request to the spend tracker so `/spend/*` and the admin UI's spend charts fill in, and estimate pre-request cost per model instead of a flat rate ([#6](https://github.com/goodput-dev/ultrallm/issues/6)).
- **Feedback API filters.** Bind the `inference_id`, `episode_id` and `metric_name` filters in `GET /v1/feedback` ([#3](https://github.com/goodput-dev/ultrallm/issues/3)).
- **Server gaps** ([#8](https://github.com/goodput-dev/ultrallm/issues/8)): Anthropic `/v1/messages` and OpenAI `/v1/responses` on the standalone server (today only the embeddable library serves them); the admin UI's calls to `/admin/models` and `/admin/cache/stats`; organisation and team creation with the master key; key creation without a `user_id`; a clean `npm run build` for the UI; non-default Cargo feature sets that compile; `doctor` flagging `localhost` in `api_base`.
- **Configurable guardrails.** Read the `guardrails:` config, make the built-in checks opt-in, fix the false positives, and make Redact work ([#15](https://github.com/goodput-dev/ultrallm/issues/15)).
- **Routing that uses its signals.** Feed the latency tracker, connect health checks and the circuit breaker to routing, price the deployment's model, and include `tools` in the cache key ([#16](https://github.com/goodput-dev/ultrallm/issues/16)).
- **Admin API, budgets, metrics and callbacks.** Working `/key/delete` and `/user/*` aliases, team and organisation budgets, LLM-level Prometheus metrics, and the LangSmith and OpenTelemetry callbacks ([#17](https://github.com/goodput-dev/ultrallm/issues/17)).
- **Plugins.** Manifests that load, hooks that can modify and abort requests, and working cache, metric and HTTP functions ([#18](https://github.com/goodput-dev/ultrallm/issues/18)).
- **Trust features.** Honour `security.audit.*`, harden the licence check, narrow the FIPS boundary, and cover image and audio calls in `--offline` ([#19](https://github.com/goodput-dev/ultrallm/issues/19)).

## LiteLLM parity

- **Published packages.** Tagged releases with signed binaries and container images, a crate on crates.io, `ultrallm` on PyPI and `@ultrallm/node` on npm. Until then, build from source.
- **Full model cost map.** Price coverage on par with LiteLLM's `model_prices_and_context_window.json`, plus per-deployment price overrides from `model_info`.
- **Per-key TPM limits, and RPM limits that match LiteLLM's.** A key's `rate_limit_rpm` is enforced today (60 requests a minute when unset); its `rate_limit_tpm` is stored but not enforced. Planned: enforce TPM, accept LiteLLM's `tpm_limit` / `rpm_limit` key fields, and make the unset default configurable.
- **LiteLLM admin-path aliases.** The remaining paths (`/team/*`, `/model/*`, `/spend/logs`, ...) and LiteLLM's request and response bodies on the aliases that exist (`/key/*`, `/user/*`), so LiteLLM admin scripts run unchanged.
- **Image and audio provider routing.** Route `/v1/images/generations` and `/v1/audio/*` through `model_list` like chat completions, so they reach Azure, Bedrock, Vertex AI or a self-hosted server; today they go straight to OpenAI with `OPENAI_API_KEY`.
- **Python and Node bindings.** Make `ultrallm-python` and `ultrallm-node` compile against the current provider layer ([#2](https://github.com/goodput-dev/ultrallm/issues/2)); in Python, honour `api_base` in `completion()` and strip provider prefixes such as `openai/` before calling the upstream ([#7](https://github.com/goodput-dev/ultrallm/issues/7)).

## Observability

- **OTLP trace exporter.** Export a span per request (model, deployment, tokens, cost, latency, outcome) over OTLP, so traces land in LMStore or any OpenTelemetry backend. The `tracing-opentelemetry` dependency is kept or dropped as part of this work ([#4](https://github.com/goodput-dev/ultrallm/issues/4)).

## Trust

- **Audit receipt signature check.** `GET /admin/audit/verify` checks the hash chain today; it will also verify each receipt's Ed25519 signature against the key registry, with an offline CLI verifier for exported chains.

## Maintenance

- **Dependency upgrades.** The deferred major-version bumps (redis, tower-http, thiserror, hf-hub, pyo3, napi and others) ([#1](https://github.com/goodput-dev/ultrallm/issues/1)).
- **Unused dependencies.** Remove `samael` and `zip`, which also drops the `libxmlsec1-dev` build requirement ([#4](https://github.com/goodput-dev/ultrallm/issues/4)).
