# Trust & Security

**UltraLLM is the LLM gateway your security and compliance teams sign off on.**

LLM gateways have become critical infrastructure: they hold provider credentials, sit in the request path of every AI feature, and increasingly fall under regulatory scrutiny. Yet the most-adopted option is a large Python dependency tree installed directly into production — which in March 2026 became the vector for a supply-chain compromise with enterprise-wide impact.

UltraLLM takes the opposite approach. It is a **single, signed, dependency-light Rust binary**, and it makes trust *verifiable* rather than asserted:

- There is **no dependency tree** to poison, and every release is cryptographically **signed, SBOM'd, and provenance-attested**.
- Every request can be recorded as a **tamper-evident, independently verifiable** audit receipt.
- It runs **fully air-gapped**, **FIPS-validated**, and **coupled to no cloud control plane** — no telemetry, ever.

The fast OpenAI-compatible hot path — and core governance such as virtual keys and per-key budgets — is **free and open source**. The Day-2 trust layer is the commercial edition, kept **source-available** so your auditors can read it.

## The trust layer at a glance

| Capability | What it gives you | Details |
|---|---|---|
| **Tamper-evident audit lineage** | Append-only, hash-chained, Ed25519-signed receipt for every request — *who* asked *what*, of which model, under which policy. Independently verifiable; survives operator tampering. | [Audit Lineage](audit-lineage.md) |
| **Supply-chain provenance** | cosign-signed binaries and images, CycloneDX SBOM, SLSA build attestation, Rekor transparency log. Verify any artifact with `ultrallm verify`. | [Provenance](provenance.md) |
| **FIPS-140-3** | Builds against the aws-lc-rs validated cryptographic module; `--fips` fails closed on a non-FIPS build. | [FIPS](fips.md) |
| **Air-gapped / no phone-home** | `--offline` asserts zero egress and refuses to start if the config reaches outside your boundary; distroless image; no telemetry. | [Air-Gap](air-gap.md) |
| **Secure by default** | `ultrallm doctor` audits weak secrets, TLS, CORS, and SSRF-prone provider endpoints; restrictive CORS and credential-sanitized logs out of the box. | [Hardening](hardening.md) |

## Control mapping

| Requirement | How UltraLLM addresses it |
|---|---|
| **EU AI Act, Art. 12** (record-keeping / logging) | Tamper-evident, retained audit lineage with verifiable integrity |
| **SOC 2** (CC — audit logging, change integrity) | Hash-chained request lineage + signed, attested release pipeline |
| **HIPAA** (audit controls) | Immutable, identity-attributed request records; configurable retention |
| **FedRAMP / DoD (FIPS)** | FIPS-140-3 validated crypto module build |
| **Supply-chain (NIST SSDF / SLSA)** | Signed releases, published SBOM, build-provenance attestation |

!!! note "Honest scope"
    These are *capabilities and control mappings*, not third-party certifications. UltraLLM uses the FIPS-validated aws-lc-rs module; accreditation of any specific deployment remains the operator's responsibility. See each linked page for current scope and limitations.

## Editions

The trust layer ships in the **Enterprise** edition (BSL-1.1, source-available). Supply-chain provenance, secure-by-default, and `ultrallm doctor` are in the **free MIT core**. See [Editions](editions.md) for the open-core line.

## Verify a release

```bash
ultrallm verify                       # prints build identity + verification commands
cosign verify-blob --signature ... --certificate ... <artifact>
gh attestation verify <artifact> --owner <org>
```
