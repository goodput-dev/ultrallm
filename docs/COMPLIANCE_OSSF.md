# Open-Source Security Credentials

This document tracks UltraLLM's free, earned security credentials and the exact steps to
claim them. They are *earned* signals (not vanity badges) that make the trust narrative
independently checkable — see [SECURITY.md](../SECURITY.md) and [PROVENANCE.md](PROVENANCE.md).

## Status

| Credential | What it shows | Status | Action needed |
|---|---|---|---|
| **OpenSSF Scorecard** | Automated supply-chain posture score | Workflow added (`.github/workflows/scorecard.yml`) | None — publishes on first run on `main`; badge then live |
| **cargo-deny** | No known-vulnerable deps; license & source policy | Enforced in CI (`deny.toml`); single SCA gate | None — passes (see triage below) |
| **CodeQL** | Static security analysis (Rust, preview) | Workflow added (`.github/workflows/codeql.yml`) | Enable code scanning in repo settings (free for public repos) |
| **Dependabot** | Dependency hygiene | Config added (`.github/dependabot.yml`) | None |
| **SLSA build provenance** | Signed, attested build provenance | Build L2 (see below); attested in CI | None for L2 |
| **OpenSSF Best Practices** | Recognized OSS best-practices checklist | Self-assessment below | Register (one form) to get the badge ID |
| **Signed commits + branch protection** | Tamper-resistant history | — | Enable in repo settings (raises Scorecard) |
| **CNCF CLOMonitor health** | Project-health report/badge | Prep below | Requires CNCF/LF landscape onboarding first |

## Dependency advisory triage

`cargo deny check` is green. The supply-chain story is "fixed where fixable, justified-and-tracked where not" — never blanket suppression. Initial scan found 6 vulnerabilities + 4 unmaintained warnings; resolution:

**Fixed by removal (4 of 6 vulnerabilities eliminated):** the `openidconnect` crate was declared but **never used** (OIDC is implemented directly over `reqwest` in `src/proxy/auth/sso/oidc.rs`). It pulled a legacy `reqwest 0.11` → `rustls 0.21` / `rustls-webpki 0.101` / `oauth2` / `rsa` chain. Removing it eliminated **RUSTSEC-2026-0098/0099/0104** (rustls-webpki cert-validation CVEs) and the active `rsa` path.

**Fixed by upgrade/replacement:**
- `RUSTSEC-2023-0071` (rsa Marvin attack) — fixed in rsa 0.10, pulled by jsonwebtoken 12 / sqlx 0.9.
- `RUSTSEC-2026-0194/0195` (quick-xml DoS) — samael 0.0.21 → 0.0.22 (quick-xml 0.41).
- `RUSTSEC-2026-0459` (bundled SQLite CVE in libsqlite3-sys) — sqlx 0.8 → 0.9 (libsqlite3-sys ≥ 0.39).
- `RUSTSEC-2026-0387` (crypto-bigint) / `RUSTSEC-2026-0620` (curve25519-dalek) — jsonwebtoken 10 → 12 and ed25519-dalek 2 → 3 (p256/p384 0.14, crypto-bigint 0.7, curve25519-dalek 5.1).
- `RUSTSEC-2024-0449` (unsafe-libyaml unmaintained) — `serde_yaml` replaced by the maintained, pure-Rust `serde-saphyr`.

**Justified, tracked ignores (in `deny.toml`):**
- `RUSTSEC-2026-0543` (chrono *unmaintained*, informational, no patched version) — chrono is a direct dep and a hard transitive of sqlx and samael, so it cannot be dropped from the graph today. **Follow-up:** coordinated migration to `jiff`/`time` once the upstreams support it.
- `RUSTSEC-2026-0176/0177` (pyo3) — affect only the optional `ultrallm-python` binding SDK, not the proxy/enterprise. **Follow-up:** bump pyo3 + pyo3-async-runtimes to 0.29 in `ultrallm-python` (needs a Python build env to validate).
- `RUSTSEC-2025-0119` / `RUSTSEC-2024-0436` / `RUSTSEC-2025-0134` (number_prefix / paste / rustls-pemfile) — *unmaintained* (informational), deep transitive via `local-embeddings` (tokenizers/hf-hub) and axum-server/qdrant; no drop-in replacement.

## SLSA build level

UltraLLM releases carry **SLSA Build Level 2** provenance: builds run on a hosted service
(GitHub Actions), and provenance is generated and cryptographically signed
(`actions/attest-build-provenance`, cosign/keyless, recorded in Rekor). Verify with
`ultrallm verify` or `gh attestation verify`.

> Roadmap to **L3**: move release builds onto an isolated/hardened builder (e.g. the SLSA
> GitHub generator reusable workflow) so provenance is non-falsifiable by the build job
> itself, and SHA-pin all third-party actions.

## OpenSSF Best Practices — self-assessment (passing tier)

Pre-filled answers for registration at <https://www.bestpractices.dev>. Most criteria are
already met:

- **Basics** — public homepage/README describing the project ✔; contribution guide
  (`CONTRIBUTING.md`) ✔; OSS license (MIT core; BSL for enterprise components) ✔; English ✔.
- **Change control** — public VCS (GitHub) ✔; version-controlled history ✔; releases use
  semantic versioning + `CHANGELOG.md` ✔.
- **Reporting** — bug reporting via GitHub issues ✔; **vulnerability reporting process**
  documented in `SECURITY.md` ✔.
- **Quality** — automated test suite (`cargo test`) ✔; CI on every PR (`.github/workflows/ci.yml`)
  ✔; `cargo fmt` + `clippy -D warnings` enforced ✔; builds warning-clean target tracked.
- **Security** — signed releases (cosign) ✔; published SBOM ✔; dependency vuln scanning
  (`cargo-audit` + `cargo-deny`) ✔; uses memory-safe Rust ✔; secure-by-default + `ultrallm doctor` ✔.
- **Analysis** — static analysis (clippy, CodeQL) ✔; dynamic checks via the optional
  compatibility harness ✔.

Action: register the project (one form) to obtain a project ID, then add the badge:
`[![OpenSSF Best Practices](https://www.bestpractices.dev/projects/<ID>/badge)](https://www.bestpractices.dev/projects/<ID>)`.

## Repo settings to enable (free, one-time, raises Scorecard)

- **Branch protection** on `main`: require PR review, require status checks (CI), no force-push.
- **Require signed commits** (and sign release tags).
- **Enable code scanning** (Security tab) so CodeQL + Scorecard SARIF surface.
- **Enable Dependabot alerts + security updates**.

## CNCF CLOMonitor health badge

[CLOMonitor](https://clomonitor.io) reports project health (documentation, license,
best-practices, security, legal) for projects in tracked foundations. It is **not** a
standalone badge — the project must first be listed in a foundation landscape (CNCF or
LF AI & Data). Most CLOMonitor checks are already satisfied by this repo: README,
`LICENSE`/`LICENSING.md`, `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md`,
`CHANGELOG.md`, signed releases, SBOM, and CI.

Path to the badge:
1. Submit UltraLLM to the **LF AI & Data Landscape** (or CNCF Landscape) — a YAML PR
   (free). See the roadmap.
2. Once listed and tracked, CLOMonitor generates the health report/badge; embed it.
