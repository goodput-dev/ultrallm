# Virtual keys, teams, budgets and rate limits

API keys ("virtual keys") are issued per user, stored as HMAC-SHA256 hashes, and sent as
`Authorization: Bearer sk-...`. Keys can belong to a team and an organisation. Keys, teams,
organisations and users carry budgets and rate limits, with LiteLLM's field names and
semantics, and they are enforced on every LLM request (`/v1/chat/completions`,
`/v1/completions`, `/v1/embeddings`, `/v1/rerank`, `/v1/images/*`, `/v1/audio/*`,
`/v1/moderations` and their un-prefixed aliases).

## What is enforced

| Field | On | Enforcement |
|-------|----|-------------|
| `max_budget` | key, team, organisation, user | Once `spend` reaches it, requests fail with `402 budget_exceeded` (LiteLLM uses `422`) |
| `budget_duration` (`30s`, `10m`, `24h`, `30d`, `1mo`) | key, team, organisation, user | Spend resets to 0 when the period ends; the period starts when the duration is set |
| `rpm_limit` | key, team, organisation, user | Requests per minute; `429` with `retry-after` |
| `tpm_limit` | key, team, organisation, user | Tokens per minute, counted from each response's `usage` (JSON or the final SSE chunk) |
| `max_parallel_requests` | key, team | Concurrent requests; `429` |
| `model_rpm_limit`, `model_tpm_limit` (`{"model": n}`) | key, team | Per model group, per minute; `429` |
| `models` | key, team, organisation | Model groups the entity may call (`*`, `all-proxy-models` and `prefix/*` patterns allowed); `401` otherwise |
| `blocked` | key, team | `401` |
| `permissions` | key | ultrallm permissions: `chat_completions` for chat, completions, images, audio and batches; `embeddings`; `read_models` for `/v1/models` |
| `expires_at` / `duration` | key | Expired and inactive keys are rejected with `401` |

A key is checked against its own limits and those of its team, its organisation (directly,
or through its team) and its user. Entities without limits are not limited: there is no
default per-key rate limit. The master key is never limited.

Spend is recorded when a request is logged: its cost is added to the key, the key's team,
organisation and user. Successful responses carry `x-ratelimit-limit-requests`,
`x-ratelimit-remaining-requests`, `x-ratelimit-limit-tokens` and
`x-ratelimit-remaining-tokens` for the first entity (key first) that has limits.

Counters for rpm, tpm and parallel requests are kept in memory per gateway process. With
several replicas, each replica enforces the limits on its own share of traffic. Limits and
spend read from the database are cached for one second.

## The LiteLLM management API

All of these need the master key or an admin user. Bodies and responses follow LiteLLM.

### Keys

```bash
curl -X POST http://localhost:4000/key/generate \
  -H "Authorization: Bearer $MASTER_KEY" -H "Content-Type: application/json" \
  -d '{
    "key_alias": "search-backend",
    "user_id": "alice@example.com",
    "team_id": "TEAM-UUID",
    "models": ["gpt-4o", "gpt-4o-mini"],
    "max_budget": 50,
    "budget_duration": "30d",
    "rpm_limit": 600,
    "tpm_limit": 200000,
    "model_rpm_limit": {"gpt-4o": 60},
    "duration": "90d",
    "metadata": {"service": "search"}
  }'
```

The response contains `key` (the secret, shown only once), `token` (the key's id) and the
key's limits. `user_id` may be an ultrallm user id, an email or a username; a user is
created when none matches, and keys made with the master key and no `user_id` belong to a
`default_user_id` user. `permissions` takes a list of ultrallm permission strings and
defaults to `read_models`, `chat_completions` and `embeddings`.

| Endpoint | Body or query |
|----------|---------------|
| `POST /key/generate` | As above |
| `POST /key/update` | `{"key": "sk-... or token id", ...fields to change}` |
| `POST /key/delete` | `{"keys": [...]}` and/or `{"key_aliases": [...]}` |
| `GET /key/info` | `?key=sk-...` or a token id |
| `GET /key/list` | `?page=1&size=25&user_id=...&team_id=...&return_full_object=true` |
| `POST /key/block`, `POST /key/unblock` | `{"key": ...}` |

### Teams, organisations and users

| Endpoint | Body or query |
|----------|---------------|
| `POST /team/new` | `team_alias`, `organization_id`, `members_with_roles: [{user_id, role: admin\|user}]`, `models`, budget and limit fields, `metadata` |
| `POST /team/update` | `team_id` plus fields to change |
| `POST /team/delete` | `{"team_ids": [...]}`. Deleting a team deletes its keys |
| `GET /team/info`, `GET /team/list` | `?team_id=` |
| `POST /team/member_add`, `POST /team/member_delete` | `{"team_id", "member": {user_id, role}}` / `{"team_id", "user_id"}` |
| `POST /team/block`, `POST /team/unblock` | `{"team_id"}` |
| `POST /organization/new`, `/organization/update`, `/organization/delete` | `organization_alias`, `models`, budget and limit fields / `organization_id` / `organization_ids` |
| `GET /organization/info`, `GET /organization/list` | `?organization_id=` |
| `POST /user/new` | `user_email`, `user_role` (`proxy_admin` makes an admin), `password`, budget and limit fields, `teams`, `auto_create_key` (default true) |
| `POST /user/update`, `POST /user/delete` | `user_id` plus fields / `{"user_ids": [...]}` |
| `GET /user/info`, `GET /user/list` | `?user_id=` / `?page=&page_size=` |

Ids are UUIDs chosen by ultrallm. Teams created without `organization_id` go into an
organisation with the slug `default`.

### Spend

| Endpoint | Returns |
|----------|---------|
| `GET /spend/keys` | `[{token, key_alias, spend}]`, highest first |
| `GET /spend/users` | `[{user_id, user_email, spend}]` |
| `GET /global/spend` | `{spend, max_budget}` over all logged requests |
| `GET /global/spend/keys`, `GET /global/spend/teams` | Spend per key / team |

Not implemented: `/spend/logs`, `/spend/tags`, `/key/regenerate`, `/team/model/*`,
`/customer/*`, `/budget/*`, soft budgets and `tpd_limit`.

## ultrallm's own endpoints

`/admin/api-keys` (list, get, revoke) and the CLI's `ultrallm admin create-api-key` still
work. Budgets created through `/admin/budgets` (`global`, `user` and `api_key`) are checked
as well, using a pre-request cost estimate; see `GET /admin/budgets/status`.

## Errors

Errors use the OpenAI shape:

```json
{"error": {"message": "...", "type": "rate_limit_error", "param": null, "code": "429"}}
```

| Situation | Status |
|-----------|--------|
| Missing, invalid, expired, inactive or blocked key | 401 |
| Model not allowed for the key, team or organisation | 401 |
| Missing permission | 403 |
| Rate or parallel limit reached | 429 (with `retry-after`) |
| Budget exceeded | 402 |

## See also

- [LiteLLM migration](LITELLM_MIGRATION.md)
- [Guardrails](GUARDRAILS.md)
- [Telemetry](TELEMETRY.md)
