"""LiteLLM-compatible API wrappers.

This module wraps the Rust bindings with a LiteLLM-compatible API,
allowing `import ultrallm as litellm` to work as a drop-in replacement.

Key features:
- Model name normalization (gpt-4 -> openai/gpt-4)
- Module-level api_key support
- Callback integration
- Caching support
"""

from typing import Any, Dict, List, Optional, Union
import time
import os

from ultrallm._ultrallm import (
    completion as _rust_completion,
    acompletion as _rust_acompletion,
    embedding as _rust_embedding,
    aembedding as _rust_aembedding,
    CompletionResponse,
    StreamingResponse,
    EmbeddingResponse,
    Provider as RustProvider,
    Router as RustRouter,
    ModelDeployment,
)
from ultrallm import _state
from ultrallm._model_map import normalize_model_name, get_provider_from_model
from ultrallm._callbacks import CallbackContext, AsyncCallbackContext
from ultrallm._registry import get_registered_model


def _get_api_key(model: str, api_key: Optional[str] = None) -> Optional[str]:
    """
    Get API key for a model, checking various sources.

    Priority:
    1. Explicitly provided api_key
    2. Module-level _state.api_key
    3. Environment variable based on provider
    4. Registered model's api_key
    """
    if api_key:
        return api_key

    if _state.api_key:
        return _state.api_key

    # Check registered model
    registered = get_registered_model(model)
    if registered and registered.get("api_key"):
        return registered["api_key"]

    # Try environment variable based on provider
    provider = get_provider_from_model(model)
    provider_upper = provider.upper().replace("-", "_")

    env_key = os.environ.get(f"{provider_upper}_API_KEY")
    if env_key:
        return env_key

    return None


def _get_api_base(model: str, api_base: Optional[str] = None) -> Optional[str]:
    """Get API base URL for a model."""
    if api_base:
        return api_base

    if _state.api_base:
        return _state.api_base

    # Check registered model
    registered = get_registered_model(model)
    if registered and registered.get("api_base"):
        return registered["api_base"]

    return None


def _check_cache(model: str, messages: list, **kwargs) -> Optional[Any]:
    """Check cache for a cached response."""
    if not _state.caching or not _state.cache:
        return None

    key = _state.cache.get_cache_key(model, messages, **kwargs)
    cached = _state.cache.get(key)

    if cached and _state.set_verbose:
        print(f"[ultrallm] Cache hit for {model}")

    return cached


def _set_cache(
    model: str,
    messages: list,
    response: Any,
    ttl: Optional[int] = None,
    **kwargs,
) -> None:
    """Store a response in cache."""
    if not _state.caching or not _state.cache:
        return

    key = _state.cache.get_cache_key(model, messages, **kwargs)

    # Convert response to dict for JSON serialization
    if hasattr(response, "__dict__"):
        cache_value = {
            "id": getattr(response, "id", None),
            "model": getattr(response, "model", None),
            "choices": [
                {
                    "index": c.index,
                    "message": {
                        "role": c.message.role,
                        "content": c.message.content,
                    },
                    "finish_reason": c.finish_reason,
                }
                for c in getattr(response, "choices", [])
            ],
            "usage": {
                "prompt_tokens": getattr(response.usage, "prompt_tokens", 0),
                "completion_tokens": getattr(response.usage, "completion_tokens", 0),
                "total_tokens": getattr(response.usage, "total_tokens", 0),
            }
            if hasattr(response, "usage")
            else None,
        }
    else:
        cache_value = response

    _state.cache.set(key, cache_value, ttl=ttl or _state.cache_ttl)


