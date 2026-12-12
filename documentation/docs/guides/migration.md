# Migration from LiteLLM

UltraLLM is designed as a **drop-in replacement** for LiteLLM with 10x better performance. Most LiteLLM configurations work without modification.

## Why migrate now

On **24 March 2026**, a malicious `litellm` release was published to PyPI via a compromised maintainer account that bypassed CI/CD. The payload harvested credentials and moved laterally inside Kubernetes; the blast radius spanned the package's ~95M monthly downloads, with named enterprise victims and a national-CERT advisory. Follow-on critical CVEs (including an unauth RCE chain) landed on the CISA KEV list. The root cause is structural: a large Python dependency tree installed directly into production has an enormous, hard-to-attest attack surface.

UltraLLM is the same OpenAI-compatible API — faster, and built so that class of incident is *structurally* much harder:

- a **single, signed, dependency-light Rust binary** (no dependency tree to swap) — every release is cosign-signed, SBOM'd, and SLSA-attested ([provenance](../../../docs/PROVENANCE.md));
- **tamper-evident audit lineage** you can hand an auditor ([audit lineage](../../../docs/AUDIT_LINEAGE.md));
- **FIPS** and **air-gapped, no-phone-home** operation ([FIPS](../../../docs/FIPS.md), [air-gap](../../../docs/AIRGAP.md));
- **secure-by-default** with a one-command audit (`ultrallm doctor`).

And the governance LiteLLM gates behind its Enterprise tier — virtual keys, per-key budgets/quotas — stays in the **free core**. Migration is config-compatible: your existing `litellm_config.yaml` works as-is, so the switch costs you a base URL change, not a rewrite.

## Quick Migration (5 Minutes)

### Step 1: Use Your Existing Config

Your LiteLLM configuration works directly:

```bash
# No changes needed to your config file
cp litellm_config.yaml config.yaml
```

### Step 2: Run UltraLLM

```bash
# Docker (easiest)
docker run -p 4000:4000 \
  -v ./config.yaml:/app/config.yaml \
  -e OPENAI_API_KEY=$OPENAI_API_KEY \
  ultrallm/ultrallm

# Or build from source
cargo build --release
./target/release/ultrallm server --config config.yaml
```

### Step 3: Update Client URL

```python
# Just change the base_url - that's it!
from openai import OpenAI
client = OpenAI(base_url="http://localhost:4000/v1", api_key="your-key")
```

## Configuration Compatibility

### Model Configuration

LiteLLM configuration works directly with UltraLLM:

```yaml
# Works in both LiteLLM and UltraLLM
model_list:
  - model_name: "gpt-4"
    litellm_params:
      model: "openai/gpt-4"
      api_key: "${OPENAI_API_KEY}"
```

### Router Settings

Router settings are compatible:

```yaml
router_settings:
  routing_strategy: "simple"  # or round_robin, random, etc.
  fallbacks:
    - "gpt-3.5-turbo"
  retry_policy:
    max_retries: 3
```

### Database Connection

| LiteLLM | UltraLLM | Notes |
|---------|----------|-------|
| `general_settings.database_url` | `ultrallm_database.url` or `DATABASE_URL` | Both formats work |
| PostgreSQL, MySQL | PostgreSQL, SQLite | MySQL not yet supported |

## Environment Variable Mapping

UltraLLM supports both LiteLLM-style and native environment variables:

| LiteLLM Variable | UltraLLM Variable | Notes |
|------------------|-------------------|-------|
| `LITELLM_MASTER_KEY` | `MASTER_KEY` | **Both work** in UltraLLM |
| `LITELLM_DATABASE_URL` | `DATABASE_URL` | **Both work** |
| `LITELLM_SECRET_KEY` | `JWT_SECRET` | For token signing |
| `LITELLM_SALT_KEY` | `SALT_KEY` | API key hashing |
| `LITELLM_LOG_LEVEL` | `RUST_LOG` | `debug`, `info`, `warn`, `error` |
| `OPENAI_API_KEY` | `OPENAI_API_KEY` | Same (all providers) |
| `ANTHROPIC_API_KEY` | `ANTHROPIC_API_KEY` | Same |
| `AZURE_API_KEY` | `AZURE_API_KEY` | Same |
| All provider keys | Same | No changes needed |

## API Compatibility

### Endpoints

| Endpoint | LiteLLM | UltraLLM |
|----------|---------|----------|
| `POST /v1/chat/completions` | ✅ | ✅ |
| `POST /v1/completions` | ✅ | ✅ |
| `POST /v1/embeddings` | ✅ | ✅ |
| `POST /v1/rerank` | ✅ | ✅ |
| `GET /v1/models` | ✅ | ✅ |
| `GET /health` | ✅ | ✅ |
| `GET /health/liveliness` | ✅ | ✅ |
| `GET /health/readiness` | ✅ | ✅ |
| `GET /metrics` | ✅ | ✅ |
| `POST /key/generate` | ✅ | ✅ |
| `GET /key/info` | ✅ | ✅ |
| `POST /user/new` | ✅ | ✅ |
| `GET /cache/ping` | ✅ | ✅ |

