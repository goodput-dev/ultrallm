# API Keys (Virtual Keys)

API keys are issued per user, stored as HMAC-SHA256 hashes, and sent as
`Authorization: Bearer sk-...`. This page covers what a key can carry today and which of
those fields are enforced.

| Field | Enforced? |
|-------|-----------|
| `permissions` | Yes. `chat_completions` is needed for chat, completions, images, audio and batches; `read_models` for `/v1/models` |
| `rate_limit_rpm` | Yes. Requests per minute, in memory and per process, default 60 |
| `expires_at` | Yes. Expired and inactive keys are rejected with 401 |
| `is_active` | Yes |
| `rate_limit_tpm` | No. Stored only |
| `max_budget` | No. Stored only ([#6](https://github.com/goodput-dev/ultrallm/issues/6)); use `/admin/budgets` instead |
| Model restrictions | No. The `allowed_models` column exists, but nothing can set it and nothing checks it |

Valid permission strings: `read_models`, `chat_completions`, `embeddings`, `admin`,
`metrics`, `user_management`, `api_key_management`.

## Create a key

From the CLI:

```bash
./target/release/ultrallm admin create-api-key \
  --user-email admin@ultrallm.local \
  --name "prod-backend"
```

The CLI always grants `read_models`, `chat_completions` and `embeddings` with 60 RPM, and
it has no flags for budgets, models or expiry.

Through the API (admin JWT or master key):

```bash
curl -X POST http://localhost:4000/admin/api-keys \
  -H "Authorization: Bearer $MASTER_KEY" \
  -H "Content-Type: application/json" \
  -d '{
    "user_id": "USER-UUID",
    "key_name": "prod-backend",
    "permissions": ["read_models", "chat_completions", "embeddings"],
    "rate_limit_rpm": 120,
    "expires_at": "2027-01-01T00:00:00Z"
  }'
```

| Field | Type | Required | Notes |
|-------|------|----------|-------|
| `key_name` | string | yes | |
| `permissions` | string[] | yes | An empty list gives a key that can't call any LLM endpoint |
| `user_id` | UUID | yes with the master key | Defaults to the caller when a JWT user calls ([#8](https://github.com/goodput-dev/ultrallm/issues/8)) |
| `rate_limit_rpm` | int | no | Defaults to 60 when unset |
| `rate_limit_tpm` | int | no | Not enforced |
| `max_budget` | number | no | Not enforced ([#6](https://github.com/goodput-dev/ultrallm/issues/6)) |
| `expires_at` | RFC 3339 | no | |

Response (`201`). The `key` is shown only once:

```json
{
  "success": true,
  "data": {
    "id": "KEY-UUID",
    "key": "sk-...",
    "key_name": "prod-backend",
    "created_at": "..."
  }
}
```

## Manage keys

| Endpoint | Description |
|----------|-------------|
| `GET /admin/api-keys` | List keys, masked. Query: `user_id`, `page`/`per_page` or `offset`/`limit` |
| `GET /admin/api-keys/{id}` | One key, masked (no secret) |
| `DELETE /admin/api-keys/{id}` | Revoke |
| `POST /key/update` | `{"key": "KEY-UUID", "is_active": false}` to disable or re-enable |

There is no endpoint for editing a key's name, permissions or limits after creation, and
no per-key usage endpoint. The `/admin/*` routes require admin. The LiteLLM-style `/key/*`
aliases currently do not require admin (see the security warning in
[LITELLM_MIGRATION.md](LITELLM_MIGRATION.md)).

## Budgets

Budgets that are actually enforced live in `/admin/budgets` (admin only):

```bash
curl -X POST http://localhost:4000/admin/budgets \
  -H "Authorization: Bearer $MASTER_KEY" \
  -H "Content-Type: application/json" \
  -d '{"limit_type": "api_key", "entity_id": "KEY-UUID", "limit_amount": 100.0, "period": "monthly"}'
```

- `limit_type` can be `global`, `user`, `api_key`, `team`, `organization` or `model`. Only
  the `global`, `user` and `api_key` budgets are checked on requests.
- `period` can be `daily`, `weekly`, `monthly` or `total`. `yearly` is accepted but treated
  as `total`, which never resets.
- Before each chat request, the check uses a model-independent cost estimate: $0.01 per
  1K estimated input tokens plus $0.03 per 1K `max_tokens`, where `max_tokens` defaults to
  500 ([#6](https://github.com/goodput-dev/ultrallm/issues/6)). When a budget
  is exceeded, the request fails with `402` and a `budget_exceeded` webhook event fires.
  `alert_threshold` is accepted, but no early-warning alert is sent.
- `GET /admin/budgets/status` shows current spend. The `/spend/*` analytics endpoints
  currently return empty results ([#6](https://github.com/goodput-dev/ultrallm/issues/6)).

## Errors

Errors use the OpenAI shape:

```json
{"error": {"message": "...", "type": "rate_limit_error", "param": null, "code": "429"}}
```

| Situation | Status |
|-----------|--------|
| Missing, invalid, expired or inactive key | 401 |
| Missing permission | 403 |
| RPM exceeded | 429 |
| Budget exceeded | 402 |

## Metrics

No per-key Prometheus metrics are exported. See [TELEMETRY.md](TELEMETRY.md) for the
metrics that are.

## See also

- [Guardrails](GUARDRAILS.md)
- [Roadmap](../ROADMAP.md): planned work on key governance

Known bugs in this area are tracked in [#17](https://github.com/goodput-dev/ultrallm/issues/17).