def completion(
    model: str,
    messages: List[Dict[str, Any]],
    api_key: Optional[str] = None,
    api_base: Optional[str] = None,
    stream: bool = False,
    temperature: Optional[float] = None,
    max_tokens: Optional[int] = None,
    top_p: Optional[float] = None,
    frequency_penalty: Optional[float] = None,
    presence_penalty: Optional[float] = None,
    stop: Optional[Union[str, List[str]]] = None,
    n: Optional[int] = None,
    timeout: Optional[float] = None,
    caching: Optional[bool] = None,
    **kwargs: Any,
) -> Union[CompletionResponse, StreamingResponse]:
    """
    LiteLLM-compatible completion function.

    This is the main entry point for chat completions, supporting all
    major LLM providers through a unified interface.

    Args:
        model: Model identifier (e.g., "gpt-4" or "openai/gpt-4")
        messages: List of message dicts with "role" and "content"
        api_key: API key (uses module-level or env var if not provided)
        api_base: Custom API endpoint
        stream: If True, returns a streaming response iterator
        temperature: Sampling temperature (0-2)
        max_tokens: Maximum tokens to generate
        top_p: Nucleus sampling parameter
        frequency_penalty: Frequency penalty (-2 to 2)
        presence_penalty: Presence penalty (-2 to 2)
        stop: Stop sequences
        n: Number of completions to generate
        timeout: Request timeout in seconds
        caching: Override module-level caching setting
        **kwargs: Additional provider-specific parameters

    Returns:
        CompletionResponse for non-streaming, StreamingResponse for streaming

    Example:
        >>> response = completion(
        ...     model="gpt-4",
        ...     messages=[{"role": "user", "content": "Hello!"}]
        ... )
        >>> print(response.choices[0].message.content)
    """
    # Normalize model name
    normalized_model = normalize_model_name(model)

    # Get credentials
    effective_api_key = _get_api_key(model, api_key)
    effective_api_base = _get_api_base(model, api_base)

    # Check cache (only for non-streaming)
    use_caching = caching if caching is not None else _state.caching
    if use_caching and not stream:
        cached = _check_cache(
            normalized_model,
            messages,
            temperature=temperature,
            max_tokens=max_tokens,
            **kwargs,
        )
        if cached:
            # TODO: Convert cached dict back to CompletionResponse
            return cached

    # Build kwargs for Rust function
    rust_kwargs = {}
    if temperature is not None:
        rust_kwargs["temperature"] = temperature
    if max_tokens is not None:
        rust_kwargs["max_tokens"] = max_tokens
    if top_p is not None:
        rust_kwargs["top_p"] = top_p
    if frequency_penalty is not None:
        rust_kwargs["frequency_penalty"] = frequency_penalty
    if presence_penalty is not None:
        rust_kwargs["presence_penalty"] = presence_penalty
    if stop is not None:
        rust_kwargs["stop"] = stop
    if n is not None:
        rust_kwargs["n"] = n

    # Add any extra kwargs
    rust_kwargs.update(kwargs)

    # Execute with callbacks
    with CallbackContext(model=model, messages=messages, **rust_kwargs) as ctx:
        try:
            response = _rust_completion(
                model=normalized_model,
                messages=messages,
                api_key=effective_api_key,
                stream=stream,
                **rust_kwargs,
            )

            if not stream:
                ctx.fire_success(response)

                # Cache the response
                if use_caching:
                    _set_cache(
                        normalized_model,
                        messages,
                        response,
                        temperature=temperature,
                        max_tokens=max_tokens,
                        **kwargs,
                    )

            return response

        except Exception as e:
            ctx.fire_failure(e)
            raise


