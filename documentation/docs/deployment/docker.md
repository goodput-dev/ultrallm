# Docker Deployment

UltraLLM ships as a single, dependency-light Rust binary, so its images are lean and easy to attest. Two Dockerfiles live at the repo root:

- `Dockerfile` — the default `debian:bookworm-slim` runtime (non-root user, `curl` HEALTHCHECK).
- `Dockerfile.distroless` — an air-gap-oriented [distroless](#air-gapped-distroless-image) image with no shell or package manager.

Published images at `ghcr.io/<org>/ultrallm` are cosign-signed and carry SBOM + SLSA provenance attestations — see [Verifying signed images](#verifying-signed-images).

## Quick Start

### Using Docker

```bash
# Build the image
docker build -t ultrallm .

# Run with environment variables
docker run -p 4000:4000 \
  -e OPENAI_API_KEY=sk-... \
  -e ANTHROPIC_API_KEY=sk-ant-... \
  -e JWT_SECRET=your-secret \
  -e MASTER_KEY=your-master-key \
  ultrallm server --dev
```

### With Custom Configuration

```bash
docker run -p 4000:4000 \
  -v $(pwd)/config.yaml:/app/config.yaml \
  -e OPENAI_API_KEY=sk-... \
  ultrallm server --config /app/config.yaml
```

### With Persistent Database

```bash
docker run -p 4000:4000 \
  -v ultrallm-data:/app/data \
  -e DATABASE_URL=sqlite:///app/data/ultrallm.db \
  ultrallm server --dev
```

## Docker Compose

### Full Stack

The included `docker-compose.yml` provides:

- UltraLLM proxy server
- PostgreSQL database
- Redis cache
- Prometheus metrics
- Grafana dashboards

```bash
# Copy environment template
cp .env.example .env

# Edit with your API keys
vim .env

# Start all services
docker-compose up -d

# View logs
docker-compose logs -f ultrallm
```

### Environment File

```bash
# .env
OPENAI_API_KEY=sk-...
ANTHROPIC_API_KEY=sk-ant-...
GROQ_API_KEY=gsk_...

JWT_SECRET=your-jwt-secret-min-32-chars
MASTER_KEY=your-master-key

POSTGRES_USER=ultrallm
POSTGRES_PASSWORD=secure-password
POSTGRES_DB=ultrallm

REDIS_URL=redis://redis:6379
```

### Services

The committed `docker-compose.yml` defines five services on a single `ultrallm-network` bridge:

| Service | Image | Purpose |
|---------|-------|---------|
| `ultrallm` | built from `Dockerfile` | the proxy (port 4000), mounts `examples/working_config.yaml` |
| `postgres` | `postgres:16-alpine` | database |
| `redis` | `redis:7-alpine` | cache |
| `prometheus` | `prom/prometheus:latest` | metrics scraping |
| `grafana` | `grafana/grafana:latest` | dashboards (port 3000) |

The `ultrallm` service waits on healthy `postgres` and `redis`, reads provider keys (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GROQ_API_KEY`, `MISTRAL_API_KEY`, `COHERE_API_KEY`) plus `JWT_SECRET`/`MASTER_KEY` from the environment, and runs `server --config /app/config.yaml`.

## Dockerfiles

The default `Dockerfile` is a two-stage build that produces a minimal Debian runtime as a non-root user:

```dockerfile
# Build stage
FROM rust:1.83 AS builder
WORKDIR /usr/src/ultrallm
# libxmlsec1-dev is required by samael for the sso-saml feature
RUN apt-get update && apt-get install -y libxmlsec1-dev pkg-config \
    && rm -rf /var/lib/apt/lists/*
COPY . .
RUN cargo build --release

# Runtime stage
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*
RUN useradd -ms /bin/bash ultrallm
COPY --from=builder /usr/src/ultrallm/target/release/ultrallm /usr/local/bin/ultrallm
USER ultrallm
EXPOSE 4000
HEALTHCHECK --interval=30s --timeout=10s --start-period=5s --retries=3 \
  CMD curl -f http://localhost:4000/health || exit 1
ENTRYPOINT ["ultrallm"]
```

## Air-gapped distroless image

For air-gapped, security-conscious, or FIPS deployments, build from `Dockerfile.distroless`:

```bash
docker build -f Dockerfile.distroless -t ultrallm:airgapped .
```

It differs from the default image in ways that matter for a locked-down boundary:

- **Distroless runtime** — `gcr.io/distroless/cc-debian12:nonroot` has no shell and no package manager, runs as non-root uid `65532`, and bundles `ca-certificates`. The attack surface is a fraction of a full base image.
- **No model-download code path** — built `--no-default-features` *without* `local-embeddings`, removing the Hugging Face `hf-hub` download path that would otherwise reach out on first use.
- **Offline by default** — the image's default command is `server --config /app/config.yaml --offline`, so it **fails closed** if the config references anything outside your boundary (external callbacks, bucket logging, external secret managers).
- **No `curl` HEALTHCHECK** — distroless has no shell, so use orchestrator probes against `GET /health` (e.g. Kubernetes liveness/readiness) instead.

For a FIPS build, add `,fips` to the feature list (the builder also needs `cmake`/`clang`). See [Air-Gapped Operation](../../../docs/AIRGAP.md) and [FIPS](../../../docs/FIPS.md).

### No phone-home

UltraLLM contains no telemetry, license server, or update check that reaches out. The model pricing database is compiled into the binary, so cost tracking works fully offline, and the enterprise license is verified entirely offline (Ed25519 token). `--offline` makes the zero-egress guarantee explicit and enforced at startup.

## Verifying signed images

Published images at `ghcr.io/<org>/ultrallm` are cosign-signed (keyless) and carry BuildKit provenance + SBOM attestations, with a SLSA attestation pushed to the registry. Verify before you run:

```bash
# Cosign keyless signature — proves the CI identity that built the image
cosign verify ghcr.io/<org>/ultrallm@<digest> \
  --certificate-identity-regexp 'https://github.com/.*/.github/workflows/docker.yml@.*' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com

# SLSA build provenance attestation
gh attestation verify oci://ghcr.io/<org>/ultrallm@<digest> --owner <org>
```

Always pin to an image **digest** (`@sha256:...`), not a mutable tag, so the thing you verified is the thing you run. See [Supply-Chain Provenance](../../../docs/PROVENANCE.md) for the full artifact list and binary verification.

## Production Considerations

### Resource Limits

```yaml
services:
  ultrallm:
    deploy:
      resources:
        limits:
          cpus: '2'
          memory: 1G
        reservations:
          cpus: '0.5'
          memory: 256M
```

### Health Checks

```yaml
services:
  ultrallm:
    healthcheck:
      test: ["CMD", "curl", "-f", "http://localhost:4000/health"]
      interval: 30s
      timeout: 10s
      retries: 3
      start_period: 10s
```

### Logging

```yaml
services:
  ultrallm:
    logging:
      driver: "json-file"
      options:
        max-size: "10m"
        max-file: "3"
```

### Scaling

```bash
# Scale to 3 replicas
docker-compose up -d --scale ultrallm=3
```

With load balancer:

```yaml
services:
  nginx:
    image: nginx
    ports:
      - "80:80"
    volumes:
      - ./nginx.conf:/etc/nginx/nginx.conf
    depends_on:
      - ultrallm

  ultrallm:
    build: .
    expose:
      - "4000"
    deploy:
      replicas: 3
```

## Networking

### Internal Network

```yaml
networks:
  ultrallm-net:
    driver: bridge

services:
  ultrallm:
    networks:
      - ultrallm-net
  postgres:
    networks:
      - ultrallm-net
```

### External Access

Only expose necessary ports:

```yaml
services:
  ultrallm:
    ports:
      - "4000:4000"   # API
  prometheus:
    ports:
      - "127.0.0.1:9090:9090"  # Local only
```

## Volumes

### Data Persistence

```yaml
volumes:
  postgres-data:
    driver: local
  redis-data:
    driver: local
  grafana-data:
    driver: local
```

### Backup

```bash
# Backup PostgreSQL
docker-compose exec postgres pg_dump -U ultrallm ultrallm > backup.sql

# Restore
cat backup.sql | docker-compose exec -T postgres psql -U ultrallm ultrallm
```

## Troubleshooting

### View Logs

```bash
docker-compose logs -f ultrallm
```

### Enter Container

```bash
docker-compose exec ultrallm /bin/bash
```

### Check Database

```bash
docker-compose exec postgres psql -U ultrallm -d ultrallm
```

### Restart Service

```bash
docker-compose restart ultrallm
```
