"""Dynamic model registration for LiteLLM compatibility.

This module allows registering custom models at runtime, similar to
LiteLLM's register_model() function.

Example:
    import ultrallm as litellm

    litellm.register_model({
        "model": "my-custom-model",
        "provider": "openai_compatible",
        "api_base": "https://my-server.com/v1",
        "max_tokens": 8192
    })

    response = litellm.completion(
        model="my-custom-model",
        messages=[{"role": "user", "content": "Hello"}]
    )
"""

from typing import Dict, Any, Optional, List

# Runtime model registry
_custom_models: Dict[str, Dict[str, Any]] = {}


def register_model(model_info: Dict[str, Any]) -> None:
    """
    Register a custom model at runtime.

    This allows using custom/private models without modifying configuration files.
    Registered models are available immediately for completion/embedding calls.

    Args:
        model_info: Dictionary with model configuration:
            - model (str, required): Model identifier used in API calls
            - provider (str): Provider name (default: "openai_compatible")
            - api_base (str): Custom API endpoint URL
            - api_key (str): API key for this model
            - input_cost_per_token (float): Cost per input token in USD
            - output_cost_per_token (float): Cost per output token in USD
            - max_tokens (int): Maximum context window size
            - supports_streaming (bool): Whether model supports streaming
            - supports_function_calling (bool): Whether model supports tools/functions
            - supports_vision (bool): Whether model supports image inputs

    Raises:
        ValueError: If model_info doesn't contain 'model' key

    Example:
        >>> register_model({
        ...     "model": "my-llama",
        ...     "provider": "openai_compatible",
        ...     "api_base": "http://localhost:8000/v1",
        ...     "max_tokens": 4096,
        ...     "supports_streaming": True
        ... })
        >>> completion(model="my-llama", messages=[...])
    """
    model_name = model_info.get("model")
    if not model_name:
        raise ValueError("model_info must contain 'model' key")

    # Set defaults
    model_info.setdefault("provider", "openai_compatible")
    model_info.setdefault("supports_streaming", True)
    model_info.setdefault("supports_function_calling", False)
    model_info.setdefault("supports_vision", False)

    _custom_models[model_name] = model_info


def get_registered_model(model: str) -> Optional[Dict[str, Any]]:
    """
    Get custom model info if registered.

    Args:
        model: Model name to look up

    Returns:
        Model info dictionary if registered, None otherwise
    """
    return _custom_models.get(model)


def list_registered_models() -> List[str]:
    """
    List all registered custom models.

    Returns:
        List of registered model names
    """
    return list(_custom_models.keys())


def unregister_model(model: str) -> bool:
    """
    Unregister a custom model.

    Args:
        model: Model name to unregister

    Returns:
        True if model was unregistered, False if not found
    """
    if model in _custom_models:
        del _custom_models[model]
        return True
    return False


def clear_registered_models() -> None:
    """Clear all registered custom models."""
    _custom_models.clear()
