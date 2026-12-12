# Security

## Reporting a vulnerability

Please report security issues privately. Do **not** open a public issue. Use "Report a vulnerability" (GitHub Security Advisories) on [goodput-dev/ultrallm](https://github.com/goodput-dev/ultrallm/security/advisories/new). We aim to acknowledge reports within 72 hours and will coordinate disclosure with you.

## Supply-chain provenance

The release workflows are set up to sign binaries, checksums, the SBOM and container images with [cosign](https://github.com/sigstore/cosign) (keyless, recorded in [Rekor](https://docs.sigstore.dev/logging/overview/)). They also publish a CycloneDX SBOM and attach [SLSA](https://slsa.dev/) build-provenance attestations. **No release has been published yet.** These steps run on the first `v*` tag, and verification instructions are in [docs/PROVENANCE.md](docs/PROVENANCE.md). Most third-party GitHub Actions are pinned by tag, not by commit SHA.

## Hardening check

`ultrallm doctor --config <file>` reports weak or default `JWT_SECRET`/`MASTER_KEY` environment values, missing TLS, wildcard CORS, verbose `RUST_LOG`, and provider `api_base` values that point at metadata, private or loopback IP addresses. It exits non-zero on any FAIL. The config loader also rejects short or known-weak JWT secrets and short master keys unless `ALLOW_INSECURE_SECRETS=true`. See [docs/HARDENING.md](docs/HARDENING.md) for details and known gaps.

## Air-gap and FIPS

- `--offline` refuses to start if the config has callbacks, bucket logging or cloud secret managers. Some egress paths are not checked; see [docs/AIRGAP.md](docs/AIRGAP.md).
- The `fips` Cargo feature builds against the aws-lc-rs FIPS 140-3 validated module, and `--fips` fails closed without it. The validated boundary does not cover everything; see [docs/FIPS.md](docs/FIPS.md).

## Audit lineage

The enterprise build (`src/enterprise/`, BSL-1.1) can record hash-chained, Ed25519-signed receipts for non-streaming chat completions. `GET /admin/audit/verify` checks the hash chain, but it does not check the signatures yet. See [docs/AUDIT_LINEAGE.md](docs/AUDIT_LINEAGE.md).
