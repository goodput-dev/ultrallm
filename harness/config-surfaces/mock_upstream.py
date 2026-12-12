#!/usr/bin/env python3
"""OpenAI-compatible mock upstream for the config-surfaces harness (stdlib only).
Returns chat completions, embeddings, and a models list for any model name."""
import json, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

def chat(model):
    return {
        "id": "chatcmpl-mock", "object": "chat.completion", "created": int(time.time()),
        "model": model or "mock",
        "choices": [{"index": 0, "message": {"role": "assistant", "content": "ok"}, "finish_reason": "stop"}],
        "usage": {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15},
    }

EMB = {"object": "list", "data": [{"object": "embedding", "index": 0, "embedding": [0.1, 0.2, 0.3]}],
       "model": "mock-embed", "usage": {"prompt_tokens": 3, "total_tokens": 3}}
MODELS = {"object": "list", "data": [{"id": "mock", "object": "model", "owned_by": "mock"}]}

class H(BaseHTTPRequestHandler):
    def _s(self, code, payload):
        b = json.dumps(payload).encode()
        self.send_response(code); self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def do_POST(self):
        n = int(self.headers.get("Content-Length", 0)); body = self.rfile.read(n)
        try: model = json.loads(body or b"{}").get("model")
        except Exception: model = None
        p = self.path.rstrip("/")
        if p.endswith("/chat/completions"): self._s(200, chat(model))
        elif p.endswith("/embeddings"): self._s(200, EMB)
        else: self._s(404, {"error": "not found"})
    def do_GET(self):
        p = self.path.rstrip("/")
        if p.endswith("/models"): self._s(200, MODELS)
        elif p in ("", "/health"): self._s(200, {"status": "ok"})
        else: self._s(404, {"error": "not found"})
    def log_message(self, *_): pass

if __name__ == "__main__":
    print("mock upstream on :8080", flush=True)
    ThreadingHTTPServer(("0.0.0.0", 8080), H).serve_forever()
