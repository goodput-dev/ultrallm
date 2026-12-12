"""Type stubs for ultrallm package."""

from typing import (
    Any,
    AsyncIterator,
    Dict,
    Iterator,
    List,
    Literal,
    Optional,
    Union,
)

# Type aliases
RoutingStrategy = Literal[
    "simple",
    "round_robin",
    "random",
    "lowest_cost",
    "weighted",
    "latency",
    "adaptive",
]

# Message types
class Message:
    role: str
    content: str
    name: Optional[str]

    def __init__(
        self,
        role: str,
        content: str,
        name: Optional[str] = None,
    ) -> None: ...
    def to_dict(self) -> Dict[str, Any]: ...

# Usage types
class Usage:
    prompt_tokens: int
    completion_tokens: int
    total_tokens: int

    def __init__(
        self,
        prompt_tokens: int = 0,
        completion_tokens: int = 0,
        total_tokens: Optional[int] = None,
    ) -> None: ...

# Choice types
class Choice:
    index: int
    message: Message
    finish_reason: Optional[str]

    def __init__(
        self,
        index: int,
        message: Message,
        finish_reason: Optional[str] = None,
    ) -> None: ...

# Response types
class CompletionResponse:
    id: str
    model: str
    choices: List[Choice]
    usage: Usage
    created: int

    def __init__(
        self,
        id: str,
        model: str,
        choices: List[Choice],
        usage: Usage,
        created: int = 0,
    ) -> None: ...
    def get_content(self) -> Optional[str]: ...

# Streaming types
class StreamChunk:
    content: Optional[str]
    finish_reason: Optional[str]
    index: int

class StreamingResponse(Iterator[StreamChunk], AsyncIterator[StreamChunk]):
    def __iter__(self) -> Iterator[StreamChunk]: ...
    def __next__(self) -> StreamChunk: ...
    def __aiter__(self) -> AsyncIterator[StreamChunk]: ...
    async def __anext__(self) -> StreamChunk: ...

# Provider class
class Provider:
    provider: str
    model: str

    def __init__(
        self,
        model: str,
        api_key: Optional[str] = None,
        api_base: Optional[str] = None,
        **kwargs: Any,
    ) -> None: ...
    def chat_completion(
        self,
        messages: List[Dict[str, str]],
        **kwargs: Any,
    ) -> CompletionResponse: ...
    async def chat_completion_async(
        self,
        messages: List[Dict[str, str]],
        **kwargs: Any,
    ) -> CompletionResponse: ...

# Cost calculator
class CostCalculator:
    def __init__(self) -> None: ...
    def calculate_cost(
        self,
        model: str,
        input_tokens: int,
        output_tokens: int,
    ) -> float: ...
    def get_model_pricing(
        self,
        model: str,
    ) -> Optional[Dict[str, Any]]: ...
    def estimate_tokens(self, text: str) -> int: ...
    def list_models(self) -> List[str]: ...

# Router types
class ModelDeployment:
    name: str
    provider: str
    model: str
    api_key: Optional[str]
    api_base: Optional[str]
    tags: Optional[List[str]]
    weight: Optional[float]
    rpm: Optional[int]
    tpm: Optional[int]

    def __init__(
        self,
        name: str,
        provider: str,
        model: str,
        api_key: Optional[str] = None,
        api_base: Optional[str] = None,
        tags: Optional[List[str]] = None,
        weight: Optional[float] = None,
        rpm: Optional[int] = None,
        tpm: Optional[int] = None,
    ) -> None: ...

class RouteResult:
    provider: str
    model: str
    deployment_id: str
    estimated_cost: Optional[float]

class RouterStats:
    total_models: int
    healthy_deployments: int
    total_deployments: int

class Router:
    def __init__(
        self,
        models: List[ModelDeployment],
        strategy: RoutingStrategy = "simple",
        fallbacks: Optional[List[str]] = None,
        **kwargs: Any,
    ) -> None: ...
    def route(
        self,
        model: str,
        tags: Optional[List[str]] = None,
        input_tokens: Optional[int] = None,
    ) -> RouteResult: ...
    def completion(
        self,
        model: str,
        messages: List[Dict[str, str]],
        **kwargs: Any,
    ) -> CompletionResponse: ...
    async def acompletion(
        self,
        model: str,
        messages: List[Dict[str, str]],
        **kwargs: Any,
    ) -> CompletionResponse: ...
    def get_stats(self) -> RouterStats: ...
    def get_deployments(self) -> List[ModelDeployment]: ...

# Core functions
def completion(
    model: str,
    messages: List[Dict[str, str]],
    api_key: Optional[str] = None,
    stream: bool = False,
    **kwargs: Any,
) -> Union[CompletionResponse, StreamingResponse]: ...

async def acompletion(
    model: str,
    messages: List[Dict[str, str]],
    api_key: Optional[str] = None,
    stream: bool = False,
    **kwargs: Any,
) -> Union[CompletionResponse, StreamingResponse]: ...

# Exceptions
class ProviderError(Exception): ...
class AuthenticationError(Exception): ...
class RateLimitError(Exception): ...
class ModelNotFoundError(Exception): ...
