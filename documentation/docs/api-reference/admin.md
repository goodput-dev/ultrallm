# Admin API

Administrative endpoints for managing users, API keys, budgets, webhooks, logs, and
audit integrity. All `/admin/*` routes are guarded and require admin privileges.

## Authentication

Admin endpoints require either:

- Master key: `Authorization: Bearer $MASTER_KEY`
- Admin user JWT: `Authorization: Bearer $ADMIN_JWT`

## Users

### Create User

```
POST /admin/users
```

```json
{
  "email": "user@example.com",
  "username": "myuser",
  "password": "securepassword",
  "is_admin": false
}
```

Response:

```json
{
  "id": "uuid",
  "email": "user@example.com",
  "username": "myuser",
  "is_admin": false,
  "is_active": true,
  "created_at": "2024-01-15T10:00:00Z"
}
```

### List Users

```
GET /admin/users
```

Query parameters: `limit` (default 50), `offset`.

### Get User

```
GET /admin/users/{user_id}
```

### Update User

```
PUT /admin/users/{user_id}
```

```json
{
  "is_admin": true,
  "is_active": false
}
```

### Delete User

```
DELETE /admin/users/{user_id}
```

## API Keys

### Create API Key

```
POST /admin/api-keys
```

```json
{
  "user_email": "user@example.com",
  "name": "Production Key",
  "permissions": ["chat_completions", "embeddings"],
  "allowed_models": ["gpt-4", "gpt-3.5-turbo"],
  "rate_limit_rpm": 100,
  "rate_limit_tpm": 200000,
  "budget_limit": 50.00,
  "expires_at": "2025-12-31T23:59:59Z"
}
```

Response (the `key` is shown only once):

```json
{
  "id": "uuid",
  "key": "sk-xxxxxxxxxxxxxxxx",
  "key_name": "Production Key",
  "user_id": "uuid",
  "is_active": true,
  "rate_limit_rpm": 100,
  "rate_limit_tpm": 200000,
  "created_at": "2024-01-15T10:00:00Z"
}
```

!!! warning
    The `key` field is only returned at creation time. Store it securely.

### List API Keys

```
GET /admin/api-keys
```

Query parameters: `user_email`, `limit`, `offset`.

### Get API Key

```
GET /admin/api-keys/{key_id}
```

### Revoke API Key

```
DELETE /admin/api-keys/{key_id}
```

### LiteLLM-Compatible Key Aliases

The same key operations are also available at LiteLLM-style paths:

| Path | Maps to |
|------|---------|
| `POST /key/generate` | Create API key |
| `GET /key/info` | List API keys |
| `POST /key/update` | Update API key |
| `POST /key/delete` | Delete API key |

## Budgets

Budgets and virtual-key governance are part of the **free** community build.

```
GET    /admin/budgets              # List budgets
POST   /admin/budgets              # Create a budget
GET    /admin/budgets/status       # Aggregate budget status
GET    /admin/budgets/{budget_id}  # Get a budget
PUT    /admin/budgets/{budget_id}  # Update a budget
DELETE /admin/budgets/{budget_id}  # Delete a budget
```

Create a budget:

```json
{
  "name": "Team A monthly",
  "max_budget": 500.00,
  "budget_duration": "monthly"
}
```

## Metrics

```
GET /admin/metrics
```

Returns aggregate system metrics (request counts, latency, spend). Prometheus-format
metrics are served separately at `GET /metrics`.

## Logs

### Request Logs

```
GET /admin/logs
```

Query parameters: `start`, `end`, `user_id`, `model`, `status`, `limit`, `offset`.

```json
{
  "data": [
    {
      "request_id": "req_abc123",
      "timestamp": "2024-01-15T10:00:00Z",
      "user_id": "uuid",
      "model": "gpt-4",
      "provider": "openai",
      "status": "success",
      "duration_ms": 1234,
      "tokens": {"input": 100, "output": 500},
      "cost_usd": 0.045
    }
  ],
  "total": 10000,
  "limit": 50,
  "offset": 0
}
```

## Audit Lineage

UltraLLM (enterprise build, with a license granting the `audit` feature) maintains a
tamper-evident, hash-chained audit log. Anyone can verify chain integrity.

### Verify Audit Chain

```
GET /admin/audit/verify
```

Walks the append-only chain and recomputes every link's hash, proving no row has been
inserted, deleted, or mutated. Returns the verification result:

```json
{
  "ok": true,
  "rows_verified": 12453,
  "first_broken_index": null
}
```

If a link fails, `ok` is `false` and `first_broken_index` points at the first tampered
row. The same check can be run offline against an exported chain.

## Webhooks

```
GET    /admin/webhooks                          # List
POST   /admin/webhooks                          # Create
GET    /admin/webhooks/{webhook_id}             # Get
PUT    /admin/webhooks/{webhook_id}             # Update
DELETE /admin/webhooks/{webhook_id}             # Delete
GET    /admin/webhooks/{webhook_id}/deliveries  # Delivery history
POST   /admin/webhooks/{webhook_id}/test        # Send a test event
GET    /admin/webhooks/deliveries               # All deliveries
GET    /admin/webhooks/stats                    # Delivery stats
```

Create a webhook:

```json
{
  "url": "https://hooks.example.com/ultrallm",
  "events": ["request.completed", "budget.exceeded"],
  "secret": "webhook-secret"
}
```

## Spend & Pricing

Spend analytics live under `/spend/*`, `/budget/*`, `/pricing/*`, and `/cost/*`:

```
GET  /spend/analytics
GET  /spend/trend
GET  /spend/top-spenders
GET  /spend/users/{id}
GET  /budget/status/{id}
GET  /pricing/model
POST /cost/estimate
```

## Cache Management

LiteLLM-compatible cache controls:

```
GET  /cache/ping     # Cache health check
POST /cache/delete   # Invalidate cache entries
```

## Health

```
GET /health             # Liveness
GET /ready              # Readiness (dependency checks)
GET /health/readiness   # LiteLLM alias
GET /health/liveliness  # LiteLLM alias
GET /health/services    # Per-service health
GET /health/deployments # Per-deployment model health
```

`GET /health`:

```json
{ "status": "healthy" }
```
