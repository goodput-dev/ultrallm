# UltraLLM Python SDK

High-performance Python bindings for UltraLLM, providing unified access to **104+ LLM providers** with intelligent routing, cost tracking, and streaming support.

**Drop-in replacement for LiteLLM** with 10x better performance.

## Features

- **104+ LLM Providers**: OpenAI, Anthropic, Google, Azure, AWS Bedrock, Groq, Mistral, and more
- **LiteLLM Compatible**: Use `import ultrallm as litellm` as a drop-in replacement
- **Unified API**: Single interface for all providers with OpenAI-compatible format
- **Intelligent Routing**: Multiple strategies (latency, cost, round-robin, weighted, adaptive)
- **Cost Tracking**: Built-in pricing database with 800+ models
- **Token Counting**: Accurate token counting with tiktoken (optional)
- **Caching**: Local and Redis caching support
- **Streaming Support**: Sync and async streaming with iterator protocols
- **High Performance**: Native Rust implementation via PyO3

## LiteLLM Compatibility

UltraLLM is designed as a **drop-in replacement** for LiteLLM:

```python
# Just change the import!
import ultrallm as litellm

# Works exactly like LiteLLM
litellm.api_key = "sk-..."

response = litellm.completion(
    model="gpt-4",  # Auto-mapped to openai/gpt-4
    messages=[{"role": "user", "content": "Hello!"}]
)
print(response.choices[0].message.content)
```

### Supported Features

| Feature | Status |
|---------|--------|
| `completion()` / `acompletion()` | ✅ Supported |
| `embedding()` / `aembedding()` | ✅ Supported |
| `text_completion()` | ✅ Supported |
| `batch_completion()` | ✅ Supported |
| `Router` with `model_list` format | ✅ Supported |
| `token_counter()` | ✅ Supported (tiktoken optional) |
| `register_model()` | ✅ Supported |
| `enable_cache()` | ✅ Supported (local + Redis) |
| Module-level `api_key`, `callbacks` | ✅ Supported |
| `get_max_tokens()` | ✅ Supported |

### Not Supported

These features are intentionally not implemented:

| Feature | Reason |
|---------|--------|
| `fine_tuning.*` | Fine-tuning is provider-specific; use provider APIs directly |
| `moderation` | Use guardrails on the UltraLLM proxy server |
| `transcription` | Audio APIs planned for future release |
| `image_generation` | Image APIs planned for future release |
| `assistants` | OpenAI-specific; use OpenAI SDK directly |

## Installation

### From Source (Development)

```bash
cd ultrallm-python

# Using uv (recommended)
uv sync
uv run maturin develop

# Or using pip
pip install maturin
maturin develop
```

### Build Wheel

```bash
maturin build --release
pip install target/wheels/ultrallm-*.whl
```

## Quick Start

### LiteLLM-Style Usage

```python
import ultrallm as litellm

# Set API key (or use OPENAI_API_KEY env var)
litellm.api_key = "sk-..."

# Simple completion
response = litellm.completion(
    model="gpt-4",
    messages=[{"role": "user", "content": "Hello!"}]
)
print(response.choices[0].message.content)

# Async
import asyncio

async def main():
    response = await litellm.acompletion(
        model="claude-3-5-sonnet",
        messages=[{"role": "user", "content": "Hello!"}]
    )
    print(response.choices[0].message.content)

asyncio.run(main())

# Streaming
for chunk in litellm.completion(
    model="gpt-4",
    messages=[{"role": "user", "content": "Count to 5"}],
    stream=True
):
    print(chunk.content, end="", flush=True)

# Token counting
count = litellm.token_counter(model="gpt-4", text="Hello world!")
print(f"Tokens: {count}")

# Caching
litellm.enable_cache(type="local")

# Custom model registration
litellm.register_model({
    "model": "my-llama",
    "provider": "openai_compatible",
    "api_base": "http://localhost:8000/v1",
})
```

### Direct UltraLLM Usage

```python
from ultrallm import completion, acompletion

# Explicit provider/model format
response = completion(
    model="openai/gpt-4",
    messages=[{"role": "user", "content": "Hello!"}],
)
print(response.choices[0].message.content)
```

### Intelligent Routing

```python
import ultrallm as litellm

# LiteLLM model_list format
router = litellm.Router(model_list=[
    {
        "model_name": "gpt-4",
        "litellm_params": {
            "model": "openai/gpt-4",
            "api_key": os.environ["OPENAI_API_KEY"]
        }
    },
    {
        "model_name": "gpt-4",
        "litellm_params": {
            "model": "azure/gpt-4",
            "api_key": os.environ["AZURE_API_KEY"],
            "api_base": "https://my-resource.openai.azure.com"
        }
    }
])

response = router.completion(
    model="gpt-4",
    messages=[{"role": "user", "content": "Hello!"}]
)
```

