# UltraLLM Quick Start Guide

This guide will help you get up and running with UltraLLM in minutes.

## Prerequisites

- Rust 1.70+ installed
- OpenAI and/or Anthropic API keys

## Step 1: Build the Project

```bash
cargo build --release
```

The binary will be located at `./target/release/ultrallm`

## Step 2: Set Up Configuration

Create a configuration file or use the provided example:

```bash
cp examples/working_config.yaml config.yaml
```

Edit `config.yaml` and set your API keys as environment variables:

```bash
export OPENAI_API_KEY="sk-your-openai-key"
export ANTHROPIC_API_KEY="sk-ant-your-anthropic-key"
```

## Step 3: Initialize the Database

The database will be automatically initialized when you create your first user.

## Step 4: Create an Admin User

```bash
./target/release/ultrallm admin create-user \
  --email admin@example.com \
  --username admin \
  --password your-secure-password \
  --admin
```

## Step 5: Create an API Key

```bash
./target/release/ultrallm admin create-api-key \
  --user-email admin@example.com \
  --name "My API Key"
```

**Important:** Save the API key that is displayed - it won't be shown again!

## Step 6: Start the Server

```bash
./target/release/ultrallm server --config config.yaml
```

Or use the development configuration:

```bash
./target/release/ultrallm server --dev
```

The server will start on `http://127.0.0.1:4000`

## Step 7: Make Your First Request

### Using cURL:

```bash
curl -X POST http://127.0.0.1:4000/v1/chat/completions \
  -H "Content-Type: application/json" \
  -H "Authorization: Bearer YOUR-API-KEY" \
  -d '{
    "model": "gpt-3.5-turbo",
    "messages": [
      {"role": "user", "content": "Hello! How are you?"}
    ]
  }'
```

### Using Python (OpenAI SDK):

```python
from openai import OpenAI

client = OpenAI(
    api_key="YOUR-API-KEY",
    base_url="http://127.0.0.1:4000/v1"
)

response = client.chat.completions.create(
    model="gpt-3.5-turbo",
    messages=[
        {"role": "user", "content": "Hello! How are you?"}
    ]
)

print(response.choices[0].message.content)
```

## Admin CLI Commands

### List all users:
```bash
./target/release/ultrallm admin list-users
```

### List API keys for a user:
```bash
./target/release/ultrallm admin list-api-keys --user-email admin@example.com
```

### List all API keys:
```bash
./target/release/ultrallm admin list-api-keys
```

## API Endpoints

- **Health Check:** `GET /health`
- **Readiness Check:** `GET /ready`
- **Chat Completions:** `POST /v1/chat/completions`
- **Embeddings:** `POST /v1/embeddings`
- **List Models:** `GET /v1/models`
- **Prometheus Metrics:** `GET /metrics`
- **API Documentation:** `GET /redoc` (if enabled)

## Configuration Options

See `examples/working_config.yaml` for a full example with comments.

Key configuration sections:
- `database`: Database connection and pooling
- `server`: HTTP server settings
- `auth`: JWT and API key configuration
- `model_list`: Available models and their providers
- `router_settings`: Routing strategy (round-robin, least-latency, cost-based, semantic)
- `intents`: Intent definitions for semantic routing (see [SEMANTIC_ROUTING.md](./SEMANTIC_ROUTING.md))
- `metrics`: Prometheus metrics configuration
- `rate_limiting`: Request rate limiting

## Environment Variables

You can reference environment variables in your config using `${VAR_NAME}` syntax:

```yaml
model_list:
  - model_name: "gpt-4"
    litellm_params:
      model: "openai/gpt-4"
      api_key: "${OPENAI_API_KEY}"
```

## Features

- ✅ OpenAI-compatible API
- ✅ Support for 25+ LLM providers
- ✅ JWT and API key authentication
- ✅ Per-user/per-key rate limiting
- ✅ Cost tracking and budget management
- ✅ Request logging and analytics
- ✅ Prometheus metrics
- ✅ SQLite and PostgreSQL support
- ✅ Connection pooling
- ✅ Model fallbacks and load balancing
- ✅ **Semantic routing** - Intent-based model selection using embeddings (see [SEMANTIC_ROUTING.md](./SEMANTIC_ROUTING.md))

## Troubleshooting

### Database connection errors
- Ensure the database file path is writable (for SQLite)
- Check database URL format is correct
- Verify PostgreSQL is running (if using PostgreSQL)

### Authentication errors
- Verify your API key is correct
- Check the Authorization header format: `Bearer YOUR-API-KEY`
- Ensure the user/API key is active

### Model not found errors
- Check the model name matches one in your `model_list`
- Verify the provider API key is set correctly
- Ensure environment variables are exported

## Next Steps

- Set up cost tracking budgets
- Configure Prometheus metrics collection
- Set up model fallbacks and load balancing
- Enable [semantic routing](./SEMANTIC_ROUTING.md) for intelligent intent-based model selection
- Deploy to production with PostgreSQL
- Configure SSL/TLS for production use

## Support

For issues and feature requests, visit the GitHub repository.
