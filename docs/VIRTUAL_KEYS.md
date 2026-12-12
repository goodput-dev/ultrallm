# Virtual Keys

Virtual Keys in UltraLLM provide secure, granular access control for your LLM proxy. They offer fine-grained controls beyond basic authentication.

## Overview

Virtual Keys (API keys) enable:
- **Model Restrictions** - Limit which models/providers a key can access
- **Budget Controls** - Set per-key spending limits with automatic enforcement
- **Expiration** - Time-limited access for contractors, trials, or temporary integrations
- **Usage Quotas** - Rate limits beyond global settings (daily/monthly)
- **Spend Tracking** - Monitor cost per key for chargebacks and analytics

## Quick Start

### Create an API Key

```bash
# Via CLI
./target/release/ultrallm admin create-api-key \
  --user-email user@example.com \
  --name "Production API Key" \
  --allowed-models "gpt-4,gpt-3.5-turbo" \
  --budget-limit 100.00 \
  --budget-period monthly

# Via API
curl -X POST http://localhost:4000/admin/api-keys \
  -H "Authorization: Bearer ADMIN-TOKEN" \
  -H "Content-Type: application/json" \
  -d '{
    "user_email": "user@example.com",
    "name": "Production API Key",
    "allowed_models": ["gpt-4", "gpt-3.5-turbo"],
    "budget_limit": 100.00,
    "budget_period": "monthly",
    "expires_at": "2025-12-31T23:59:59Z"
  }'
```

### Response

```json
{
  "success": true,
  "data": {
    "id": "key-uuid",
    "key": "sk-ulite-xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
    "name": "Production API Key",
    "allowed_models": ["gpt-4", "gpt-3.5-turbo"],
    "budget_limit": 100.00,
    "current_spend": 0.00,
    "budget_period": "monthly",
    "expires_at": "2025-12-31T23:59:59Z",
    "created_at": "2024-01-15T10:30:00Z"
  }
}
```

**Important:** The `key` value is only shown once at creation. Store it securely.

## Model Restrictions

### Basic Restrictions

Limit a key to specific models:

```json
{
  "allowed_models": ["gpt-4", "gpt-3.5-turbo", "claude-3-sonnet"]
}
```

### Wildcard Patterns

Use wildcards for flexible restrictions:

```json
{
  "allowed_models": [
    "gpt-*",           // All GPT models
    "claude-3-*",      // All Claude 3 models
    "openai/*",        // All OpenAI provider models
    "anthropic/*"      // All Anthropic provider models
  ]
}
```

### Provider-Level Access

Restrict by provider:

```json
{
  "allowed_models": [
    "openai/*",        // All OpenAI models
    "groq/*"           // All Groq models
  ]
}
```

### Request Validation

When a restricted key tries to access a disallowed model:

```json
{
  "error": {
    "type": "model_not_allowed",
    "code": "FORBIDDEN",
    "message": "Model 'claude-3-opus' is not allowed for this API key",
    "allowed_models": ["gpt-4", "gpt-3.5-turbo"]
  }
}
```

## Budget Controls

### Setting Budgets

```json
{
  "budget_limit": 500.00,        // Maximum spend in USD
  "budget_period": "monthly"     // daily, weekly, monthly, yearly
}
```

### Budget Periods

| Period | Reset Schedule |
|--------|---------------|
| `daily` | Midnight UTC |
| `weekly` | Monday 00:00 UTC |
| `monthly` | 1st of month 00:00 UTC |
| `yearly` | January 1st 00:00 UTC |

### Budget Enforcement

When budget is exceeded:

```json
{
  "error": {
    "type": "budget_exceeded",
    "code": "PAYMENT_REQUIRED",
    "message": "API key budget limit exceeded",
    "details": {
      "budget_limit": 100.00,
      "current_spend": 100.42,
      "budget_period": "monthly",
      "resets_at": "2024-02-01T00:00:00Z"
    }
  }
}
```

### Soft Budget Alerts

Configure webhook alerts before hard limit:

```yaml
budget_alerts:
  - threshold: 0.75   # 75% of budget
    webhook: "https://your-webhook.com/budget-warning"
  - threshold: 0.90   # 90% of budget
    webhook: "https://your-webhook.com/budget-critical"
```

## Key Expiration

### Setting Expiration

```json
{
  "expires_at": "2024-12-31T23:59:59Z"
}
```

### Use Cases

- **Trial keys**: 30-day trials for new customers
- **Contractor access**: Time-bounded for project duration
- **Rotating keys**: Security best practice

### Expired Key Response

```json
{
  "error": {
    "type": "key_expired",
    "code": "UNAUTHORIZED",
    "message": "API key has expired",
    "expired_at": "2024-01-15T00:00:00Z"
  }
}
```

## Usage Quotas

### Request Limits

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

### Quota Exceeded Response

