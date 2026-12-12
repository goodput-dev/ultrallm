"""Model name mapping for LiteLLM compatibility.

LiteLLM uses bare model names (e.g., "gpt-4"), while UltraLLM uses
provider/model format (e.g., "openai/gpt-4"). This module provides
bidirectional mapping between the two formats.
"""

from typing import Optional, Dict

# Direct mappings from LiteLLM model names to UltraLLM format
MODEL_MAP: Dict[str, str] = {
    # OpenAI models
    "gpt-4": "openai/gpt-4",
    "gpt-4-turbo": "openai/gpt-4-turbo",
    "gpt-4-turbo-preview": "openai/gpt-4-turbo-preview",
    "gpt-4-0125-preview": "openai/gpt-4-0125-preview",
    "gpt-4-1106-preview": "openai/gpt-4-1106-preview",
    "gpt-4-vision-preview": "openai/gpt-4-vision-preview",
    "gpt-4o": "openai/gpt-4o",
    "gpt-4o-mini": "openai/gpt-4o-mini",
    "gpt-3.5-turbo": "openai/gpt-3.5-turbo",
    "gpt-3.5-turbo-16k": "openai/gpt-3.5-turbo-16k",
    "gpt-3.5-turbo-instruct": "openai/gpt-3.5-turbo-instruct",
    "o1": "openai/o1",
    "o1-preview": "openai/o1-preview",
    "o1-mini": "openai/o1-mini",
    "text-embedding-ada-002": "openai/text-embedding-ada-002",
    "text-embedding-3-small": "openai/text-embedding-3-small",
    "text-embedding-3-large": "openai/text-embedding-3-large",

    # Anthropic models
    "claude-3-opus": "anthropic/claude-3-opus-20240229",
    "claude-3-opus-20240229": "anthropic/claude-3-opus-20240229",
    "claude-3-sonnet": "anthropic/claude-3-sonnet-20240229",
    "claude-3-sonnet-20240229": "anthropic/claude-3-sonnet-20240229",
    "claude-3-haiku": "anthropic/claude-3-haiku-20240307",
    "claude-3-haiku-20240307": "anthropic/claude-3-haiku-20240307",
    "claude-3-5-sonnet": "anthropic/claude-3-5-sonnet-20241022",
    "claude-3-5-sonnet-20241022": "anthropic/claude-3-5-sonnet-20241022",
    "claude-3-5-sonnet-20240620": "anthropic/claude-3-5-sonnet-20240620",
    "claude-3-5-haiku": "anthropic/claude-3-5-haiku-20241022",
    "claude-2": "anthropic/claude-2",
    "claude-2.1": "anthropic/claude-2.1",
    "claude-instant-1.2": "anthropic/claude-instant-1.2",

    # Groq models
    "llama-3.1-70b": "groq/llama-3.1-70b-versatile",
    "llama-3.1-70b-versatile": "groq/llama-3.1-70b-versatile",
    "llama-3.1-8b": "groq/llama-3.1-8b-instant",
    "llama-3.1-8b-instant": "groq/llama-3.1-8b-instant",
    "llama-3.2-90b-vision": "groq/llama-3.2-90b-vision-preview",
    "llama-3.2-11b-vision": "groq/llama-3.2-11b-vision-preview",
    "llama-3.3-70b": "groq/llama-3.3-70b-versatile",
    "mixtral-8x7b": "groq/mixtral-8x7b-32768",
    "mixtral-8x7b-32768": "groq/mixtral-8x7b-32768",
    "gemma-7b-it": "groq/gemma-7b-it",
    "gemma2-9b-it": "groq/gemma2-9b-it",

    # Google models
    "gemini-pro": "google/gemini-pro",
    "gemini-pro-vision": "google/gemini-pro-vision",
    "gemini-1.5-pro": "google/gemini-1.5-pro",
    "gemini-1.5-flash": "google/gemini-1.5-flash",
    "gemini-2.0-flash": "google/gemini-2.0-flash-exp",

    # Mistral models
    "mistral-tiny": "mistral/mistral-tiny",
    "mistral-small": "mistral/mistral-small-latest",
    "mistral-medium": "mistral/mistral-medium-latest",
    "mistral-large": "mistral/mistral-large-latest",
    "mistral-large-latest": "mistral/mistral-large-latest",
    "codestral": "mistral/codestral-latest",
    "pixtral": "mistral/pixtral-12b-2409",

    # Cohere models
    "command": "cohere/command",
    "command-light": "cohere/command-light",
    "command-r": "cohere/command-r",
    "command-r-plus": "cohere/command-r-plus",
    "embed-english-v3.0": "cohere/embed-english-v3.0",
    "embed-multilingual-v3.0": "cohere/embed-multilingual-v3.0",
    "rerank-english-v3.0": "cohere/rerank-english-v3.0",

    # DeepSeek models
    "deepseek-chat": "deepseek/deepseek-chat",
    "deepseek-coder": "deepseek/deepseek-coder",
    "deepseek-reasoner": "deepseek/deepseek-reasoner",

    # xAI models
    "grok-beta": "xai/grok-beta",
    "grok-2": "xai/grok-2",

    # Perplexity models
    "pplx-7b-chat": "perplexity/pplx-7b-chat",
    "pplx-70b-chat": "perplexity/pplx-70b-chat",
    "sonar-small-chat": "perplexity/sonar-small-chat",
    "sonar-medium-chat": "perplexity/sonar-medium-chat",

    # Together AI models
    "togethercomputer/llama-2-70b-chat": "together/togethercomputer/llama-2-70b-chat",
    "mistralai/Mixtral-8x7B-Instruct-v0.1": "together/mistralai/Mixtral-8x7B-Instruct-v0.1",

    # Replicate models
    "replicate/llama-2-70b-chat": "replicate/meta/llama-2-70b-chat",

    # AI21 models
    "j2-ultra": "ai21/j2-ultra",
    "j2-mid": "ai21/j2-mid",
    "jamba-instruct": "ai21/jamba-instruct",

    # Voyage embeddings
    "voyage-large-2": "voyage/voyage-large-2",
    "voyage-code-2": "voyage/voyage-code-2",
    "voyage-2": "voyage/voyage-2",
}

