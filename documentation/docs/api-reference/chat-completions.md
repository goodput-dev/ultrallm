# Chat Completions API

Create chat completions using OpenAI-compatible API.

## Endpoint

```
POST /v1/chat/completions
```

## Request

### Headers

| Header | Required | Description |
|--------|----------|-------------|
| `Authorization` | Yes | `Bearer <api-key>` |
| `Content-Type` | Yes | `application/json` |

### Body

```json
{
  "model": "gpt-4",
  "messages": [
    {"role": "system", "content": "You are a helpful assistant."},
    {"role": "user", "content": "Hello!"}
  ],
  "temperature": 0.7,
  "max_tokens": 1000,
  "stream": false
}
```

### Parameters

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `model` | string | No | Model name from your configuration. Falls back to `general_settings.completion_model` if omitted. |
| `messages` | array | Yes | Array of message objects |
| `temperature` | float | No | Sampling temperature (0-2). Default: 1 |
| `max_tokens` | integer | No | Maximum tokens to generate |
| `top_p` | float | No | Nucleus sampling parameter |
| `stream` | boolean | No | Stream responses. Default: false |
| `stop` | string/array | No | Stop sequences |
| `presence_penalty` | float | No | Presence penalty (-2 to 2) |
| `frequency_penalty` | float | No | Frequency penalty (-2 to 2) |
| `tools` | array | No | Tool/function definitions |
| `tool_choice` | string/object | No | Tool selection control |
| `user` | string | No | User identifier (also used for conditional routing) |
| `metadata` | object | No | Custom metadata (UltraLLM extension) — see below |
| `episode_id` | string (UUID) | No | Link request to a feedback episode (UltraLLM extension) |

### Message Object

```json
{
  "role": "user",
  "content": "Hello!"
}
```

| Field | Type | Description |
|-------|------|-------------|
| `role` | string | `system`, `user`, or `assistant` |
| `content` | string | Message content |
| `name` | string | Optional name for the message author |

## Response

### Non-Streaming

```json
{
  "id": "chatcmpl-abc123",
  "object": "chat.completion",
  "created": 1705320000,
  "model": "gpt-4",
  "choices": [
    {
      "index": 0,
      "message": {
        "role": "assistant",
        "content": "Hello! How can I help you today?"
      },
      "finish_reason": "stop"
    }
  ],
  "usage": {
    "prompt_tokens": 20,
    "completion_tokens": 10,
    "total_tokens": 30
  }
}
```

### Streaming

When `stream: true`, responses are Server-Sent Events:

```
data: {"id":"chatcmpl-abc123","object":"chat.completion.chunk","created":1705320000,"model":"gpt-4","choices":[{"index":0,"delta":{"role":"assistant"},"finish_reason":null}]}

data: {"id":"chatcmpl-abc123","object":"chat.completion.chunk","created":1705320000,"model":"gpt-4","choices":[{"index":0,"delta":{"content":"Hello"},"finish_reason":null}]}

data: {"id":"chatcmpl-abc123","object":"chat.completion.chunk","created":1705320000,"model":"gpt-4","choices":[{"index":0,"delta":{"content":"!"},"finish_reason":null}]}

data: {"id":"chatcmpl-abc123","object":"chat.completion.chunk","created":1705320000,"model":"gpt-4","choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}

data: [DONE]
```

## Examples

### cURL

```bash
curl -X POST http://localhost:4000/v1/chat/completions \
  -H "Authorization: Bearer $API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
    "model": "gpt-4",
    "messages": [
      {"role": "user", "content": "What is 2+2?"}
    ]
  }'
```

### Python

```python
from openai import OpenAI

client = OpenAI(
    api_key="your-api-key",
    base_url="http://localhost:4000/v1"
)

# Non-streaming
response = client.chat.completions.create(
    model="gpt-4",
    messages=[
        {"role": "system", "content": "You are a helpful assistant."},
        {"role": "user", "content": "Hello!"}
    ]
)
print(response.choices[0].message.content)

# Streaming
stream = client.chat.completions.create(
    model="gpt-4",
    messages=[{"role": "user", "content": "Tell me a story"}],
    stream=True
)
for chunk in stream:
    if chunk.choices[0].delta.content:
        print(chunk.choices[0].delta.content, end="")
```

### JavaScript

```javascript
import OpenAI from 'openai';

const client = new OpenAI({
  apiKey: 'your-api-key',
  baseURL: 'http://localhost:4000/v1',
});

// Non-streaming
const response = await client.chat.completions.create({
  model: 'gpt-4',
  messages: [{ role: 'user', content: 'Hello!' }],
});
console.log(response.choices[0].message.content);

// Streaming
const stream = await client.chat.completions.create({
  model: 'gpt-4',
  messages: [{ role: 'user', content: 'Tell me a story' }],
  stream: true,
});
for await (const chunk of stream) {
  process.stdout.write(chunk.choices[0]?.delta?.content || '');
}
```

## Correlation ID

Every request is tagged with a correlation ID for tracing. If you send an
`x-correlation-id` request header it is propagated; otherwise one is generated. The same
value is returned on the response:

| Header | Description |
|--------|-------------|
| `x-correlation-id` | Request correlation/trace ID (echoed back on the response) |

## Error Responses

### 400 Bad Request

```json
{
  "error": {
    "message": "Invalid model: xyz",
    "type": "invalid_request_error",
    "code": "invalid_model"
  }
}
```

### 401 Unauthorized

```json
{
  "error": {
    "message": "Invalid API key",
    "type": "authentication_error",
    "code": "invalid_api_key"
  }
}
```

### 429 Rate Limited

```json
{
  "error": {
    "message": "Rate limit exceeded",
    "type": "rate_limit_error",
    "code": "rate_limit_exceeded"
  }
}
```

### 500 Internal Error

```json
{
  "error": {
    "message": "Provider error: Connection timeout",
    "type": "api_error",
    "code": "provider_error"
  }
}
```

## UltraLLM Extensions

These optional fields are accepted in the request **body** (not as headers):

```json
{
  "model": "gpt-4",
  "messages": [...],
  "episode_id": "550e8400-e29b-41d4-a716-446655440000",
  "metadata": {
    "user_id": "user_123",
    "session_id": "sess_456",
    "tags": ["production", "eu-region"]
  }
}
```

- `metadata` — used for conditional/tag-based routing, analytics, and plugin logic.
  Place tags under `metadata.tags` for tag filtering.
- `episode_id` — links the request to a feedback episode (see the Feedback API).
- `user` — user identifier, also used for conditional routing.
