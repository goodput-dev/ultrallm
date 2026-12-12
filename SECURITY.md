# Security

UltraLLM is built for teams that have to *prove* their gateway is trustworthy — not just assert it. This document covers our supply-chain posture, the secure-by-default baseline, and how to report a vulnerability.

## Why this exists

In March 2026 the most-installed open-source LLM proxy shipped a malicious release to PyPI (a compromised maintainer account bypassed CI/CD); the payload harvested credentials and moved laterally inside Kubernetes. The blast radius was enormous because the proxy is a sprawling Python dependency tree installed straight into production. UltraLLM's architecture — a single, signed, dependency-light Rust binary — is a direct response: there is no dependency tree to compromise, and every release is verifiable.

## Supply-chain provenance

Every UltraLLM release is:

- **Signed** with [cosign](https://github.com/sigstore/cosign) (keyless, OIDC) — binaries, checksums, and container images.
- **Recorded** in the [Rekor](https://docs.sigstore.dev/rekor/overview/) transparency log.
- **Accompanied by a CycloneDX SBOM** (`*.cdx.json`).
- **Attested** with [SLSA build provenance](https://slsa.dev/) (`actions/attest-build-provenance`).

Verify a download end-to-end with `ultrallm verify`, or see [docs/PROVENANCE.md](docs/PROVENANCE.md).

> Hardening in progress: third-party GitHub Actions are tag-pinned and being migrated to full commit-SHA pins (SLSA L3).

## Secure-by-default baseline

Run `ultrallm doctor --config <file>` to audit a deployment. It checks for weak/default secrets, missing TLS, wildcard CORS, verbose logging, SSRF-prone provider `api_base` (private/loopback/link-local or the cloud metadata endpoint), and trust posture (audit / offline / FIPS). It exits non-zero on any FAIL — wire it into CI. See [docs/HARDENING.md](docs/HARDENING.md).

The config loader already rejects known weak dev secrets unless `ALLOW_INSECURE_SECRETS=true`, validates trusted proxies, and sanitizes DB credentials in logs.

## Air-gap & FIPS

- `--offline` asserts zero outbound egress and fails closed if the config references external endpoints — see [docs/AIRGAP.md](docs/AIRGAP.md).
- A FIPS-140-3 validated build is available via the `fips` feature — see [docs/FIPS.md](docs/FIPS.md).

## Tamper-evident audit lineage

The enterprise edition records an append-only, hash-chained, Ed25519-signed receipt for every request. Integrity is independently verifiable (`GET /admin/audit/verify`). See [docs/AUDIT_LINEAGE.md](docs/AUDIT_LINEAGE.md).

## Reporting a vulnerability

Please report security issues privately to the maintainers (do **not** open a public issue). Use GitHub's "Report a vulnerability" (Security Advisories) on the repository. We aim to acknowledge within 72 hours and will coordinate disclosure. Signed, fixed releases are published with provenance as described above.
