# UltraLLM

**The LLM gateway your security and compliance teams sign off on.**

A high-performance, OpenAI-compatible LLM gateway written in Rust — a drop-in replacement for LiteLLM that adds the controls regulated and security-conscious organizations require: **tamper-evident audit lineage, supply-chain provenance, FIPS-140-3, and air-gapped operation**. A single signed binary, with no dependency tree to compromise.

## Why UltraLLM

LLM gateways have become critical infrastructure — they hold provider credentials, sit in the request path of every AI feature, and increasingly fall under regulatory scrutiny. Yet the most-adopted option is a large Python dependency tree installed directly into production, which in March 2026 became the vector for a supply-chain compromise with enterprise-wide impact.

UltraLLM takes the opposite approach. It is a **single, signed, dependency-light Rust binary**, and it makes trust *verifiable* rather than asserted:

- There is **no dependency tree** to poison, and every release is cryptographically **signed, SBOM'd, and provenance-attested**.
- Every request can be recorded as a **tamper-evident, independently verifiable** audit receipt.
- It runs **fully air-gapped**, **FIPS-validated**, and **coupled to no cloud control plane** — no telemetry, ever.

The fast, OpenAI-compatible hot path — and core governance such as virtual keys and per-key budgets — is **free and open source**. The Day-2 trust layer is the commercial edition, kept **source-available** so your auditors can read it.

## Provable by design

<div class="grid cards" markdown>

-   :material-file-certificate:{ .lg .middle } **Tamper-Evident Audit Lineage**

    ---

    Append-only, hash-chained, Ed25519-signed receipt for every request — *who* asked *what*, of which model, under which policy. Independently verifiable.

    [Learn more](security/audit-lineage.md)

-   :material-shield-check:{ .lg .middle } **Supply-Chain Provenance**

    ---

    cosign-signed binaries and images, CycloneDX SBOM, SLSA build attestation. Verify any artifact with `ultrallm verify`.

    [Learn more](security/provenance.md)

-   :material-lock:{ .lg .middle } **FIPS-140-3**

    ---

    Builds against the aws-lc-rs validated cryptographic module; `--fips` fails closed on a non-FIPS build.

    [Learn more](security/fips.md)

-   :material-server-network-off:{ .lg .middle } **Air-Gapped, No Phone-Home**

    ---

    `--offline` asserts zero egress and refuses to start if the config reaches outside your boundary. No telemetry, ever.

    [Learn more](security/air-gap.md)

</div>

## Capabilities

- **OpenAI-compatible API** — chat, completions, embeddings, rerank, models; SSE streaming.
- **100+ providers** — OpenAI, Anthropic, Azure, Bedrock, Vertex AI, Groq, Mistral, and many more.
- **Intelligent routing** — simple, round-robin, weighted, lowest-cost, latency-based, adaptive, conditional, and semantic strategies, with circuit-breaker failover.
- **Governance (free, not gated)** — virtual keys with model restrictions, per-key budgets, quotas, and expiry.
- **Cost tracking** — real-time pricing for 800+ models (compiled into the binary; no external lookups).
- **Observability** — Prometheus, OpenTelemetry, and bucket logging integrations.
- **Extensibility** — Rhai plugin system with request-lifecycle hooks; SSO (SAML/OIDC) and secret-manager (Vault/AWS/K8s) integrations.

## Editions

UltraLLM is open-core. The line is drawn so it is natural to organizations and invisible to individuals.

| | **Community** | **Enterprise** |
|---|---|---|
| License | MIT | BSL-1.1 (source-available, converts to Apache-2.0) |
| OpenAI-compatible gateway, 100+ providers, routing, streaming | ✅ | ✅ |
| Virtual keys, per-key budgets & quotas, conditional routing | ✅ | ✅ |
| Supply-chain provenance, secure-by-default, `doctor` | ✅ | ✅ |
| Tamper-evident audit lineage | — | ✅ |
| FIPS-140-3 build | — | ✅ |
| Air-gap offline license | — | ✅ |

See [Editions & Licensing](security/editions.md).

## Quick start

UltraLLM reads your existing LiteLLM configuration unchanged — only the base URL changes.

```bash
docker run -p 4000:4000 \
  -v ./config.yaml:/app/config.yaml \
  -e OPENAI_API_KEY=$OPENAI_API_KEY \
  ghcr.io/goodput-dev/ultrallm
```

```python
from openai import OpenAI
client = OpenAI(base_url="http://localhost:4000/v1", api_key="YOUR_KEY")
client.chat.completions.create(model="gpt-4", messages=[{"role": "user", "content": "Hello"}])
```

From source:

```bash
cargo build --release
./target/release/ultrallm server --config config.yaml      # or: --dev
./target/release/ultrallm doctor --config config.yaml      # hardening check
```

- [Installation](getting-started/installation.md)
- [Quick Start](getting-started/quickstart.md)
- [Migrate from LiteLLM](litellm-compatibility.md)
- [Trust & Security](security/index.md)

## License

Core is [MIT](https://github.com/ultrallm/ultrallm/blob/main/LICENSE); enterprise components under `src/enterprise/` are BSL-1.1. See [Editions & Licensing](security/editions.md).