async def acompletion(
    model: str,
    messages: List[Dict[str, Any]],
    api_key: Optional[str] = None,
    api_base: Optional[str] = None,
    stream: bool = False,
    temperature: Optional[float] = None,
    max_tokens: Optional[int] = None,
    top_p: Optional[float] = None,
    frequency_penalty: Optional[float] = None,
    presence_penalty: Optional[float] = None,
    stop: Optional[Union[str, List[str]]] = None,
    n: Optional[int] = None,
    timeout: Optional[float] = None,
    caching: Optional[bool] = None,
    **kwargs: Any,
) -> Union[CompletionResponse, StreamingResponse]:
    """
    Async LiteLLM-compatible completion function.

    Same as completion() but async. See completion() for full documentation.

    Example:
        >>> response = await acompletion(
        ...     model="gpt-4",
        ...     messages=[{"role": "user", "content": "Hello!"}]
        ... )
    """
    # Normalize model name
    normalized_model = normalize_model_name(model)

    # Get credentials
    effective_api_key = _get_api_key(model, api_key)
    effective_api_base = _get_api_base(model, api_base)

    # Check cache (only for non-streaming)
    use_caching = caching if caching is not None else _state.caching
    if use_caching and not stream:
        cached = _check_cache(
            normalized_model,
            messages,
            temperature=temperature,
            max_tokens=max_tokens,
            **kwargs,
        )
        if cached:
            return cached

    # Build kwargs
    rust_kwargs = {}
    if temperature is not None:
        rust_kwargs["temperature"] = temperature
    if max_tokens is not None:
        rust_kwargs["max_tokens"] = max_tokens
    if top_p is not None:
        rust_kwargs["top_p"] = top_p
    if frequency_penalty is not None:
        rust_kwargs["frequency_penalty"] = frequency_penalty
    if presence_penalty is not None:
        rust_kwargs["presence_penalty"] = presence_penalty
    if stop is not None:
        rust_kwargs["stop"] = stop
    if n is not None:
        rust_kwargs["n"] = n
    rust_kwargs.update(kwargs)

    # Execute with callbacks
    async with AsyncCallbackContext(model=model, messages=messages, **rust_kwargs) as ctx:
        try:
            response = await _rust_acompletion(
                model=normalized_model,
                messages=messages,
                api_key=effective_api_key,
                stream=stream,
                **rust_kwargs,
            )

            if not stream:
                await ctx.fire_success(response)

                if use_caching:
                    _set_cache(
                        normalized_model,
                        messages,
                        response,
                        temperature=temperature,
                        max_tokens=max_tokens,
                        **kwargs,
                    )

            return response

        except Exception as e:
            await ctx.fire_failure(e)
            raise


def embedding(
    model: str,
    input: Union[str, List[str]],
    api_key: Optional[str] = None,
    api_base: Optional[str] = None,
    timeout: Optional[float] = None,
    caching: Optional[bool] = None,
    **kwargs: Any,
) -> EmbeddingResponse:
    """
    LiteLLM-compatible embedding function.

    Generate embeddings for text using various LLM providers.

    Args:
        model: Model identifier (e.g., "text-embedding-ada-002" or "openai/text-embedding-ada-002")
        input: Text string or list of strings to embed
        api_key: API key (uses module-level or env var if not provided)
        api_base: Custom API endpoint
        timeout: Request timeout in seconds
        caching: Override module-level caching setting
        **kwargs: Additional provider-specific parameters

    Returns:
        EmbeddingResponse with embedding vectors

    Example:
        >>> response = embedding(
        ...     model="text-embedding-ada-002",
        ...     input=["Hello world"]
        ... )
        >>> print(len(response.data[0].embedding))
        1536
    """
    # Normalize model name
    normalized_model = normalize_model_name(model)

    # Get credentials
    effective_api_key = _get_api_key(model, api_key)

    # Execute with callbacks
    with CallbackContext(model=model, input=input, **kwargs) as ctx:
        try:
            response = _rust_embedding(
                model=normalized_model,
                input=input,
                api_key=effective_api_key,
                **kwargs,
            )

            ctx.fire_success(response)
            return response

        except Exception as e:
            ctx.fire_failure(e)
            raise


