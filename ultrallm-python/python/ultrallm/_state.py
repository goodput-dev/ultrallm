"""Module-level state for LiteLLM compatibility.

This module provides module-level variables that can be set like:
    import ultrallm as litellm
    litellm.api_key = "sk-..."
    litellm.set_verbose = True

This matches the LiteLLM API where configuration is done via module globals.
"""

from typing import Optional, List, Callable, Any, Dict

# =============================================================================
# API Configuration
# =============================================================================

#: Default API key used when not provided in function calls
api_key: Optional[str] = None

#: Default API base URL used when not provided in function calls
api_base: Optional[str] = None

#: Default organization ID (for OpenAI)
organization: Optional[str] = None

#: Default project ID (for OpenAI)
project: Optional[str] = None

#: Default headers to include in all requests
headers: Dict[str, str] = {}

# =============================================================================
# Behavior Flags
# =============================================================================

#: Enable verbose logging
set_verbose: bool = False

#: Enable debug logging (more detailed than verbose)
debug: bool = False

#: Drop unsupported parameters instead of raising errors
drop_params: bool = False

#: Allow modification of parameters by the SDK
modify_params: bool = False

#: Return response headers in response object
return_response_headers: bool = False

# =============================================================================
# Budget Management
# =============================================================================

#: Maximum budget in USD (None = unlimited)
max_budget: Optional[float] = None

#: Current spend tracking (internal use)
_current_spend: float = 0.0

# =============================================================================
# Callbacks
# =============================================================================

#: List of callback functions called for all events
callbacks: List[Callable] = []

#: List of callback functions called on successful completion
success_callback: List[Callable] = []

#: List of callback functions called on failure
failure_callback: List[Callable] = []

#: List of async callback functions called on successful completion
async_success_callback: List[Callable] = []

#: List of async callback functions called on failure
async_failure_callback: List[Callable] = []

# =============================================================================
# Caching
# =============================================================================

#: Cache instance (set via enable_cache())
cache: Optional[Any] = None

#: Enable caching globally
caching: bool = False

#: Default cache TTL in seconds
cache_ttl: int = 3600

# =============================================================================
# Request Configuration
# =============================================================================

#: Default request timeout in seconds
request_timeout: Optional[float] = None

#: Number of retries for failed requests
num_retries: int = 0

#: Retry delay in seconds
retry_delay: float = 1.0

# =============================================================================
# Telemetry
# =============================================================================

#: Disable telemetry/usage tracking
telemetry: bool = True

# =============================================================================
# Helper Functions
# =============================================================================


def reset() -> None:
    """Reset all module-level state to defaults."""
    global api_key, api_base, organization, project, headers
    global set_verbose, debug, drop_params, modify_params, return_response_headers
    global max_budget, _current_spend
    global callbacks, success_callback, failure_callback
    global async_success_callback, async_failure_callback
    global cache, caching, cache_ttl
    global request_timeout, num_retries, retry_delay
    global telemetry

    api_key = None
    api_base = None
    organization = None
    project = None
    headers = {}

    set_verbose = False
    debug = False
    drop_params = False
    modify_params = False
    return_response_headers = False

    max_budget = None
    _current_spend = 0.0

    callbacks = []
    success_callback = []
    failure_callback = []
    async_success_callback = []
    async_failure_callback = []

    cache = None
    caching = False
    cache_ttl = 3600

    request_timeout = None
    num_retries = 0
    retry_delay = 1.0

    telemetry = True


def get_secret(secret_name: str, default: Optional[str] = None) -> Optional[str]:
    """
    Get a secret value from environment variables.

    Checks for ULTRALLM_<secret_name> and <secret_name> environment variables.

    Args:
        secret_name: Name of the secret (e.g., "OPENAI_API_KEY")
        default: Default value if not found

    Returns:
        Secret value or default
    """
    import os

    # Check ULTRALLM_ prefixed version first
    value = os.environ.get(f"ULTRALLM_{secret_name}")
    if value:
        return value

    # Check bare name
    value = os.environ.get(secret_name)
    if value:
        return value

    return default
