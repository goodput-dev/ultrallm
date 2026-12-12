<div align="center">

# ultrallm

**Put every LLM provider behind one OpenAI-compatible gateway, in a single Rust binary, with virtual keys, budgets and a config file you already know from LiteLLM.**

[![CI](https://github.com/goodput-dev/ultrallm/actions/workflows/ci.yml/badge.svg)](https://github.com/goodput-dev/ultrallm/actions/workflows/ci.yml)
[![Licence: MIT + BSL-1.1](https://img.shields.io/badge/licence-MIT%20%2B%20BSL--1.1-blue.svg)](LICENSING.md)
[![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/goodput-dev/ultrallm/badge)](https://scorecard.dev/viewer/?uri=github.com/goodput-dev/ultrallm)
[![Docs](https://img.shields.io/badge/docs-ultrallm.goodput.dev-c6ef3a.svg)](https://ultrallm.goodput.dev)

[Website](https://ultrallm.goodput.dev) · [Docs](docs/README.md) · [Install](#install) · [Quickstart](#quickstart-in-60-seconds) · [Part of Goodput OSS](https://github.com/goodput-dev)

</div>

<p align="center">
  <img src="docs/assets/hero.png" alt="Terminal: ultrallm server starts with a config whose model_list points at simllm, applies its SQLite migrations, starts Prometheus metrics and listens on port 59400 with 2 models configured and JWT auth enabled; a curl chat completion for gpt-4o-mini through the gateway returns the model and usage (12 prompt, 12 completion, 24 total tokens); the gateway log line shows the request routed to the gpt-4o-mini deployment at the simllm base URL on the first attempt in about 116 ms" width="860">
</p>

ultrallm is an open-source alternative to LiteLLM's proxy. Point any OpenAI client at it, keep your `model_list` config, and get one place to issue keys, cap spend and see every request, without a Python dependency tree in production.

ultrallm is early: v0.1.0 is the first release. This README lists only what works today; [Known limitations](#known-limitations) and the [roadmap](ROADMAP.md) cover the rest.

## Why ultrallm

- **Swap the base URL, keep your clients.** The official OpenAI SDKs work unchanged against `/v1/chat/completions` (plain and streaming), `/v1/embeddings` and `/v1/models`.
- **Bring your LiteLLM config.** `model_list` / `litellm_params` / `general_settings` / `router_settings` load as written, with `${ENV}` substitution; the [migration guide](docs/LITELLM_MIGRATION.md) lists the few keys that differ.
- **Give every team its own key and spending cap.** Users, API keys with permissions and per-key request-rate limits, and daily, weekly, monthly or total budgets that refuse requests with `BUDGET_EXCEEDED`.
- **Catch insecure settings before you deploy.** `ultrallm doctor` checks secrets, TLS, CORS and private-address `api_base` values and exits non-zero on any failure, so it can gate CI; config loading refuses short or placeholder secrets.
- **One binary to run and audit.** A single Rust binary with SQLite or PostgreSQL; an `--offline` mode that refuses to start if the config would send data to cloud callbacks, bucket logging or cloud secret managers.

## Install

```bash
curl -fsSL https://raw.githubusercontent.com/goodput-dev/ultrallm/main/install.sh | sh
```

The script detects your OS and CPU, downloads the matching archive from the [latest release](https://github.com/goodput-dev/ultrallm/releases/latest), checks its SHA-256 and installs `ultrallm` to `~/.local/bin` (set `INSTALL_DIR` to change it, or `ULTRALLM_VERSION=v0.1.0` to pin a version). On Linux it installs the static musl build by default. That build has no SAML SSO or local embeddings; `ULTRALLM_LIBC=gnu` installs the full build, which needs `libxmlsec1-openssl`.

Other ways to install:

| Method | Command |
|--------|---------|
| Homebrew (macOS, Linux) | `brew install goodput-dev/tap/ultrallm` |
| Docker (amd64, arm64; full build) | `docker pull ghcr.io/goodput-dev/ultrallm:latest` |
| Release archives | [GitHub Releases](https://github.com/goodput-dev/ultrallm/releases): Linux x86_64/aarch64 (gnu and musl), macOS arm64/x86_64, each with a `.sha256`, cosign signatures and an SBOM |
| From source | `cargo install --locked --git https://github.com/goodput-dev/ultrallm ultrallm` (Debian/Ubuntu: `apt-get install libxmlsec1-dev pkg-config clang libclang-dev` first) |

ultrallm isn't on crates.io, PyPI or npm yet.

## Quickstart in 60 seconds

Install the binary as above (or build a checkout with `cargo build --release` and use `./target/release/ultrallm`).

Try it offline with [simllm](https://github.com/goodput-dev/simllm) as the upstream, so you need no provider key. In another terminal, from a simllm checkout: `cargo build --release --bins && ./target/release/simllm serve --config examples/demo/simllm.yaml` (it listens on `:8080`). Then:

```bash
cat > config.yaml <<'EOF'
model_list:
  - model_name: gpt-4o-mini
    litellm_params:
      model: openai/gpt-4o-mini
      api_base: http://localhost:8080/v1   # simllm; drop this line to use OpenAI itself
      api_key: ${OPENAI_API_KEY}

general_settings:
  master_key: ${MASTER_KEY}
EOF

export OPENAI_API_KEY=sk-anything MASTER_KEY="sk-$(openssl rand -hex 24)" JWT_SECRET="$(openssl rand -hex 32)"
RUST_LOG=info ultrallm server --config config.yaml     # listens on 0.0.0.0:4000
```

```bash
curl -s localhost:4000/v1/chat/completions -H "Authorization: Bearer $MASTER_KEY" \
  -H "Content-Type: application/json" \
  -d '{"model":"gpt-4o-mini","messages":[{"role":"user","content":"Hello"}]}'
```

Any OpenAI SDK works the same way, streaming included:

```python
import os
from openai import OpenAI
client = OpenAI(base_url="http://localhost:4000/v1", api_key=os.environ["MASTER_KEY"])
client.chat.completions.create(model="gpt-4o-mini", messages=[{"role": "user", "content": "Hello"}])
```

<p align="center">
  <img src="docs/assets/chat-streaming.png" alt="Terminal: a curl chat completion through ultrallm returns the gpt-4o-mini model, the generated content and token usage (14 prompt, 16 completion); the same request with stream true returns server-sent events: a role chunk, one content delta per word, a finish_reason length chunk, a usage chunk and data: [DONE]" width="860">
</p>

Without a `database` section the gateway uses an in-memory SQLite database; set `database: {db_type: sqlite, url: "sqlite://ultrallm.db?mode=rwc"}` or a PostgreSQL URL to keep keys and logs, and keep `JWT_SECRET` stable across restarts (API keys are hashed with a secret derived from it). Before you deploy, run the hardening check against the same config:

```bash
ultrallm doctor --config config.yaml
```

<p align="center">
  <img src="docs/assets/doctor.png" alt="Terminal: ultrallm doctor passes the JWT_SECRET and MASTER_KEY checks and the CORS check, warns that TLS is not configured and that both models' api_base reach the loopback address 127.0.0.1 (an SSRF risk), reports audit lineage disabled and offline and FIPS off, and ends with 0 failures and 3 warnings and exit code 0" width="760">
</p>

The full startup log, health check and model list are in [`docs/assets/server.png`](docs/assets/server.png).

### A virtual key with a budget

Create a user and a key with the admin API, attach a daily budget to the key with `/admin/budgets`, and the gateway refuses a request once its estimated cost would take the key over budget:

<p align="center">
  <img src="docs/assets/virtual-keys.png" alt="Terminal: curl creates a user and an API key named search-team with the chat_completions permission, then a daily budget of $0.00024 for that key; seven chat completions with the key follow: five succeed with 17 tokens each and the last two return the error code BUDGET_EXCEEDED; listing budgets shows the limit and a current spend of $0.000024" width="860">
</p>

The flow, with every request body, is in [`scripts/screenshots/keys.sh`](scripts/screenshots/keys.sh). The refusal is based on a pre-request estimate, not on per-model prices, and a key's own `max_budget` field is not enforced yet ([#6](https://github.com/goodput-dev/ultrallm/issues/6)); see [docs/VIRTUAL_KEYS.md](docs/VIRTUAL_KEYS.md).

### Admin UI

A Vue admin UI lives in [`ui/`](ui/): dashboard, users, API keys, budgets, request logs with message content, webhooks and a playground. Run it against a gateway with `cd ui && npm ci && npm run dev`; it proxies `/api` to `localhost:4000`. Log in with a user created with `is_admin: true`.

<p align="center">
  <img src="docs/assets/ui-logs.png" alt="ultrallm admin UI, Request Logs page: a table of recent gpt-4o-mini requests through the gateway with time, model, provider (OpenAI), input and output tokens, cost, latency and status, with search and status and provider filters" width="860">
</p>

<p align="center">
  <img src="docs/assets/ui-dashboard.png" alt="ultrallm admin UI dashboard: metric cards for total spend ($0.00), 28 requests, 3.1K tokens, 100% success rate, 4 active users and 3 active API keys" width="420">
  <img src="docs/assets/ui-playground.png" alt="ultrallm admin UI, Model Playground: GPT-4o Mini selected, a user message asking for a one-line status update and the reply generated by simllm through the gateway" width="420">
</p>

<p align="center">
  <img src="docs/assets/ui-keys.png" alt="ultrallm admin UI, API Keys page: three active keys (analytics-prod, support-prod, search-prod) with the chat_completions permission, masked key values, no expiry, $0.00 spend and last-used dates, and a Create API Key button" width="420">
</p>

### Audit lineage (enterprise build)

Built with `--features full,enterprise` and a licence token granting `audit`, the gateway appends each successful non-streaming chat completion to a hash chain of Ed25519-signed records. `GET /admin/audit/verify` walks the chain, so a record altered in the database shows up as a break:

<p align="center">
  <img src="docs/assets/audit-verify.png" alt="Terminal: the ultrallm enterprise build logs that audit lineage is enabled with a signing key id; three chat completions are sent; GET /admin/audit/verify returns ok true with length 3; one stored record is altered directly in SQLite; the next verify returns ok false, broken_at 2, reason payload_hash mismatch at index 1" width="860">
</p>

The endpoint checks the hash chain, not yet the signatures; [`scripts/screenshots/audit.sh`](scripts/screenshots/audit.sh) shows the licence and key setup, and [docs/AUDIT_LINEAGE.md](docs/AUDIT_LINEAGE.md) the details.

## Features

Everything here is in the default build and was checked against the code. Items marked *verified* were exercised end to end for this README; the rest are implemented and covered by the linked docs.

| Area | What you get |
|---|---|
| **API** | OpenAI-compatible `/v1/chat/completions` with SSE streaming (*verified*), `/v1/completions`, `/v1/embeddings`, `/v1/rerank`, `/v1/moderations`, `/v1/models` (*verified*), `/v1/files` and `/v1/batches`; `/v1/images/generations` and `/v1/audio/*` forward to OpenAI only; optional Swagger UI and ReDoc |
| **Providers** | About 50 provider integrations (OpenAI, Anthropic, Azure OpenAI, Bedrock, Vertex AI, Google AI Studio, Cohere, Mistral, Groq, Ollama, vLLM, OpenRouter, watsonx, ...); any OpenAI-compatible server through `api_base` (*verified* with simllm) |
| **Routing** | simple, shuffle, round-robin, lowest-cost and adaptive strategies (LiteLLM's strategy names are accepted as aliases); retries, a global fallback list and a per-deployment circuit breaker ([docs/ROUTING_SYSTEM.md](docs/ROUTING_SYSTEM.md)) |
| **Governance** | users, API keys with permissions, expiry and per-key RPM limits; budgets per key, user or globally through `/admin/budgets` (*verified*); organisations and teams; OIDC and SAML SSO endpoints ([docs/VIRTUAL_KEYS.md](docs/VIRTUAL_KEYS.md)) |
| **Logging and cost** | every chat request logged with tokens, cost, latency and message content, browsable in the admin UI (*verified*); cost from a compiled-in price table |
| **Caching** | exact-match response cache for non-streaming chat completions, in memory, Redis or on disk ([docs/CACHING.md](docs/CACHING.md)) |
| **Guardrails** | built-in PII, prompt-injection, toxicity and length checks on chat input, on by default ([docs/GUARDRAILS.md](docs/GUARDRAILS.md)) |
| **Observability** | Prometheus `/metrics` for HTTP requests; Langfuse, Datadog and Sentry callbacks; webhooks; feedback and episode API ([docs/TELEMETRY.md](docs/TELEMETRY.md)) |
| **Extensibility** | Rhai plugins with request-lifecycle hooks ([docs/PLUGIN_SYSTEM.md](docs/PLUGIN_SYSTEM.md)); an `embedded` feature that exposes the providers and OpenAI, Anthropic and Responses endpoints as an axum `Router` for your own program |
| **Trust** | `ultrallm doctor` (*verified*); `--offline` egress guard ([docs/AIRGAP.md](docs/AIRGAP.md)); release archives and images signed with cosign, with a CycloneDX SBOM and build provenance ([docs/PROVENANCE.md](docs/PROVENANCE.md)); restrictive CORS and security headers by default |
| **Enterprise build (BSL-1.1)** | hash-chained, Ed25519-signed audit records for chat completions, checked with `GET /admin/audit/verify` ([docs/AUDIT_LINEAGE.md](docs/AUDIT_LINEAGE.md)); a FIPS build via aws-lc-rs with `--fips` failing closed on a non-FIPS binary ([docs/FIPS.md](docs/FIPS.md)) |

## Known limitations

These are open bugs in features listed above. They are fixed before new features; see the [roadmap](ROADMAP.md).

- **OpenAI(-compatible) deployments always receive `gpt-4o-mini` upstream**, whatever the deployment's `model` says ([#5](https://github.com/goodput-dev/ultrallm/issues/5)). The captures above request `gpt-4o-mini`, so they are unaffected.
- **Spend:** a key's own `max_budget` is not enforced, `/spend/*` and the UI's spend charts are empty, and pre-request estimates use flat rates ([#6](https://github.com/goodput-dev/ultrallm/issues/6)). Budgets created through `/admin/budgets` are enforced.
- **The built-in guardrails can't be turned off or configured** and block some ordinary prompts ([#15](https://github.com/goodput-dev/ultrallm/issues/15)).
- **Server gaps** ([#8](https://github.com/goodput-dev/ultrallm/issues/8)): `/v1/messages` and `/v1/responses` exist only in the embeddable library; the admin UI's Models and Cache pages call endpoints that don't exist; the master key can't create organisations or teams; `npm run build` in `ui/` fails type checking (`npx vite build` works); non-default Cargo feature sets don't compile; `doctor` doesn't flag `localhost` in `api_base`.
- **Bindings:** the Python and Node bindings in [`ultrallm-python/`](ultrallm-python/) and [`ultrallm-node/`](ultrallm-node/) don't compile against the current crate ([#2](https://github.com/goodput-dev/ultrallm/issues/2), [#7](https://github.com/goodput-dev/ultrallm/issues/7)).
- **Feedback API** list filters are ignored ([#3](https://github.com/goodput-dev/ultrallm/issues/3)).

## LiteLLM compatibility

What has been checked against this repository, and nothing more:

- **Config:** `model_list` entries with `model_name` and `litellm_params` (`model: provider/name`, `api_base`, `api_key`, `${ENV}`), `general_settings.master_key` and `router_settings.routing_strategy` load unchanged. `router_settings.fallbacks` takes a flat list rather than LiteLLM's list of maps.
- **Clients:** chat completions (plain and streaming) and `/v1/models` work through the official `openai` Python SDK by changing only `base_url` and `api_key`.
- **Admin paths:** LiteLLM-style `/key/*`, `/user/*`, `/health/liveliness`, `/health/readiness` and `/cache/ping` are served, but with ultrallm's request bodies, not LiteLLM's.

Field-by-field notes are in [docs/LITELLM_MIGRATION.md](docs/LITELLM_MIGRATION.md), and a row-by-row comparison with LiteLLM is in [docs/LITELLM_PARITY.md](docs/LITELLM_PARITY.md); the remaining parity work (published packages, the full model cost map, an OTLP exporter, per-key TPM limits, the rest of the admin paths, image and audio routing) is on the [roadmap](ROADMAP.md).

## How it fits

ultrallm is part of Goodput OSS. Each tool stands on its own; they work best together.

| tool | what it does | site |
|---|---|---|
| **ultrallm** (this repo) | Put every LLM provider behind one OpenAI-compatible gateway, with virtual keys, budgets and a LiteLLM-style config. | [ultrallm.goodput.dev](https://ultrallm.goodput.dev) |
| **[LMStore](https://github.com/goodput-dev/lmstore)** | See what your models actually did: store every trace over OTLP and query it with **LMQL**, a query language built for LLM traces. | [lmstore.goodput.dev](https://lmstore.goodput.dev) |
| **[simllm](https://github.com/goodput-dev/simllm)** | Test your LLM stack without paying for tokens: a synthetic provider with realistic streaming, latency, refusals and errors, fully offline. | [simllm.goodput.dev](https://simllm.goodput.dev) |
| **[lmdistill](https://github.com/goodput-dev/lmdistill)** | Research automated distillation end to end: find the workloads worth distilling, generate data from a teacher, train a student and check it before it ships. | [lmdistill.goodput.dev](https://lmdistill.goodput.dev) |
| **[route-switch](https://github.com/goodput-dev/route-switch)** | Route across providers and let prompts improve themselves: an OpenAI-compatible router with MIPROv2 prompt optimisation and per-route analytics. | [route-switch.goodput.dev](https://route-switch.goodput.dev) |
| **[goodput](https://github.com/goodput-dev/goodput)** | Drive Goodput from your terminal or scripts: workloads, receipts, guards, estimates and chat. | [docs.goodput.dev](https://docs.goodput.dev) |

ultrallm sits in front of your providers; simllm stands in for them in tests (every capture in this README uses it); LMStore is the planned destination for ultrallm's OTLP traces ([roadmap](ROADMAP.md)).

## Docs and configuration

- **Index:** [docs/README.md](docs/README.md).
- **Getting started:** [quickstart](docs/QUICKSTART.md), [LiteLLM migration](docs/LITELLM_MIGRATION.md), example configs in [`examples/`](examples/).
- **Deploy:** [`Dockerfile`](Dockerfile), [`docker-compose.yml`](docker-compose.yml), [Kubernetes manifests](deployment/kubernetes/README.md) and Grafana and Prometheus configs in [`deployment/`](deployment/). No container image is published yet; build it locally.

README captures are real runs against simllm, regenerated with `make screenshots` ([`scripts/screenshots/`](scripts/screenshots/)).

## Contributing, security, licence

Contributions are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md), the [Code of Conduct](CODE_OF_CONDUCT.md) and the [roadmap](ROADMAP.md). `cargo fmt`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` must pass. Report vulnerabilities privately as described in [SECURITY.md](SECURITY.md), not in public issues.

© Goodput. The core is [MIT](LICENSE); the components under `src/enterprise/` are [BSL-1.1](LICENSE-BSL), source-available and converting to Apache-2.0. See [LICENSING.md](LICENSING.md).