async def aembedding(
    model: str,
    input: Union[str, List[str]],
    api_key: Optional[str] = None,
    api_base: Optional[str] = None,
    timeout: Optional[float] = None,
    caching: Optional[bool] = None,
    **kwargs: Any,
) -> EmbeddingResponse:
    """
    Async LiteLLM-compatible embedding function.

    Same as embedding() but async. See embedding() for full documentation.

    Example:
        >>> response = await aembedding(
        ...     model="text-embedding-ada-002",
        ...     input=["Hello world"]
        ... )
    """
    # Normalize model name
    normalized_model = normalize_model_name(model)

    # Get credentials
    effective_api_key = _get_api_key(model, api_key)

    # Execute with callbacks
    async with AsyncCallbackContext(model=model, input=input, **kwargs) as ctx:
        try:
            response = await _rust_aembedding(
                model=normalized_model,
                input=input,
                api_key=effective_api_key,
                **kwargs,
            )

            await ctx.fire_success(response)
            return response

        except Exception as e:
            await ctx.fire_failure(e)
            raise


def text_completion(
    model: str,
    prompt: Union[str, List[str]],
    api_key: Optional[str] = None,
    **kwargs: Any,
) -> CompletionResponse:
    """
    Legacy text completion (non-chat format).

    Converts the prompt to chat format and calls completion().

    Args:
        model: Model identifier
        prompt: Text prompt or list of prompts
        api_key: API key
        **kwargs: Additional parameters

    Returns:
        CompletionResponse
    """
    # Convert prompt to messages format
    if isinstance(prompt, str):
        messages = [{"role": "user", "content": prompt}]
    else:
        # List of prompts - take first one
        messages = [{"role": "user", "content": prompt[0]}]

    return completion(model=model, messages=messages, api_key=api_key, **kwargs)


async def atext_completion(
    model: str,
    prompt: Union[str, List[str]],
    api_key: Optional[str] = None,
    **kwargs: Any,
) -> CompletionResponse:
    """Async version of text_completion()."""
    if isinstance(prompt, str):
        messages = [{"role": "user", "content": prompt}]
    else:
        messages = [{"role": "user", "content": prompt[0]}]

    return await acompletion(model=model, messages=messages, api_key=api_key, **kwargs)


def batch_completion(
    model: str,
    messages: List[List[Dict[str, Any]]],
    api_key: Optional[str] = None,
    num_workers: int = 10,
    **kwargs: Any,
) -> List[Union[CompletionResponse, Exception]]:
    """
    Execute multiple completions in parallel.

    Args:
        model: Model identifier
        messages: List of message lists (one per completion)
        api_key: API key
        num_workers: Number of parallel workers
        **kwargs: Additional parameters for all completions

    Returns:
        List of CompletionResponse objects (or Exception for failures)

    Example:
        >>> results = batch_completion(
        ...     model="gpt-4",
        ...     messages=[
        ...         [{"role": "user", "content": "Hello"}],
        ...         [{"role": "user", "content": "World"}],
        ...     ]
        ... )
    """
    from concurrent.futures import ThreadPoolExecutor, as_completed

    results: List[Any] = [None] * len(messages)

    def _run_completion(idx: int, msgs: List[Dict]) -> tuple:
        try:
            result = completion(model=model, messages=msgs, api_key=api_key, **kwargs)
            return idx, result
        except Exception as e:
            return idx, e

    with ThreadPoolExecutor(max_workers=num_workers) as executor:
        futures = {
            executor.submit(_run_completion, i, msgs): i
            for i, msgs in enumerate(messages)
        }

        for future in as_completed(futures):
            idx, result = future.result()
            results[idx] = result

    return results


async def abatch_completion(
    model: str,
    messages: List[List[Dict[str, Any]]],
    api_key: Optional[str] = None,
    **kwargs: Any,
) -> List[Union[CompletionResponse, Exception]]:
    """
    Async version of batch_completion.

    Uses asyncio.gather for parallel execution.
    """
    import asyncio

    async def _run_completion(msgs: List[Dict]) -> Union[CompletionResponse, Exception]:
        try:
            return await acompletion(model=model, messages=msgs, api_key=api_key, **kwargs)
        except Exception as e:
            return e

    tasks = [_run_completion(msgs) for msgs in messages]
    return await asyncio.gather(*tasks)


# =============================================================================
# Router with LiteLLM model_list format support
# =============================================================================


