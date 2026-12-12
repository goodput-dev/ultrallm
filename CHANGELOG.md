# Changelog

All notable changes to UltraLLM will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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

## [0.1.0] - 2024-09-14

### Added
- Initial release of UltraLLM