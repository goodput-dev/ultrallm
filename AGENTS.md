# AGENTS.md

ultrallm is a single-binary Rust LLM gateway: an OpenAI-compatible proxy with LiteLLM-style config, routing, virtual keys, guardrails and spend tracking.

## Commands

These are the commands CI runs (`.github/workflows/ci.yml`). Run them before opening a PR.

```bash
# System packages CI installs (Debian/Ubuntu names)
sudo apt-get install -y pkg-config clang libclang-dev

cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features --workspace
cargo build --release
```

- Narrow a test run while iterating: `cargo test --all-features --test governance_test`, or `cargo test --all-features --lib <module>`.
- Tests that need Postgres, Redis, Qdrant or simllm read `DATABASE_URL`, `ULTRALLM_TEST_REDIS_URL`, `ULTRALLM_TEST_REDIS_STACK_URL`, `ULTRALLM_TEST_QDRANT_URL` and `SIMLLM_BIN`, and skip themselves when those are unset. Most other tests use `sqlite::memory:`.
- Build with the default features or `--all-features`. Other feature subsets do not compile yet ([#8](https://github.com/goodput-dev/ultrallm/issues/8)).
- The Code Coverage job (`cargo tarpaulin`, main only) has a known flaky rate-limit test ([#72](https://github.com/goodput-dev/ultrallm/issues/72)).
- Run the server locally: `cargo run -- server --config examples/simple_config.yaml`.
- The admin UI in `ui/` is not built in CI; `npm run build` there currently reports TypeScript errors ([#8](https://github.com/goodput-dev/ultrallm/issues/8)).

## Project layout

- `src/proxy/`: the server: config, routes, request pipeline (`pipeline/stages/`), router, cache, guardrails, governance, database repositories.
- `src/providers/`: one module per upstream provider.
- `src/embedded/`: the embeddable gateway (`--features embedded`) and the OpenAI / Anthropic / Responses format translators.
- `src/plugins/`, `src/webhooks/`, `src/streaming/`, `src/utils/`: plugin runtime (Rhai), webhooks, SSE helpers, shared utilities.
- `src/enterprise/`: BSL-1.1 components (see `LICENSING.md`); everything else is MIT.
- `migrations/sqlite/`, `migrations/postgres/`: SQL migrations, one set per backend, kept in step.
- `tests/`: integration tests (one file per area); `tests/common/` holds shared helpers.
- `ultrallm-python/`, `ultrallm-node/`: Python (pyo3) and Node (napi) bindings, workspace members.
- `docs/`: user and reference docs; `examples/`: sample configs; `harness/`: Python compatibility harnesses.
- `ui/`: Vue admin UI; `deployment/`: Kubernetes, Prometheus and Grafana samples.

## Conventions

- HTTP errors use the OpenAI error shape via `ErrorResponse` (`src/proxy/routes/mod.rs`).
- Config follows LiteLLM's `config.yaml` keys where they exist; `docs/LITELLM_PARITY.md` tracks what matches.
- Add a new migration file for both backends rather than editing an existing one.
- Update the relevant file under `docs/` when you change user-facing behaviour, config or environment variables, and add a line under `[Unreleased]` in `CHANGELOG.md` (CONTRIBUTING.md).
- British spelling in docs and user-facing text (behaviour, organisation, licence).

## What not to touch

- `.github/workflows/release.yml` and `docker.yml`: they sign, attest and publish with maintainer secrets.
- `data/model_prices_and_context_window.json`: vendored from LiteLLM; refresh it only with `scripts/sync-model-prices.sh`.
- `src/enterprise/`, `LICENSE`, `LICENSE-BSL`, `LICENSING.md` and `deny.toml`: maintainer changes only.
- `Cargo.lock`, `ui/package-lock.json`, `ultrallm-node/package-lock.json`, `ultrallm-python/uv.lock`: only when your change needs a dependency change.
- README claims and positioning: open an issue instead of editing them.
- Security problems: never open a public issue or PR. Report them privately from the repository's **Security** tab, then **Report a vulnerability**.

## Picking work

- Start with issues labelled `agent-ready`: https://github.com/goodput-dev/ultrallm/issues?q=is%3Aissue+is%3Aopen+label%3Aagent-ready
- The project board: https://github.com/orgs/goodput-dev/projects/1
- Comment on the issue to claim it before you start. One issue per PR.
- Run the fmt, clippy and test commands above before opening the PR, and say in the PR which ones you ran.
