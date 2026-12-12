# Open-Source Security Checks

Which supply-chain and project-health checks are in place, and which still need a repository setting or a first release. See also [../SECURITY.md](../SECURITY.md) and [PROVENANCE.md](PROVENANCE.md).

## Status

| Check | State |
|---|---|
| **OpenSSF Scorecard** | `.github/workflows/scorecard.yml` runs weekly and on pushes to `main`. It uploads SARIF, which shows up once code scanning is enabled. |
| **cargo-deny** | The `security` job in `ci.yml` runs `cargo deny check` (advisories, licenses, bans, sources) using `deny.toml`. This is the only dependency-advisory gate; there is no separate `cargo-audit` step. |
| **CodeQL** | `.github/workflows/codeql.yml` analyses Rust. Code scanning must be enabled in the repository settings. |
| **Dependabot** | `.github/dependabot.yml` covers Cargo and GitHub Actions, weekly. |
| **Trivy** | `docker.yml` scans the pushed image. |
| **Signing, SBOM, SLSA provenance** | Implemented in `release.yml` and `docker.yml` (see [PROVENANCE.md](PROVENANCE.md)). Nothing has been released yet, so there are no signed artifacts. |
| **OpenSSF Best Practices badge** | Not registered. |
| **Branch protection / signed commits** | Repository settings; not yet confirmed. |

## Advisory ignores in `deny.toml`

Each ignore is scoped to one advisory ID:

- `RUSTSEC-2026-0543`: chrono is marked *unmaintained* (informational, no patched version). It is a direct dependency and is also pulled in by sqlx.
- `RUSTSEC-2025-0119` (number_prefix) and `RUSTSEC-2024-0436` (paste): *unmaintained*, pulled in through `tokenizers` / `hf-hub` (`local-embeddings`).
- `RUSTSEC-2025-0134` (rustls-pemfile): *unmaintained*, pulled in through `axum-server` and `qdrant-client`.

The unused `openidconnect` crate was removed (OIDC is implemented over `reqwest` in `src/proxy/auth/sso/oidc.rs`). `serde_yaml` was replaced by `serde-saphyr`, and `jsonwebtoken` 12, `sqlx` 0.9 and `ed25519-dalek` 3 are current. The unused `samael` crate was removed, which also drops the `libxmlsec1` system dependency; `zip` stays because it unifies the version `utoipa-swagger-ui`'s build script uses, and `tracing-opentelemetry` is kept for the OTLP trace exporter.

## SLSA

The release workflows produce signed SLSA provenance from GitHub-hosted runners (`actions/attest-build-provenance`, cosign keyless, Rekor). That is designed for Build Level 2. Level 3 needs an isolated builder (for example the SLSA GitHub generator reusable workflow) and commit-SHA pins for all third-party actions. Most actions are currently pinned by tag.

## OpenSSF Best Practices (passing tier): current answers

- **Basics:** README, `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, licenses (MIT core, BSL-1.1 for `src/enterprise/`; see [../LICENSING.md](../LICENSING.md)).
- **Change control:** public Git history on GitHub, `CHANGELOG.md`. Releases are tagged `v*` and published on GitHub Releases, starting with v0.1.0.
- **Reporting:** GitHub issues for bugs. Private vulnerability reports go through GitHub Security Advisories ([../SECURITY.md](../SECURITY.md)).
- **Quality:** `cargo test --all-features --workspace`, `cargo fmt --check` and `cargo clippy --all-targets --all-features -D warnings` run in CI on pushes and on PRs to `main`.
- **Security:** dependency advisories via `cargo-deny`. Release signing and SBOM are implemented but have not been exercised by a release. `ultrallm doctor` checks configuration ([HARDENING.md](HARDENING.md)).
- **Analysis:** clippy and CodeQL.

To get the badge, register the project at <https://www.bestpractices.dev> and add the badge it issues to the README.

## Repository settings to enable

- Branch protection on `main`: require review and passing CI, block force-pushes.
- Require signed commits and signed release tags.
- Enable code scanning so CodeQL, Scorecard and Trivy SARIF appear in the Security tab.
- Enable Dependabot alerts and security updates.
