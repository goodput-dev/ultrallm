#!/usr/bin/env python3
"""Drop-in compatibility checker: send identical OpenAI-compatible requests to UltraLLM
and LiteLLM and assert the responses are shape-compatible. Stdlib only.

Exit 0 if UltraLLM is a drop-in replacement for the covered surface; non-zero otherwise.
"""
import json
import sys
import urllib.error
import urllib.request

ULTRALLM = "http://localhost:4000"
LITELLM = "http://localhost:4001"
KEY = "sk-harness-master-key-1234567890"

# Keys whose *presence and type* must match across both gateways (values may differ,
# e.g. ids/timestamps). For choices/message we compare structure + role.
TOP_LEVEL = ["object", "model", "choices", "usage"]


def call(base, path, method="POST", body=None):
    url = base + path
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(url, data=data, method=method)
    req.add_header("Authorization", f"Bearer {KEY}")
    req.add_header("Content-Type", "application/json")
    try:
        with urllib.request.urlopen(req, timeout=15) as r:
            return r.status, json.loads(r.read() or b"{}")
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b"{}")
    except Exception as e:  # noqa
        return None, {"error": str(e)}


def shape(resp):
    """Reduce a chat completion to a comparable shape signature."""
    sig = {k: type(resp.get(k)).__name__ for k in TOP_LEVEL if k in resp}
    ch = (resp.get("choices") or [{}])[0]
    msg = ch.get("message") or {}
    sig["choice0.role"] = msg.get("role")
    sig["choice0.has_content"] = "content" in msg
    sig["choice0.finish_reason_present"] = "finish_reason" in ch
    return sig


def check(name, ok, detail=""):
    print(f"{'PASS' if ok else 'FAIL'}  {name}{(' — ' + detail) if detail else ''}")
    return ok


def main():
    chat_body = {
        "model": "gpt-4o-mini",
        "messages": [{"role": "user", "content": "Say hello."}],
    }
    failures = 0

    u_status, u_resp = call(ULTRALLM, "/v1/chat/completions", body=chat_body)
    l_status, l_resp = call(LITELLM, "/v1/chat/completions", body=chat_body)

    if not check("both gateways reachable", u_status is not None and l_status is not None,
                 f"ultrallm={u_status} litellm={l_status}"):
        print(json.dumps({"ultrallm": u_resp, "litellm": l_resp}, indent=2))
        return 2

    failures += not check("chat status codes match", u_status == l_status,
                          f"ultrallm={u_status} litellm={l_status}")
    failures += not check("chat status is 200", u_status == 200, f"ultrallm={u_status}")

    u_sig, l_sig = shape(u_resp), shape(l_resp)
    failures += not check("chat response shape matches LiteLLM", u_sig == l_sig,
                          f"\n    ultrallm={u_sig}\n    litellm={l_sig}")

    content = ((u_resp.get("choices") or [{}])[0].get("message") or {}).get("content")
    failures += not check("ultrallm returns assistant content", bool(content))

    # /v1/models compatibility
    u_ms, u_m = call(ULTRALLM, "/v1/models", method="GET")
    l_ms, l_m = call(LITELLM, "/v1/models", method="GET")
    failures += not check("models endpoint status matches", u_ms == l_ms,
                          f"ultrallm={u_ms} litellm={l_ms}")
    failures += not check("models payload is a list object",
                          u_m.get("object") == "list" and isinstance(u_m.get("data"), list))

    print()
    if failures:
        print(f"DROP-IN COMPAT: {failures} check(s) FAILED")
        return 1
    print("DROP-IN COMPAT: all checks passed — UltraLLM matches LiteLLM on the covered surface")
    return 0


if __name__ == "__main__":
    sys.exit(main())
