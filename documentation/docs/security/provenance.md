# Supply-Chain Provenance

!!! success "Free core"
    Available in the free MIT core. This page summarizes the canonical reference at `docs/PROVENANCE.md`.

Every UltraLLM release is signed, recorded in a public transparency log, shipped with an SBOM, and carries a SLSA build-provenance attestation. This lets you prove a binary or image came from this repo's CI and was not tampered with — the failure mode behind the March-2026 LiteLLM PyPI compromise.

## What ships with a release

| Artifact | Purpose |
|---|---|
| `ultrallm-<tag>-<target>.tar.gz` | the binary |
| `SHA256SUMS.txt` | checksums |
| `*.sig` + `*.pem` | cosign keyless signature + certificate |
| `*.cdx.json` | CycloneDX SBOM |
| SLSA attestation | build provenance (via GitHub attestations) |

Container images (`ghcr.io/...`) are cosign-signed and carry BuildKit provenance + SBOM attestations, with a SLSA attestation pushed to the registry.

## Verify a binary

```bash
ultrallm verify        # prints build identity + the commands below

# 1. checksum
sha256sum --check SHA256SUMS.txt

# 2. cosign signature (keyless) — proves the CI identity that built it
cosign verify-blob \
  --certificate ultrallm-<tag>-<target>.tar.gz.pem \
  --signature   ultrallm-<tag>-<target>.tar.gz.sig \
  --certificate-identity-regexp 'https://github.com/.*/.github/workflows/release.yml@.*' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com \
  ultrallm-<tag>-<target>.tar.gz

# 3. SLSA build provenance
gh attestation verify ultrallm-<tag>-<target>.tar.gz --owner <org>
```

## Verify an image

```bash
cosign verify ghcr.io/<org>/ultrallm@<digest> \
  --certificate-identity-regexp 'https://github.com/.*/.github/workflows/docker.yml@.*' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
gh attestation verify oci://ghcr.io/<org>/ultrallm@<digest> --owner <org>
```

## SLSA level

Releases carry **SLSA Build Level 2** provenance — built on a hosted service (GitHub Actions) with signed, attested provenance. The path to **L3** (isolated/hardened builder + SHA-pinned actions) is tracked in the roadmap.

## CI

Provenance steps use least-privilege per-job permissions (`id-token`, `attestations`). Supply-chain posture is additionally scored by OpenSSF Scorecard and gated by `cargo-deny` / `cargo-audit`.

!!! note "Hardening in progress"
    Third-party actions are tag-pinned; migrating to commit-SHA pins for SLSA L3.

See `docs/PROVENANCE.md` for the full reference.
