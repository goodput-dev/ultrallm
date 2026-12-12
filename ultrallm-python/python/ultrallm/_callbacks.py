"""Callback system for LiteLLM compatibility.

This module implements a callback system similar to LiteLLM's callbacks,
allowing users to hook into the request/response lifecycle.

Example:
    import ultrallm as litellm

    def log_request(kwargs, response, start_time, end_time):
        print(f"Model: {kwargs['model']}, Latency: {end_time - start_time}")

    litellm.success_callback = [log_request]
"""

from typing import Any, Dict, Optional
import time
from functools import wraps

from ultrallm import _state


def _fire_callbacks(
    event: str,
    model: Optional[str] = None,
    messages: Optional[list] = None,
    response: Optional[Any] = None,
    exception: Optional[Exception] = None,
    start_time: Optional[float] = None,
    end_time: Optional[float] = None,
    **kwargs: Any,
) -> None:
    """
    Fire registered callbacks for an event.

    Args:
        event: Event type ("pre_api_call", "success", "failure")
        model: Model name
        messages: Request messages
        response: Response object (for success events)
        exception: Exception object (for failure events)
        start_time: Request start timestamp
        end_time: Request end timestamp
        **kwargs: Additional context
    """
    # Build kwargs dict for callback
    callback_kwargs = {
        "model": model,
        "messages": messages,
        **kwargs,
    }

    # Get callbacks to fire
    callbacks_to_fire = list(_state.callbacks)

    if event == "success":
        callbacks_to_fire.extend(_state.success_callback)
    elif event == "failure":
        callbacks_to_fire.extend(_state.failure_callback)

    # Fire each callback
    for callback in callbacks_to_fire:
        try:
            # LiteLLM callback signature: (kwargs, response, start_time, end_time)
            if event == "success":
                callback(callback_kwargs, response, start_time, end_time)
            elif event == "failure":
                callback(callback_kwargs, exception, start_time, end_time)
            elif event == "pre_api_call":
                # Pre-call only gets kwargs
                callback(callback_kwargs)
        except Exception:
            # LiteLLM ignores callback errors
            if _state.set_verbose:
                import traceback
                traceback.print_exc()


async def _fire_async_callbacks(
    event: str,
    model: Optional[str] = None,
    messages: Optional[list] = None,
    response: Optional[Any] = None,
    exception: Optional[Exception] = None,
    start_time: Optional[float] = None,
    end_time: Optional[float] = None,
    **kwargs: Any,
) -> None:
    """
    Fire registered async callbacks for an event.

    Same as _fire_callbacks but also fires async callbacks.
    """
    import asyncio

    # Fire sync callbacks first
    _fire_callbacks(
        event=event,
        model=model,
        messages=messages,
        response=response,
        exception=exception,
        start_time=start_time,
        end_time=end_time,
        **kwargs,
    )

    # Build kwargs dict for callback
    callback_kwargs = {
        "model": model,
        "messages": messages,
        **kwargs,
    }

    # Get async callbacks to fire
    async_callbacks = []
    if event == "success":
        async_callbacks = list(_state.async_success_callback)
    elif event == "failure":
        async_callbacks = list(_state.async_failure_callback)

    # Fire each async callback
    for callback in async_callbacks:
        try:
            if asyncio.iscoroutinefunction(callback):
                if event == "success":
                    await callback(callback_kwargs, response, start_time, end_time)
                elif event == "failure":
                    await callback(callback_kwargs, exception, start_time, end_time)
            else:
                # Sync callback in async list
                if event == "success":
                    callback(callback_kwargs, response, start_time, end_time)
                elif event == "failure":
                    callback(callback_kwargs, exception, start_time, end_time)
        except Exception:
            if _state.set_verbose:
                import traceback
                traceback.print_exc()


class CallbackContext:
    """Context manager for tracking callback timing."""

    def __init__(
        self,
        model: str,
        messages: list,
        **kwargs: Any,
    ):
        self.model = model
        self.messages = messages
        self.kwargs = kwargs
        self.start_time: Optional[float] = None
        self.end_time: Optional[float] = None

    def __enter__(self) -> "CallbackContext":
        self.start_time = time.time()
        _fire_callbacks(
            "pre_api_call",
            model=self.model,
            messages=self.messages,
            **self.kwargs,
        )
        return self

    def __exit__(self, exc_type, exc_val, exc_tb) -> None:
        self.end_time = time.time()
        # Note: actual success/failure callbacks are fired by the caller
        # after checking the response

    def fire_success(self, response: Any) -> None:
        """Fire success callbacks with the response."""
        _fire_callbacks(
            "success",
            model=self.model,
            messages=self.messages,
            response=response,
            start_time=self.start_time,
            end_time=self.end_time,
            **self.kwargs,
        )

    def fire_failure(self, exception: Exception) -> None:
        """Fire failure callbacks with the exception."""
        _fire_callbacks(
            "failure",
            model=self.model,
            messages=self.messages,
            exception=exception,
            start_time=self.start_time,
            end_time=self.end_time,
            **self.kwargs,
        )


class AsyncCallbackContext:
    """Async context manager for tracking callback timing."""

    def __init__(
        self,
        model: str,
        messages: list,
        **kwargs: Any,
    ):
        self.model = model
        self.messages = messages
        self.kwargs = kwargs
        self.start_time: Optional[float] = None
        self.end_time: Optional[float] = None

    async def __aenter__(self) -> "AsyncCallbackContext":
        self.start_time = time.time()
        _fire_callbacks(
            "pre_api_call",
            model=self.model,
            messages=self.messages,
            **self.kwargs,
        )
        return self

    async def __aexit__(self, exc_type, exc_val, exc_tb) -> None:
        self.end_time = time.time()

    async def fire_success(self, response: Any) -> None:
        """Fire success callbacks with the response."""
        await _fire_async_callbacks(
            "success",
            model=self.model,
            messages=self.messages,
            response=response,
            start_time=self.start_time,
            end_time=self.end_time,
            **self.kwargs,
        )

    async def fire_failure(self, exception: Exception) -> None:
        """Fire failure callbacks with the exception."""
        await _fire_async_callbacks(
            "failure",
            model=self.model,
            messages=self.messages,
            exception=exception,
            start_time=self.start_time,
            end_time=self.end_time,
            **self.kwargs,
        )