# Provider prefix patterns for auto-detection
PROVIDER_PREFIXES: Dict[str, str] = {
    "gpt-": "openai",
    "o1": "openai",
    "text-embedding-": "openai",
    "claude-": "anthropic",
    "llama-": "groq",
    "mixtral-": "groq",
    "gemma": "groq",
    "gemini-": "google",
    "mistral-": "mistral",
    "codestral": "mistral",
    "pixtral": "mistral",
    "command": "cohere",
    "embed-": "cohere",
    "rerank-": "cohere",
    "deepseek-": "deepseek",
    "grok": "xai",
    "pplx-": "perplexity",
    "sonar-": "perplexity",
    "j2-": "ai21",
    "jamba": "ai21",
    "voyage-": "voyage",
}


def normalize_model_name(model: str, provider: Optional[str] = None) -> str:
    """
    Convert LiteLLM-style model name to UltraLLM provider/model format.

    Args:
        model: Model name (e.g., "gpt-4" or "openai/gpt-4")
        provider: Optional explicit provider override

    Returns:
        Model name in provider/model format (e.g., "openai/gpt-4")

    Examples:
        >>> normalize_model_name("gpt-4")
        "openai/gpt-4"
        >>> normalize_model_name("claude-3-opus")
        "anthropic/claude-3-opus-20240229"
        >>> normalize_model_name("openai/gpt-4")
        "openai/gpt-4"
    """
    # Already in provider/model format
    if "/" in model and provider is None:
        return model

    # Explicit provider override
    if provider:
        return f"{provider}/{model}"

    # Check custom registry first
    try:
        from ultrallm._registry import get_registered_model
        custom = get_registered_model(model)
        if custom:
            reg_provider = custom.get("provider", "openai_compatible")
            return f"{reg_provider}/{model}"
    except ImportError:
        pass

    # Check direct mapping
    if model in MODEL_MAP:
        return MODEL_MAP[model]

    # Try prefix detection
    for prefix, detected_provider in PROVIDER_PREFIXES.items():
        if model.startswith(prefix):
            return f"{detected_provider}/{model}"

    # Default to OpenAI for unknown models
    return f"openai/{model}"


def get_provider_from_model(model: str) -> str:
    """
    Extract provider name from a model string.

    Args:
        model: Model name (e.g., "gpt-4" or "openai/gpt-4")

    Returns:
        Provider name (e.g., "openai")
    """
    normalized = normalize_model_name(model)
    return normalized.split("/")[0]


def get_model_name(model: str) -> str:
    """
    Extract bare model name from a model string.

    Args:
        model: Model name (e.g., "openai/gpt-4")

    Returns:
        Bare model name (e.g., "gpt-4")
    """
    if "/" in model:
        return model.split("/", 1)[1]
    return model
