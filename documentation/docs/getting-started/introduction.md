# Introduction

UltraLLM is **the LLM gateway your security and compliance teams sign off on**: a high-performance, OpenAI-compatible gateway written in Rust that ships as a **single, signed, dependency-light binary**. It is a drop-in replacement for LiteLLM on the hot path — and faster — while adding the Day-2 trust layer regulated organizations require: tamper-evident audit lineage, supply-chain provenance, FIPS-140-3, and air-gapped operation.

## What is UltraLLM?

UltraLLM sits between your application and 100+ LLM providers, acting as an intelligent gateway that:

- **Unifies APIs** — use the same OpenAI-compatible API for all providers.
- **Manages costs** — track spending, enforce budgets, and optimize routing for cost.
- **Ensures reliability** — automatic failover, retries, and circuit-breaker patterns.
- **Governs access (free, not gated)** — virtual keys, model restrictions, per-key budgets and quotas.
- **Proves trust** — tamper-evident audit lineage, signed/SBOM'd/attested releases, FIPS, and air-gapped operation.
- **Provides observability** — Prometheus, OpenTelemetry, and bucket-logging integrations.

```
┌─────────────┐     ┌─────────────┐     ┌─────────────┐
│   Client    │────▶│  UltraLLM   │────▶│  OpenAI     │
│ Application │     │   Gateway   │     ├─────────────┤
└─────────────┘     │             │────▶│  Anthropic  │
                    │             │     ├─────────────┤
                    │             │────▶│  Groq       │
                    │             │     ├─────────────┤
                    └─────────────┘     │  100+ more  │
                                        └─────────────┘
```

## Why it matters

LLM gateways hold provider credentials and sit in the request path of every AI feature. The most-adopted option is a large Python dependency tree installed directly into production — which in March 2026 became the vector for a supply-chain compromise with enterprise-wide impact.

UltraLLM is built so that class of incident is *structurally* much harder: no dependency tree to poison, every release cryptographically signed and attested, and trust made **verifiable** rather than asserted. The fast hot path and core governance are **free and open source**; the trust layer is the source-available enterprise edition. See [Trust & Security](../security/index.md).

## Supported providers

UltraLLM supports **100+ providers** (104 today), covering all major LiteLLM providers — OpenAI, Anthropic, Azure OpenAI, AWS Bedrock, Google Vertex AI, Groq, Mistral, Cohere, Together AI, Fireworks AI, OpenRouter, Ollama, vLLM, and many more, plus regional and multimodal providers. Models are addressed with a `provider/model` prefix. See the [LiteLLM Compatibility](../litellm-compatibility.md) guide for the full provider table.

## Core concepts

### Model routing

UltraLLM uses a model routing system where you define "virtual models" that map to actual provider models:

```yaml
model_list:
  - model_name: "gpt-4"           # Virtual name your clients use
    litellm_params:
      model: "openai/gpt-4"       # Actual provider/model
      api_key: "${OPENAI_API_KEY}"
```

### Routing strategies

Choose how requests are distributed across model deployments:

- **Simple** — use the first available deployment
- **Round Robin** — distribute evenly across deployments
- **Weighted / Random** — weighted or random distribution
- **Lowest Cost** — route to the cheapest available model
- **Latency-Based** — route to the fastest responding model
- **Adaptive** — dynamically adjust based on performance
- **Conditional** — route based on request metadata
- **Semantic** — intent-based selection using embeddings

All strategies run behind circuit-breaker failover.

### Virtual keys (free)

API keys with fine-grained controls — model access restrictions, budget limits, rate limits (RPM/TPM), expiration dates, and usage quotas. Governance is in the free core, not gated behind an enterprise tier.

## Next steps

- [Installation](installation.md) — install UltraLLM
- [Quick Start](quickstart.md) — get up and running in minutes
- [Trust & Security](../security/index.md) — the compliance layer
