# Virtual Keys

Virtual keys are API keys with fine-grained access controls, budgets, and restrictions.

!!! tip "Free in the open-source core"
    Virtual keys, per-key **budgets**, and **quotas** are part of the **free, MIT-licensed core** — not a paid add-on. This is a deliberate differentiator: governance that other gateways gate behind an enterprise tier is governance you get for free here. The commercial edition adds the Day-2 *trust* layer (tamper-evident audit lineage, FIPS, air-gap); see [Trust & Security](../security/index.md).

## Overview

Virtual keys provide:

- **Model Restrictions** - Limit which models or providers a key can access
- **Budget Limits** - Set spending limits per key, enforced automatically
- **Rate Limits** - Control requests/tokens per minute and per day
- **Expiration** - Time-limited access for contractors, trials, or temporary integrations
- **Usage Quotas** - Total request or token limits
- **Spend Tracking** - Monitor cost per key for chargebacks and analytics

## Creating Virtual Keys

### Via CLI

```bash
./target/release/ultrallm admin create-api-key \
  --user-email user@example.com \
  --name "Production Key"
```

### Via API

```bash
curl -X POST http://localhost:4000/admin/api-keys \
  -H "Authorization: Bearer ${MASTER_KEY}" \
  -H "Content-Type: application/json" \
  -d '{
    "user_email": "user@example.com",
    "name": "Production Key",
    "allowed_models": ["gpt-4", "gpt-3.5-turbo"],
    "rate_limits": {
      "requests_per_minute": 100,
      "tokens_per_minute": 200000
    },
    "budget_limit": 50.00,
    "budget_period": "monthly",
    "expires_at": "2025-12-31T23:59:59Z"
  }'
```

The generated key (prefix `sk-ulite-...`) is returned **only once** at creation — store it securely.

## Key Properties

| Property | Type | Description |
|----------|------|-------------|
| `name` | string | Friendly name for the key |
| `allowed_models` | array | Allowed model names / patterns (null = all) |
| `blocked_models` | array | Blocked model names |
| `rate_limits` | object | Per-minute and per-day request/token limits |
| `budget_limit` | float | Max spend in USD |
| `budget_period` | string | daily, weekly, monthly, yearly |
| `max_requests` | int | Total request quota |
| `max_tokens` | int | Total token quota |
| `expires_at` | datetime | Expiration timestamp |
| `metadata` | object | Custom metadata |

## Model Restrictions

### Allow Specific Models

```json
{
  "allowed_models": ["gpt-4", "gpt-3.5-turbo"]
}
```

Only these models can be used with this key.

### Block Specific Models

```json
{
  "blocked_models": ["gpt-4", "claude-3-opus"]
}
```

These models cannot be used; all others allowed.

### Model Patterns

```json
{
  "allowed_models": ["gpt-*", "claude-3-*"]
}
```

Wildcard patterns for flexible matching.

## Budget Controls

### Daily Budget

```json
{
  "budget_limit": 10.00,
  "budget_period": "daily"
}
```

Budget resets at midnight UTC.

### Monthly Budget

```json
{
  "budget_limit": 100.00,
  "budget_period": "monthly"
}
```

### Reset Schedule

| Period | Resets |
|--------|--------|
| `daily` | Midnight UTC |
| `weekly` | Monday 00:00 UTC |
| `monthly` | 1st of month 00:00 UTC |
| `yearly` | January 1st 00:00 UTC |

### Budget Exceeded Response

```json
{
  "error": {
    "type": "budget_exceeded",
    "message": "API key budget of $10.00 exceeded",
    "current_spend": 10.42,
    "budget_limit": 10.00,
    "resets_at": "2024-01-16T00:00:00Z"
  }
}
```

## Rate Limits

Rate limits are configured as a `rate_limits` object supporting both per-minute and per-day windows:

```json
{
  "rate_limits": {
    "requests_per_minute": 60,
    "requests_per_day": 10000,
    "tokens_per_minute": 100000,
    "tokens_per_day": 5000000
  }
}
```

### Rate Limit Exceeded Response