```json
{
  "error": {
    "type": "rate_limit_exceeded",
    "code": "TOO_MANY_REQUESTS",
    "message": "Daily request limit exceeded",
    "retry_after": 3600,
    "limits": {
      "requests_per_day": 10000,
      "current_count": 10001
    }
  }
}
```

## API Reference

### POST /admin/api-keys

Create a new API key.

**Request Body:**

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| `user_email` | string | Yes | Owner's email |
| `name` | string | Yes | Descriptive name |
| `allowed_models` | array | No | Model restrictions |
| `budget_limit` | number | No | Maximum spend (USD) |
| `budget_period` | string | No | daily/weekly/monthly/yearly |
| `expires_at` | datetime | No | Expiration timestamp |
| `rate_limits` | object | No | Request/token limits |
| `metadata` | object | No | Custom metadata |

### GET /admin/api-keys

List all API keys (admin only).

**Query Parameters:**

| Parameter | Type | Description |
|-----------|------|-------------|
| `user_id` | UUID | Filter by user |
| `active` | bool | Only active keys |
| `offset` | int | Pagination |
| `limit` | int | Page size |

### GET /admin/api-keys/{id}

Get API key details.

### PATCH /admin/api-keys/{id}

Update API key settings.

```json
{
  "name": "Updated Name",
  "allowed_models": ["gpt-4"],
  "budget_limit": 200.00,
  "is_active": false
}
```

### DELETE /admin/api-keys/{id}

Revoke an API key permanently.

### GET /admin/api-keys/{id}/usage

Get usage statistics for a key.

**Response:**

```json
{
  "key_id": "uuid",
  "period": "2024-01",
  "requests": 5000,
  "tokens_input": 2500000,
  "tokens_output": 1500000,
  "total_cost": 45.23,
  "by_model": {
    "gpt-4": { "requests": 1000, "cost": 35.00 },
    "gpt-3.5-turbo": { "requests": 4000, "cost": 10.23 }
  }
}
```

## Configuration

### YAML Configuration

```yaml
api_keys:
  # Default settings for new keys
  defaults:
    budget_period: monthly
    rate_limits:
      requests_per_minute: 100
      tokens_per_minute: 200000

  # Global budget alerts
  budget_alerts:
    - threshold: 0.80
      notify:
        - email: admin@example.com
        - webhook: https://alerts.example.com/budget

  # Key rotation settings
  rotation:
    enabled: true
    max_age_days: 90
    notify_before_expiry_days: 14
```

### Environment Variables

```bash
# Default budget for new keys
ULTRALLM_DEFAULT_KEY_BUDGET=100.00
ULTRALLM_DEFAULT_BUDGET_PERIOD=monthly

# Rate limit defaults
ULTRALLM_DEFAULT_RPM=100
ULTRALLM_DEFAULT_TPM=200000
```

## Best Practices

### Security

1. **Rotate keys regularly** - Set expiration dates and rotate quarterly
2. **Principle of least privilege** - Restrict models to only what's needed
3. **Monitor usage** - Set up budget alerts before limits hit
4. **Use descriptive names** - Include purpose, team, environment

### Cost Control

1. **Set budgets early** - Prevent runaway costs before they happen
2. **Start conservative** - Begin with lower limits, increase as needed
3. **Monitor daily** - Review spend dashboards frequently
4. **Use model restrictions** - Prevent accidental expensive model usage

### Key Management

```bash
# Example: Create keys for different environments
# Development - limited budget, all models
./target/release/ultrallm admin create-api-key \
  --user-email dev@company.com \
  --name "Development - All Models" \
  --budget-limit 50.00 \
  --budget-period monthly

# Production - higher budget, specific models only
./target/release/ultrallm admin create-api-key \
  --user-email prod@company.com \
  --name "Production - GPT-4 Only" \
  --allowed-models "gpt-4,gpt-4-turbo" \
  --budget-limit 1000.00 \
  --budget-period monthly

# Trial - time-limited
./target/release/ultrallm admin create-api-key \
  --user-email trial@customer.com \
  --name "30-Day Trial" \
  --budget-limit 10.00 \
  --expires-in 30d
```

## Metrics

Virtual key metrics exported to Prometheus:

```
# Requests by key
ultrallm_key_requests_total{key_id="uuid",model="gpt-4"} 1000

# Spend by key
ultrallm_key_spend_total{key_id="uuid",model="gpt-4"} 35.00

# Budget utilization
ultrallm_key_budget_utilization{key_id="uuid"} 0.75

# Keys near expiration (days remaining)
ultrallm_key_expiry_days{key_id="uuid"} 14
```

## See Also

- [Authentication](../src/proxy/auth/README.md) - JWT and API key auth details
- [Cost Tracking](../src/proxy/cost/README.md) - Pricing and budget system
- [Guardrails](GUARDRAILS.md) - Additional per-request controls
