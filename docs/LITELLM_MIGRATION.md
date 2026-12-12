# LiteLLM Migration Guide

Quick reference for migrating from LiteLLM to UltraLLM.

## Why migrate now

On **24 March 2026**, a malicious `litellm` release was published to PyPI via a compromised maintainer account that bypassed CI/CD. The payload harvested credentials and moved laterally inside Kubernetes; the blast radius spanned the package's ~95M monthly downloads, with named enterprise victims and a national-CERT advisory. Follow-on critical CVEs (including an unauth RCE chain) landed on the CISA KEV list. The root cause is structural: a large Python dependency tree installed directly into production has an enormous, hard-to-attest attack surface.

UltraLLM is the same OpenAI-compatible API — faster, and built so that class of incident is *structurally* much harder:

- a **single, signed, dependency-light Rust binary** (no dependency tree to swap) — every release is cosign-signed, SBOM'd, and SLSA-attested ([docs/PROVENANCE.md](PROVENANCE.md));
- **tamper-evident audit lineage** you can hand an auditor ([docs/AUDIT_LINEAGE.md](AUDIT_LINEAGE.md));
- **FIPS** and **air-gapped, no-phone-home** operation ([docs/FIPS.md](FIPS.md), [docs/AIRGAP.md](AIRGAP.md));
- **secure-by-default** with a one-command audit (`ultrallm doctor`).

And the governance LiteLLM gates behind its Enterprise tier (virtual keys, per-key budgets/quotas) stays in the **free core**. Migration is config-compatible — your existing `litellm_config.yaml` works as-is.

## 5-Minute Migration

```bash
# Step 1: Your LiteLLM config works as-is
cp litellm_config.yaml config.yaml

# Step 2: Run UltraLLM
docker run -p 4000:4000 \
  -v ./config.yaml:/app/config.yaml \
  -e OPENAI_API_KEY=$OPENAI_API_KEY \
  ultrallm/ultrallm

# Step 3: Update client URL
# Just change base_url from litellm:4000 to ultrallm:4000
```

## Config Format

Your LiteLLM config works without changes:

```yaml
model_list:
  - model_name: "gpt-4"
    litellm_params:
      model: "openai/gpt-4"
      api_key: "${OPENAI_API_KEY}"

router_settings:
  routing_strategy: "simple"
  fallbacks: ["gpt-3.5-turbo"]
```

## Environment Variables

| LiteLLM | UltraLLM | Notes |
|---------|----------|-------|
| `LITELLM_MASTER_KEY` | `MASTER_KEY` | **Both work** |
| `LITELLM_DATABASE_URL` | `DATABASE_URL` | **Both work** |
| `LITELLM_SECRET_KEY` | `JWT_SECRET` | Token signing |
| `LITELLM_SALT_KEY` | `SALT_KEY` | Key hashing |
| All provider keys | Same | No changes |

## API Endpoints

All LiteLLM endpoints work:

| Endpoint | Status |
|----------|--------|
| `POST /v1/chat/completions` | Supported |
| `POST /v1/completions` | Supported |
| `POST /v1/embeddings` | Supported |
| `POST /v1/rerank` | Supported |
| `GET /v1/models` | Supported |
| `POST /key/generate` | Supported |
| `GET /key/info` | Supported |
| `POST /user/new` | Supported |
| `GET /health/liveliness` | Supported |
| `GET /health/readiness` | Supported |
| `GET /cache/ping` | Supported |

## Callbacks to Plugins

| LiteLLM Callback | UltraLLM Hook |
|------------------|---------------|
| `success_callback` | `on_response` |
| `failure_callback` | `on_error` |
| `async_success_callback` | `on_complete` |
| `pre_call_callback` | `on_request` |

### Example Conversion

**LiteLLM (Python):**
```python
def log_request(kwargs, response, start_time, end_time):
    print(f"Model: {kwargs['model']}")

litellm.success_callback = [log_request]
```

**UltraLLM (Rhai):**
```rhai
// plugins/logger.rhai
fn on_response(ctx) {
    log_info(`Model: ${ctx.request.model}`);
    ctx
}
```

```toml
# plugins/logger.toml
[metadata]
name = "logger"
version = "1.0.0"
hooks = ["on_response"]
enabled = true
```

## Performance Gains

| Metric | LiteLLM | UltraLLM |
|--------|---------|----------|
| Memory | ~500MB | ~50MB |
| Latency | 10-50ms | <1ms |
| RPS | 500-1K | 5K-10K |
| Startup | 5-10s | <1s |

## Common Issues

### "Model not found"

Use `provider/model` format:
```yaml
# Wrong: model: "gpt-4"
# Right: model: "openai/gpt-4"
```

### "Auth failed"

Check env vars:
```bash
echo $OPENAI_API_KEY
echo $MASTER_KEY  # or $LITELLM_MASTER_KEY
```

### "Database error"

Use explicit paths:
```yaml
# Wrong: sqlite://data/db.sqlite
# Right: sqlite://./data/db.sqlite
```

## Full Documentation

- [Detailed Migration Guide](../documentation/docs/guides/migration.md)
- [Plugin Quick Start](PLUGIN_QUICKSTART.md)
- [Plugin System Reference](PLUGIN_SYSTEM.md)
- [LiteLLM Compatibility](../documentation/docs/litellm-compatibility.md)
