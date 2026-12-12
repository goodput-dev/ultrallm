# Authentication

UltraLLM supports JWT tokens and API keys for authentication.

## Configuration

```yaml
auth:
  jwt_secret: "${JWT_SECRET}"          # Auto-generated if empty
  master_key: "${MASTER_KEY}"          # Master key for admin operations
  token_expiry: 3600                   # JWT lifetime in seconds
  enable_api_keys: true
  admin_bootstrap_mode: "disabled"     # disabled | token | master_key_only
  first_user_is_admin: false           # SECURITY: disabled by default
```

LiteLLM users can set `general_settings.master_key` instead of `auth.master_key`.

### Admin Bootstrap

The first admin is created according to `admin_bootstrap_mode`:

- `disabled` — no automatic admin creation (safest default)
- `token` — `POST /auth/bootstrap` requires a one-time bootstrap token
- `master_key_only` — only the master key may create admins

```bash
curl -X POST http://localhost:4000/auth/bootstrap \
  -H "Content-Type: application/json" \
  -d '{"email": "admin@example.com", "password": "…", "bootstrap_token": "…"}'
```

## Authentication Methods

### API Keys

Recommended for programmatic access:

```bash
curl -X POST http://localhost:4000/v1/chat/completions \
  -H "Authorization: Bearer sk-xxxxxxxxxxxxxxxx" \
  -H "Content-Type: application/json" \
  -d '{"model": "gpt-4", "messages": [...]}'
```

### JWT Tokens

Recommended for web applications:

```bash
curl -X POST http://localhost:4000/v1/chat/completions \
  -H "Authorization: Bearer eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9..." \
  -H "Content-Type: application/json" \
  -d '{"model": "gpt-4", "messages": [...]}'
```

### Master Key

For admin operations (use sparingly):

```bash
curl -X POST http://localhost:4000/admin/users \
  -H "Authorization: Bearer ${MASTER_KEY}" \
  -H "Content-Type: application/json" \
  -d '{"email": "user@example.com", ...}'
```

## User Management

### Create User (CLI)

```bash
./target/release/ultrallm admin create-user \
  --email user@example.com \
  --username myuser \
  --password securepassword123 \
  --admin  # Optional: grant admin privileges
```

### Create User (API)

```bash
curl -X POST http://localhost:4000/admin/users \
  -H "Authorization: Bearer ${MASTER_KEY}" \
  -H "Content-Type: application/json" \
  -d '{
    "email": "user@example.com",
    "username": "myuser",
    "password": "securepassword123",
    "is_admin": false
  }'
```

### List Users

```bash
./target/release/ultrallm admin list-users
```

## API Key Management

### Create API Key (CLI)

```bash
./target/release/ultrallm admin create-api-key \
  --user-email user@example.com \
  --name "Production Key"
```

### Create API Key (API)

```bash
curl -X POST http://localhost:4000/admin/api-keys \
  -H "Authorization: Bearer ${MASTER_KEY}" \
  -H "Content-Type: application/json" \
  -d '{
    "user_email": "user@example.com",
    "name": "Production Key",
    "permissions": ["chat_completions", "embeddings"],
    "rate_limit_rpm": 100,
    "rate_limit_tpm": 200000,
    "expires_at": "2025-12-31T23:59:59Z"
  }'
```

### List API Keys

```bash
./target/release/ultrallm admin list-api-keys --user-email user@example.com
```

### Revoke API Key

```bash
curl -X DELETE http://localhost:4000/admin/api-keys/{key_id} \
  -H "Authorization: Bearer ${MASTER_KEY}"
```

## API Key Properties

| Property | Description |
|----------|-------------|
| `name` | Friendly name for the key |
| `permissions` | List of allowed operations |
| `rate_limit_rpm` | Requests per minute limit |
| `rate_limit_tpm` | Tokens per minute limit |
| `expires_at` | Expiration timestamp (optional) |
| `allowed_models` | List of allowed model names (optional) |
| `budget_limit` | Maximum spend in USD (optional) |

## Permissions

Available permissions:

- `read_models` - List available models
- `chat_completions` - Create chat completions
- `embeddings` - Create embeddings
- `admin` - Admin operations (users, keys, etc.)

## JWT Token Flow

### 1. Login

```bash
curl -X POST http://localhost:4000/auth/login \
  -H "Content-Type: application/json" \
  -d '{
    "email": "user@example.com",
    "password": "securepassword123"
  }'
```

Response:

```json
{
  "access_token": "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9...",
  "token_type": "Bearer",
  "expires_in": 3600
}
```

### 2. Use Token

```bash
curl -X POST http://localhost:4000/v1/chat/completions \
  -H "Authorization: Bearer eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9..." \
  -H "Content-Type: application/json" \
  -d '{"model": "gpt-4", "messages": [...]}'
```

## Security Best Practices

1. **Rotate secrets regularly** - Change `JWT_SECRET` and `MASTER_KEY` periodically
2. **Use short token expiry** - Default 1 hour is recommended
3. **Limit permissions** - Grant minimum required permissions
4. **Set expiration dates** - API keys should have expiration dates
5. **Monitor usage** - Review API key usage in logs and metrics
6. **Use HTTPS** - Always use TLS in production
