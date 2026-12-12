# Feedback Collection API

UltraLLM provides a comprehensive feedback collection system for capturing user signals on LLM inference quality. This enables data-driven optimization and Dynamic In-Context Learning (DICL).

## Overview

The feedback system supports:
- **Inference feedback** - Rate individual LLM responses
- **Episode feedback** - Rate multi-step workflows holistically
- **Metric feedback** - Track custom numeric and boolean metrics
- **Demonstrations** - Provide ground truth corrections

## Quick Start

### Submit Feedback

```bash
curl -X POST http://localhost:4000/v1/feedback \
  -H "Content-Type: application/json" \
  -H "Authorization: Bearer YOUR-API-KEY" \
  -d '{
    "inference_id": "550e8400-e29b-41d4-a716-446655440000",
    "value": true,
    "metadata": {
      "source": "user_click",
      "user_tier": "premium"
    }
  }'
```

### Response

```json
{
  "success": true,
  "data": {
    "id": "7c9e6679-7425-40de-944b-e07fc1f90ae7",
    "inference_id": "550e8400-e29b-41d4-a716-446655440000",
    "feedback_type": "boolean",
    "created_at": "2024-01-15T10:30:00Z"
  }
}
```

## Feedback Types

### 1. Boolean Feedback

Simple thumbs up/down signal:

```json
{
  "inference_id": "uuid",
  "value": true
}
```

Use cases:
- "Was this helpful?" buttons
- Accept/reject suggestions
- Correct/incorrect classifications

### 2. Float Feedback

Numeric scores for fine-grained ratings:

```json
{
  "inference_id": "uuid",
  "value": 4.5,
  "metric_name": "quality_score"
}
```

Use cases:
- 1-5 star ratings
- Quality scores (0.0-1.0)
- Custom numeric metrics

### 3. String Feedback (Comments)

Free-form text feedback:

```json
{
  "inference_id": "uuid",
  "value": "The response was accurate but could be more concise"
}
```

Use cases:
- User comments
- Error descriptions
- Improvement suggestions

### 4. Demonstration Feedback

Ground truth corrections for training data:

```json
{
  "inference_id": "uuid",
  "value": "The correct answer should be: Paris is the capital of France",
  "metadata": {
    "is_demonstration": true
  }
}
```

Use cases:
- Human corrections
- Expert annotations
- Fine-tuning dataset creation

## Episodes

Episodes group multiple LLM calls into a single workflow for holistic feedback.

### Create Episode

```bash
curl -X POST http://localhost:4000/v1/episodes \
  -H "Authorization: Bearer YOUR-API-KEY" \
  -H "Content-Type: application/json" \
  -d '{"metadata": {"workflow": "customer_support"}}'
```

Response:
```json
{
  "success": true,
  "data": {
    "id": "episode-uuid",
    "started_at": "2024-01-15T10:30:00Z"
  }
}
```

### Include Episode in Requests

Pass the episode ID in your chat completion requests:

```bash
curl -X POST http://localhost:4000/v1/chat/completions \
  -H "Authorization: Bearer YOUR-API-KEY" \
  -H "Content-Type: application/json" \
  -d '{
    "model": "gpt-4",
    "messages": [{"role": "user", "content": "Hello"}],
    "episode_id": "episode-uuid"
  }'
```

### Add Inference to Episode

```bash
curl -X POST http://localhost:4000/v1/episodes/{episode_id}/inferences \
  -H "Authorization: Bearer YOUR-API-KEY" \
  -H "Content-Type: application/json" \
  -d '{"inference_id": "inference-uuid"}'
```

### End Episode

```bash
curl -X POST http://localhost:4000/v1/episodes/{episode_id}/end \
  -H "Authorization: Bearer YOUR-API-KEY"
```

### Submit Episode Feedback

Rate the entire workflow:

```json
{
  "episode_id": "episode-uuid",
  "value": true,
  "metric_name": "task_completed"
}
```

## API Reference

### POST /v1/feedback

Submit feedback on an inference or episode.

**Request Body:**

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| `inference_id` | UUID | No* | ID from chat completion response |
| `episode_id` | UUID | No* | ID of episode |
| `metric_name` | string | No | Custom metric name |
| `value` | bool/number/string | Yes | Feedback value |
| `metadata` | object | No | Additional context |

*Either `inference_id` or `episode_id` is required.

### GET /v1/feedback/{id}

Retrieve feedback by ID.

### GET /v1/feedback

List feedback with filters.

**Query Parameters:**

