# Installation

UltraLLM ships as one statically-linkable binary (~15 MB) with sub-second startup. It is a drop-in replacement for LiteLLM — your existing config works as-is.

## Prerequisites

- **Rust 1.70+** - Install from [rustup.rs](https://rustup.rs/) (only needed to build from source)
- **API keys** for your LLM providers

## From Source

Clone the repository and build:

```bash
git clone https://github.com/ultrallm/ultrallm.git
cd ultrallm

# Community edition (MIT) — default
cargo build --release

# Binary is at ./target/release/ultrallm
```

### Enterprise edition

The Day-2 trust layer (tamper-evident audit lineage, FIPS, air-gap offline license) is built with extra Cargo features and requires a runtime license token:

```bash
# Enterprise build
cargo build --release --features "full,enterprise"

# Enterprise + FIPS-140-3 validated crypto (needs the AWS-LC FIPS toolchain: CMake, C compiler, Go)
cargo build --release --features "full,enterprise,fips"
```

See [Editions & Licensing](../security/editions.md).

## Docker

Pull the official image:

```bash
docker pull ghcr.io/goodput-dev/ultrallm
```

Or build locally:

```bash
docker build -t ultrallm .
```

### Air-gapped / distroless image

For air-gapped deployments, `Dockerfile.distroless` builds a minimal image (`gcr.io/distroless/cc-debian12`, no shell or package manager, runs as nonroot) that defaults to `--offline`:

```bash
docker build -f Dockerfile.distroless -t ultrallm:airgapped .
```

See [Air-Gapped Operation](../security/air-gap.md).

## Docker Compose

For a full stack with PostgreSQL, Redis, Prometheus, and Grafana:

```bash
# Copy environment template
cp .env.example .env

# Edit .env with your API keys
vim .env

# Start all services
docker-compose up -d
```

## Kubernetes

Apply the Kubernetes manifests:

```bash
kubectl apply -k deployment/kubernetes/
```

This deploys:

- UltraLLM with HPA (3-20 replicas)
- PostgreSQL database
- Redis cache
- Prometheus metrics
- Network policies and RBAC

## Verifying Installation

Check the installation:

```bash
# Show version and help
./target/release/ultrallm --help

# Start with development config
./target/release/ultrallm server --dev

# Test health endpoint
curl http://127.0.0.1:4000/health
```

Expected output:

```json
{"status": "healthy"}
```

## Verify your build (supply-chain provenance)

Every release is cosign-signed, SBOM'd, and SLSA-attested. Verify any artifact came from this repo's CI and was not tampered with:

```bash
ultrallm verify        # prints build identity + verification commands
sha256sum --check SHA256SUMS.txt
gh attestation verify ultrallm-<tag>-<target>.tar.gz --owner <org>
```

See [Supply-Chain Provenance](../security/provenance.md).

## Run a hardening check

```bash
./target/release/ultrallm doctor --config config.yaml   # exits non-zero on any FAIL
```

`ultrallm doctor` audits weak secrets, TLS, CORS, and SSRF-prone provider endpoints. See [Hardening](../security/hardening.md).

## Next Steps

- [Quick Start](quickstart.md) - Create users, API keys, and make your first request
- [Trust & Security](../security/index.md) - Audit lineage, provenance, FIPS, air-gap
