# Feedback API

UltraLLM provides a feedback collection system for capturing quality signals on LLM responses, enabling data-driven optimization and Dynamic In-Context Learning (DICL). It is part of the free, open-source core.

## Overview

The feedback system supports:

- **Inference feedback** — rate individual LLM responses
- **Episode feedback** — rate multi-step workflows holistically
- **Metric feedback** — track named numeric or boolean metrics
- **Demonstrations** — provide ground-truth corrections
- **DICL** — automatically retrieve positive examples as few-shot demonstrations

Every chat completion response carries an `id` (the **inference ID**). You attach feedback to that ID.

## Submitting Feedback

Feedback is submitted to `POST /v1/feedback`. The `value` field is polymorphic — a boolean, number, or string — and the feedback type is inferred from it.

### Boolean (thumbs up/down)

```bash
curl -X POST http://localhost:4000/v1/feedback \
  -H "Authorization: Bearer ${API_KEY}" \
  -H "Content-Type: application/json" \
  -d '{
    "inference_id": "550e8400-e29b-41d4-a716-446655440000",
    "value": true,
    "metadata": { "source": "user_click", "user_tier": "premium" }
  }'
```

### Float (fine-grained score)

```bash
curl -X POST http://localhost:4000/v1/feedback \
  -H "Authorization: Bearer ${API_KEY}" \
  -d '{
    "inference_id": "550e8400-e29b-41d4-a716-446655440000",
    "value": 4.5,
    "metric_name": "quality_score"
  }'
```

### String (free-form comment)

```bash
curl -X POST http://localhost:4000/v1/feedback \
  -H "Authorization: Bearer ${API_KEY}" \
  -d '{
    "inference_id": "550e8400-e29b-41d4-a716-446655440000",
    "value": "Accurate but could be more concise"
  }'
```

### Demonstration (ground-truth correction)

```bash
curl -X POST http://localhost:4000/v1/feedback \
  -H "Authorization: Bearer ${API_KEY}" \
  -d '{
    "inference_id": "550e8400-e29b-41d4-a716-446655440000",
    "value": "The correct answer is: Paris is the capital of France",
    "metadata": { "is_demonstration": true }
  }'
```

## Feedback Types

The type is derived from the `value`:

| Type | `value` | Use case |
|------|---------|----------|
| `boolean` | `true` / `false` | Thumbs up/down, accept/reject |
| `float` | number | Star ratings, quality scores |
| `string` | text | Comments, error descriptions |
| `demonstration` | text + `metadata.is_demonstration: true` | Human corrections, fine-tuning data |

## Episodes

Episodes group multiple LLM calls into a single workflow so you can rate the outcome as a whole.

### Create an Episode

```bash
curl -X POST http://localhost:4000/v1/episodes \
  -H "Authorization: Bearer ${API_KEY}" \
  -d '{ "metadata": { "workflow": "customer_support" } }'
```

```json
{ "success": true, "data": { "id": "episode-uuid", "started_at": "2024-01-15T10:30:00Z" } }
```

### Attach Requests to an Episode

Pass the `episode_id` directly in the chat completion body:

```bash
curl -X POST http://localhost:4000/v1/chat/completions \
  -H "Authorization: Bearer ${API_KEY}" \
  -d '{
    "model": "gpt-4",
    "messages": [{"role": "user", "content": "Hello"}],
    "episode_id": "episode-uuid"
  }'
```

You can also add an inference to an episode after the fact:

```bash
curl -X POST http://localhost:4000/v1/episodes/{episode_id}/inferences \
  -H "Authorization: Bearer ${API_KEY}" \
  -d '{ "inference_id": "inference-uuid" }'
```

### End an Episode

```bash
curl -X POST http://localhost:4000/v1/episodes/{episode_id}/end \
  -H "Authorization: Bearer ${API_KEY}"
```

### Rate an Episode

Submit feedback with `episode_id` instead of `inference_id`:

```bash
curl -X POST http://localhost:4000/v1/feedback \
  -H "Authorization: Bearer ${API_KEY}" \
  -d '{
    "episode_id": "episode-uuid",
    "value": true,
    "metric_name": "task_completed"
  }'
```

## Dynamic In-Context Learning (DICL)