| Parameter | Type | Description |
|-----------|------|-------------|
| `inference_id` | UUID | Filter by inference |
| `episode_id` | UUID | Filter by episode |
| `metric_name` | string | Filter by metric |
| `feedback_type` | string | boolean, float, string, demonstration |
| `start_time` | datetime | Filter by time range |
| `end_time` | datetime | Filter by time range |
| `positive_only` | bool | Only positive feedback |
| `offset` | int | Pagination offset |
| `limit` | int | Pagination limit (default 100) |

### GET /v1/feedback/metrics/{metric_name}/stats

Get statistics for a metric.

**Response:**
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

### POST /v1/episodes

Create a new episode.

### GET /v1/episodes/{id}

Get episode details.

### POST /v1/episodes/{id}/inferences

Add an inference to an episode.

### POST /v1/episodes/{id}/end

Mark an episode as completed.

## Dynamic In-Context Learning (DICL)

DICL automatically retrieves relevant positive examples from feedback to improve LLM responses.

### How It Works

1. User submits positive feedback on an inference
2. The input/output pair is stored with embeddings (via semantic cache)
3. On new requests, similar positive examples are retrieved
4. Examples are prepended to the prompt as few-shot demonstrations

### Configuration

```yaml
feedback:
  dicl:
    enabled: true
    max_examples: 3           # k-shot examples
    min_similarity: 0.7       # Embedding similarity threshold
    cache_ttl_seconds: 3600   # Example cache TTL
```

### Example Flow

1. **Original Request:**
   ```
   User: "What's the capital of France?"
   Assistant: "The capital of France is Paris."
   ```

2. **User submits positive feedback** (thumbs up)

3. **New similar request comes in:**
   ```
   User: "What's the capital of Germany?"
   ```

4. **DICL retrieves similar positive example:**
   ```
   System: Here's an example of a good response:
   Q: "What's the capital of France?"
   A: "The capital of France is Paris."

   User: "What's the capital of Germany?"
   ```

5. **Better response from LLM** following the pattern

### Per-Model DICL

Configure DICL per model:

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
      enabled: false  # Disable for this model
```

## Integration with SDKs

### Python SDK

```python
from openai import OpenAI

client = OpenAI(
    api_key="YOUR-API-KEY",
    base_url="http://localhost:4000/v1"
)

# Make request with metadata for tracking
response = client.chat.completions.create(
    model="gpt-4",
    messages=[{"role": "user", "content": "Hello!"}],
    extra_body={
        "metadata": {"session_id": "abc123"},
        "episode_id": "your-episode-uuid"
    }
)

# Get inference ID from response
inference_id = response.id

# Submit feedback
import requests
requests.post(
    "http://localhost:4000/v1/feedback",
    headers={"Authorization": "Bearer YOUR-API-KEY"},
    json={
        "inference_id": inference_id,
        "value": True,
        "metadata": {"source": "user_click"}
    }
)
```

### JavaScript/TypeScript

```typescript
import OpenAI from 'openai';

const client = new OpenAI({
  apiKey: 'YOUR-API-KEY',
  baseURL: 'http://localhost:4000/v1'
});

// Make request
const response = await client.chat.completions.create({
  model: 'gpt-4',
  messages: [{ role: 'user', content: 'Hello!' }]
});

// Submit feedback
await fetch('http://localhost:4000/v1/feedback', {
  method: 'POST',
  headers: {
    'Authorization': 'Bearer YOUR-API-KEY',
    'Content-Type': 'application/json'
  },
  body: JSON.stringify({
    inference_id: response.id,
    value: true
  })
});
```

## Metrics

Feedback metrics exported to Prometheus:

```
# Feedback submissions by type
ultrallm_feedback_total{type="boolean",positive="true"} 850
ultrallm_feedback_total{type="boolean",positive="false"} 150

# Episode metrics
ultrallm_episodes_total 200
ultrallm_episode_duration_seconds{quantile="0.5"} 45.0

# DICL metrics
ultrallm_dicl_retrievals_total 500
ultrallm_dicl_examples_used{count="3"} 450
```

## Best Practices

1. **Capture inference IDs** - Store the response ID for later feedback submission
2. **Use episodes for workflows** - Group related calls for meaningful feedback
3. **Add metadata** - Include context like user tier, session ID, A/B variant
4. **Enable DICL for repetitive tasks** - Works best for consistent input patterns
5. **Monitor positive rates** - Track feedback trends to identify model issues

## See Also

- [Guardrails](GUARDRAILS.md) - Safety checks for LLM requests
- [Routing System](ROUTING_SYSTEM.md) - Route based on feedback metrics
- [Telemetry](TELEMETRY.md) - Export feedback metrics
