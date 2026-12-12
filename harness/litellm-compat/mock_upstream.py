#!/usr/bin/env python3
"""Minimal OpenAI-compatible mock upstream for the drop-in compatibility harness.

Both LiteLLM and UltraLLM are pointed at this server as their provider `api_base`, so
the harness compares how each *gateway* shapes the OpenAI response for the same backend
— with no real provider or API keys required. Stdlib only.
"""
import json
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

CHAT_RESPONSE = {
    "id": "chatcmpl-mock-0001",
    "object": "chat.completion",
    "created": 1700000000,
    "model": "gpt-4o-mini",
    "choices": [
        {
            "index": 0,
            "message": {"role": "assistant", "content": "Hello from the mock upstream."},
            "finish_reason": "stop",
        }
    ],
    "usage": {"prompt_tokens": 9, "completion_tokens": 7, "total_tokens": 16},
}

MODELS_RESPONSE = {
    "object": "list",
    "data": [{"id": "gpt-4o-mini", "object": "model", "owned_by": "mock"}],
}


class Handler(BaseHTTPRequestHandler):
    def _send(self, code, payload):
        body = json.dumps(payload).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        length = int(self.headers.get("Content-Length", 0))
        _ = self.rfile.read(length)
        if self.path.rstrip("/").endswith("/chat/completions"):
            self._send(200, CHAT_RESPONSE)
        else:
            self._send(404, {"error": "not found"})

    def do_GET(self):
        if self.path.rstrip("/").endswith("/models"):
            self._send(200, MODELS_RESPONSE)
        elif self.path.rstrip("/") in ("", "/health"):
            self._send(200, {"status": "ok"})
        else:
            self._send(404, {"error": "not found"})

    def log_message(self, *_):  # quiet
        pass


if __name__ == "__main__":
    print("mock upstream listening on :8080", flush=True)
    ThreadingHTTPServer(("0.0.0.0", 8080), Handler).serve_forever()
