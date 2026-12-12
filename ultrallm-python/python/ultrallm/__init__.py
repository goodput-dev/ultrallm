"""UltraLLM - High-performance LLM provider access for 104+ providers.

This package provides Python bindings to the UltraLLM Rust library, offering:
- Drop-in replacement for LiteLLM with 10x performance
- Direct LLM access to 104+ providers (OpenAI, Anthropic, Groq, Azure, Bedrock, etc.)
- Chat completions with streaming support
- Embeddings API
- Cost tracking with 800+ model pricing database
- Intelligent routing with multiple strategies
- Token counting and caching
- Both sync and async APIs

Example usage:

    # Simple completion (LiteLLM-compatible)
    import ultrallm as litellm

    litellm.api_key = "sk-..."  # Or set OPENAI_API_KEY env var

    response = litellm.completion(
        model="gpt-4",  # Auto-mapped to openai/gpt-4
        messages=[{"role": "user", "content": "Hello!"}],
    )
    print(response.choices[0].message.content)

    # Async completion
    import asyncio

    async def main():
        response = await litellm.acompletion(
            model="claude-3-5-sonnet",
            messages=[{"role": "user", "content": "Hello!"}],
        )
        print(response.choices[0].message.content)

    asyncio.run(main())

    # Streaming
    for chunk in litellm.completion(
        model="gpt-4",
        messages=[...],
        stream=True
    ):
        print(chunk.content, end="")

    # Embeddings
    response = litellm.embedding(
        model="text-embedding-ada-002",
        input=["Hello world"]
    )

    # Token counting
    count = litellm.token_counter(model="gpt-4", text="Hello world!")

    # Caching
    litellm.enable_cache(type="local")

    # Router with LiteLLM model_list format
    router = litellm.Router(model_list=[
        {"model_name": "gpt-4", "litellm_params": {"model": "openai/gpt-4"}},
    ])
"""

# =============================================================================
# Core completion functions (LiteLLM-compatible wrappers)
# =============================================================================
from ultrallm._compat import (
    completion,
    acompletion,
    embedding,
    aembedding,
    text_completion,
    atext_completion,
    batch_completion,
    abatch_completion,
    Router,
    # Not implemented stubs
    fine_tuning,
    moderation,
    transcription,
    image_generation,
    assistants,
)

# =============================================================================
# Module-level state (for litellm.api_key = "..." pattern)
# =============================================================================
from ultrallm import _state
from ultrallm._state import (
    reset,
    get_secret,
)

# =============================================================================
# Caching
# =============================================================================
from ultrallm._caching import (
    Cache,
    enable_cache,
    disable_cache,
    flush_cache,
)

# =============================================================================
# Token counting
# =============================================================================
from ultrallm._token_counter import (
    token_counter,
    get_max_tokens,
    encode,
    decode,
)

# =============================================================================
# Model registration
# =============================================================================
from ultrallm._registry import (
    register_model,
    get_registered_model,
    list_registered_models,
    unregister_model,
    clear_registered_models,
)

# =============================================================================
# Model name utilities
# =============================================================================
from ultrallm._model_map import (
    normalize_model_name,
    get_provider_from_model,
    get_model_name,
    MODEL_MAP,
)

# =============================================================================
# Rust bindings (direct access)
# =============================================================================
from ultrallm._ultrallm import (
    # Provider class
    Provider,
    # Response types
    CompletionResponse,
    Choice,
    Message,
    Usage,
    # Embedding types
    EmbeddingResponse,
    EmbeddingData,
    EmbeddingUsage,
    # Streaming types
    StreamingResponse,
    StreamChunk,
    # Cost calculator
    CostCalculator,
    # Router classes (base)
    ModelDeployment,
    RouteResult,
    RouterStats,
    # Exceptions
    ProviderError,
    AuthenticationError,
    RateLimitError,
    ModelNotFoundError,
)

# =============================================================================
# Version
# =============================================================================
__version__ = "0.1.0"

# =============================================================================
# Public API
# =============================================================================
__all__ = [
    # Core functions (LiteLLM-compatible)
    "completion",
    "acompletion",
    "embedding",
    "aembedding",
    "text_completion",
    "atext_completion",
    "batch_completion",
    "abatch_completion",
    # Not implemented (raise NotImplementedError)
    "fine_tuning",
    "moderation",
    "transcription",
    "image_generation",
    "assistants",
    # Module-level state
    "api_key",
    "api_base",
    "organization",
    "project",
    "headers",
    "set_verbose",
    "debug",
    "drop_params",
    "modify_params",
    "return_response_headers",
    "max_budget",
    "callbacks",
    "success_callback",
    "failure_callback",
    "async_success_callback",
    "async_failure_callback",
    "caching",
    "cache_ttl",
    "request_timeout",
    "num_retries",
    "retry_delay",
    "telemetry",
    "reset",
    "get_secret",
    # Caching
    "Cache",
    "enable_cache",
    "disable_cache",
    "flush_cache",
    # Token counting
    "token_counter",
    "get_max_tokens",
    "encode",
    "decode",
    # Model registration
    "register_model",
    "get_registered_model",
    "list_registered_models",
    "unregister_model",
    "clear_registered_models",
    # Model utilities
    "normalize_model_name",
    "get_provider_from_model",
    "get_model_name",
    "MODEL_MAP",
    # Provider class
    "Provider",
    # Response types
    "CompletionResponse",
    "Choice",
    "Message",
    "Usage",
    # Embedding types
    "EmbeddingResponse",
    "EmbeddingData",
    "EmbeddingUsage",
    # Streaming types
    "StreamingResponse",
    "StreamChunk",
    # Cost calculator
    "CostCalculator",
    # Router classes
    "Router",
    "ModelDeployment",
    "RouteResult",
    "RouterStats",
    # Exceptions
    "ProviderError",
    "AuthenticationError",
    "RateLimitError",
    "ModelNotFoundError",
]

# =============================================================================
# Dynamic attribute access for mutable state
# =============================================================================
# State variables need to be accessed dynamically so that changes made by
# enable_cache(), etc. are visible when accessing ultrallm.caching

_STATE_ATTRS = {
    "api_key",
    "api_base",
    "organization",
    "project",
    "headers",
    "set_verbose",
    "debug",
    "drop_params",
    "modify_params",
    "return_response_headers",
    "max_budget",
    "callbacks",
    "success_callback",
    "failure_callback",
    "async_success_callback",
    "async_failure_callback",
    "caching",
    "cache",
    "cache_ttl",
    "request_timeout",
    "num_retries",
    "retry_delay",
    "telemetry",
}


def __getattr__(name: str):
    """Get module-level state attributes dynamically."""
    if name in _STATE_ATTRS:
        return getattr(_state, name)
    raise AttributeError(f"module 'ultrallm' has no attribute '{name}'")
