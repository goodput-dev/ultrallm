# Cost Tracking

UltraLLM provides comprehensive cost tracking with real-time pricing for 800+ models. The pricing database is **compiled into the binary** — there are no external pricing lookups and no phone-home, which keeps cost tracking accurate in air-gapped deployments.

!!! tip "Free in the open-source core"
    Cost tracking, per-user/per-key/global **budgets**, and budget enforcement are part of the **free, MIT-licensed core** — not gated behind an enterprise tier.

## Overview

The cost tracking system:

- Calculates costs in real-time based on token usage
- Enforces budgets at user, team, and global levels
- Tracks spending history and analytics
- Supports provider-specific pricing adjustments

## How Costs are Calculated

```
Cost = (Input Tokens × Input Price) + (Output Tokens × Output Price)
```

For models with special pricing (e.g., Anthropic caching):

```
Cost = Base Cost + Cache Read Cost + Cache Write Cost + Provider Adjustments
```

## Budget Configuration

### User Budgets

```yaml
# Set via API when creating/updating user
{
  "email": "user@example.com",
  "budget_limit": 100.00,      # USD
  "budget_period": "monthly"   # daily, weekly, monthly
}
```

### API Key Budgets

```yaml
# Set when creating API key
{
  "name": "Production Key",
  "budget_limit": 50.00,
  "budget_period": "daily"
}
```

### Global Budget

```yaml
# In config.yaml
cost_tracking:
  global_budget:
    limit: 10000.00
    period: "monthly"
    alert_threshold: 0.8  # Alert at 80%
```

## Budget Enforcement

When a budget is exceeded:

1. Request is rejected with `429 Too Many Requests`
2. Response includes budget information:

```json
{
  "error": {
    "type": "budget_exceeded",
    "message": "Monthly budget of $100.00 exceeded",
    "current_spend": 100.42,
    "budget_limit": 100.00,
    "resets_at": "2024-02-01T00:00:00Z"
  }
}
```

## Spend Analytics

### Get User Spend

```bash
curl http://localhost:4000/spend/user/{user_id} \
  -H "Authorization: Bearer ${API_KEY}"
```

Response:

```json
{
  "user_id": "uuid",
  "current_period": {
    "start": "2024-01-01T00:00:00Z",
    "end": "2024-01-31T23:59:59Z",
    "spend": 45.67,
    "budget_limit": 100.00,
    "remaining": 54.33
  },
  "by_model": {
    "gpt-4": 30.00,
    "gpt-3.5-turbo": 10.00,
    "claude-3-sonnet": 5.67
  },
  "total_requests": 1250,
  "total_tokens": {
    "input": 500000,
    "output": 250000
  }
}
```

### Get Team Spend

```bash
curl http://localhost:4000/spend/team/{team_id} \
  -H "Authorization: Bearer ${API_KEY}"
```

### Get Global Spend

```bash
curl http://localhost:4000/spend/global \
  -H "Authorization: Bearer ${MASTER_KEY}"
```

## Model Pricing

UltraLLM includes a built-in pricing database with 800+ models, compiled into the binary so it works offline with no external lookups. Prices are refreshed with each release.

### View Model Prices

```bash
curl http://localhost:4000/v1/models/pricing \
  -H "Authorization: Bearer ${API_KEY}"
```

### Sample Pricing (per 1M tokens)

| Model | Input | Output |
|-------|-------|--------|
| gpt-4-turbo | $10.00 | $30.00 |
| gpt-4 | $30.00 | $60.00 |
| gpt-3.5-turbo | $0.50 | $1.50 |
| claude-3-opus | $15.00 | $75.00 |
| claude-3-5-sonnet | $3.00 | $15.00 |
| claude-3-haiku | $0.25 | $1.25 |

## Provider-Specific Adjustments

### Anthropic Caching

For Anthropic models with prompt caching:

```
Cache Write: 1.25× base input price
Cache Read: 0.1× base input price
```

### Batch API Discounts

For OpenAI Batch API:

```
Batch requests: 50% discount on input and output tokens
```

### Reasoning Tokens

For OpenAI o1 models:

```
Reasoning tokens charged at output token rate
```

## Cost Alerts

Configure alerts when spending reaches thresholds:

```yaml
cost_tracking:
  alerts:
    - threshold: 0.5   # 50% of budget
      action: "log"
    - threshold: 0.8   # 80% of budget
      action: "webhook"
      webhook_url: "https://hooks.example.com/alerts"
    - threshold: 1.0   # 100% of budget
      action: "block"
```

## Webhooks for Cost Events

```yaml
webhooks:
  - url: "https://hooks.example.com/costs"
    events:
      - "budget.warning"
      - "budget.exceeded"
      - "spend.daily_summary"
```

Webhook payload:

```json
{
  "event": "budget.warning",
  "timestamp": "2024-01-15T12:00:00Z",
  "data": {
    "user_id": "uuid",
    "current_spend": 80.00,
    "budget_limit": 100.00,
    "percentage": 0.8
  }
}
```

## Cost Estimation

Estimate cost before making a request:

```bash
curl -X POST http://localhost:4000/v1/cost/estimate \
  -H "Authorization: Bearer ${API_KEY}" \
  -H "Content-Type: application/json" \
  -d '{
    "model": "gpt-4",
    "messages": [
      {"role": "user", "content": "..."}
    ]
  }'
```

Response:

```json
{
  "estimated_cost": 0.045,
  "estimated_tokens": {
    "input": 100,
    "output": 500
  },
  "model_pricing": {
    "input_per_1m": 30.00,
    "output_per_1m": 60.00
  }
}
```

## See Also

- [Virtual Keys](virtual-keys.md) — per-key budgets and quotas
- [Telemetry](telemetry.md) — `ultrallm_cost_total` and cost-per-request metrics
- [Caching](caching.md) — reduce spend by serving cached responses
