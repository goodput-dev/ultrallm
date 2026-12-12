# Model Configuration

UltraLLM uses a `model_list` that is compatible with the LiteLLM format and supports
**100+ providers** (104). Each entry maps a user-facing `model_name` to a provider
deployment via `litellm_params`.

## Basic Model Definition

```yaml
model_list:
  - model_name: "gpt-4"              # Name clients use
    litellm_params:
      model: "openai/gpt-4"          # provider/model format
      api_key: "${OPENAI_API_KEY}"
```

## Provider Format

Models are specified as `provider/model-id`:

| Provider | Format | Example |
|----------|--------|---------|
| OpenAI | `openai/model` | `openai/gpt-4` |
| Anthropic | `anthropic/model` | `anthropic/claude-3-5-sonnet-20241022` |
| Groq | `groq/model` | `groq/llama-3.1-70b-versatile` |
| Mistral | `mistral/model` | `mistral/mistral-large-latest` |
| Azure | `azure/deployment` | `azure/gpt-4-deployment` |
| Bedrock | `bedrock/model` | `bedrock/anthropic.claude-3-sonnet` |
| Vertex AI | `vertex_ai/model` | `vertex_ai/gemini-pro` |

## Multiple Deployments

Define multiple deployments for the same model for load balancing and failover:

```yaml
model_list:
  - model_name: "gpt-4"
    litellm_params:
      model: "openai/gpt-4"
      api_key: "${OPENAI_API_KEY}"

  - model_name: "gpt-4"
    litellm_params:
      model: "azure/gpt-4-east"
      api_key: "${AZURE_API_KEY}"
      api_base: "https://myresource-east.openai.azure.com"

  - model_name: "gpt-4"
    litellm_params:
      model: "azure/gpt-4-west"
      api_key: "${AZURE_API_KEY}"
      api_base: "https://myresource-west.openai.azure.com"
```

## Provider-Specific Configuration

### OpenAI

```yaml
- model_name: "gpt-4"
  litellm_params:
    model: "openai/gpt-4"
    api_key: "${OPENAI_API_KEY}"
    api_base: "https://api.openai.com/v1"  # Optional
    organization: "${OPENAI_ORG_ID}"        # Optional
```

### Anthropic

```yaml
- model_name: "claude-3-5-sonnet"
  litellm_params:
    model: "anthropic/claude-3-5-sonnet-20241022"
    api_key: "${ANTHROPIC_API_KEY}"
```

### Azure OpenAI

```yaml
- model_name: "gpt-4"
  litellm_params:
    model: "azure/gpt-4"
    api_key: "${AZURE_API_KEY}"
    api_base: "https://myresource.openai.azure.com"
    api_version: "2024-02-15-preview"
```

### AWS Bedrock

```yaml
- model_name: "claude-3-sonnet"
  litellm_params:
    model: "bedrock/anthropic.claude-3-sonnet-20240229-v1:0"
    aws_access_key_id: "${AWS_ACCESS_KEY_ID}"
    aws_secret_access_key: "${AWS_SECRET_ACCESS_KEY}"
    aws_region_name: "us-east-1"
```

### Google Vertex AI

```yaml
- model_name: "gemini-pro"
  litellm_params:
    model: "vertex_ai/gemini-pro"
    vertex_project: "${GOOGLE_PROJECT_ID}"
    vertex_location: "us-central1"
```

### Groq

```yaml
- model_name: "llama-3.1-70b"
  litellm_params:
    model: "groq/llama-3.1-70b-versatile"
    api_key: "${GROQ_API_KEY}"
```

### Local Models (Ollama)

```yaml
- model_name: "llama3"
  litellm_params:
    model: "ollama/llama3"
    api_base: "http://localhost:11434"
```

## Model Aliases

Create user-friendly aliases:

```yaml
model_list:
  # Users can request "fast" instead of the full model name
  - model_name: "fast"
    litellm_params:
      model: "groq/llama-3.1-8b-instant"
      api_key: "${GROQ_API_KEY}"

  # Or "smart" for the most capable model
  - model_name: "smart"
    litellm_params:
      model: "anthropic/claude-3-5-sonnet-20241022"
      api_key: "${ANTHROPIC_API_KEY}"
```

## `litellm_params` Reference

Recognized keys on each deployment's `litellm_params`:

| Key | Description |
|-----|-------------|
| `model` | `provider/model-id` (required) |
| `api_key` | Provider API key |
| `api_base` | Override base URL |
| `api_version` | API version (required for Azure) |
| `rpm` / `tpm` | Per-deployment requests / tokens per minute |
| `order` | Deployment priority (lower = higher priority) |
| `weight` | Weight for `weighted` routing |
| `timeout` / `stream_timeout` | Request / streaming timeout (seconds) |
| `aws_access_key_id`, `aws_secret_access_key`, `aws_region_name`, `aws_session_token` | Bedrock / SageMaker |
| `vertex_project`, `vertex_location` | Google Vertex AI |

Any additional keys (e.g. `temperature`, `organization`) are passed through to the
provider as default request parameters:

```yaml
- model_name: "gpt-4"
  litellm_params:
    model: "openai/gpt-4"
    api_key: "${OPENAI_API_KEY}"
    organization: "${OPENAI_ORG_ID}"
    temperature: 0.7
    max_tokens: 4096
```

## Model Info

The optional `model_info` block declares capabilities and pricing. It has a fixed schema:

```yaml
- model_name: "gpt-4"
  litellm_params:
    model: "openai/gpt-4"
    api_key: "${OPENAI_API_KEY}"
  model_info:
    max_tokens: 8192
    input_cost_per_token: 0.00003
    output_cost_per_token: 0.00006
    supports_streaming: true
    supports_function_calling: true
    supports_vision: false
```

## Rate Limits per Model

```yaml
- model_name: "gpt-4"
  litellm_params:
    model: "openai/gpt-4"
    api_key: "${OPENAI_API_KEY}"
  rpm: 500    # Requests per minute
  tpm: 100000 # Tokens per minute
```

## Tags for Deployment Filtering

Tag deployments for filtered routing:

```yaml
model_list:
  - model_name: "gpt-4"
    litellm_params:
      model: "openai/gpt-4"
      api_key: "${OPENAI_API_KEY}"
    tags:
      - "production"
      - "us-region"
      - "fast"

  - model_name: "gpt-4"
    litellm_params:
      model: "azure/gpt-4"
      api_key: "${AZURE_API_KEY}"
    tags:
      - "production"
      - "eu-region"
      - "compliant"

  - model_name: "gpt-4"
    litellm_params:
      model: "openai/gpt-4"
      api_key: "${OPENAI_API_KEY_DEV}"
    tags:
      - "development"
      - "testing"
```

Enable tag filtering in router settings:

```yaml
router_settings:
  enable_tag_filtering: true
```

Clients can request specific deployments by tag:

```bash
curl -X POST http://localhost:4000/v1/chat/completions \
  -H "Authorization: Bearer $API_KEY" \
  -d '{
    "model": "gpt-4",
    "messages": [{"role": "user", "content": "Hello"}],
    "metadata": {"tags": ["eu-region", "compliant"]}
  }'
```

## Default Models

Configure default models when clients don't specify one:

```yaml
general_settings:
  completion_model: "gpt-4"           # Default for chat completions
  embedding_model: "text-embedding-3-small"  # Default for embeddings
  moderation_model: "text-moderation-stable" # Default for moderation
  image_generation_model: "dall-e-3"  # Default for image generation
```

Example - request without model:

```bash
# Uses default completion_model (gpt-4)
curl -X POST http://localhost:4000/v1/chat/completions \
  -H "Authorization: Bearer $API_KEY" \
  -d '{"messages": [{"role": "user", "content": "Hello"}]}'
```
