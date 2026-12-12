# Production Guide

Best practices for deploying UltraLLM in production. UltraLLM is secure-by-default and ships a one-command audit so you can prove your posture rather than assert it.

## Pre-flight audit: `ultrallm doctor`

Before (and in CI on) every deploy, audit your config. `doctor` exits non-zero if any check **FAIL**s, so it gates a pipeline cleanly:

```bash
ultrallm doctor --config prod.yaml
```

It checks for the failure modes behind real proxy CVEs:

| Check | Severity | Why |
|-------|----------|-----|
| Weak/default `JWT_SECRET` / `MASTER_KEY` | FAIL | credential takeover |
| Wildcard CORS (`*`) | FAIL | cross-origin abuse |
| TLS not configured | WARN | plaintext transport |
| Verbose logging (`RUST_LOG=debug/trace`) | WARN | sensitive-data leakage |
| Provider `api_base` is private/loopback/link-local or `169.254.169.254` | WARN | SSRF / cloud-metadata exfiltration |
| Audit / offline / FIPS posture | INFO | trust configuration |

### Secure by default

These baselines are enforced without configuration:

- The config loader **rejects known weak dev secrets** unless `ALLOW_INSECURE_SECRETS=true` — never set this in production.
- CORS is restrictive (same-origin) unless origins are explicitly configured.
- Trusted-proxy validation guards against IP spoofing; DB credentials are sanitized in logs.

See [Secure-by-Default Hardening](../../../docs/HARDENING.md) for the full list.

## Security

### TLS/HTTPS

Always use TLS in production:

```yaml
# Kubernetes Ingress with TLS
apiVersion: networking.k8s.io/v1
kind: Ingress
metadata:
  annotations:
    cert-manager.io/cluster-issuer: letsencrypt-prod
spec:
  tls:
    - hosts:
        - api.yourdomain.com
      secretName: ultrallm-tls
```

Or with a reverse proxy:

```nginx
server {
    listen 443 ssl;
    server_name api.yourdomain.com;

    ssl_certificate /etc/ssl/certs/cert.pem;
    ssl_certificate_key /etc/ssl/private/key.pem;

    location / {
        proxy_pass http://ultrallm:4000;
        proxy_set_header Host $host;
        proxy_set_header X-Real-IP $remote_addr;
    }
}
```

### Secrets Management

Never commit secrets to version control:

```bash
# Use environment variables
export JWT_SECRET=$(openssl rand -hex 32)
export MASTER_KEY=$(openssl rand -hex 32)

# Or Kubernetes Secrets
kubectl create secret generic ultrallm-secrets \
  --from-literal=jwt-secret=$(openssl rand -hex 32) \
  --from-literal=master-key=$(openssl rand -hex 32)
```

For enterprise deployments, use:

- HashiCorp Vault
- AWS Secrets Manager
- Google Secret Manager
- Azure Key Vault

### Network Security

Restrict network access:

```yaml
# Kubernetes NetworkPolicy
apiVersion: networking.k8s.io/v1
kind: NetworkPolicy
metadata:
  name: ultrallm-policy
spec:
  podSelector:
    matchLabels:
      app: ultrallm
  ingress:
    - from:
        - namespaceSelector:
            matchLabels:
              name: ingress
      ports:
        - port: 4000
```

### API Key Rotation

Rotate API keys regularly:

```bash
# Create new key
./ultrallm admin create-api-key --user-email user@example.com --name "New Key"

# Update clients with new key

# Revoke old key
./ultrallm admin revoke-api-key --key-id OLD_KEY_ID
```

## High Availability

### Replicas

Run multiple replicas:

```yaml
spec:
  replicas: 3  # Minimum 3 for HA
```

### Pod Disruption Budget

```yaml
apiVersion: policy/v1
kind: PodDisruptionBudget
metadata:
  name: ultrallm-pdb
spec:
  minAvailable: 2
  selector:
    matchLabels:
      app: ultrallm
```

### Anti-Affinity

Spread pods across nodes:

```yaml
spec:
  affinity:
    podAntiAffinity:
      preferredDuringSchedulingIgnoredDuringExecution:
        - weight: 100
          podAffinityTerm:
            labelSelector:
              matchLabels:
                app: ultrallm
            topologyKey: kubernetes.io/hostname
```

### Multi-Region

For global deployments:

1. Deploy to multiple regions
2. Use global load balancer (Cloudflare, AWS Global Accelerator)
3. Route to nearest region

## Database

### PostgreSQL for Production

```yaml
database:
  db_type: postgres
  url: "postgres://user:pass@host:5432/ultrallm"
```

### Connection Pooling

Use PgBouncer for connection pooling:

```yaml
# pgbouncer.ini
[databases]
ultrallm = host=postgres port=5432 dbname=ultrallm

[pgbouncer]
pool_mode = transaction
max_client_conn = 1000
default_pool_size = 20
```

### Backups

Automate database backups:

```bash
# Daily backup to S3
pg_dump ultrallm | gzip | aws s3 cp - s3://backups/ultrallm/$(date +%Y%m%d).sql.gz
```

## Caching

### Redis for Production

```yaml
caching:
  backend: redis
  redis:
    url: "redis://redis:6379"
    pool_size: 20
```

