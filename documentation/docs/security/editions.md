# Editions & Licensing

UltraLLM is **open-core**. The line is drawn so it is *natural to organizations and invisible to individuals*: the entire gateway hot path and basic governance are free; only the Day-2 enterprise trust/compliance layer is licensed.

## What's in each edition

| | **Community** | **Enterprise** |
|---|---|---|
| License | MIT | BSL-1.1 (source-available, converts to Apache-2.0) |
| OpenAI-compatible gateway, 100+ providers, routing, streaming | ✅ | ✅ |
| Virtual keys, per-key budgets & quotas, conditional routing | ✅ | ✅ |
| Supply-chain provenance (`ultrallm verify`), secure-by-default, `doctor` | ✅ | ✅ |
| Tamper-evident audit lineage | — | ✅ |
| FIPS-140-3 build | — | ✅ |
| Air-gap offline license | — | ✅ |
| Build | `cargo build --release` | `cargo build --release --features "full,enterprise"` |

!!! note "Governance is free"
    Virtual keys, per-key budgets, quotas, and conditional routing are in the **free MIT core** — not gated behind an enterprise wall.

## Two licenses

| Component | Location | License |
|---|---|---|
| **Core** — the gateway, 100+ providers, routing, virtual keys, budgets/quotas, caching, SSO baseline, secrets, plugins, observability, and the supply-chain **provenance** of the release itself (signing/SBOM/SLSA) | everything except `src/enterprise/` | **MIT** (`LICENSE`) |
| **Enterprise Components** — tamper-evident hash-chained audit lineage, the offline license system, and FIPS builds | `src/enterprise/**` and any build with the `enterprise` or `fips` Cargo features | **BSL 1.1** (`LICENSE-BSL`), converts to Apache-2.0 four years after each version's release |

## Why source-available (BSL), not closed

Our entire value proposition is **provability** — security and compliance teams must be able to *read* the code that produces tamper-evident audit receipts and handles keys. A closed binary would contradict that. BSL keeps the Enterprise Components fully source-available (you can read, audit, modify, and use them non-production freely) while reserving competing commercial hosting. Internal production use within your own organization is permitted by the Additional Use Grant — see `LICENSE-BSL`.

## Builds

- **Community edition** (MIT only): `cargo build --release` — does **not** include the `enterprise` or `fips` features.
- **Enterprise edition**: `cargo build --release --features "full,enterprise"` (add `,fips` for the FIPS-validated crypto build). Enterprise features additionally require a valid offline license token at runtime (`ULTRALLM_LICENSE` / `ULTRALLM_LICENSE_FILE`).

If you need a commercial license or have questions about the Additional Use Grant, contact the maintainers. See `LICENSING.md` for the canonical reference.
