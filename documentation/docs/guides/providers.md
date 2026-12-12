# Provider Setup Guide

UltraLLM speaks one OpenAI-compatible API in front of **100+ providers** (104 and counting). Every model is declared in `model_list` and routed by the `provider/model` prefix in `litellm_params.model`:

```yaml
model_list:
  - model_name: "my-model"          # the name your clients call
    litellm_params:
      model: "<provider>/<model>"   # e.g. openai/gpt-4, anthropic/claude-3-5-sonnet-20241022
      api_key: "${PROVIDER_API_KEY}"
      api_base: "https://..."       # optional: override the endpoint (see below)
```

## Configuring `api_base`

`api_base` overrides the upstream endpoint for a model. Set it whenever you are not hitting a provider's public cloud default — self-hosted/OpenAI-compatible servers (vLLM, Ollama, LM Studio, TGI), Azure resources, gateways, or in-boundary mirrors for air-gapped deployments. Any provider that exposes an OpenAI-compatible API can be reached with the `openai/` prefix plus its `api_base`.

> Air-gap note: in `--offline` mode, point every `api_base` at an in-boundary host. `ultrallm doctor` flags private/loopback/link-local or cloud-metadata (`169.254.169.254`) `api_base` values as SSRF risks — review them before deploying. See [Hardening](../../../docs/HARDENING.md) and [Air-Gapped Operation](../../../docs/AIRGAP.md).

The sections below cover the most common providers; the same `provider/model` + `api_base` pattern extends to the full set.

## OpenAI

### Configuration

```yaml
model_list:
  - model_name: "gpt-4"
    litellm_params:
      model: "openai/gpt-4"
      api_key: "${OPENAI_API_KEY}"

  - model_name: "gpt-4-turbo"
    litellm_params:
      model: "openai/gpt-4-turbo"
      api_key: "${OPENAI_API_KEY}"

  - model_name: "gpt-3.5-turbo"
    litellm_params:
      model: "openai/gpt-3.5-turbo"
      api_key: "${OPENAI_API_KEY}"
```

### Environment Variables

```bash
export OPENAI_API_KEY="sk-..."
export OPENAI_ORG_ID="org-..."  # Optional
```

### Available Models

- `gpt-4`, `gpt-4-turbo`, `gpt-4o`
- `gpt-3.5-turbo`
- `text-embedding-3-small`, `text-embedding-3-large`

## Anthropic

### Configuration

```yaml
model_list:
  - model_name: "claude-3-5-sonnet"
    litellm_params:
      model: "anthropic/claude-3-5-sonnet-20241022"
      api_key: "${ANTHROPIC_API_KEY}"

  - model_name: "claude-3-opus"
    litellm_params:
      model: "anthropic/claude-3-opus-20240229"
      api_key: "${ANTHROPIC_API_KEY}"

  - model_name: "claude-3-haiku"
    litellm_params:
      model: "anthropic/claude-3-haiku-20240307"
      api_key: "${ANTHROPIC_API_KEY}"
```

### Environment Variables

```bash
export ANTHROPIC_API_KEY="sk-ant-..."
```

### Prompt Caching

Anthropic supports prompt caching for reduced costs:

```yaml
- model_name: "claude-3-5-sonnet"
  litellm_params:
    model: "anthropic/claude-3-5-sonnet-20241022"
    api_key: "${ANTHROPIC_API_KEY}"
    cache_control: true  # Enable caching
```

## Azure OpenAI

### Configuration

```yaml
model_list:
  - model_name: "gpt-4"
    litellm_params:
      model: "azure/gpt-4"
      api_key: "${AZURE_API_KEY}"
      api_base: "https://your-resource.openai.azure.com"
      api_version: "2024-02-15-preview"
```

### Environment Variables

```bash
export AZURE_API_KEY="..."
export AZURE_API_BASE="https://your-resource.openai.azure.com"
export AZURE_API_VERSION="2024-02-15-preview"
```

### Multi-Region Setup

```yaml
model_list:
  - model_name: "gpt-4"
    litellm_params:
      model: "azure/gpt-4-east"
      api_key: "${AZURE_API_KEY}"
      api_base: "https://eastus.openai.azure.com"
    model_info:
      region: "eastus"

  - model_name: "gpt-4"
    litellm_params:
      model: "azure/gpt-4-west"
      api_key: "${AZURE_API_KEY}"
      api_base: "https://westus.openai.azure.com"
    model_info:
      region: "westus"
```

## AWS Bedrock

### Configuration

```yaml
model_list:
  - model_name: "claude-3-sonnet"
    litellm_params:
      model: "bedrock/anthropic.claude-3-sonnet-20240229-v1:0"
      aws_access_key_id: "${AWS_ACCESS_KEY_ID}"
      aws_secret_access_key: "${AWS_SECRET_ACCESS_KEY}"
      aws_region_name: "us-east-1"

  - model_name: "llama-3-70b"
    litellm_params:
      model: "bedrock/meta.llama3-70b-instruct-v1:0"
      aws_access_key_id: "${AWS_ACCESS_KEY_ID}"
      aws_secret_access_key: "${AWS_SECRET_ACCESS_KEY}"
      aws_region_name: "us-east-1"
```