```json
{
  "error": {
    "type": "rate_limit_exceeded",
    "message": "Rate limit exceeded: 60 RPM",
    "retry_after": 45
  }
}
```

Response includes `Retry-After` header.

## Usage Quotas

### Total Request Limit

```json
{
  "max_requests": 10000
}
```

Key becomes inactive after 10,000 requests.

### Total Token Limit

```json
{
  "max_tokens": 1000000
}
```

Key becomes inactive after 1M tokens used.

## Expiration

### Set Expiration

```json
{
  "expires_at": "2025-06-30T23:59:59Z"
}
```

### Expired Key Response

```json
{
  "error": {
    "type": "key_expired",
    "message": "API key expired on 2025-06-30",
    "expired_at": "2025-06-30T23:59:59Z"
  }
}
```

## Managing Keys

### List Keys

```bash
# All keys
curl http://localhost:4000/admin/api-keys \
  -H "Authorization: Bearer ${MASTER_KEY}"

# User's keys
curl http://localhost:4000/admin/api-keys?user_email=user@example.com \
  -H "Authorization: Bearer ${MASTER_KEY}"
```

### Get Key Details

```bash
curl http://localhost:4000/admin/api-keys/{key_id} \
  -H "Authorization: Bearer ${MASTER_KEY}"
```

### Update Key

```bash
curl -X PATCH http://localhost:4000/admin/api-keys/{key_id} \
  -H "Authorization: Bearer ${MASTER_KEY}" \
  -d '{
    "rate_limit_rpm": 120,
    "budget_limit": 75.00
  }'
```

### Revoke Key

```bash
curl -X DELETE http://localhost:4000/admin/api-keys/{key_id} \
  -H "Authorization: Bearer ${MASTER_KEY}"
```

### Rotate Key

Generate new key with same settings:

```bash
curl -X POST http://localhost:4000/admin/api-keys/{key_id}/rotate \
  -H "Authorization: Bearer ${MASTER_KEY}"
```

## Key Usage Statistics

```bash
curl http://localhost:4000/admin/api-keys/{key_id}/usage \
  -H "Authorization: Bearer ${MASTER_KEY}"
```

Response:

```json
{
  "key_id": "uuid",
  "name": "Production Key",
  "usage": {
    "total_requests": 5432,
    "total_tokens": {
      "input": 2500000,
      "output": 1250000
    },
    "total_spend": 45.67
  },
  "current_period": {
    "requests": 1234,
    "spend": 12.34,
    "budget_remaining": 37.66
  },
  "by_model": {
    "gpt-4": {"requests": 500, "spend": 30.00},
    "gpt-3.5-turbo": {"requests": 734, "spend": 15.67}
  }
}
```

## Metadata

Store custom metadata with keys:

```json
{
  "name": "Partner API Key",
  "metadata": {
    "partner_id": "partner_123",
    "environment": "production",
    "team": "integrations",
    "notes": "Rate limit increased per agreement"
  }
}
```

Metadata can be used for:

- Conditional routing
- Custom analytics
- Billing integration
- Access control decisions

## Default Key Settings

Configure defaults and rotation policy in `config.yaml`:

```yaml
api_keys:
  # Default settings applied to new keys
  defaults:
    budget_period: monthly
    rate_limits:
      requests_per_minute: 100
      tokens_per_minute: 200000

  # Soft budget alerts (webhook before the hard limit)
  budget_alerts:
    - threshold: 0.80
      notify:
        - webhook: https://alerts.example.com/budget

  # Key rotation policy
  rotation:
    enabled: true
    max_age_days: 90
    notify_before_expiry_days: 14
```

Environment variables:

```bash
ULTRALLM_DEFAULT_KEY_BUDGET=100.00
ULTRALLM_DEFAULT_BUDGET_PERIOD=monthly
ULTRALLM_DEFAULT_RPM=100
ULTRALLM_DEFAULT_TPM=200000
```

## See Also

- [Virtual Keys reference](../../../docs/VIRTUAL_KEYS.md) — full API and configuration details
- [Cost Tracking](cost-tracking.md) — budgets, spend analytics, and alerts
- [Authentication](../configuration/authentication.md) — JWT and API-key auth
