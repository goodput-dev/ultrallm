# Kubernetes Deployment Guide

This directory contains Kubernetes manifests for deploying UltraLLM in a production Kubernetes environment.

## Overview

UltraLLM can be deployed to Kubernetes with full high-availability, auto-scaling, and production-grade security features.

## Architecture

```
┌─────────────────┐
│     Ingress     │ ← External traffic (HTTPS)
└────────┬────────┘
         │
┌────────▼────────┐
│   Service (LB)  │ ← ClusterIP / LoadBalancer
└────────┬────────┘
         │
┌────────▼────────┐
│  UltraLLM   │ ← Auto-scaled (3-20 pods)
│    (Pods)       │
└─────┬───┬───────┘
      │   │
      │   └──────────┐
      │              │
┌─────▼──────┐ ┌────▼──────┐
│ PostgreSQL │ │   Redis   │
│  (StatefulSet)  (Deployment)
└────────────┘ └───────────┘
```

## Prerequisites

- Kubernetes cluster (v1.24+)
- `kubectl` CLI installed and configured
- Container registry access for pushing images
- (Optional) `kustomize` for advanced deployments
- (Optional) Helm (if using Helm charts)

## Quick Start

### 1. Build and Push Docker Image

```bash
# Build the Docker image
docker build -t your-registry.example.com/ultrallm:latest .

# Push to your registry
docker push your-registry.example.com/ultrallm:latest
```

### 2. Update Configuration

Edit `secret.yaml` with your actual API keys and secrets:

```yaml
stringData:
  OPENAI_API_KEY: "sk-your-actual-openai-key"
  ANTHROPIC_API_KEY: "sk-ant-your-actual-anthropic-key"
  GROQ_API_KEY: "gsk_your-actual-groq-key"
  JWT_SECRET: "your-secure-jwt-secret-at-least-32-chars"
  MASTER_KEY: "sk-master-your-secure-master-key"
```

### 3. Deploy Using Script

```bash
cd deployment/kubernetes
./deploy.sh
```

### 4. Manual Deployment

```bash
# Create namespace
kubectl apply -f namespace.yaml

# Deploy secrets and config
kubectl apply -f secret.yaml
kubectl apply -f configmap.yaml

# Deploy application
kubectl apply -f serviceaccount.yaml
kubectl apply -f deployment.yaml
kubectl apply -f service.yaml
kubectl apply -f hpa.yaml
kubectl apply -f networkpolicy.yaml
kubectl apply -f ingress.yaml

# Wait for deployment
kubectl wait --for=condition=available --timeout=300s deployment/ultrallm -n ultrallm

# Check status
kubectl get all -n ultrallm
```

### 5. Using Kustomize

```bash
# Preview changes
kubectl kustomize .

# Apply with kustomize
kubectl apply -k .

# Or using kubectl built-in kustomize
kubectl apply -k deployment/kubernetes/
```

## Manifest Files

| File | Purpose |
|------|---------|
| `namespace.yaml` | Creates `ultrallm` namespace |
| `configmap.yaml` | Application configuration |
| `secret.yaml` | Sensitive credentials (API keys, secrets) |
| `serviceaccount.yaml` | RBAC service account and permissions |
| `deployment.yaml` | Main application deployment (3 replicas) |
| `service.yaml` | ClusterIP service and metrics service |
| `ingress.yaml` | HTTP/HTTPS ingress routing |
| `hpa.yaml` | Horizontal Pod Autoscaler (3-20 replicas) |
| `networkpolicy.yaml` | Network security policies |
| `postgres.yaml` | PostgreSQL StatefulSet (optional) |
| `redis.yaml` | Redis deployment (optional) |
| `kustomization.yaml` | Kustomize configuration |
| `deploy.sh` | Automated deployment script |

## Configuration

### Environment Variables

All secrets are injected via Kubernetes Secrets:

```yaml
env:
- name: OPENAI_API_KEY
  valueFrom:
    secretKeyRef:
      name: ultrallm-secrets
      key: OPENAI_API_KEY
```

### Application Config

Modify `configmap.yaml` to customize:
- Database connection
- Model configurations
- Rate limits
- Authentication settings
- Feature flags

## Database Options

### Option 1: In-Cluster PostgreSQL (Development)

```bash
kubectl apply -f postgres.yaml
```

**Pros**: Simple, no external dependencies
**Cons**: Not recommended for production

