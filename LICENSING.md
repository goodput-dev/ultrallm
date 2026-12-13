# Licensing

UltraLLM uses two licenses.

| Component | Location | License |
|---|---|---|
| Core: the gateway and everything outside `src/enterprise/` | all files except `src/enterprise/` | **MIT** ([LICENSE](LICENSE)) |
| Enterprise components: the audit-lineage signer and the offline license check | `src/enterprise/**`, and any build with the `enterprise` or `fips` Cargo features | **BSL 1.1** ([LICENSE-BSL](LICENSE-BSL)). Each version converts to Apache-2.0 four years after it is first published. |

The BSL-licensed code is source-available: you may read, copy, modify and redistribute it, and use it outside production. The Additional Use Grant in `LICENSE-BSL` also allows production use, including unrestricted internal use within your organization, except offering it to third parties as a hosted or embedded commercial product that competes with the Licensor's. `LICENSE-BSL` is the authoritative text.

## Third-party data

`data/model_prices_and_context_window.json` is LiteLLM's model cost and context-window map, imported unchanged from [github.com/BerriAI/litellm](https://github.com/BerriAI/litellm) (a file at its repository root, outside LiteLLM's non-MIT `enterprise/` directory). It is MIT-licensed, Copyright (c) 2023 Berri AI, and is embedded in every build. [data/README.md](data/README.md) records the pinned commit and reproduces LiteLLM's licence notice. No LiteLLM code is included.

## Builds

- **Default (MIT only):** `cargo build --release`. The default features do not include `enterprise` or `fips`.
- **Enterprise:** `cargo build --release --features "full,enterprise"`; add `,fips` for the FIPS build. Non-default feature sets currently fail to compile ([#8](https://github.com/goodput-dev/ultrallm/issues/8)). The audit-lineage feature also needs a license token at runtime (see [docs/AUDIT_LINEAGE.md](docs/AUDIT_LINEAGE.md)). FIPS mode does not.

For questions about the Additional Use Grant, open an issue or contact the maintainers.