### Redis Cluster

For high traffic:

```yaml
caching:
  redis:
    cluster: true
    nodes:
      - redis-node-1:6379
      - redis-node-2:6379
      - redis-node-3:6379
```

## Monitoring

### Essential Metrics

Monitor these metrics:

- `ultrallm_requests_total` - Request count
- `ultrallm_request_duration_seconds` - Latency
- `ultrallm_request_errors_total` - Errors
- `ultrallm_cost_total` - Spending

### Alerting

Configure alerts:

```yaml
# Prometheus alerting rules
groups:
  - name: ultrallm
    rules:
      - alert: HighErrorRate
        expr: rate(ultrallm_request_errors_total[5m]) > 0.1
        for: 5m
        labels:
          severity: critical

      - alert: HighLatency
        expr: histogram_quantile(0.99, rate(ultrallm_request_duration_seconds_bucket[5m])) > 30
        for: 5m
        labels:
          severity: warning
```

### Log Aggregation

Use centralized logging:

```yaml
logging:
  format: json  # For log aggregation
  level: info
```

Ship to ELK, Datadog, or similar.

## Performance

### Resource Sizing

Start with:

```yaml
resources:
  requests:
    cpu: 500m
    memory: 512Mi
  limits:
    cpu: 2000m
    memory: 2Gi
```

Adjust based on load testing.

### Horizontal Scaling

Use HPA:

```yaml
apiVersion: autoscaling/v2
kind: HorizontalPodAutoscaler
spec:
  minReplicas: 3
  maxReplicas: 50
  metrics:
    - type: Resource
      resource:
        name: cpu
        target:
          averageUtilization: 70
```

### Connection Limits

Configure connection limits:

```yaml
server:
  max_connections: 10000
  request_timeout: 300
```

## Disaster Recovery

### Backup Strategy

1. **Database**: Daily full, hourly incremental
2. **Configuration**: Version controlled
3. **Secrets**: Stored in secrets manager with backup

### Recovery Procedure

1. Restore database from backup
2. Deploy application from container registry
3. Apply configuration from version control
4. Restore secrets from secrets manager

### RTO/RPO

- **RTO** (Recovery Time Objective): < 1 hour
- **RPO** (Recovery Point Objective): < 1 hour (with hourly backups)

## Supply-chain provenance

Verify what you deploy. Every UltraLLM release is cosign-signed, ships a CycloneDX SBOM, and carries a SLSA build-provenance attestation (recorded in the Rekor transparency log). This lets you prove a binary or image came from this repo's CI and was not tampered with.

```bash
# Built-in helper prints build identity + the verification commands
ultrallm verify

# Binary: checksum, then keyless cosign signature, then SLSA provenance
sha256sum --check SHA256SUMS.txt
cosign verify-blob \
  --certificate ultrallm-<tag>-<target>.tar.gz.pem \
  --signature   ultrallm-<tag>-<target>.tar.gz.sig \
  --certificate-identity-regexp 'https://github.com/.*/.github/workflows/release.yml@.*' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com \
  ultrallm-<tag>-<target>.tar.gz
gh attestation verify ultrallm-<tag>-<target>.tar.gz --owner <org>
```

For container images, see [Verifying signed images](docker.md#verifying-signed-images). Releases carry **SLSA Build Level 2** provenance. Full details in [Supply-Chain Provenance](../../../docs/PROVENANCE.md).

## Air-gapped & FIPS options

For regulated or disconnected environments:

- **Air-gapped / no phone-home** — run with `--offline` (or `security.offline: true` / `ULTRALLM_OFFLINE=1`). It **fails closed**, refusing to start if the config references external callbacks, bucket logging, or external secret managers. There is no telemetry, license server, or update check; the pricing database is compiled in, so cost tracking works offline. Use the [distroless image](docker.md#air-gapped-distroless-image), built without `local-embeddings` to remove the model-download egress path. See [Air-Gapped Operation](../../../docs/AIRGAP.md).
- **FIPS** — build with the `fips` feature for FIPS-140-3 cryptography. See [FIPS](../../../docs/FIPS.md).
- **Tamper-evident audit lineage** — an append-only, hash-chained, Ed25519-signed receipt for every request, independently verifiable. See [Audit Lineage](../../../docs/AUDIT_LINEAGE.md).

## Checklist

Before going to production:

- [ ] `ultrallm doctor --config prod.yaml` passes (run it in CI)
- [ ] Image/binary verified (`ultrallm verify` / cosign) and pinned to a digest
- [ ] Strong `JWT_SECRET` and `MASTER_KEY` (no `ALLOW_INSECURE_SECRETS`)
- [ ] TLS enabled
- [ ] Secrets in secrets manager
- [ ] PostgreSQL (not SQLite)
- [ ] Redis cache configured
- [ ] Minimum 3 replicas
- [ ] HPA configured
- [ ] Network policies applied
- [ ] Monitoring and alerting
- [ ] Log aggregation (`RUST_LOG=info`, never `debug`/`trace`)
- [ ] Backup strategy
- [ ] Load testing completed
- [ ] Security review completed
- [ ] (Regulated/disconnected) `--offline` and/or FIPS build verified