### Environment Variables

```bash
export AWS_ACCESS_KEY_ID="..."
export AWS_SECRET_ACCESS_KEY="..."
export AWS_DEFAULT_REGION="us-east-1"
```

### IAM Policy

```json
{
  "Version": "2012-10-17",
  "Statement": [
    {
      "Effect": "Allow",
      "Action": [
        "bedrock:InvokeModel",
        "bedrock:InvokeModelWithResponseStream"
      ],
      "Resource": "*"
    }
  ]
}
```

## Google Vertex AI

### Configuration

```yaml
model_list:
  - model_name: "gemini-pro"
    litellm_params:
      model: "vertex_ai/gemini-pro"
      vertex_project: "${GOOGLE_PROJECT_ID}"
      vertex_location: "us-central1"

  - model_name: "gemini-1.5-pro"
    litellm_params:
      model: "vertex_ai/gemini-1.5-pro"
      vertex_project: "${GOOGLE_PROJECT_ID}"
      vertex_location: "us-central1"
```

### Authentication

```bash
# Set up Application Default Credentials
gcloud auth application-default login

# Or use service account
export GOOGLE_APPLICATION_CREDENTIALS="/path/to/service-account.json"
export GOOGLE_PROJECT_ID="your-project-id"
```

## Groq

### Configuration

```yaml
model_list:
  - model_name: "llama-3.1-70b"
    litellm_params:
      model: "groq/llama-3.1-70b-versatile"
      api_key: "${GROQ_API_KEY}"

  - model_name: "llama-3.1-8b"
    litellm_params:
      model: "groq/llama-3.1-8b-instant"
      api_key: "${GROQ_API_KEY}"

  - model_name: "mixtral-8x7b"
    litellm_params:
      model: "groq/mixtral-8x7b-32768"
      api_key: "${GROQ_API_KEY}"
```

### Environment Variables

```bash
export GROQ_API_KEY="gsk_..."
```

## Mistral

### Configuration

```yaml
model_list:
  - model_name: "mistral-large"
    litellm_params:
      model: "mistral/mistral-large-latest"
      api_key: "${MISTRAL_API_KEY}"

  - model_name: "mistral-medium"
    litellm_params:
      model: "mistral/mistral-medium-latest"
      api_key: "${MISTRAL_API_KEY}"
```

### Environment Variables

```bash
export MISTRAL_API_KEY="..."
```

## Cohere

### Configuration

```yaml
model_list:
  - model_name: "command-r-plus"
    litellm_params:
      model: "cohere/command-r-plus"
      api_key: "${COHERE_API_KEY}"

  - model_name: "embed-english"
    litellm_params:
      model: "cohere/embed-english-v3.0"
      api_key: "${COHERE_API_KEY}"
```

## Local Models

### Ollama

```yaml
model_list:
  - model_name: "llama3"
    litellm_params:
      model: "ollama/llama3"
      api_base: "http://localhost:11434"

  - model_name: "codellama"
    litellm_params:
      model: "ollama/codellama"
      api_base: "http://localhost:11434"
```

Start Ollama:

```bash
ollama serve
ollama pull llama3
```

### vLLM

```yaml
model_list:
  - model_name: "llama-3-70b"
    litellm_params:
      model: "openai/meta-llama/Meta-Llama-3-70B-Instruct"
      api_base: "http://localhost:8000/v1"
      api_key: "dummy"  # vLLM doesn't require key
```

Start vLLM:

```bash
python -m vllm.entrypoints.openai.api_server \
  --model meta-llama/Meta-Llama-3-70B-Instruct
```

### LM Studio

```yaml
model_list:
  - model_name: "local-model"
    litellm_params:
      model: "openai/local-model"
      api_base: "http://localhost:1234/v1"
      api_key: "lm-studio"
```

## Multi-Provider Setup

Example with fallbacks:

```yaml
model_list:
  # Primary: OpenAI
  - model_name: "gpt-4"
    litellm_params:
      model: "openai/gpt-4"
      api_key: "${OPENAI_API_KEY}"

  # Fallback 1: Azure
  - model_name: "gpt-4-azure"
    litellm_params:
      model: "azure/gpt-4"
      api_key: "${AZURE_API_KEY}"
      api_base: "${AZURE_API_BASE}"

  # Fallback 2: Anthropic
  - model_name: "claude-3-sonnet"
    litellm_params:
      model: "anthropic/claude-3-sonnet-20240229"
      api_key: "${ANTHROPIC_API_KEY}"

router_settings:
  fallbacks:
    - "gpt-4-azure"
    - "claude-3-sonnet"
```
