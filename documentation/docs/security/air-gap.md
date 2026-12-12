# Air-Gapped Operation

!!! info "Free core (offline mode) + enterprise (offline license)"
    This page summarizes the canonical reference at `docs/AIRGAP.md`.

UltraLLM runs fully disconnected, in your boundary, coupled to no cloud — and it never phones home. `--offline` makes that guarantee explicit and **fails closed**.

## Enabling

```bash
ultrallm server --config prod.yaml --offline
# or: security.offline: true ; or ULTRALLM_OFFLINE=1
```

On startup, offline mode refuses to run if the config references anything that reaches an external network:

- external observability **callbacks** (Langfuse / Datadog / Sentry / LangSmith)
- **bucket logging** (S3 / GCS / Azure)
- external **secret managers** (Vault / AWS / Azure / GCP) — `env` and `kubernetes` are local and allowed

If clean, it logs `Air-gapped mode active`.

!!! note "Conservative by design"
    Better to refuse startup than to silently leak. **Not yet auto-validated** (operator must ensure these point in-boundary): provider `api_base` URLs, cloud embedding providers for semantic cache/routing, and metrics exporter endpoints. Use `ultrallm doctor` to surface SSRF-prone `api_base` values.

## Minimal image

`Dockerfile.distroless` builds an air-gap-oriented image:

- `gcr.io/distroless/cc-debian12` (no shell/package manager, runs as nonroot)
- built **without `local-embeddings`**, which removes the Hugging Face model-download code path entirely
- defaults to `--offline`
- no `curl` HEALTHCHECK — use orchestrator probes against `GET /health`

```bash
docker build -f Dockerfile.distroless -t ultrallm:airgapped .
```

## No phone-home

There is no telemetry, license server, or update check that reaches out. The model pricing database is compiled into the binary (`include_str!`), so cost tracking works offline. The enterprise license is verified **entirely offline** (Ed25519 token; `ULTRALLM_LICENSE` / `ULTRALLM_LICENSE_FILE`).

## Offline semantic features

If you use semantic caching/routing with local embeddings, pre-seed the model cache (the build downloads models from Hugging Face on first use otherwise). For strict air-gap, prefer the distroless image (built without `local-embeddings`) or a pre-populated cache directory.

See `docs/AIRGAP.md` for the full reference.
