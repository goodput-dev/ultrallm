<div align="center">

# ultrallm

**Run every LLM provider behind one gateway your security team will approve: OpenAI-compatible, with virtual keys, budgets, guardrails, a tamper-evident audit trail and signed builds, in a single Rust binary.**

[![CI](https://github.com/goodput-dev/ultrallm/actions/workflows/ci.yml/badge.svg)](https://github.com/goodput-dev/ultrallm/actions/workflows/ci.yml)
[![Licence: MIT + BSL-1.1](https://img.shields.io/badge/licence-MIT%20%2B%20BSL--1.1-blue.svg)](LICENSING.md)
[![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/goodput-dev/ultrallm/badge)](https://scorecard.dev/viewer/?uri=github.com/goodput-dev/ultrallm)
[![Docs](https://img.shields.io/badge/docs-ultrallm.goodput.dev-c6ef3a.svg)](https://ultrallm.goodput.dev)

[Website](https://ultrallm.goodput.dev) · [Docs](https://ultrallm.goodput.dev/docs/) · [Quickstart](#quickstart-in-60-seconds) · [Part of Goodput OSS](https://github.com/goodput-dev)

</div>

<p align="center">
  <img src="docs/assets/hero.png" alt="Terminal: ultrallm server starts with a config whose model_list points at simllm, applies its SQLite migrations, starts Prometheus metrics and listens on port 59400 with 2 models configured and JWT auth enabled; a curl chat completion for gpt-4o-mini through the gateway returns the model and usage (12 prompt, 12 completion, 24 total tokens); the gateway log line shows the request routed to the gpt-4o-mini deployment at the simllm base URL on the first attempt in about 120 ms" width="860">
</p>

ultrallm is an open-source alternative to LiteLLM's proxy. Point any OpenAI client at it, keep your LiteLLM-style `model_list` config, and get one place to issue keys, cap spend, filter prompts and record who asked what, without installing a Python dependency tree into production.

## Why ultrallm

- **Ship a gateway your security team will approve:** one binary with no interpreter or package tree to compromise; the release workflow signs every artifact with cosign and publishes a CycloneDX SBOM and SLSA provenance, and `ultrallm verify` prints the commands to check them.
- **Give every team its own key and spending cap:** virtual keys, users, teams and budgets are in the free core; once a key's budget would be exceeded, its requests are refused with `BUDGET_EXCEEDED`.
- **Keep your existing clients and config:** OpenAI SDKs work by changing the base URL, and `model_list` / `litellm_params` / `general_settings` configs load as they are.
- **Catch insecure settings before you deploy:** `ultrallm doctor` checks secrets, TLS, CORS and SSRF-prone `api_base` values and exits non-zero on any failure, so it can gate CI.
- **Answer the auditor:** run air-gapped with `--offline`, which refuses to start if the config would send data out (cloud callbacks, bucket logging, cloud secrets); the enterprise edition adds a hash-chained, Ed25519-signed receipt for every request and a FIPS 140-3 build.

## Quickstart in 60 seconds

Build from source (Rust stable; on Debian or Ubuntu first `apt-get install libxmlsec1-dev pkg-config clang libclang-dev`):

```bash
git clone https://github.com/goodput-dev/ultrallm && cd ultrallm
cargo build --release
```

Try it offline with [simllm](https://github.com/goodput-dev/simllm) as the upstream, so you need no provider key. In another terminal, from a simllm checkout: `cargo build --release --bins && ./target/release/simllm serve --config examples/demo/simllm.yaml` (listens on `:8080`). Then:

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
./target/release/ultrallm server --config config.yaml          # listens on 0.0.0.0:4000
```

```bash
curl -s localhost:4000/v1/chat/completions -H "Authorization: Bearer $MASTER_KEY" \
  -H "Content-Type: application/json" \
  -d '{"model":"gpt-4o-mini","messages":[{"role":"user","content":"Hello"}]}'
```

Any OpenAI SDK works the same way:

```python
import os
from openai import OpenAI
client = OpenAI(base_url="http://localhost:4000/v1", api_key=os.environ["MASTER_KEY"])
client.chat.completions.create(model="gpt-4o-mini", messages=[{"role": "user", "content": "Hello"}])
```

Without a `database` section the gateway uses an in-memory SQLite database; set `database: {db_type: sqlite, url: "sqlite://ultrallm.db?mode=rwc"}` or a PostgreSQL URL to keep keys and logs. Before you deploy, run the hardening check against the same config:

```bash
./target/release/ultrallm doctor --config config.yaml
```

<p align="center">
  <img src="docs/assets/doctor.png" alt="Terminal: ultrallm doctor passes the JWT_SECRET and MASTER_KEY checks and the CORS check, warns that TLS is not configured and that both models' api_base reach a loopback address (an SSRF risk), reports audit lineage disabled and offline and FIPS off, and ends with 0 failures and 3 warnings and exit code 0" width="760">
</p>

### A virtual key with a budget

Create a user and a key with the admin API, attach a daily budget to the key, and the gateway refuses requests once the estimated cost of the next one would exceed what is left:

<p align="center">
  <img src="docs/assets/virtual-keys.png" alt="Terminal: curl creates a user and an API key named search-team with the chat_completions permission, then a daily budget of $0.00024 for that key; seven chat completions with the key follow: five succeed with 17 tokens each and the last two return the error code BUDGET_EXCEEDED; listing budgets shows the limit and a current spend of $0.000024" width="860">
</p>

The full flow, with every request body, is in [`scripts/screenshots/keys.sh`](scripts/screenshots/keys.sh). Keys carry permissions (`chat_completions`, `embeddings`, ...), optional expiry and model restrictions; see [docs/VIRTUAL_KEYS.md](docs/VIRTUAL_KEYS.md).

### Admin UI

A Vue admin UI lives in [`ui/`](ui/): dashboard, users, API keys, budgets, request logs with message content, organisations and teams, webhooks and a playground. Run it against a gateway with `cd ui && npm ci && npm run dev` (it proxies `/api` to `localhost:4000`).

<p align="center">
  <img src="docs/assets/ui-logs.png" alt="ultrallm admin UI, Request Logs page: a table of recent gpt-4o-mini requests through the gateway with time, model, provider (OpenAI), input and output tokens, cost, latency and status, with search and status and provider filters" width="860">
</p>

<p align="center">
  <img src="docs/assets/ui-keys.png" alt="ultrallm admin UI, API Keys page: three active keys (analytics-prod, support-prod, search-prod) with the chat_completions permission, masked key values, no expiry, spend and last-used dates, and a Create API Key button" width="420">
  <img src="docs/assets/ui-dashboard.png" alt="ultrallm admin UI dashboard: metric cards for total spend ($0.00, as 28 short gpt-4o-mini requests cost a fraction of a cent), 28 requests, 3.3K tokens, 100% success rate, 4 active users and 3 active API keys" width="420">
</p>

## Features

| Area | What you get |
|---|---|
| **API** | OpenAI-compatible `/v1/chat/completions` (with SSE streaming), `/v1/completions`, `/v1/embeddings`, `/v1/rerank`, `/v1/moderations`, `/v1/models`, `/v1/images/generations`, `/v1/audio/*`, `/v1/files`, `/v1/batches`; optional Swagger UI and ReDoc |
| **Providers** | 100+ providers: native integrations (OpenAI, Anthropic, Azure OpenAI, Bedrock, Vertex AI, Google AI Studio, Cohere, Mistral, Groq, Ollama, vLLM, OpenRouter, watsonx, ...) plus a family of OpenAI-compatible endpoints; any OpenAI-compatible server via `api_base` |
| **Routing** | simple shuffle, round-robin, weighted, least-busy, usage-based, lowest-latency, lowest-cost, adaptive and semantic (intent-based) strategies; retries, fallbacks, model aliases and health-based cooldown ([docs/ROUTING_SYSTEM.md](docs/ROUTING_SYSTEM.md)) |
| **Governance** | users, virtual keys with permissions, expiry and model restrictions; daily, weekly, monthly or total budgets per key, user, team or globally; organisations and teams; SSO over OIDC and SAML |
| **Cost** | per-request cost from a compiled-in price table, recorded with tokens and latency in the request log |
| **Caching** | in-memory, Redis, disk and S3 response caches; semantic cache over Redis or Qdrant with local ONNX embeddings ([docs/CACHING.md](docs/CACHING.md)) |
| **Guardrails** | built-in PII, prompt-injection, toxicity, regex, max-length and JSON-schema checks; Lakera, Azure Content Safety and OpenAI moderation ([docs/GUARDRAILS.md](docs/GUARDRAILS.md)) |
| **Observability** | Prometheus `/metrics`; callbacks to Langfuse, LangSmith, Datadog and Sentry; webhooks; S3 and GCS request logging; feedback and episode API ([docs/FEEDBACK_API.md](docs/FEEDBACK_API.md)) |
| **Extensibility** | Rhai plugins with request-lifecycle hooks ([docs/PLUGIN_SYSTEM.md](docs/PLUGIN_SYSTEM.md)); secrets from Vault, AWS, Azure, GCP, Kubernetes or env; an `embedded` feature that exposes the providers and endpoints as an axum `Router` for your own program |
| **Trust** | `ultrallm doctor` hardening check; `ultrallm verify`; signed, SBOM'd, SLSA-attested release pipeline ([docs/PROVENANCE.md](docs/PROVENANCE.md)); `--offline` egress guard and distroless image ([docs/AIRGAP.md](docs/AIRGAP.md)); restrictive CORS and security headers by default |
| **Enterprise (BSL-1.1)** | tamper-evident audit lineage with `GET /admin/audit/verify` ([docs/AUDIT_LINEAGE.md](docs/AUDIT_LINEAGE.md)); FIPS 140-3 build via aws-lc-rs, with `--fips` failing closed on a non-FIPS binary ([docs/FIPS.md](docs/FIPS.md)); offline licence |
| **Bindings** | Python ([`ultrallm-python`](ultrallm-python/), PyO3) and Node.js ([`ultrallm-node`](ultrallm-node/), napi-rs) libraries over the same provider layer, built from source today |

## LiteLLM compatibility

What has been checked against this repository, and nothing more:

- **Config:** `model_list` entries with `model_name` and `litellm_params` (`model: provider/name`, `api_base`, `api_key`, `${ENV}` substitution), `general_settings.master_key` and `router_settings` load unchanged.
- **OpenAI-compatible endpoints:** chat completions (plain and streaming) and `/v1/models` work through the official `openai` Python SDK by changing only `base_url` and `api_key`.
- **Admin paths:** LiteLLM-style `/key/generate`, `/key/info`, `/key/update`, `/key/delete`, `/user/new`, `/user/info`, `/health/liveliness` and `/health/readiness` are served; request bodies follow ultrallm's admin API, not LiteLLM's.
- **Anthropic `/v1/messages`:** served by the embeddable gateway (`embedded` feature, alongside `/v1/responses`); the standalone `ultrallm server` does not route it yet.
- **Python SDK:** `ultrallm-python` exposes LiteLLM's function names (`completion`, `acompletion`, `embedding`, `text_completion`, `batch_completion`, `Router`, `token_counter`, `register_model`, ...), so `import ultrallm as litellm` resolves common call sites. Checked end to end: `Router(model_list=[...])` sync and async completions against a custom `api_base`, and `token_counter`. Not yet: `completion(api_base=...)` ignores `api_base`, and the `openai/` prefix is sent upstream as part of the model name (see Roadmap).

Migration notes: [docs/LITELLM_MIGRATION.md](docs/LITELLM_MIGRATION.md).

## Roadmap

- Model cost map coverage on par with LiteLLM's, and per-model price overrides from `model_info`
- OTLP trace export, so every request lands in LMStore or any OpenTelemetry backend
- Enforced per-key TPM/RPM limits, and the key's own `max_budget` counted by the request pipeline (budgets set through `/admin/budgets` are enforced today)
- Spend analytics (`/spend/*` and the UI's spend pages) fed from the request pipeline
- Anthropic `/v1/messages` and OpenAI `/v1/responses` on the standalone server
- The remaining LiteLLM admin-path aliases (`/team/*`, `/model/*`, LiteLLM request bodies)
- Python SDK: honour `api_base` in `completion()` and strip provider prefixes before calling the upstream
- Published packages: crates.io, PyPI (`ultrallm`), npm (`@ultrallm/node`), and tagged releases with container images


## How it fits

ultrallm is part of Goodput OSS. Each tool stands on its own; they work best together.

| tool | what it does | site |
|---|---|---|
| **ultrallm** (this repo) | Run every LLM provider behind one gateway your security team will approve: OpenAI-compatible, virtual keys, budgets, caching, guardrails, tamper-evident audit and signed builds. | [ultrallm.goodput.dev](https://ultrallm.goodput.dev) |
| **[LMStore](https://github.com/goodput-dev/lmstore)** | See what your models actually did: store every trace over OTLP and query it with **LMQL**, a query language built for LLM traces. | [lmstore.goodput.dev](https://lmstore.goodput.dev) |
| **[simllm](https://github.com/goodput-dev/simllm)** | Test your LLM stack without paying for tokens: a synthetic provider with realistic streaming, latency, refusals and errors, fully offline. | [simllm.goodput.dev](https://simllm.goodput.dev) |
| **[lmdistill](https://github.com/goodput-dev/lmdistill)** | Research automated distillation end to end: find the workloads worth distilling, generate data from a teacher, train a student and check it before it ships. | [lmdistill.goodput.dev](https://lmdistill.goodput.dev) |
| **[route-switch](https://github.com/goodput-dev/route-switch)** | Route across providers and let prompts improve themselves: an OpenAI-compatible router with MIPROv2 prompt optimisation and per-route analytics. | [route-switch.goodput.dev](https://route-switch.goodput.dev) |
| **[goodput](https://github.com/goodput-dev/goodput)** | Drive Goodput from your terminal or scripts: workloads, receipts, guards, estimates and chat. | [docs.goodput.dev](https://docs.goodput.dev) |

ultrallm sits in front of your providers, or of Goodput's outcome router; simllm stands in for those providers in tests (every capture above uses it); and served-back student models from lmdistill are just another `model_list` entry.

## Docs and configuration

- **Getting started:** [quickstart](docs/QUICKSTART.md), [LiteLLM migration](docs/LITELLM_MIGRATION.md), example configs in [`examples/`](examples/) (`simple_config.yaml`, `full_config.yaml`, `production_config.yaml`, ...).
- **Features:** [virtual keys](docs/VIRTUAL_KEYS.md), [routing](docs/ROUTING_SYSTEM.md), [semantic routing](docs/SEMANTIC_ROUTING.md), [caching](docs/CACHING.md), [guardrails](docs/GUARDRAILS.md), [plugins](docs/PLUGIN_SYSTEM.md), [telemetry](docs/TELEMETRY.md).
- **Trust:** [hardening](docs/HARDENING.md), [provenance](docs/PROVENANCE.md), [audit lineage](docs/AUDIT_LINEAGE.md), [FIPS](docs/FIPS.md), [air-gap](docs/AIRGAP.md), [OpenSSF](docs/COMPLIANCE_OSSF.md).
- **Deploy:** [`Dockerfile`](Dockerfile), [`Dockerfile.distroless`](Dockerfile.distroless), [`docker-compose.yml`](docker-compose.yml), [Kubernetes manifests](deployment/kubernetes/README.md), Grafana and Prometheus configs in [`deployment/`](deployment/).

The MkDocs sources for the docs site are in [`documentation/`](documentation/). README captures are regenerated with `make screenshots` ([`scripts/screenshots/`](scripts/screenshots/)).

## Contributing, security, licence

Contributions are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md) and the [Code of Conduct](CODE_OF_CONDUCT.md). `cargo fmt`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` must pass. Report vulnerabilities privately as described in [SECURITY.md](SECURITY.md), not in public issues.

© Goodput. The core is [MIT](LICENSE); the enterprise components under `src/enterprise/` are [BSL-1.1](LICENSE-BSL), source-available and converting to Apache-2.0. See [LICENSING.md](LICENSING.md).
