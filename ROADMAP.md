# Roadmap

Open work for ultrallm, grouped by area. There are no dates: items land when they are ready, and each one links to its open tracking issue. Released features are in the [changelog](CHANGELOG.md); the [README](README.md#known-limitations) lists their known limitations.

To propose an item or pick one up, open an issue or comment on the linked one.

## Correctness fixes first

These are bugs in features that already exist. They come before new features.

- **Spend analytics.** Record requests to the spend tracker so the analytics and admin UI's spend charts fill in ([#6](https://github.com/goodput-dev/ultrallm/issues/6)).
- **Feedback API filters.** Bind the `inference_id`, `episode_id` and `metric_name` filters in `GET /v1/feedback` ([#3](https://github.com/goodput-dev/ultrallm/issues/3)).
- **Server gaps** ([#8](https://github.com/goodput-dev/ultrallm/issues/8)): the admin UI's calls to `/admin/models` and `/admin/cache/stats`; a clean `npm run build` for the UI; non-default Cargo feature sets that compile; `doctor` flagging `localhost` in `api_base`.
- **Routing and cache.** The unfixed items in [#16](https://github.com/goodput-dev/ultrallm/issues/16), such as the `semantic` strategy falling back to `adaptive`.
- **Admin API, budgets, metrics and callbacks.** The unfixed items in [#17](https://github.com/goodput-dev/ultrallm/issues/17), such as starting the LangSmith callback.
- **Plugins.** Manifests that load, hooks that can modify and abort requests, and working cache, metric and HTTP functions ([#18](https://github.com/goodput-dev/ultrallm/issues/18)).
- **Trust features.** Honour `security.audit.*` and address the remaining licence, FIPS, offline and `verify` gaps ([#19](https://github.com/goodput-dev/ultrallm/issues/19)).
- **Batch cancellation.** Stop the worker when a running batch is cancelled ([#62](https://github.com/goodput-dev/ultrallm/issues/62)).
- **Moderations.** Make `/v1/moderations` report configured guardrail violations ([#63](https://github.com/goodput-dev/ultrallm/issues/63)).
- **Health and config.** Require admin credentials for detailed health routes ([#64](https://github.com/goodput-dev/ultrallm/issues/64)); exempt probes from rate limits and flag ignored config sections ([#69](https://github.com/goodput-dev/ultrallm/issues/69)).

## LiteLLM parity

- **Registry publishing.** A crate on crates.io, `ultrallm` on PyPI and `@ultrallm/node` on npm ([#65](https://github.com/goodput-dev/ultrallm/issues/65)).
- **Remaining admin APIs.** `/spend/logs`, `/key/regenerate`, and spend attribution to tags and end-users ([#47](https://github.com/goodput-dev/ultrallm/issues/47)).
- **Router controls.** Apply `allowed_fails_policy`, enforce `stream_timeout` throughout a stream, and accept request tags for tag-based routing ([#46](https://github.com/goodput-dev/ultrallm/issues/46)).
- **Shared state across replicas.** Share router, rate-limit and budget-window state through Redis ([#45](https://github.com/goodput-dev/ultrallm/issues/45)).
- **Media accounting and providers.** Record image and audio spend and request logs, record rerank spend, and add more media providers ([#61](https://github.com/goodput-dev/ultrallm/issues/61)).
- **Python binding.** Honour `api_base` in `completion()` ([#7](https://github.com/goodput-dev/ultrallm/issues/7)).

## Observability

- **Request logs.** Log streamed and failed chat requests and apply `/admin/logs` filters ([#59](https://github.com/goodput-dev/ultrallm/issues/59)).
- **Webhooks.** Persist registrations, fire the missing events, and use the documented event names in headers ([#60](https://github.com/goodput-dev/ultrallm/issues/60)).
- **OTLP metrics.** Export metrics when `metrics.backend: opentelemetry` is set ([#83](https://github.com/goodput-dev/ultrallm/issues/83)).

## Trust

- **Audit receipt signature check.** Verify each receipt's Ed25519 signature against the key registry in `GET /admin/audit/verify`, with an offline CLI verifier for exported chains ([#19](https://github.com/goodput-dev/ultrallm/issues/19)).

## Maintenance

- **Dependency upgrades.** The remaining major-version bumps ([#1](https://github.com/goodput-dev/ultrallm/issues/1)).
- **Unused dependencies.** Remove the unused `tracing-opentelemetry` dependency ([#4](https://github.com/goodput-dev/ultrallm/issues/4)).