def _convert_litellm_model_list(model_list: List[Dict[str, Any]]) -> List[ModelDeployment]:
    """Convert LiteLLM model_list format to UltraLLM ModelDeployment list."""
    deployments = []

    for item in model_list:
        model_name = item.get("model_name", "")
        litellm_params = item.get("litellm_params", {})

        # Parse provider/model from litellm_params
        model_str = litellm_params.get("model", "")
        if "/" in model_str:
            provider, model = model_str.split("/", 1)
        else:
            provider = "openai"
            model = model_str

        deployment = ModelDeployment(
            name=model_name,
            provider=provider,
            model=model,
            api_key=litellm_params.get("api_key"),
            api_base=litellm_params.get("api_base"),
            rpm=item.get("rpm"),
            tpm=item.get("tpm"),
            tags=item.get("tags"),
            weight=item.get("weight"),
        )
        deployments.append(deployment)

    return deployments


class Router:
    """
    LiteLLM-compatible Router that accepts model_list format.

    This class wraps the Rust Router with LiteLLM model_list compatibility.

    Example:
        >>> router = Router(model_list=[
        ...     {
        ...         "model_name": "gpt-4",
        ...         "litellm_params": {
        ...             "model": "openai/gpt-4",
        ...             "api_key": os.environ["OPENAI_API_KEY"]
        ...         }
        ...     }
        ... ])
        >>> response = router.completion(model="gpt-4", messages=[...])
    """

    def __init__(
        self,
        model_list: Optional[List[Dict]] = None,
        models: Optional[List[ModelDeployment]] = None,
        strategy: str = "simple",
        fallbacks: Optional[List[str]] = None,
        **kwargs,
    ):
        if model_list is not None:
            models = _convert_litellm_model_list(model_list)

        self._router = RustRouter(
            models=models or [],
            strategy=strategy,
            fallbacks=fallbacks,
            **kwargs,
        )

    def completion(
        self,
        model: str,
        messages: List[Dict[str, Any]],
        **kwargs: Any,
    ):
        """Route a completion request through the router."""
        return self._router.completion(model, messages, **kwargs)

    async def acompletion(
        self,
        model: str,
        messages: List[Dict[str, Any]],
        **kwargs: Any,
    ):
        """Route an async completion request through the router."""
        return await self._router.acompletion(model, messages, **kwargs)

    def get_stats(self):
        """Get router statistics."""
        return self._router.get_stats()

    def __repr__(self) -> str:
        return f"Router(models={len(self._router.models)})"


# =============================================================================
# Not Implemented Stubs
# =============================================================================


def fine_tuning(*args, **kwargs):
    """
    Not implemented.

    Fine-tuning is provider-specific and not supported in UltraLLM.
    Use provider APIs directly for fine-tuning.
    """
    raise NotImplementedError(
        "fine_tuning is not supported in UltraLLM. "
        "Use provider APIs directly (e.g., OpenAI fine-tuning API)."
    )


def moderation(*args, **kwargs):
    """
    Not implemented.

    Use guardrails on the UltraLLM proxy server instead.
    """
    raise NotImplementedError(
        "moderation is not supported in UltraLLM SDK. "
        "Configure guardrails on the UltraLLM proxy server for content moderation."
    )


def transcription(*args, **kwargs):
    """
    Not implemented.

    Audio transcription (Whisper) support is planned for a future release.
    """
    raise NotImplementedError(
        "transcription is not yet supported in UltraLLM. "
        "Audio APIs are planned for a future release."
    )


def image_generation(*args, **kwargs):
    """
    Not implemented.

    Image generation support is planned for a future release.
    """
    raise NotImplementedError(
        "image_generation is not yet supported in UltraLLM. "
        "Image APIs are planned for a future release."
    )


def assistants(*args, **kwargs):
    """
    Not implemented.

    OpenAI Assistants API is OpenAI-specific and not supported.
    """
    raise NotImplementedError(
        "assistants is not supported in UltraLLM. "
        "Use the OpenAI SDK directly for Assistants API."
    )