### Option 2: Managed Database (Production Recommended)

Update `configmap.yaml` with your managed database URL:

```yaml
database:
  url: "postgresql://user:pass@your-rds-endpoint:5432/ultrallm"
```

**Recommended Services**:
- AWS: RDS PostgreSQL
- GCP: Cloud SQL
- Azure: Azure Database for PostgreSQL
- DigitalOcean: Managed Databases

## Scaling

### Horizontal Pod Autoscaling

Automatically scales based on CPU and memory:

```yaml
minReplicas: 3
maxReplicas: 20
targetCPUUtilizationPercentage: 70
```

View HPA status:
```bash
kubectl get hpa -n ultrallm
```

### Manual Scaling

```bash
kubectl scale deployment ultrallm --replicas=10 -n ultrallm
```

## Resource Requests and Limits

Default pod resources:

```yaml
resources:
  requests:
    memory: "256Mi"
    cpu: "100m"
  limits:
    memory: "1Gi"
    cpu: "1000m"
```

Adjust based on your workload in `deployment.yaml`.

## Networking

### Ingress Configuration

The deployment includes two ingress options:

1. **TLS-enabled** (production):
   - Requires TLS certificate
   - Uses cert-manager for automatic HTTPS
   - Domain: `ultrallm.example.com`

2. **Simple** (development):
   - No TLS
   - Accessible via cluster IP

Update `ingress.yaml` with your domain:

```yaml
spec:
  rules:
  - host: ultrallm.yourdomain.com  # Change this
```

### Network Policies

Network policies restrict traffic:
- UltraLLM can only access PostgreSQL, Redis, and external APIs
- PostgreSQL/Redis only accept connections from UltraLLM
- Ingress traffic only from nginx-ingress namespace

## Security

### Secrets Management

**For Production**: Use external secrets management:

#### AWS Secrets Manager

```yaml
apiVersion: external-secrets.io/v1beta1
kind: ExternalSecret
metadata:
  name: ultrallm-secrets
spec:
  secretStoreRef:
    name: aws-secretsmanager
  target:
    name: ultrallm-secrets
  data:
  - secretKey: OPENAI_API_KEY
    remoteRef:
      key: prod/ultrallm/openai-api-key
```

#### HashiCorp Vault

```yaml
apiVersion: secrets-store.csi.x-k8s.io/v1
kind: SecretProviderClass
metadata:
  name: ultrallm-vault-secrets
spec:
  provider: vault
  parameters:
    vaultAddress: "https://vault.example.com"
    roleName: "ultrallm"
    objects: |
      - objectName: "openai-api-key"
        secretPath: "secret/data/ultrallm/openai"
        secretKey: "api_key"
```

### Pod Security

The deployment includes security best practices:
- Non-root user (UID 1000)
- Read-only root filesystem
- No privilege escalation
- Dropped all capabilities

### RBAC

Service account with minimal permissions:
```bash
kubectl get serviceaccount ultrallm -n ultrallm
kubectl get role ultrallm -n ultrallm
```

## Monitoring

### Prometheus Metrics

UltraLLM exposes Prometheus metrics at `/metrics`:

```yaml
annotations:
  prometheus.io/scrape: "true"
  prometheus.io/port: "9090"
  prometheus.io/path: "/metrics"
```

### ServiceMonitor (Prometheus Operator)

```yaml
apiVersion: monitoring.coreos.com/v1
kind: ServiceMonitor
metadata:
  name: ultrallm
  namespace: ultrallm
spec:
  selector:
    matchLabels:
      app: ultrallm
  endpoints:
  - port: metrics
    interval: 30s
```

### Grafana Dashboards

Import pre-built dashboards from `deployment/grafana/`.

## Logging

### View logs

```bash
# All pods
kubectl logs -f -l app=ultrallm -n ultrallm

# Specific pod
kubectl logs -f ultrallm-xxxxxx-yyyyy -n ultrallm

# Previous pod instance
kubectl logs -f ultrallm-xxxxxx-yyyyy -n ultrallm --previous
```

### Centralized Logging

Deploy log aggregation:
- **ELK Stack**: Elasticsearch, Logstash, Kibana
- **Loki**: Grafana Loki
- **Cloud**: CloudWatch (AWS), Cloud Logging (GCP), Azure Monitor

## Health Checks

### Liveness Probe

Checks if container is alive:
```yaml
livenessProbe:
  httpGet:
    path: /health
    port: 4000
  initialDelaySeconds: 30
  periodSeconds: 10
```

