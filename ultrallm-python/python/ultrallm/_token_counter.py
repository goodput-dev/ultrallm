"""Token counting for LiteLLM compatibility.

This module provides token counting functionality compatible with LiteLLM.
Uses tiktoken when available, falls back to approximation otherwise.

Example:
    import ultrallm as litellm

    # Count tokens in text
    count = litellm.token_counter(model="gpt-4", text="Hello, world!")

    # Count tokens in messages
    count = litellm.token_counter(
        model="gpt-4",
        messages=[{"role": "user", "content": "Hello!"}]
    )

    # Get max tokens for a model
    max_tokens = litellm.get_max_tokens(model="gpt-4")
"""

from typing import List, Union, Optional, Dict, Any


def _approx_tokens(text: str) -> int:
    """
    Approximate token count using character heuristics.

    This is a fallback when tiktoken is not available.
    Approximates ~4 characters per token for English text.

    Args:
        text: Text to count tokens for

    Returns:
        Approximate token count
    """
    if not text:
        return 0
    # ~4 chars per token for English, adjust for non-ASCII
    char_count = len(text)
    # Count non-ASCII characters (often use more tokens)
    non_ascii = sum(1 for c in text if ord(c) > 127)
    return max(1, (char_count + non_ascii) // 4)


def _get_encoding_for_model(model: str):
    """
    Get tiktoken encoding for a model.

    Args:
        model: Model name

    Returns:
        Tiktoken encoding or None if tiktoken not available
    """
    try:
        import tiktoken

        # Extract base model name
        if "/" in model:
            model = model.split("/")[-1]

        # Try to get model-specific encoding
        try:
            return tiktoken.encoding_for_model(model)
        except KeyError:
            pass

        # Map model prefixes to encodings
        if model.startswith("gpt-4") or model.startswith("gpt-3.5"):
            return tiktoken.get_encoding("cl100k_base")
        elif model.startswith("claude"):
            return tiktoken.get_encoding("cl100k_base")  # Approximation
        elif model.startswith("o1"):
            return tiktoken.get_encoding("o200k_base")
        else:
            # Default to cl100k_base (GPT-4 encoding)
            return tiktoken.get_encoding("cl100k_base")

    except ImportError:
        return None


def token_counter(
    model: str,
    text: Optional[Union[str, List[str]]] = None,
    messages: Optional[List[Dict[str, Any]]] = None,
    count_response_tokens: bool = False,
) -> int:
    """
    Count tokens for text or messages.

    Uses tiktoken when available for accurate counts, falls back to
    approximation otherwise.

    Args:
        model: Model name (e.g., "gpt-4", "openai/gpt-4")
        text: Text string or list of strings to count
        messages: List of message dicts with "role" and "content"
        count_response_tokens: If True, add expected response overhead

    Returns:
        Token count

    Example:
        >>> token_counter(model="gpt-4", text="Hello, world!")
        4
        >>> token_counter(
        ...     model="gpt-4",
        ...     messages=[{"role": "user", "content": "Hello!"}]
        ... )
        10
    """
    encoding = _get_encoding_for_model(model)

    if encoding:
        # Use tiktoken for accurate counting
        if messages:
            # Chat format overhead per OpenAI documentation
            total = 0
            for msg in messages:
                total += 4  # Every message has overhead
                content = msg.get("content", "")
                if isinstance(content, str):
                    total += len(encoding.encode(content))
                elif isinstance(content, list):
                    # Multi-modal content
                    for item in content:
                        if isinstance(item, dict) and item.get("type") == "text":
                            total += len(encoding.encode(item.get("text", "")))
                if msg.get("name"):
                    total += len(encoding.encode(msg["name"]))
                if msg.get("function_call"):
                    total += len(
                        encoding.encode(str(msg["function_call"]))
                    )

            # Reply priming
            total += 2
            if count_response_tokens:
                total += 3  # <|start|>assistant<|message|>

            return total

        elif text:
            if isinstance(text, list):
                return sum(len(encoding.encode(t)) for t in text)
            return len(encoding.encode(text))

    else:
        # Fallback to approximation
        if messages:
            total = 0
            for msg in messages:
                total += 4  # Message overhead
                content = msg.get("content", "")
                if isinstance(content, str):
                    total += _approx_tokens(content)
                elif isinstance(content, list):
                    for item in content:
                        if isinstance(item, dict) and item.get("type") == "text":
                            total += _approx_tokens(item.get("text", ""))
                if msg.get("name"):
                    total += _approx_tokens(msg["name"])

            total += 2  # Reply priming
            if count_response_tokens:
                total += 3

            return total

        elif text:
            if isinstance(text, list):
                return sum(_approx_tokens(t) for t in text)
            return _approx_tokens(text)

    return 0


def get_max_tokens(model: str) -> int:
    """
    Get maximum context window for a model.

    Args:
        model: Model name

    Returns:
        Maximum token count for the model's context window
    """
    # Extract base model name
    if "/" in model:
        model = model.split("/")[-1]

    # Known context windows
    context_windows = {
        # OpenAI
        "gpt-4": 8192,
        "gpt-4-turbo": 128000,
        "gpt-4-turbo-preview": 128000,
        "gpt-4o": 128000,
        "gpt-4o-mini": 128000,
        "gpt-3.5-turbo": 16385,
        "gpt-3.5-turbo-16k": 16385,
        "o1": 200000,
        "o1-preview": 128000,
        "o1-mini": 128000,
        # Anthropic
        "claude-3-opus": 200000,
        "claude-3-sonnet": 200000,
        "claude-3-haiku": 200000,
        "claude-3-5-sonnet": 200000,
        "claude-3-5-haiku": 200000,
        "claude-2": 100000,
        "claude-2.1": 200000,
        # Mistral
        "mistral-large": 128000,
        "mistral-medium": 32000,
        "mistral-small": 32000,
        # Groq (Llama)
        "llama-3.1-70b": 131072,
        "llama-3.1-8b": 131072,
        "llama-3.3-70b": 131072,
        "mixtral-8x7b": 32768,
        # Google
        "gemini-pro": 32760,
        "gemini-1.5-pro": 1000000,
        "gemini-1.5-flash": 1000000,
        # Cohere
        "command-r": 128000,
        "command-r-plus": 128000,
    }

    # Check exact match
    if model in context_windows:
        return context_windows[model]

    # Check prefix matches
    for prefix, tokens in context_windows.items():
        if model.startswith(prefix):
            return tokens

    # Default fallback
    return 4096


def encode(model: str, text: str) -> List[int]:
    """
    Encode text to token IDs.

    Args:
        model: Model name
        text: Text to encode

    Returns:
        List of token IDs

    Raises:
        ImportError: If tiktoken is not available
    """
    encoding = _get_encoding_for_model(model)
    if encoding is None:
        raise ImportError(
            "tiktoken is required for encoding. Install with: pip install tiktoken"
        )
    return encoding.encode(text)


def decode(model: str, tokens: List[int]) -> str:
    """
    Decode token IDs to text.

    Args:
        model: Model name
        tokens: List of token IDs

    Returns:
        Decoded text

    Raises:
        ImportError: If tiktoken is not available
    """
    encoding = _get_encoding_for_model(model)
    if encoding is None:
        raise ImportError(
            "tiktoken is required for decoding. Install with: pip install tiktoken"
        )
    return encoding.decode(tokens)
