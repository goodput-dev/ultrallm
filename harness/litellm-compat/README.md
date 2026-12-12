# LiteLLM Drop-In Compatibility Harness (optional)

Proves UltraLLM is a drop-in replacement for LiteLLM on the OpenAI-compatible surface, by
running **both** gateways against a shared mock upstream and diffing their responses.

**This harness is entirely optional and is NOT part of the binary build** — it's pure
Docker + Python stdlib, lives outside `src/` and outside cargo's `tests/`, and nothing
here is compiled into or required by `cargo build` / `cargo test`.

## What it does

```
            ┌─────────────┐         ┌──────────────────┐
  request → │  UltraLLM    │ ──┐     │                  │
            └─────────────┘   ├──→  │  mock-upstream    │  (canned OpenAI response,
            ┌─────────────┐   │     │  :8080            │   no real provider/keys)
  request → │  LiteLLM     │ ──┘     └──────────────────┘
            └─────────────┘
```

`compat_test.py` sends identical requests to UltraLLM (`:4000`) and LiteLLM (`:4001`) and
asserts: matching status codes, matching `chat.completion` response shape (`object`,
`model`, `choices[0].message.role`, content presence, `finish_reason`, `usage`), and a
compatible `/v1/models` payload. Exits non-zero on any mismatch.

## Run it

```bash
cd harness/litellm-compat
./run.sh
```

Requirements: Docker (with `docker compose`) and Python 3. The first run builds the
UltraLLM image from the repo `Dockerfile` (slow); set the `ultrallm` service in
`docker-compose.yml` to a published image to skip the build.

## Files

| File | Purpose |
|---|---|
| `docker-compose.yml` | mock-upstream + LiteLLM + UltraLLM |
| `mock_upstream.py` | tiny OpenAI-compatible backend (no keys needed) |
| `litellm-config.yaml` / `ultrallm-config.yaml` | equivalent configs pointed at the mock |
| `compat_test.py` | sends identical requests to both, diffs responses |
| `run.sh` | up → wait → test → tear down |

## Notes

- Covered surface today: `/v1/chat/completions` (non-streaming) and `/v1/models`. Extend
  `compat_test.py` for embeddings, streaming, tool calls, etc.
- Because both gateways share one mock upstream, this isolates *gateway* behavior — it
  shows UltraLLM shapes the OpenAI response the same way LiteLLM does for the same backend.
