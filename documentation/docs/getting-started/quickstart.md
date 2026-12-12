# Quick Start

This guide walks you through setting up UltraLLM and making your first request. If you already run LiteLLM, your existing config works unchanged — see [Migrate from LiteLLM](../litellm-compatibility.md).

## 1. Configure Environment

Set your LLM provider API keys:

```bash
export OPENAI_API_KEY="sk-..."
export ANTHROPIC_API_KEY="sk-ant-..."
export GROQ_API_KEY="gsk_..."
```

## 2. Start the Server

Start with the development configuration:

```bash
./target/release/ultrallm server --dev
```

Or with a custom configuration file:

```bash
./target/release/ultrallm server --config config.yaml
```

You should see:

```
INFO Starting UltraLLM proxy server
INFO Server listening on 0.0.0.0:4000
```

## 3. Create Admin User

In a new terminal:

```bash
./target/release/ultrallm admin create-user \
  --email admin@example.com \
  --username admin \
  --password your-secure-password \
  --admin
```

## 4. Create API Key

```bash
./target/release/ultrallm admin create-api-key \
  --user-email admin@example.com \
  --name "My First API Key"
```

!!! warning "Save Your API Key"
    The API key is shown only once. Save it securely!

## 5. Make a Request

### Using cURL

```bash
curl -X POST http://127.0.0.1:4000/v1/chat/completions \
  -H "Content-Type: application/json" \
  -H "Authorization: Bearer YOUR-API-KEY" \
  -d '{
    "model": "gpt-4",
    "messages": [{"role": "user", "content": "Hello!"}]
  }'
```

### Using Python (OpenAI SDK)

```python
from openai import OpenAI

client = OpenAI(
    api_key="YOUR-API-KEY",
    base_url="http://127.0.0.1:4000/v1"
)

# Non-streaming
response = client.chat.completions.create(
    model="gpt-4",
    messages=[{"role": "user", "content": "Hello!"}]
)
print(response.choices[0].message.content)

# Streaming
stream = client.chat.completions.create(
    model="gpt-4",
    messages=[{"role": "user", "content": "Tell me a story"}],
    stream=True
)
for chunk in stream:
    if chunk.choices[0].delta.content:
        print(chunk.choices[0].delta.content, end="")
```

### Using JavaScript (OpenAI SDK)

```javascript
import OpenAI from 'openai';

const client = new OpenAI({
  apiKey: 'YOUR-API-KEY',
  baseURL: 'http://127.0.0.1:4000/v1',
});

const response = await client.chat.completions.create({
  model: 'gpt-4',
  messages: [{ role: 'user', content: 'Hello!' }],
});

console.log(response.choices[0].message.content);
```

## 6. Explore the API

### Health Check

```bash
curl http://127.0.0.1:4000/health
```

### List Models

```bash
curl http://127.0.0.1:4000/v1/models \
  -H "Authorization: Bearer YOUR-API-KEY"
```

### API Documentation

Open in your browser:

- Swagger UI: [http://127.0.0.1:4000/swagger-ui](http://127.0.0.1:4000/swagger-ui)
- ReDoc: [http://127.0.0.1:4000/redoc](http://127.0.0.1:4000/redoc)

### Metrics

```bash
curl http://127.0.0.1:4000/metrics
```

## Example Configuration

Create a `config.yaml` file:

```yaml
database:
  url: "sqlite://ultrallm.db"

server:
  host: "0.0.0.0"
  port: 4000

auth:
  jwt_secret: "${JWT_SECRET}"
  master_key: "${MASTER_KEY}"

model_list:
  - model_name: "gpt-4"
    litellm_params:
      model: "openai/gpt-4"
      api_key: "${OPENAI_API_KEY}"

  - model_name: "gpt-3.5-turbo"
    litellm_params:
      model: "openai/gpt-3.5-turbo"
      api_key: "${OPENAI_API_KEY}"

  - model_name: "claude-3-5-sonnet"
    litellm_params:
      model: "anthropic/claude-3-5-sonnet-20241022"
      api_key: "${ANTHROPIC_API_KEY}"

  - model_name: "llama-3.1-70b"
    litellm_params:
      model: "groq/llama-3.1-70b-versatile"
      api_key: "${GROQ_API_KEY}"

router_settings:
  routing_strategy: "lowest_cost"
  fallbacks:
    - "gpt-3.5-turbo"
  retry_policy:
    max_retries: 3
    backoff_factor: 2.0
```

## Harden Before Production

Before exposing UltraLLM, run the built-in hardening audit:

```bash
./target/release/ultrallm doctor --config config.yaml   # exits non-zero on any FAIL
```

It flags weak/default secrets, wildcard CORS, missing TLS, and SSRF-prone provider endpoints. See [Hardening](../security/hardening.md).

## Next Steps

- [Configuration Overview](../configuration/overview.md) - Deep dive into configuration options
- [Cost Tracking](../features/cost-tracking.md) - Set up budgets and track spending
- [Guardrails](../features/guardrails.md) - Add safety checks to your requests
- [Trust & Security](../security/index.md) - Audit lineage, provenance, FIPS, air-gap
