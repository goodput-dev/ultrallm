# Configuration Overview

UltraLLM uses a **LiteLLM-compatible YAML** configuration file with environment-variable
substitution. A drop-in LiteLLM `config.yaml` works as-is; UltraLLM-specific sections are
optional and have safe defaults.

## Loading Configuration

```bash
# Explicit config file
ultrallm server --config config.yaml

# Built-in development config (in-memory SQLite, no external deps)
ultrallm server --dev

# Validate a config against the secure-by-default hardening checks
ultrallm doctor --config config.yaml
```

The server accepts `--config <path>` or `--dev`. Host/port can be overridden with
`--host` / `--port`. See [the CLI flags](#cli-flags) below.

## Top-Level Structure

```yaml
# --- LiteLLM-compatible sections ---
model_list: []          # Model/provider routing (required)
litellm_settings: {}    # Global LLM behavior
general_settings: {}    # Proxy-wide behavior (master_key, default models, routes)
router_settings: {}     # Routing strategy, fallbacks, retries, Redis
guardrails: []          # Guardrail pipeline
callbacks: {}           # Observability integrations (Langfuse, Datadog, Sentry)
secrets: {}             # External secret managers

# --- UltraLLM extensions (optional; aliases shown) ---
database: {}            # alias of ultrallm_database
server: {}              # alias of ultrallm_server
auth: {}                # alias of ultrallm_auth
metrics: {}
caching: {}
rate_limiting: {}
security: {}            # Trust controls: offline / fips / audit (alias of ultrallm_security)
```

The non-prefixed names (`database`, `server`, `auth`, `plugins`, `sso`, `security`) are
accepted as aliases for the `ultrallm_`-prefixed fields for LiteLLM compatibility.

## Environment Variables

Values support `${VAR_NAME}` substitution:

```yaml
auth:
  jwt_secret: "${JWT_SECRET}"
  master_key: "${MASTER_KEY}"

model_list:
  - model_name: "gpt-4"
    litellm_params:
      model: "openai/gpt-4"
      api_key: "${OPENAI_API_KEY}"
```

### Common Variables

| Variable | Description |
|----------|-------------|
| `JWT_SECRET` | Secret key for JWT token signing (auto-generated if unset) |
| `MASTER_KEY` | Master key for admin operations |
| `DATABASE_URL` / `LITELLM_DATABASE_URL` | Database connection string |
| `HOST` / `PORT` | Server bind address / port |
| `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GROQ_API_KEY`, … | Provider credentials |
| `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` | AWS Bedrock |
| `ULTRALLM_OFFLINE`, `ULTRALLM_FIPS` | Equivalent of `--offline` / `--fips` |
| `ULTRALLM_LICENSE` / `ULTRALLM_LICENSE_FILE` | Offline enterprise license |

UltraLLM connects to **100+ providers** (104 supported). See
[Model Configuration](models.md) for the `provider/model` format.

## Database

```yaml
# SQLite (development)
database:
  db_type: "sqlite"
  url: "sqlite://ultrallm.db"   # or sqlite::memory:

# PostgreSQL (production)
database:
  db_type: "postgres"
  url: "${DATABASE_URL}"
  pool:
    max_connections: 10
    min_connections: 1
    connect_timeout: 30   # seconds
    idle_timeout: 300     # seconds
```

LiteLLM users can instead set `general_settings.database_url`.

## Server

```yaml
server:
  host: "0.0.0.0"            # Bind address (default 0.0.0.0)
  port: 4000                 # Listen port (default 4000)
  enable_cors: true
  cors_allowed_origins:      # Empty + CORS on = same-origin only (secure default)
    - "https://app.example.com"
  timeout: 300               # Request timeout in seconds
  enable_swagger: false      # Serve Swagger UI at /swagger-ui
  enable_redoc: false        # Serve Redoc at /redoc
  ssl:
    cert_file: "/etc/ultrallm/tls/cert.pem"
    key_file: "/etc/ultrallm/tls/key.pem"
  trusted_proxies:           # CIDRs allowed to set X-Forwarded-For / X-Real-IP
    - "10.0.0.0/8"
  trusted_proxy_hops: 1
```

Worker-thread count is set with the `--num-workers` CLI flag, not the config file.

## Authentication

```yaml
auth:
  jwt_secret: "${JWT_SECRET}"
  token_expiry: 3600                 # JWT lifetime in seconds
  enable_api_keys: true
  master_key: "${MASTER_KEY}"
  admin_bootstrap_mode: "disabled"   # disabled | token | master_key_only
  first_user_is_admin: false         # SECURITY: off by default
```

See [Authentication](authentication.md) for the full flow, SSO/SAML, and API keys.

## General Settings

```yaml
general_settings:
  master_key: "${MASTER_KEY}"
  database_url: "${DATABASE_URL}"
  max_parallel_requests: 1000

  # Default models when a request omits "model"
  completion_model: "gpt-4"
  embedding_model: "text-embedding-3-small"
  moderation_model: "text-moderation-stable"
  image_generation_model: "dall-e-3"

  # Request/response size limits (MB)
  max_request_size_mb: 100
  max_response_size_mb: 100

  # Background health monitoring
  background_health_checks: true
  health_check_interval: 60      # seconds
  health_check_details: false

  # Spend tracking
  disable_spend_logs: false
  disable_spend_updates: false

  # Route permissions
  allowed_routes:
    - "/v1/chat/completions"
    - "/v1/embeddings"
  admin_only_routes:
    - "/admin"
    - "/spend"

  # Pass-through endpoints (proxy arbitrary paths to an upstream)
  pass_through_endpoints:
    - path: "/custom/api"
      target: "https://api.example.com"
      methods: ["GET", "POST"]
      forward_headers: ["X-Custom-Header"]
```

## LiteLLM Settings

```yaml
litellm_settings:
  request_timeout: 600
  num_retries: 3
  drop_params: true                  # Drop params the provider doesn't support
  set_verbose: false
  json_logs: true
  success_callback: ["langfuse"]
  failure_callback: ["sentry"]

  # Privacy
  turn_off_message_logging: false    # Redact message content from logs
  redact_user_api_key_info: false

  # Network
  force_ipv4: false
```

## Metrics

```yaml
metrics:
  backend: "prometheus"              # prometheus | opentelemetry
  prometheus:
    enabled: true
    endpoint: "/metrics"
    namespace: "ultrallm"
  opentelemetry:
    enabled: false
    endpoint: "http://otel-collector:4317"
    service_name: "ultrallm"
```

Prometheus metrics are exposed at `GET /metrics`.

## Caching

```yaml
caching:
  cache_type: "memory"               # memory | redis | database
  default_ttl: 300                   # seconds
  semantic_caching: false
  redis:                             # only when cache_type: redis
    url: "redis://localhost:6379"
    db: 0
    pool_size: 10
```

## Rate Limiting

```yaml
rate_limiting:
  global_rpm: 10000                  # Global requests per minute
  global_tpm: 1000000                # Global tokens per minute
  per_user:
    rpm: 100
    tpm: 100000
  storage: "memory"                  # memory | redis
```

Per-model and per-deployment limits (`rpm`/`tpm`) live in `model_list`; see
[Model Configuration](models.md).

## Security & Trust Controls

UltraLLM is built as a security/compliance-grade gateway. The optional `security:`
section groups the Day-2 trust controls. All default **off**, so the community build is
unchanged unless you opt in.

```yaml
security:
  # Air-gapped mode: assert zero outbound egress. Startup fails closed if the config
  # references anything that reaches an external network (cloud callbacks, bucket
  # logging, external secret managers, cloud embedding providers).
  offline: true

  # Require the FIPS-140-3 validated crypto build. Startup fails closed unless the
  # binary was compiled with the `fips` Cargo feature.
  fips: false

  # Tamper-evident audit lineage (enterprise build + a license granting "audit").
  audit:
    enabled: true
    signing_key_file: "/etc/ultrallm/audit-ed25519.seed"  # 32-byte Ed25519 seed (hex/base64)
    retention_days: 0    # 0 = keep forever (compliance default)
```

Governance features — virtual keys, budgets, and spend tracking — are **free** in the
community build (no enterprise license required). The `audit:` chain is the only
enterprise-gated control here; verify its integrity any time with
`GET /admin/audit/verify` (see the [Admin API](../api-reference/admin.md)).

### CLI flags {#cli-flags}

| Command / flag | Effect |
|----------------|--------|
| `server --config <path>` | Start the proxy with a config file |
| `server --dev` | Start with the built-in development config |
| `server --host / --port` | Override bind address / port |
| `server --num-workers <n>` | Worker thread count |
| `server --offline` | Air-gap mode (= `security.offline: true`; env `ULTRALLM_OFFLINE`) |
| `server --fips` | Require the FIPS build (= `security.fips: true`; env `ULTRALLM_FIPS`) |
| `server --debug` / `--detailed_debug` | Verbose logging |
| `server --health` / `--test` | Run model health check / test request, then exit |
| `doctor --config <path>` | Run secure-by-default hardening checks; exit non-zero on any FAIL |
| `verify` | Print supply-chain provenance (cosign, SLSA, Rekor) for the build |
| `admin …` | User / API-key admin subcommands |

`ultrallm doctor` flags weak/default secrets, missing TLS, wildcard CORS, verbose
production logging, and SSRF-prone provider `api_base` values.

## Validation

Configuration is validated at startup: required fields, environment-variable
resolution, model definitions, and database connectivity. On failure the server
prints detailed errors and refuses to start (fail-closed).

## Hot Reload

Configuration changes require a restart. For zero-downtime updates, use rolling
deployments.

## Next Steps

- [Model Configuration](models.md) — providers, deployments, tags
- [Router Settings](routing.md) — routing strategies, fallbacks, retries
- [Authentication](authentication.md) — JWT, API keys, SSO
