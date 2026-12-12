# Air-Gapped Operation

*MIT core. The offline license check used by the enterprise audit feature is BSL-1.1.*

UltraLLM sends no telemetry and makes no license or update calls. `--offline` adds a startup check that **fails closed** when the config contains settings that imply egress.

## Enabling

```bash
ultrallm server --config prod.yaml --offline
# or security.offline: true in the config, or ULTRALLM_OFFLINE=1
```

With offline mode on, startup aborts if the config contains:

- a `callbacks` section (any callback, for example Langfuse, Datadog, Sentry or LangSmith)
- a `bucket_logging` section (S3 / GCS / Azure)
- a `secrets.providers` entry of type `vault`, `aws`, `azure` or `gcp` (`env` and `kubernetes` are allowed)

If none are present, the server logs `Air-gapped mode active`.

**Not checked:** provider `api_base` URLs, `/v1/images/generations` and `/v1/audio/*` (which always call `api.openai.com` when `OPENAI_API_KEY` is set), the legacy `webhooks` section and webhooks created through `/admin/webhooks`, cloud embedding providers for semantic cache and routing, and metrics or OpenTelemetry exporter endpoints. Make sure these point inside your boundary. `ultrallm doctor` reports `api_base` values that point at metadata, private or loopback IP addresses (see [HARDENING.md](HARDENING.md)).

## Minimal image

`Dockerfile.distroless` builds a smaller image:

- `gcr.io/distroless/cc-debian12:nonroot` runtime (no shell or package manager, runs as uid 65532)
- built with `cache-redis,cache-qdrant,sso-oidc,sso-saml,plugins,enterprise` and **without `local-embeddings`**, which removes the Hugging Face model-download path. It therefore includes the BSL-1.1 enterprise components.
- runs `server --config /app/config.yaml --offline` by default, so mount your config at `/app/config.yaml`
- no `HEALTHCHECK`. Point orchestrator probes at `GET /health`.

```bash
docker build -f Dockerfile.distroless -t ultrallm:airgapped .
```

This is a non-default feature set, and those currently fail to compile ([#8](https://github.com/goodput-dev/ultrallm/issues/8)). CI does not build this image and no prebuilt one is published.

## No phone-home

The model pricing table is compiled into the binary (`include_str!("data/pricing.json")`), so cost tracking works offline. The enterprise license token is checked locally against an Ed25519 public key, with no network call (`ULTRALLM_LICENSE` / `ULTRALLM_LICENSE_FILE`; see [AUDIT_LINEAGE.md](AUDIT_LINEAGE.md)).

## Local embeddings

Builds with `local-embeddings` (included in the default `full` feature set) download embedding models from Hugging Face on first use. For a disconnected deployment, pre-populate the model cache directory or use a build without `local-embeddings`.

Known bugs in this area are tracked in [#19](https://github.com/goodput-dev/ultrallm/issues/19).
