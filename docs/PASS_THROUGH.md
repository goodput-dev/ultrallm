# Pass-through endpoints

Pass-through endpoints forward a request to another API unchanged (method, sub-path, query
string, body) and stream the answer back unchanged (status, headers, body, including
server-sent events). ultrallm has two kinds, both compatible with LiteLLM's:

- **Provider routes**: `/openai/*`, `/anthropic/*`, `/gemini/*`, `/cohere/*` and
  `/mistral/*` call the provider's own API with the proxy's credentials. Clients use the
  provider's native SDK and only need a proxy key.
- **Custom endpoints**: `general_settings.pass_through_endpoints` serve any path you
  configure and forward it to a target URL.

Pass-through traffic is not translated, guardrailed, cached or budgeted. Each call is
written to the request log (endpoint, method, status, latency, caller), with no tokens and
no cost.

## Provider routes

| Route | Upstream (default base) | Upstream auth | Credentials |
|-------|-------------------------|---------------|-------------|
| `/openai/{path}`, `/openai_passthrough/{path}` | `https://api.openai.com` | `Authorization: Bearer` | `OPENAI_API_KEY`, `OPENAI_API_BASE` |
| `/anthropic/{path}` | `https://api.anthropic.com` | `x-api-key` (+ `anthropic-version: 2023-06-01` if the client sends none) | `ANTHROPIC_API_KEY`, `ANTHROPIC_API_BASE` |
| `/gemini/{path}` | `https://generativelanguage.googleapis.com` | `?key=` | `GEMINI_API_KEY` or `GOOGLE_API_KEY`, `GEMINI_API_BASE` |
| `/cohere/{path}` | `https://api.cohere.com` | `Authorization: Bearer` | `COHERE_API_KEY` or `CO_API_KEY`, `COHERE_API_BASE` |
| `/mistral/{path}` | `https://api.mistral.ai` | `Authorization: Bearer` | `MISTRAL_API_KEY`, `MISTRAL_API_BASE` |

`{path}` is appended to the base: `/anthropic/v1/messages` goes to
`https://api.anthropic.com/v1/messages`. For OpenAI, `/v1` is added when neither the base
nor the path has it, and a base that already ends in `/v1` is not doubled.

**Which credentials are used.** As in LiteLLM, the first `model_list` deployment of that
provider with `use_in_pass_through: true` supplies `api_key` (and `api_base`, if set).
Otherwise the environment variables in the table are used. Without either, the route
answers 500 with a message saying what to set.

```yaml
model_list:
  - model_name: claude-sonnet
    litellm_params:
      model: anthropic/claude-sonnet-4-5
      api_key: os.environ/ANTHROPIC_API_KEY
      use_in_pass_through: true     # /anthropic/* uses this key
```

**Proxy auth.** Every provider route needs a valid proxy key (the master key, a virtual
key or a user JWT). It can be sent in `Authorization: Bearer`, `x-api-key`, `api-key` or
`x-goog-api-key`. On `/gemini`, `?key=` also works, which is how Google clients send it.
The caller's credentials are never forwarded: the proxy's provider key replaces them.

```python
import anthropic
client = anthropic.Anthropic(base_url="http://localhost:4000/anthropic", api_key="sk-<virtual key>")
client.messages.create(model="claude-sonnet-4-5", max_tokens=100,
                       messages=[{"role": "user", "content": "hi"}])
```

```bash
curl http://localhost:4000/gemini/v1beta/models/gemini-2.0-flash:generateContent?key=sk-<virtual key> \
  -H 'content-type: application/json' -d '{"contents":[{"parts":[{"text":"hi"}]}]}'
```

**Not available:** `/vertex_ai/*` and `/bedrock/*`. They need Google OAuth from service-account
credentials and AWS SigV4 request signing, which ultrallm doesn't implement yet. Other
LiteLLM provider routes (azure, vllm, openrouter, assemblyai, langfuse, ...) are also missing.

## Custom endpoints

```yaml
general_settings:
  pass_through_endpoints:
    - path: /v1/rerank-cohere          # served at exactly this path
      target: https://api.cohere.com/v1/rerank
      headers:                         # added to every forwarded request
        Authorization: "bearer os.environ/COHERE_API_KEY"
    - path: /langfuse
      target: https://cloud.langfuse.com
      include_subpath: true            # /langfuse/api/public/ingestion -> <target>/api/public/ingestion
      forward_headers: true            # forward the client's headers too
    - path: /webhook
      target: https://hooks.example.com/in
      auth: false                      # no proxy key needed (see below)
      methods: [POST]
      forward_headers: [x-signature]   # forward only these client headers
      timeout: 30
      default_query_params: {source: ultrallm}
```

| Field | Meaning |
|-------|---------|
| `path` | Path served on the proxy. Served at exactly this path (not under a prefix). |
| `target` | URL the request is forwarded to (http or https). |
| `headers` | Headers added to the forwarded request; they override client headers. `os.environ/VAR` is expanded when the config loads. |
| `forward_headers` | `true` forwards every client header, as in LiteLLM. A list forwards only the named headers. Unset: only `content-type`, `headers` and `x-pass-*` headers are sent. |
| `include_subpath` | `true` also serves `<path>/...` and appends the sub-path to `target`. Default `false`, as in LiteLLM. |
| `auth` | Require a valid proxy key. **Defaults to `true` in ultrallm** (LiteLLM defaults to no auth). Set `auth: false` for an open endpoint. `require_auth` is accepted as an older name. |
| `methods` | Allowed HTTP methods. Other methods get 405. Default: all. |
| `timeout` | Upstream timeout in seconds (default 600). |
| `default_query_params` | Query parameters added unless the client sends them. |

Behaviour:

- The client's query string and body are forwarded as-is. Hop-by-hop headers, `host`,
  `content-length` and `accept-encoding` are never forwarded. When `auth` is on, the
  caller's proxy key (`authorization`, `x-api-key`, `api-key`, `x-goog-api-key`, `cookie`)
  is never forwarded either, even with `forward_headers: true`.
- `x-pass-<name>: value` request headers are forwarded as `<name>: value` whatever
  `forward_headers` says, except credential and hop-by-hop names (LiteLLM behaviour).
- Sub-paths are normalised (`.`, `..` and empty segments are resolved), so a request can
  never reach anything above `target` or change its host.
- Built-in routes win. A custom `path` that matches an ultrallm route (for example
  `/v1/models`) is ignored for that route. Startup never fails because of a pass-through
  entry: an entry with an invalid `target` is logged and answers 500.
- The old `/passthrough/<path>` prefix is gone.

Not implemented: the `/config/pass_through_endpoint` management API, per-key
`allowed_passthrough_routes` (an enterprise feature in LiteLLM), `cost_per_request`,
`merge_query_params` and guardrails on pass-through traffic.
