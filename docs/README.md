# ultrallm documentation

Reference docs for the ultrallm gateway. Each page describes what the code does today, including its limits; planned work is in the [roadmap](../ROADMAP.md). For a five-minute tour, start with the [README](../README.md).

## Getting started

| Doc | What it covers |
|---|---|
| [QUICKSTART.md](QUICKSTART.md) | Build from source, write a config, run the server, create a user and key, CLI flags |
| [LITELLM_MIGRATION.md](LITELLM_MIGRATION.md) | Which LiteLLM config keys, env vars and endpoints carry over, and which don't |
| [LITELLM_PARITY.md](LITELLM_PARITY.md) | Row-by-row comparison with LiteLLM's proxy and SDK, checked against the code |

## Running the gateway

| Doc | What it covers |
|---|---|
| [VIRTUAL_KEYS.md](VIRTUAL_KEYS.md) | API keys, permissions, per-key RPM limits, budgets through `/admin/budgets` |
| [ROUTING_SYSTEM.md](ROUTING_SYSTEM.md) | Strategies, request tags, session affinity, retries, cooldowns and fallbacks |
| [SEMANTIC_ROUTING.md](SEMANTIC_ROUTING.md) | Semantic auto-routing: `model: auto` matched to routes by embedding similarity, with model pools and conditions |
| [CACHING.md](CACHING.md) | Exact-match response cache: memory, Redis and disk backends |
| [GUARDRAILS.md](GUARDRAILS.md) | The built-in input guardrails on chat completions and moderations |
| [TELEMETRY.md](TELEMETRY.md) | Prometheus `/metrics`, the Langfuse, Datadog and Sentry callbacks |
| [FEEDBACK_API.md](FEEDBACK_API.md) | Feedback and episode endpoints |

## Extending

| Doc | What it covers |
|---|---|
| [PLUGIN_QUICKSTART.md](PLUGIN_QUICKSTART.md) | Write and load a first Rhai plugin |
| [PLUGIN_SYSTEM.md](PLUGIN_SYSTEM.md) | Plugin hooks, context and API reference |

## Security and compliance

| Doc | What it covers |
|---|---|
| [HARDENING.md](HARDENING.md) | `ultrallm doctor`, secret rules and safe defaults |
| [PROVENANCE.md](PROVENANCE.md) | Release signing, SBOM and build provenance, and how to verify them |
| [AIRGAP.md](AIRGAP.md) | `--offline` mode and what it does and doesn't check |
| [AUDIT_LINEAGE.md](AUDIT_LINEAGE.md) | Hash-chained, signed audit records and `GET /admin/audit/verify` (BSL-1.1 `enterprise` build) |
| [FIPS.md](FIPS.md) | The `fips` build and `--fips` |
| [COMPLIANCE_OSSF.md](COMPLIANCE_OSSF.md) | OpenSSF Scorecard, `cargo deny` and the current advisory ignores |
| [CONTROL_MAPPING.md](CONTROL_MAPPING.md) | Questionnaire rows (AI-CAIQ so far) mapped to these docs, with known gaps |

Example configs live in [`../examples/`](../examples/); deployment manifests in [`../deployment/`](../deployment/). The captures in `assets/` are regenerated with `make screenshots` (see [`../scripts/screenshots/`](../scripts/screenshots/)).
