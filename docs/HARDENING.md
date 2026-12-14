# Hardening

*MIT core.*

## `ultrallm doctor`

```bash
ultrallm doctor --config prod.yaml     # or --dev for the built-in dev config
```

It prints one line per check and a summary, and exits 1 if any check FAILs, so you can run it in CI.

| Check | Result |
|---|---|
| `JWT_SECRET` / `MASTER_KEY` **environment variables** are empty, contain `dev-secret` or `change`, or `MASTER_KEY` equals `sk-master-key-for-admin` | FAIL |
| `JWT_SECRET` / `MASTER_KEY` not set in the environment | WARN (values set only in the config file are not inspected) |
| `server.cors_allowed_origins` contains `*` | FAIL |
| `server.ssl` not configured | WARN |
| `RUST_LOG` contains `debug` or `trace` | WARN |
| A `model_list` entry's `api_base` host is `169.254.169.254`, `*.metadata.google.internal`, a private, loopback or link-local IPv4 address, or IPv6 loopback | WARN |
| Audit lineage (`security.audit.enabled`), `security.offline`, `security.fips` | PASS / INFO only |

Known gap: hostnames such as `localhost` are not flagged, only IP literals ([#8](https://github.com/goodput-dev/ultrallm/issues/8)). The audit line reports the config flag only. It does not show whether the server will actually record audit events (see [AUDIT_LINEAGE.md](AUDIT_LINEAGE.md)).

## Baseline enforced at startup

- The config loader requires `JWT_SECRET` to be at least 32 characters. It rejects secrets containing known weak values (`secret`, `change-me`, `test`, `insecure`, ...) unless `ALLOW_INSECURE_SECRETS=true`. A master key must be at least 32 characters.
- CORS, when enabled, allows no cross-origin requests unless `server.cors_allowed_origins` lists them.
- Trusted-proxy settings (`server.trusted_proxies`) control which forwarded client-IP headers are believed.
- The database URL is logged with its credentials stripped.

## Not enforced yet

- `/metrics` (Prometheus) is served without authentication. Restrict it at the network layer.
- A guardrail that errors is skipped (logged as a warning), and a plugin that errors is skipped too: both fail open.
- Risky provider `api_base` values are not blocked at runtime. `doctor` only reports them.
