# Changelog

All notable changes to UltraLLM will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- **Semantic auto-routing.** A `model_list` entry with `model: auto_router/<name>` (LiteLLM's
  semantic auto-router config) turns its `model_name`, for example `auto`, into a router
  alias. Each request is matched to the route with the most similar utterance, using a
  configured embedding deployment; requests below the threshold go to
  `auto_router_default_model`. ultrallm adds ordered `models` pools per route (primary,
  then fallbacks), `when` metadata conditions (the `ConditionalStrategy`, now selectable
  from config), and the `x-ultrallm-route`, `x-ultrallm-route-method` and
  `x-ultrallm-route-score` response headers and matching OTel attributes (#93).
- **Request tags.** Clients send tags in `tags`, `metadata.tags`, `x-litellm-tags` or
  `x-ultrallm-tags`. With `enable_tag_filtering` they choose deployments with LiteLLM's
  semantics: plain, `&required` and `!excluded` tags, the `default` pool, and
  `tag_filtering_match_any` (#92).
- **Session affinity.** `X-Model-Affinity` (or `X-Session-Id`) pins a session to the first
  deployment that served it, for `session_ttl_seconds` since last use. With
  `route_on_user_only`, a new user turn is routed afresh but a tool loop never is. A failed
  pin falls back and re-pins. The `x-ultrallm-affinity` header reports `new`, `pinned` or
  `repicked`. Pins are in memory per process (#94).

### Changed
- With `enable_tag_filtering`, untagged requests go to the `default`-tagged deployments
  when there are any, and a request whose tags match nothing (and no `default` pool) gets
  `429 no_deployments_with_tag_routing` instead of being sent to any deployment, as in
  LiteLLM.
- `docs/ROUTING_SYSTEM.md` and `docs/SEMANTIC_ROUTING.md` describe the current router;
  `examples/semantic_routing_config.yaml`, which configured an unused component, is
  replaced by `examples/auto_router_config.yaml`.

## [0.2.1] - 2026-12-13

### Fixed
- **Batches:** each line of a batch runs as the API key (or user) that submitted the batch,
  so its model allow-list, budget and rate limits apply. A line must be a `POST` to the
  batch's own endpoint; other lines fail without being sent. Before, lines ran with the
  master key at any gateway URL (#66).
- **Webhooks:** signing secrets and credential headers are masked when webhooks are read
  back (`has_secret` says whether one is set). An update that omits the secret, or sends
  back the masked value, keeps the stored secret (#58).
- **Health:** `/health` reports `uptime_seconds` since startup and a readable `uptime`.
  The admin UI's Health page shows the uptime instead of `NaN`, and the database state
  from `/ready` (#57).
- **Metrics:** Prometheus label values are matched to their label names, so HTTP metrics
  no longer swap `method`, `path` and `status` values (#67).
- **Routing:** a non-streaming request returns `429 rate_limit_exceeded` instead of `500`
  when no deployment of the model can take it (#68).
- **Spend:** streamed responses are priced by the deployment that served them, not the
  model alias (#56).

### Tests
- A regression test pins the v0.2.0 fix for early `BUDGET_EXCEEDED` refusals from the
  flat-rate cost estimate (#70).

## [0.2.0] - 2026-12-13

LiteLLM parity release. The row-by-row status is in `docs/LITELLM_PARITY.md`.

### Added
- **LiteLLM config, unchanged:** `os.environ/` (an unset variable becomes null),
  `environment_variables`, `include`, `litellm_settings`, `router_settings` and
  LiteLLM-format `fallbacks`, `default_fallbacks`, context-window and content-policy
  fallbacks, `retry_policy` and `model_group_alias` (including hidden aliases). Keys
  ultrallm doesn't act on are named in a startup warning (#26).
- **Router with LiteLLM semantics:** `simple-shuffle` weighted by weight, rpm or tpm;
  `least-busy`; usage-based and latency-based routing; per-deployment `rpm`/`tpm` and
  `order`; wildcard deployments; cooldowns with `allowed_fails` and `cooldown_time`;
  retries chosen by error kind (#29).
- **Providers:**
  - deployment settings and LiteLLM's provider environment variables (#28);
  - Bedrock Converse and ConverseStream with SigV4 or Bedrock API keys; Azure OpenAI;
    Cohere v2; native Ollama; Gemini (#31);
  - Vertex AI with service-account and authorized-user credentials (#34);
  - images and audio routed through `model_list` (#37);
  - embeddings and rerank forward every parameter; Voyage, Jina and Together rerank;
    `/rerank` and `/v2/rerank` (#38).
- **Model cost map:** LiteLLM's `model_prices_and_context_window.json` (MIT) is built in,
  with a sync script and per-deployment overrides. Also `/model/info`, `/v1/model/info`
  and `/model_group/info` (#30).
- **Governance:** enforced budgets with `budget_duration`; TPM, RPM, parallel-request and
  per-model limits; model allow-lists on keys, teams, organisations and users;
  `x-ratelimit-*` headers; LiteLLM's `/key/*`, `/team/*`, `/organization/*`, `/user/*`
  and `/spend/*` APIs behind admin auth (#27).
- **Guardrails:** LiteLLM's `guardrails:` config with `pre_call`, `during_call`,
  `post_call` and `logging_only`. Built-in PII, prompt-injection, length, regex and
  JSON-schema checks; Presidio, Lakera, OpenAI moderation and Azure content safety;
  `/guardrails/list` (#32).
- **Caching:** `litellm_settings.cache` / `cache_params` (local, Redis, S3, disk,
  Redis and Qdrant semantic); streaming hits; per-request cache controls; working
  `/cache/delete` (#39).
- **Callbacks:**
  - `success_callback` / `failure_callback` with an OTLP/HTTP exporter (GenAI semantic
    conventions), Langfuse, an LMStore preset and LiteLLM-named Prometheus metrics (#35).
- **APIs:** `/v1/responses` and `/v1/messages` on the server, streaming included (#33).
  Provider pass-through routes, and custom `pass_through_endpoints` at their configured
  path (#36).
- **Tests:** provider conformance in CI against simllm (#52, #53).

### Changed
- Upstream HTTP statuses are passed through in the OpenAI error shape, and timeouts
  return 408 (#28, #50).
- There is no default per-key rate limit (v0.1.0 applied 60 RPM).
- Guardrails don't run unless configured, and an unknown guardrail type stops startup.
- A cache misconfiguration stops startup. `REDIS_URL` no longer turns caching on.

### Fixed
- OpenAI deployments sent `gpt-4o-mini` upstream whatever their model was (#5).
- Key budgets were never enforced; pre-request estimates used a flat rate (#6).
- Built-in guardrails blocked ordinary prompts and could not be turned off (#15).
- Postgres migrations failed: multi-statement SQL now runs as raw SQL, and the
  repositories cast to enum types the schema never created.
- The Python and Node bindings build again (#2).

## [0.1.0] - 2026-12-12

### Changed
- The LiteLLM-compatible `/key/*`, `/user/*` and `/cache/delete` routes now require admin
  credentials, like their `/admin/*` equivalents. `POST /user/new` creates a user as an admin
  (same body as `POST /admin/users`) instead of acting as self-registration.
- Feedback and episode writes require credentials; non-admin callers can only modify their own
  episodes. Reading feedback (`GET /v1/feedback*`) requires admin credentials.

### Added
- **Trust Edition (Phase 0)** — the Day-2 trust layer that makes UltraLLM provable, not just fast:
  - **Tamper-evident audit lineage** (enterprise): append-only, hash-chained, Ed25519-signed
    request receipts; `GET /admin/audit/verify` chain-integrity endpoint. See `docs/AUDIT_LINEAGE.md`.
  - **Supply-chain provenance**: cosign-signed binaries + images, CycloneDX SBOM, SLSA build
    attestation, Rekor transparency log; `ultrallm verify` command. See `docs/PROVENANCE.md`.
  - **FIPS-140-3 mode** via the `fips` feature (aws-lc-rs validated module) + `--fips` (fail-closed).
    See `docs/FIPS.md`.
  - **Air-gapped operation**: `--offline` egress guard (fail-closed) + `Dockerfile.distroless`,
    no phone-home. See `docs/AIRGAP.md`.
  - **`ultrallm doctor`** secure-by-default hardening check (weak secrets, TLS, CORS, SSRF). See `docs/HARDENING.md`.
  - **Open-core boundary**: BSL-1.1-licensed `src/enterprise/` module + offline Ed25519 license; MIT core. See `LICENSING.md`.
- Initial release of UltraLLM
- Full LiteLLM configuration file compatibility (YAML/JSON)
- Multi-provider support (OpenAI, Anthropic)
- Load balancing with weighted and random routing strategies
- Response caching with TTL and size limits
- Per-model rate limiting
- Authentication with master key support
- Retry logic with exponential backoff
- Comprehensive metrics collection
- OpenAI-compatible API endpoints
- Docker support
- CLI argument parsing
- Health check endpoints
- Connection pooling for improved performance
- Async request handling for high concurrency

### Changed
- None

### Deprecated
- None

### Removed
- None

### Fixed
- None

### Security
- Releases are now cryptographically signed (cosign/keyless), recorded in the Rekor
  transparency log, ship a CycloneDX SBOM, and carry a SLSA build-provenance attestation.
- Secure-by-default audit via `ultrallm doctor`; SSRF detection on provider `api_base`.
- FIPS-140-3 validated crypto provider available via the `fips` build.

## Pre-release history

### Added
- Initial release of UltraLLM