DICL automatically retrieves relevant positive examples from past feedback and prepends them to new prompts as few-shot demonstrations.

### How It Works

1. A user submits positive feedback on an inference.
2. The input/output pair is stored with embeddings (via the semantic cache).
3. On new requests, similar positive examples are retrieved.
4. Examples are prepended to the prompt as few-shot demonstrations.

### Configuration

```yaml
feedback:
  dicl:
    enabled: true
    max_examples: 3           # k-shot examples to inject
    min_similarity: 0.7       # embedding similarity threshold
    cache_ttl_seconds: 3600   # example cache TTL
```

### Per-Model DICL

Enable or disable DICL per deployment in `model_list`:

```yaml
model_list:
  - model_name: "gpt-4"
    litellm_params:
      model: "openai/gpt-4"
    dicl:
      enabled: true
      max_examples: 5

  - model_name: "claude-3"
    litellm_params:
      model: "anthropic/claude-3-sonnet"
    dicl:
      enabled: false   # disable for this model
```

DICL works best for repetitive tasks with consistent input patterns. It adds embedding + retrieval latency and extra prompt tokens per example, so disable it for strict-latency or cost-sensitive paths and during cold start when little feedback exists.

## API Reference

### `POST /v1/feedback`

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| `inference_id` | UUID | No* | ID from a chat completion response |
| `episode_id` | UUID | No* | ID of an episode |
| `metric_name` | string | No | Custom metric name |
| `value` | bool / number / string | Yes | The feedback value |
| `metadata` | object | No | Additional context |

\* Either `inference_id` or `episode_id` is required.

### `GET /v1/feedback`

List feedback with filters: `inference_id`, `episode_id`, `metric_name`, `feedback_type` (boolean/float/string/demonstration), `start_time`, `end_time`, `positive_only`, `offset`, `limit` (default 100).

### `GET /v1/feedback/{id}`

Retrieve a single feedback record.

### `GET /v1/feedback/metrics/{metric_name}/stats`

```json
{
  "metric_name": "quality_score",
  "count": 1000,
  "mean": 4.2,
  "median": 4.0,
  "std_dev": 0.8,
  "min": 1.0,
  "max": 5.0,
  "positive_rate": 0.85
}
```

### Episode endpoints

| Endpoint | Description |
|----------|-------------|
| `POST /v1/episodes` | Create an episode |
| `GET /v1/episodes/{id}` | Get episode details |
| `POST /v1/episodes/{id}/inferences` | Add an inference to an episode |
| `POST /v1/episodes/{id}/end` | Mark an episode completed |

## SDK Integration

```python
from openai import OpenAI
import requests

client = OpenAI(api_key="YOUR-API-KEY", base_url="http://localhost:4000/v1")

response = client.chat.completions.create(
    model="gpt-4",
    messages=[{"role": "user", "content": "Hello!"}],
    extra_body={"episode_id": "your-episode-uuid"},
)
inference_id = response.id  # capture for feedback

requests.post(
    "http://localhost:4000/v1/feedback",
    headers={"Authorization": "Bearer YOUR-API-KEY"},
    json={"inference_id": inference_id, "value": True, "metadata": {"source": "user_click"}},
)
```

## Metrics

Feedback metrics are exported to Prometheus (see [Telemetry](telemetry.md)):

```
ultrallm_feedback_total{type="boolean",positive="true"} 850
ultrallm_feedback_total{type="boolean",positive="false"} 150
ultrallm_episodes_total 200
ultrallm_dicl_retrievals_total 500
ultrallm_dicl_examples_used{count="3"} 450
```

## Best Practices

1. **Capture inference IDs** — store the response `id` for later feedback.
2. **Use episodes for workflows** — group related calls for meaningful, outcome-level feedback.
3. **Add metadata** — context like user tier, session ID, or A/B variant aids analysis.
4. **Enable DICL for repetitive tasks** — it shines with consistent input patterns.
5. **Monitor positive rates** — track trends to catch model quality regressions early.

## See Also

- [Feedback API reference](../../../docs/FEEDBACK_API.md) — full endpoint and DICL details
- [Semantic Routing](semantic-routing.md) — DICL reuses the embedding stack
- [Telemetry](telemetry.md) — exporting feedback metrics