### Cost Tracking

```python
from ultrallm import CostCalculator

calc = CostCalculator()

# Calculate cost
cost = calc.calculate_cost(
    model="gpt-4",
    provider="openai",
    input_tokens=1000,
    output_tokens=500,
)
print(f"Cost: ${cost:.6f}")

# Get pricing info
pricing = calc.get_model_pricing("gpt-4", "openai")
print(f"Input: ${pricing['input_cost_per_million']}/1M tokens")
```

## API Reference

### Core Functions

#### `completion(model, messages, api_key=None, stream=False, **kwargs)`

LiteLLM-compatible synchronous completion.

- `model`: Model identifier (e.g., "gpt-4" or "openai/gpt-4")
- `messages`: List of message dicts with "role" and "content"
- `api_key`: Optional API key (uses `litellm.api_key` or env var if not provided)
- `stream`: If True, returns a StreamingResponse iterator
- `**kwargs`: Additional parameters (temperature, max_tokens, etc.)

#### `acompletion(...)` - Async version

#### `batch_completion(model, messages, num_workers=10, **kwargs)`

Execute multiple completions in parallel.

#### `token_counter(model, text=None, messages=None)`

Count tokens for text or messages (uses tiktoken if available).

#### `register_model(model_info)`

Register a custom model at runtime.

### Module-Level Configuration

```python
import ultrallm as litellm

litellm.api_key = "sk-..."          # Default API key
litellm.api_base = "https://..."    # Default API base
litellm.set_verbose = True          # Enable verbose logging
litellm.max_budget = 100.0          # Budget limit in USD

# Callbacks
litellm.success_callback = [my_callback]
litellm.failure_callback = [my_error_handler]

# Caching
litellm.enable_cache(type="redis", host="localhost", port=6379)
```

### Response Types

```python
response.id                              # Request ID
response.model                           # Model used
response.choices[0].message.content      # Response content
response.choices[0].finish_reason        # Stop reason
response.usage.prompt_tokens             # Input tokens
response.usage.completion_tokens         # Output tokens
response.usage.total_tokens              # Total tokens
```

### Routing Strategies

| Strategy | Description |
|----------|-------------|
| `simple` | First available deployment |
| `round_robin` | Evenly distribute across deployments |
| `random` | Random selection |
| `lowest_cost` | Cheapest based on token pricing |
| `weighted` | Based on configured weights |
| `latency` | Fastest responding deployment |
| `adaptive` | Combines latency, cost, and success rate |

### Exceptions

```python
from ultrallm import (
    ProviderError,        # Base provider error
    AuthenticationError,  # Invalid API key (401)
    RateLimitError,       # Rate limit exceeded (429)
    ModelNotFoundError,   # Unknown model
)
```

## Environment Variables

API keys are read from environment variables:

- `OPENAI_API_KEY` - OpenAI
- `ANTHROPIC_API_KEY` - Anthropic
- `GOOGLE_API_KEY` - Google AI
- `AZURE_API_KEY` - Azure OpenAI
- `AWS_ACCESS_KEY_ID` / `AWS_SECRET_ACCESS_KEY` - AWS Bedrock
- `GROQ_API_KEY` - Groq
- `MISTRAL_API_KEY` - Mistral
- And 90+ more...

## Supported Providers (104+)

| Category | Providers |
|----------|-----------|
| **Core** | OpenAI, Anthropic, Google, Azure, AWS Bedrock, Groq, Mistral |
| **Enterprise** | IBM WatsonX, Snowflake Cortex, Salesforce Einstein, Oracle OCI |
| **OpenAI-Compatible** | Together AI, Anyscale, Perplexity, Fireworks, DeepInfra, Replicate, OpenRouter, and 60+ more |
| **Regional** | Qwen, Moonshot, Baichuan, Yi, Yandex GPT, Tencent, NAVER |

## Development

```bash
cd ultrallm-python

# Setup
uv venv
uv sync

# Build
uv run maturin develop

# Test
uv run pytest

# Type check
uv run mypy python/ultrallm

# Lint
uv run ruff check .
uv run ruff format .
```

## Performance vs LiteLLM

| Metric | LiteLLM (Python) | UltraLLM (Rust) |
|--------|------------------|-----------------|
| Memory | ~500MB | ~50MB |
| Latency overhead | 10-50ms | <1ms |
| Requests/sec | 500-1,000 | 5,000-10,000 |
| Startup time | 5-10s | <1s |

## License

MIT License
