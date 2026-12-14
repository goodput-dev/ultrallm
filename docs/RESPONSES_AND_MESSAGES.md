# OpenAI Responses API and Anthropic Messages API

The server accepts three request formats for every model in `model_list`, whatever the
deployment's provider:

| Endpoint | Format | Clients |
|----------|--------|---------|
| `POST /v1/chat/completions` | OpenAI Chat Completions | OpenAI SDKs, most tools |
| `POST /v1/responses` (also `/responses`) | OpenAI Responses API | OpenAI SDK `client.responses`, Codex-style agents |
| `POST /v1/messages` | Anthropic Messages API | Anthropic SDKs, Claude Code |

```python
from openai import OpenAI
client = OpenAI(base_url="http://localhost:4000/v1", api_key="sk-<virtual key>")
r = client.responses.create(model="gpt-4o", instructions="be terse", input="hi")
print(r.output_text)
```

```python
import anthropic
client = anthropic.Anthropic(base_url="http://localhost:4000", api_key="sk-<virtual key>")
m = client.messages.create(model="any-model-in-model_list", max_tokens=256,
                           messages=[{"role": "user", "content": "hi"}])
```

## How it works

A Responses or Messages request is translated to a chat completion. It is then served by
the same pipeline as `/v1/chat/completions`, and the answer is translated back into a
Responses `response` object or an Anthropic `message`.

- **Non-streaming:** auth and the `chat_completions` permission, input guardrails, cache,
  budget check, routing through the router (load balancing, retries, fallbacks), cost,
  budget update, output guardrails, callbacks, the request log and webhooks. All of these
  behave exactly as for chat completions.
- **Streaming** (`"stream": true`): auth, permission, input guardrails, budget check and
  callbacks run before the upstream call. The upstream stream is opened through the router
  (retries and fallbacks apply until the stream starts). Each chunk becomes the format's
  own events:
  - Responses: `response.created`, `response.in_progress`, `response.output_item.added`,
    `response.content_part.added`, `response.output_text.delta` ...
    `response.output_text.done`, `response.output_item.done`, `response.completed`. Every
    event has a `sequence_number`. Function calls stream as
    `response.function_call_arguments.delta`/`.done` and reasoning as reasoning items.
  - Messages: `message_start`, `ping`, `content_block_start`, `content_block_delta`
    (`text_delta`, `input_json_delta`, `thinking_delta`), `content_block_stop`,
    `message_delta` (with `stop_reason` and usage), `message_stop`.

  When the stream ends, fails or the client disconnects, the usage from the stream is
  recorded: cost, budget usage, callbacks, the request log and webhooks.
- Request logs show the endpoint the client called (`/v1/responses` or `/v1/messages`),
  with input/output tokens and cost, so spend reports include this traffic.
- Errors come back in each API's own shape: OpenAI `{"error": {...}}` for Responses,
  Anthropic `{"type": "error", "error": {...}}` for Messages. The upstream status code is
  kept where it is known.

**Translated:** text and multi-part input (images, files), system prompts / `instructions`,
function tools and `tool_choice`, tool calls and tool results, `max_output_tokens` /
`max_tokens`, `temperature`, `top_p`, stop sequences, reasoning effort / `thinking`,
structured output (`text.format` JSON schema), `parallel_tool_calls`, and usage (including
cached and reasoning tokens when the upstream reports them).

## Authentication

Use any proxy key (master key, virtual key or user JWT) in `Authorization: Bearer <key>`.
Clients that send the key in `x-api-key` (Anthropic SDKs), `api-key` (Azure-style clients)
or `x-goog-api-key` (Google SDKs) work too. When no `Authorization` header is present, the
key is taken from these headers, on every route, as LiteLLM does.

## Limits

- **`/v1/responses` is stateless.** Responses are not stored:
  - `previous_response_id`, `conversation`, `background: true` and prompt templates
    (`prompt`) are rejected with a 400 that says so. Send the whole conversation in `input`.
  - `GET /v1/responses/{id}`, `DELETE /v1/responses/{id}`,
    `GET /v1/responses/{id}/input_items` and `POST /v1/responses/{id}/cancel` need a valid
    key and always answer 404, explaining that nothing is stored.
  - Response objects report `"store": false`.
- Hosted tools (web search, file search, code interpreter, computer use, MCP) are rejected:
  only function tools are supported. OpenAI deployments are also served through the chat
  translation, not forwarded natively. Use the `/openai/*` pass-through route for the
  native Responses API.
- Anthropic deployments behind `/v1/messages` go through the same translation (Anthropic
  → chat → Anthropic). Anthropic-only request fields such as `cache_control` are not
  carried through. Use the `/anthropic/*` pass-through route for raw Anthropic access.
- Not implemented: `POST /v1/messages/count_tokens`, `POST /v1/responses/input_tokens`,
  `POST /v1/responses/compact` and WebSocket mode.
- Streaming responses are not cached (as for chat completions), and output guardrails only
  run on non-streaming requests.
