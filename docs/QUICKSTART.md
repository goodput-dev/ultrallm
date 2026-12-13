# UltraLLM Quick Start

Build the binary, point it at a config, create a key, send a request.

## Prerequisites

- The `ultrallm` binary (see step 1)
- An API key for at least one provider (the example config uses OpenAI and Anthropic)

## 1. Install

```bash
curl -fsSL https://raw.githubusercontent.com/goodput-dev/ultrallm/main/install.sh | sh
```

Or `brew install goodput-dev/tap/ultrallm`, `docker pull ghcr.io/goodput-dev/ultrallm`, or build
from source with `cargo build --release` (the binary is then `./target/release/ultrallm`; on
Debian/Ubuntu install `pkg-config clang libclang-dev` first). See the
[README](../README.md#install) for the options.

## 2. Configure

```bash
cp examples/working_config.yaml config.yaml
```

`working_config.yaml` references these environment variables with `${VAR}`, and loading
fails if any of them is unset:

```bash
export JWT_SECRET="$(openssl rand -base64 32)"        # at least 32 characters
export MASTER_KEY="sk-$(openssl rand -base64 24)"     # at least 32 characters
export OPENAI_API_KEY="sk-..."
export ANTHROPIC_API_KEY="sk-ant-..."
```

Config loading rejects a JWT secret or master key that is shorter than 32 characters or
contains weak markers such as `test`, `dev` or `change`. Set `ALLOW_INSECURE_SECRETS=true`
to override this, and only for local testing.

Keep `JWT_SECRET` the same across restarts. API keys are hashed with a secret derived from
it unless you set `ULTRALLM_API_KEY_SECRET`, so if the secret changes, every issued key
stops working.

## 3. Create an admin user and an API key

The `admin` subcommands read the config from `$ULTRALLM_CONFIG`, falling back to
`./config.yaml`. They create the database tables on first use.

```bash
ultrallm admin create-user \
  --email admin@ultrallm.local \
  --username admin \
  --password 'a-strong-password' \
  --admin

ultrallm admin create-api-key \
  --user-email admin@ultrallm.local \
  --name "my-first-key"
```

The key is printed once. Keys created this way get the permissions `read_models`,
`chat_completions` and `embeddings`, a limit of 60 requests per minute, and a recorded
TPM value of 100,000. The TPM value is stored but not enforced. The `--permissions` flag
is currently ignored.

If the SQLite file doesn't exist yet and startup fails with "unable to open database
file", create the file (`touch ultrallm.db`) or append `?mode=rwc` to the SQLite URL.

## 4. Start the server

```bash
ultrallm server --config config.yaml
```

The server listens on port 4000 by default. `working_config.yaml` binds to `127.0.0.1`;
when a config has no `server` section, the default bind address is `0.0.0.0`. To override
these, use `--host` and `--port`, or the `HOST` and `PORT` environment variables.

`--dev` starts a built-in development config instead: one `gpt-3.5-turbo` model, SQLite
at `./proxy.db`, `127.0.0.1:4000`, Swagger and ReDoc turned on, and an insecure default
JWT secret unless `JWT_SECRET` is set. Don't use it in production.

Other server flags:

| Flag | What it does |
|------|--------------|
| `--debug` / `--detailed_debug` | Debug or trace logging |
| `--health` | Health-checks every configured model, then exits |
| `--test` | Sends one test request, then exits |
| `--offline` (`ULTRALLM_OFFLINE`) | Refuses to start if the config implies outbound egress; see [AIRGAP.md](AIRGAP.md) |
| `--fips` (`ULTRALLM_FIPS`) | Requires a binary built with the `fips` feature; see [FIPS.md](FIPS.md) |
| `--num_workers` | Accepted, but has no effect yet. Use `TOKIO_WORKER_THREADS` instead |

To audit a config before you deploy it, run `ultrallm doctor --config config.yaml`.

## 5. Send a request

```bash
curl http://127.0.0.1:4000/v1/chat/completions \
  -H "Content-Type: application/json" \
  -H "Authorization: Bearer YOUR-API-KEY" \
  -d '{"model": "gpt-3.5-turbo", "messages": [{"role": "user", "content": "Hello"}]}'
```

```python
from openai import OpenAI

client = OpenAI(api_key="YOUR-API-KEY", base_url="http://127.0.0.1:4000/v1")
r = client.chat.completions.create(
    model="gpt-3.5-turbo",
    messages=[{"role": "user", "content": "Hello"}],
)
print(r.choices[0].message.content)
```

The master key (`Authorization: Bearer $MASTER_KEY`) is also accepted on every endpoint.

> **Known issue:** the OpenAI provider currently ignores the deployment's `model` and
> always sends `gpt-4o-mini` upstream
> ([#5](https://github.com/goodput-dev/ultrallm/issues/5)).

## Admin CLI

```bash
ultrallm admin list-users
ultrallm admin list-api-keys [--user-email EMAIL]
ultrallm verify      # print supply-chain provenance and how to verify this build
```

## Main endpoints

| Endpoint | Notes |
|----------|-------|
| `GET /health`, `GET /ready` | Liveness and readiness checks |
| `POST /v1/chat/completions` | OpenAI-compatible, supports streaming |
| `POST /v1/responses`, `POST /v1/messages` | OpenAI Responses API and Anthropic Messages API for every model, streaming included; see [RESPONSES_AND_MESSAGES.md](RESPONSES_AND_MESSAGES.md) |
| `POST /v1/completions`, `/v1/embeddings`, `/v1/rerank`, `/v1/moderations` | |
| `GET /v1/models` | Lists the configured model names (requires auth) |
| `/v1/images/generations`, `/v1/audio/*`, `/v1/files`, `/v1/batches` | OpenAI-compatible |
| `GET /metrics` | Prometheus text format; see [TELEMETRY.md](TELEMETRY.md) |
| `/admin/*` | Users, API keys, budgets, webhooks, logs (admin only) |
| `/openai/*`, `/anthropic/*`, `/gemini/*`, `/cohere/*`, `/mistral/*` | Provider pass-through with the proxy's credentials; see [PASS_THROUGH.md](PASS_THROUGH.md) |
| `/swagger-ui`, `/redoc` | Only when `server.enable_swagger` / `server.enable_redoc` is true |

`/v1/responses` is stateless: `previous_response_id` and the stored-response routes
(`GET`/`DELETE /v1/responses/{id}`) are not supported.

## Config sections

See `examples/working_config.yaml` and `examples/full_config.yaml`.

- `database` (alias of `ultrallm_database`): `sqlite:` or `postgres://` URL, plus pool settings
- `server`: host, port, CORS, Swagger/ReDoc, TLS
- `auth`: `jwt_secret`, `master_key`, `token_expiry`
- `model_list`: LiteLLM-style model entries (`model_name`, `litellm_params`, `model_info`)
- `router_settings`: `routing_strategy` (`simple`, `simple-shuffle`, `round_robin`,
  `weighted`, `lowest_latency`, `lowest_cost`, `adaptive`, plus LiteLLM aliases),
  `fallbacks`, retries, and `semantic_routing` (see [SEMANTIC_ROUTING.md](SEMANTIC_ROUTING.md))
- `general_settings`, `litellm_settings`: LiteLLM-compatible settings
- `metrics`, `caching`, `callbacks`, `guardrails`, `secrets`, `security`

Config values can reference environment variables with `${VAR}`, `${VAR:-default}`, or
LiteLLM's `os.environ/VAR`.

The `rate_limiting` section is parsed but not enforced. Rate limiting is per API key (its
`rate_limit_rpm`, default 60), 60 RPM per JWT user, 1000 RPM for the master key, and 10 RPM
per IP for unauthenticated requests. Limits are counted in memory, per process.

## Troubleshooting

- **The config won't load.** Check that every `${VAR}` it references is exported, and
  that the secrets are 32+ characters.
- **401 with a valid key.** The key was probably created under a different `JWT_SECRET` or
  `ULTRALLM_API_KEY_SECRET` than the one the server is running with, or the CLI read a
  different config (set `ULTRALLM_CONFIG`).
- **Model not found.** `model` in the request must match a `model_name` in `model_list`.

Issues: https://github.com/goodput-dev/ultrallm/issues. Docs: https://ultrallm.goodput.dev