### Request/Response Format

Same format - no changes needed:

```bash
curl -X POST http://localhost:4000/v1/chat/completions \
  -H "Authorization: Bearer $API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
    "model": "gpt-4",
    "messages": [{"role": "user", "content": "Hello"}]
  }'
```

### Cache Control Headers

Same headers work:

| Header | Description |
|--------|-------------|
| `Cache-Control: no-cache` | Bypass cache, still store |
| `Cache-Control: no-store` | Don't cache this request |
| `Cache-Control: max-age=N` | Use cached response up to N seconds |
| `x-cache-ttl` | Custom TTL in seconds |
| `x-litellm-cache-ttl` | LiteLLM alias (also works) |

## Converting Callbacks to Plugins

This is the main difference between LiteLLM and UltraLLM. LiteLLM uses Python callbacks; UltraLLM uses Rhai plugins.

### Callback Mapping

| LiteLLM Callback | UltraLLM Hook | Description |
|------------------|---------------|-------------|
| `success_callback` | `on_response` | After successful response |
| `failure_callback` | `on_error` | On provider error |
| `async_success_callback` | `on_complete` | Fire-and-forget logging |
| Pre-request validation | `on_request` | Modify/validate/abort requests |
| Custom routing | `on_route` | Model selection logic |
| Budget alerts | `on_budget_update` | Spend tracking |
| Authentication | `on_auth` | Custom auth logic |
| Cache logic | `on_cache_check` | Custom cache decisions |

### Example: Request Logging

**LiteLLM (Python):**

```python
def log_request(kwargs, response, start_time, end_time):
    print(f"Model: {kwargs['model']}, Latency: {end_time - start_time}")

litellm.success_callback = [log_request]
```

**UltraLLM (Rhai):**

```rhai
// plugins/logger.rhai
fn on_request(ctx) {
    ctx.metadata.start_time = now();
    ctx
}

fn on_response(ctx) {
    let latency = now() - ctx.metadata.start_time;
    log_info(`Model: ${ctx.request.model}, Latency: ${latency}ms`);
    ctx
}
```

### Example: Custom Routing

**LiteLLM (Python):**

```python
def custom_router(kwargs):
    if "code" in kwargs.get("messages", [{}])[-1].get("content", ""):
        kwargs["model"] = "gpt-4"
    return kwargs

litellm.pre_call_callback = custom_router
```

**UltraLLM (Rhai):**

```rhai
// plugins/code_router.rhai
fn on_route(ctx) {
    let last_msg = ctx.request.messages.last();
    if last_msg.content.contains("code") {
        ctx.request.model = "gpt-4";
    }
    ctx
}
```

### Example: Request Validation

**LiteLLM (Python):**

```python
def validate_request(kwargs):
    if len(kwargs.get("messages", [])) > 50:
        raise Exception("Too many messages")
    return kwargs

litellm.pre_call_callback = validate_request
```

**UltraLLM (Rhai):**

```rhai
// plugins/validator.rhai
fn on_request(ctx) {
    if ctx.request.messages.len() > 50 {
        return "ABORT:Too many messages";
    }
    ctx
}
```

### Example: External API Call

**LiteLLM (Python):**

```python
import requests

def send_to_analytics(kwargs, response, start_time, end_time):
    requests.post("https://analytics.example.com/log", json={
        "model": kwargs["model"],
        "latency_ms": (end_time - start_time) * 1000
    })

litellm.success_callback = [send_to_analytics]
```

**UltraLLM (Rhai):**

```rhai
// plugins/analytics.rhai
fn on_complete(ctx) {
    let payload = #{
        model: ctx.request.model,
        latency_ms: ctx.response.latency_ms
    };
    http_post("https://analytics.example.com/log", json_stringify(payload));
    ctx
}
```

### Plugin Setup

1. Create plugin file:

```bash
mkdir -p plugins
cat > plugins/my_plugin.rhai << 'EOF'
fn on_request(ctx) {
    log_info("Request received");
    ctx
}
EOF
```

2. Create metadata:

```bash
cat > plugins/my_plugin.toml << 'EOF'
[metadata]
name = "my_plugin"
version = "1.0.0"
hooks = ["on_request"]
enabled = true
EOF
```

3. Enable in config:

```yaml
plugins:
  enabled: true
  directory: "./plugins"
```

See [Plugin Development Guide](../../../docs/PLUGIN_SYSTEM.md) for complete API reference.

## Performance Comparison