### Readiness Probe

Checks if container can serve traffic:
```yaml
readinessProbe:
  httpGet:
    path: /ready
    port: 4000
  initialDelaySeconds: 10
  periodSeconds: 5
```

Test manually:
```bash
kubectl exec -it ultrallm-xxx -n ultrallm -- curl localhost:4000/health
```

## Troubleshooting

### Pod not starting

```bash
# Check pod status
kubectl get pods -n ultrallm

# Describe pod for events
kubectl describe pod ultrallm-xxx -n ultrallm

# Check logs
kubectl logs ultrallm-xxx -n ultrallm
```

### Database connection issues

```bash
# Test database connectivity from pod
kubectl exec -it ultrallm-xxx -n ultrallm -- nc -zv postgres 5432

# Check secret values
kubectl get secret ultrallm-secrets -n ultrallm -o yaml
```

### Image pull errors

```bash
# Check if image exists
docker pull your-registry.example.com/ultrallm:latest

# Create image pull secret if using private registry
kubectl create secret docker-registry regcred \
  --docker-server=your-registry.example.com \
  --docker-username=your-username \
  --docker-password=your-password \
  -n ultrallm

# Add to deployment
spec:
  imagePullSecrets:
  - name: regcred
```

### HPA not scaling

```bash
# Check HPA status
kubectl get hpa ultrallm -n ultrallm

# Check metrics server
kubectl top pods -n ultrallm

# Ensure metrics-server is installed
kubectl get deployment metrics-server -n kube-system
```

## Updating

### Rolling Update

```bash
# Update image
kubectl set image deployment/ultrallm ultrallm=your-registry.example.com/ultrallm:v2.0.0 -n ultrallm

# Watch rollout
kubectl rollout status deployment/ultrallm -n ultrallm

# Rollback if needed
kubectl rollout undo deployment/ultrallm -n ultrallm
```

### Update ConfigMap

```bash
# Apply new config
kubectl apply -f configmap.yaml

# Restart pods to pick up changes
kubectl rollout restart deployment/ultrallm -n ultrallm
```

## Backup and Disaster Recovery

### PostgreSQL Backup

```bash
# Manual backup
kubectl exec -it postgres-0 -n ultrallm -- \
  pg_dump -U ultrallm ultrallm > backup.sql

# Restore
cat backup.sql | kubectl exec -i postgres-0 -n ultrallm -- \
  psql -U ultrallm ultrallm
```

### Automated Backups

Use tools like:
- Velero (for Kubernetes resources)
- pgBackRest (for PostgreSQL)
- Cloud provider snapshot tools

## Production Checklist

- [ ] Update all secrets in `secret.yaml`
- [ ] Configure external PostgreSQL database
- [ ] Set up TLS certificates for Ingress
- [ ] Configure external secret management (Vault/AWS Secrets Manager)
- [ ] Enable network policies
- [ ] Set up monitoring (Prometheus + Grafana)
- [ ] Configure centralized logging
- [ ] Set up backup automation
- [ ] Configure PodDisruptionBudget
- [ ] Review and adjust resource limits
- [ ] Configure HPA thresholds
- [ ] Set up alerts and notifications
- [ ] Document runbooks for common issues
- [ ] Configure WAF (Web Application Firewall)
- [ ] Enable audit logging

## Cost Optimization

### Right-sizing

```bash
# Monitor resource usage
kubectl top pods -n ultrallm

# Analyze over time with Prometheus
# Adjust requests/limits in deployment.yaml
```

### Spot/Preemptible Instances

Use node selectors for cost savings:

```yaml
nodeSelector:
  node.kubernetes.io/instance-type: "spot"
tolerations:
- key: "spot"
  operator: "Equal"
  value: "true"
  effect: "NoSchedule"
```

### Auto-shutdown (Dev Environments)

```bash
# Scale down after hours
kubectl scale deployment ultrallm --replicas=0 -n ultrallm

# Scale up
kubectl scale deployment ultrallm --replicas=3 -n ultrallm
```

## Support and Resources

- [Kubernetes Documentation](https://kubernetes.io/docs/)
- [kubectl Cheat Sheet](https://kubernetes.io/docs/reference/kubectl/cheatsheet/)
- [UltraLLM Issues](https://github.com/your-org/ultrallm/issues)

## License

Same as UltraLLM project license.
