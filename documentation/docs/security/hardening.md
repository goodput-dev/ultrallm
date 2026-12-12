# Secure-by-Default Hardening

!!! success "Free core"
    Available in the free MIT core. This page summarizes the canonical reference at `docs/HARDENING.md`.

UltraLLM ships safe defaults and gives you a one-command audit. Run it in CI.

## `ultrallm doctor`

```bash
ultrallm doctor --config prod.yaml
# exits non-zero if any FAIL is found
```

Checks:

| Check | Severity | Why |
|---|---|---|
| Weak/default `JWT_SECRET` / `MASTER_KEY` | FAIL | credential takeover |
| Wildcard CORS (`*`) | FAIL | cross-origin abuse |
| TLS not configured | WARN | plaintext transport |
| Verbose logging (`RUST_LOG=debug/trace`) | WARN | sensitive-data leakage |
| Provider `api_base` is private/loopback/link-local or `169.254.169.254` | WARN | SSRF / cloud-metadata exfiltration (cf. LiteLLM CVE-class #24952) |
| Audit / offline / FIPS posture | INFO | trust configuration |

## Baseline already enforced

- Config loader rejects known weak dev secrets unless `ALLOW_INSECURE_SECRETS=true`.
- Trusted-proxy validation guards against IP spoofing; DB credentials are sanitized in logs.
- CORS is restrictive (same-origin) unless origins are explicitly configured.

## Follow-ups (enforced-by-default, in progress)

These detection checks are being promoted to runtime enforcement, mirroring real LiteLLM CVEs:

- **Authenticated `/metrics` by default** (LiteLLM #24530 leaked PII to anonymous scrapers).
- **Fail-closed guardrails** — evaluation errors block rather than pass (LiteLLM #30728 failed open).
- **Runtime SSRF blocking** on `api_base` using `ssrf_host_risk()` (currently surfaced by `doctor`).

See `docs/HARDENING.md` for the full reference.