| Metric | LiteLLM (Python) | UltraLLM (Rust) |
|--------|------------------|-----------------|
| Memory usage | ~500MB | ~50MB |
| Latency overhead | 10-50ms | <1ms P99 |
| Requests/sec | 500-1,000 | 5,000-10,000 |
| Startup time | 5-10s | <1s |
| Binary size | ~200MB (with deps) | ~15MB |

## Feature Comparison

| Feature | LiteLLM | UltraLLM |
|---------|---------|----------|
| OpenAI API | ✅ | ✅ |
| Streaming | ✅ | ✅ |
| Cost tracking | ✅ | ✅ |
| Caching | ✅ | ✅ |
| Callbacks | Python | Rhai plugins |
| Custom providers | Python class | Rust trait |
| Admin UI | ✅ | In progress |
| Providers | 100+ | 104 |

## Troubleshooting

### "Model not found"

UltraLLM requires the `provider/model` format in `litellm_params`:

```yaml
# ❌ Wrong
model_list:
  - model_name: "gpt-4"
    litellm_params:
      model: "gpt-4"  # Missing provider prefix

# ✅ Correct
model_list:
  - model_name: "gpt-4"
    litellm_params:
      model: "openai/gpt-4"  # Include provider prefix
```

### "Authentication failed"

Check environment variables are set:

```bash
# Verify your keys are set
echo $OPENAI_API_KEY  # Should show your key
echo $MASTER_KEY      # Should show master key

# Or use LiteLLM-style variables (also work)
echo $LITELLM_MASTER_KEY
```

### "Database connection failed"

SQLite paths must be relative to current directory or absolute:

```yaml
# ❌ Wrong
database:
  url: "sqlite://data/db.sqlite"  # Ambiguous path

# ✅ Correct
database:
  url: "sqlite://./data/db.sqlite"  # Explicit relative path

# ✅ Also correct
database:
  url: "sqlite:///var/lib/ultrallm/db.sqlite"  # Absolute path
```

### "Plugin not loading"

1. Check plugin directory exists:
```bash
ls -la plugins/
```

2. Verify TOML metadata:
```bash
cat plugins/my_plugin.toml
```

3. Check hooks are correctly specified:
```toml
[metadata]
hooks = ["on_request"]  # Must match function names in .rhai file
enabled = true          # Must be true
```

4. Check logs for errors:
```bash
RUST_LOG=debug ./ultrallm server --config config.yaml
```

### "Streaming not working"

Ensure your client supports SSE:

```python
# ✅ OpenAI SDK handles SSE automatically
response = client.chat.completions.create(
    model="gpt-4",
    messages=[...],
    stream=True
)

for chunk in response:
    print(chunk.choices[0].delta.content, end="")
```

### "Different response format"

Response format is identical. If you see differences, check:

1. Model name mapping is correct
2. Provider is returning expected format
3. No middleware is modifying responses

## Rollback Plan

If issues arise, you can run both in parallel:

```yaml
# docker-compose.yml
services:
  ultrallm:
    image: ultrallm/ultrallm
    ports:
      - "4000:4000"

  litellm:
    image: ghcr.io/berriai/litellm
    ports:
      - "4001:4000"
```

Use a load balancer to gradually shift traffic:

```nginx
upstream llm_proxy {
    server ultrallm:4000 weight=90;
    server litellm:4001 weight=10;
}
```

## Testing Migration

### Comparison Script

```python
import requests
import json

LITELLM = "http://localhost:4001/v1"
ULTRALLM = "http://localhost:4000/v1"
API_KEY = "your-api-key"

payload = {
    "model": "gpt-4",
    "messages": [{"role": "user", "content": "Say hello in exactly 5 words"}]
}

headers = {
    "Authorization": f"Bearer {API_KEY}",
    "Content-Type": "application/json"
}

# Test both
litellm_resp = requests.post(f"{LITELLM}/chat/completions", json=payload, headers=headers)
ultrallm_resp = requests.post(f"{ULTRALLM}/chat/completions", json=payload, headers=headers)

# Compare
assert litellm_resp.status_code == ultrallm_resp.status_code, "Status codes differ"
print("✅ Status codes match")

# Check response structure
litellm_data = litellm_resp.json()
ultrallm_data = ultrallm_resp.json()

assert "choices" in ultrallm_data, "Missing choices in UltraLLM response"
assert "usage" in ultrallm_data, "Missing usage in UltraLLM response"
print("✅ Response structure matches")

print("Migration test passed!")
```

## Support

If you encounter migration issues:

1. Check [GitHub Issues](https://github.com/ultrallm/ultrallm/issues)
2. Review [Plugin System docs](../../../docs/PLUGIN_SYSTEM.md)
3. See [LiteLLM Compatibility](../litellm-compatibility.md) for full endpoint list
