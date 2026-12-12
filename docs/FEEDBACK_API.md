# Feedback API

Use this API to store feedback (thumbs up/down, scores, comments) against an inference or
an episode, then query it and get aggregate statistics. Feedback is saved in the proxy's
database, in the `feedback` and `episodes` tables.

> **Known issue:** in the database, `feedback.inference_id` is a foreign key to the
> `inferences` table, but the server never writes to that table. As a result, feedback that
> sets `inference_id` fails with `400 feedback_failed` (a foreign-key violation; this always
> happens on Postgres). Until that's fixed, attach feedback to an **episode** (create one
> with `POST /v1/episodes`), or send it with no ID and put your own request identifier in
> `metadata`.

## Access

- `POST /v1/feedback` and the `/v1/episodes` routes need valid credentials (an API key, a
  user token or the master key); without them they return `401`.
- A non-admin caller can only add to or end episodes it created; other episodes return `403`.
- The read routes (`GET /v1/feedback`, `GET /v1/feedback/{id}` and
  `GET /v1/feedback/metrics/{metric_name}`) return feedback from every user, so they need the
  master key or an admin user: `401` without credentials, `403` for non-admin keys.

## Submit feedback

```bash
curl -X POST http://localhost:4000/v1/feedback \
  -H "Authorization: Bearer YOUR-API-KEY" \
  -H "Content-Type: application/json" \
  -d '{
    "episode_id": "EPISODE-UUID",
    "metric_name": "helpful",
    "value": true,
    "metadata": {"source": "thumbs_button", "request_id": "chatcmpl-..."}
  }'
```

| Field | Type | Required | Notes |
|-------|------|----------|-------|
| `inference_id` | UUID | no | Must exist in `inferences`, which is never populated (see above) |
| `episode_id` | UUID | no | Must be an existing episode |
| `metric_name` | string | no | Free-form |
| `value` | bool, number or string | yes | |
| `metadata` | object | no | Stored as-is |

The `feedback_type` is inferred from the value:

| Value | `metric_name` set | `feedback_type` |
|-------|-------------------|-----------------|
| bool | either | `boolean_metric` |
| number | yes | `float_metric` |
| number | no | `boolean_metric` |
| string | either | `comment` |

`demonstration` exists as a type, but the API can't currently set it. The user ID is taken
from the caller's credentials when there are any.

Response (`201`):

```json
{
  "success": true,
  "data": {
    "id": "7c9e6679-7425-40de-944b-e07fc1f90ae7",
    "inference_id": null,
    "episode_id": "EPISODE-UUID",
    "metric_name": "helpful",
    "feedback_type": "boolean_metric",
    "created_at": "2026-01-15T10:30:00Z"
  }
}
```

## Read feedback

### `GET /v1/feedback/{id}`

Returns the full record: `value`, `user_id` and `metadata` as well as the fields above.

### `GET /v1/feedback`

Query parameters: `inference_id`, `episode_id`, `metric_name`, `feedback_type`,
`start_time`, `end_time` (RFC 3339), `positive_only`, `offset` (default 0) and `limit`
(default 100).

> **Known issue:** the filter parameters are added to the SQL without their values being
> bound, so any filter makes the query fail
> ([#3](https://github.com/goodput-dev/ultrallm/issues/3)). Only `offset`/`limit` work for
> now.

### `GET /v1/feedback/metrics/{metric_name}`

Statistics for one metric over the last 30 days:

```json
{
  "success": true,
  "data": {
    "total_count": 1000,
    "positive_count": 850,
    "negative_count": 150,
    "average_value": 0.85,
    "min_value": 0.0,
    "max_value": 1.0,
    "std_dev": 0.36
  }
}
```

`std_dev` is always `null` on SQLite.

## Episodes

An episode groups several inference IDs so you can rate a multi-step workflow as a whole.

| Endpoint | Body | Description |
|----------|------|-------------|
| `POST /v1/episodes` | `{}` | Create; returns `id`, `user_id`, `inference_ids`, `started_at`, `ended_at`. The `metadata` you send is currently not stored |
| `POST /v1/episodes/{id}/inferences` | `{"inference_id": "UUID"}` | Add an inference ID |
| `POST /v1/episodes/{id}/end` | none | Set `ended_at` |

There is no `GET /v1/episodes/{id}`. To rate an episode, submit feedback with its
`episode_id`.

The chat completions request type includes an `episode_id` field, but the server ignores
it, so requests are not added to episodes automatically.

## Example (Python)

```python
import requests
from openai import OpenAI

BASE = "http://localhost:4000"
H = {"Authorization": "Bearer YOUR-API-KEY"}
client = OpenAI(api_key="YOUR-API-KEY", base_url=f"{BASE}/v1")

episode = requests.post(f"{BASE}/v1/episodes", headers=H, json={}).json()["data"]["id"]
resp = client.chat.completions.create(
    model="gpt-4", messages=[{"role": "user", "content": "Hello!"}]
)
requests.post(
    f"{BASE}/v1/feedback",
    headers=H,
    json={
        "episode_id": episode,
        "metric_name": "helpful",
        "value": True,
        "metadata": {"request_id": resp.id},
    },
)
```

## Not implemented

The feedback service contains a Dynamic In-Context Learning (DICL) example cache, but the
server doesn't set it up or call it. Positive feedback is never injected into prompts, and
there is no `feedback:` config section. No feedback metrics are exported to Prometheus.
These are on the roadmap ([ROADMAP.md](../ROADMAP.md)).

## See also

- [Telemetry](TELEMETRY.md)
- [Routing system](ROUTING_SYSTEM.md)

Known bugs in this area are tracked in [#17](https://github.com/goodput-dev/ultrallm/issues/17).
