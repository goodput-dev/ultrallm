"""Caching support for LiteLLM compatibility.

This module provides a caching interface compatible with LiteLLM's caching system.

Example:
    import ultrallm as litellm

    # Enable local caching
    litellm.enable_cache(type="local")

    # Enable Redis caching
    litellm.enable_cache(type="redis", host="localhost", port=6379)

    # Completions will now be cached
    response = litellm.completion(model="gpt-4", messages=[...])
"""

from typing import Optional, Any, Dict, Union
import hashlib
import json
import time
from dataclasses import dataclass

from ultrallm import _state


@dataclass
class CacheEntry:
    """A cached response with metadata."""

    value: Any
    created_at: float
    ttl: int


class Cache:
    """
    LiteLLM-compatible caching interface.

    Supports local (in-memory) and Redis backends.
    """

    def __init__(
        self,
        type: str = "local",
        ttl: int = 3600,
        **kwargs: Any,
    ):
        """
        Initialize cache.

        Args:
            type: Cache type ("local" or "redis")
            ttl: Default TTL in seconds
            **kwargs: Backend-specific options
                For Redis: host, port, db, password, ssl, etc.
        """
        self.type = type
        self.ttl = ttl
        self._local_cache: Dict[str, CacheEntry] = {}
        self._redis: Optional[Any] = None

        if type == "redis":
            try:
                import redis

                self._redis = redis.Redis(
                    host=kwargs.get("host", "localhost"),
                    port=kwargs.get("port", 6379),
                    db=kwargs.get("db", 0),
                    password=kwargs.get("password"),
                    ssl=kwargs.get("ssl", False),
                    decode_responses=False,
                )
            except ImportError:
                raise ImportError(
                    "redis package is required for Redis caching. "
                    "Install with: pip install redis"
                )

    def get_cache_key(
        self,
        model: str,
        messages: list,
        **kwargs: Any,
    ) -> str:
        """
        Generate a cache key from request parameters.

        Args:
            model: Model name
            messages: Request messages
            **kwargs: Additional parameters that affect the response

        Returns:
            SHA256 hash of the request
        """
        # Include parameters that affect output
        cache_params = {
            "model": model,
            "messages": messages,
            "temperature": kwargs.get("temperature"),
            "max_tokens": kwargs.get("max_tokens"),
            "top_p": kwargs.get("top_p"),
            "frequency_penalty": kwargs.get("frequency_penalty"),
            "presence_penalty": kwargs.get("presence_penalty"),
            "stop": kwargs.get("stop"),
            "seed": kwargs.get("seed"),
        }

        # Remove None values for consistent hashing
        cache_params = {k: v for k, v in cache_params.items() if v is not None}

        data = json.dumps(cache_params, sort_keys=True)
        return hashlib.sha256(data.encode()).hexdigest()

    def get(self, key: str) -> Optional[Any]:
        """
        Get a value from cache.

        Args:
            key: Cache key

        Returns:
            Cached value if found and not expired, None otherwise
        """
        if self.type == "redis" and self._redis:
            try:
                data = self._redis.get(f"ultrallm:{key}")
                if data:
                    return json.loads(data)
            except Exception:
                pass
            return None

        # Local cache
        entry = self._local_cache.get(key)
        if entry:
            # Check TTL
            if time.time() - entry.created_at < entry.ttl:
                return entry.value
            else:
                # Expired, remove it
                del self._local_cache[key]

        return None

    def set(
        self,
        key: str,
        value: Any,
        ttl: Optional[int] = None,
    ) -> None:
        """
        Set a value in cache.

        Args:
            key: Cache key
            value: Value to cache (must be JSON-serializable)
            ttl: Time-to-live in seconds (uses default if not specified)
        """
        ttl = ttl or self.ttl

        if self.type == "redis" and self._redis:
            try:
                self._redis.setex(
                    f"ultrallm:{key}",
                    ttl,
                    json.dumps(value),
                )
            except Exception:
                pass
            return

        # Local cache
        self._local_cache[key] = CacheEntry(
            value=value,
            created_at=time.time(),
            ttl=ttl,
        )

    def delete(self, key: str) -> bool:
        """
        Delete a value from cache.

        Args:
            key: Cache key

        Returns:
            True if deleted, False if not found
        """
        if self.type == "redis" and self._redis:
            try:
                return bool(self._redis.delete(f"ultrallm:{key}"))
            except Exception:
                return False

        if key in self._local_cache:
            del self._local_cache[key]
            return True
        return False

    def clear(self) -> None:
        """Clear all cached values."""
        if self.type == "redis" and self._redis:
            try:
                # Delete all ultrallm keys
                keys = self._redis.keys("ultrallm:*")
                if keys:
                    self._redis.delete(*keys)
            except Exception:
                pass
            return

        self._local_cache.clear()

    def flush(self) -> None:
        """Alias for clear()."""
        self.clear()


def enable_cache(
    type: str = "local",
    ttl: int = 3600,
    **kwargs: Any,
) -> Cache:
    """
    Enable caching globally.

    Args:
        type: Cache type ("local" or "redis")
        ttl: Default TTL in seconds
        **kwargs: Backend-specific options

    Returns:
        Cache instance

    Example:
        >>> enable_cache(type="local")
        >>> enable_cache(type="redis", host="localhost", port=6379)
    """
    cache = Cache(type=type, ttl=ttl, **kwargs)
    _state.cache = cache
    _state.caching = True
    _state.cache_ttl = ttl
    return cache


def disable_cache() -> None:
    """Disable caching globally."""
    _state.cache = None
    _state.caching = False


def flush_cache() -> None:
    """Clear all cached values."""
    if _state.cache:
        _state.cache.clear()
