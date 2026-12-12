# Kubernetes Deployment

Production-ready manifests live in [`deployment/kubernetes/`](https://github.com/your-org/ultrallm/tree/main/deployment/kubernetes) and are wired together by `kustomization.yaml`. The YAML snippets below are illustrative; the committed manifests are the source of truth and already apply non-root, read-only-rootfs pod hardening (see [Pod security](#pod-security)).

## Quick Start

```bash
kubectl apply -k deployment/kubernetes/
```

This deploys:

- UltraLLM Deployment (3 replicas, rolling updates) with HPA (3-20 replicas)
- ConfigMap and Secrets
- ServiceAccount + RBAC
- Service (ClusterIP) and Ingress
- Network policies

PostgreSQL and Redis manifests (`postgres.yaml`, `redis.yaml`) ship in the same directory but are commented out in `kustomization.yaml` — uncomment them for an in-cluster datastore, or point the ConfigMap at a managed database for production.

Because UltraLLM is a single lean binary, pods start in under a second and request only `256Mi`/`100m` by default — verify the image before rolling it out (see [Verifying signed images](#verifying-signed-images)).

## Architecture

```
                    ┌─────────────┐
                    │   Ingress   │
                    └──────┬──────┘
                           │
                    ┌──────▼──────┐
                    │   Service   │
                    └──────┬──────┘
                           │
        ┌──────────────────┼──────────────────┐
        │                  │                  │
   ┌────▼────┐       ┌────▼────┐       ┌────▼────┐
   │ Pod 1   │       │ Pod 2   │       │ Pod N   │
   │UltraLLM │       │UltraLLM │       │UltraLLM │
   └────┬────┘       └────┬────┘       └────┬────┘
        │                  │                  │
        └──────────────────┼──────────────────┘
                           │
              ┌────────────┴────────────┐
              │                         │
        ┌─────▼─────┐             ┌─────▼─────┐
        │ PostgreSQL│             │   Redis   │
        └───────────┘             └───────────┘
```

## Manifests

### Namespace

```yaml
# namespace.yaml
apiVersion: v1
kind: Namespace
metadata:
  name: ultrallm
```

### Secrets

```yaml
# secret.yaml
apiVersion: v1
kind: Secret
metadata:
  name: ultrallm-secrets
  namespace: ultrallm
type: Opaque
stringData:
  jwt-secret: "your-jwt-secret"
  master-key: "your-master-key"
  openai-api-key: "sk-..."
  anthropic-api-key: "sk-ant-..."
  database-url: "postgres://ultrallm:password@postgres:5432/ultrallm"
```

### ConfigMap

```yaml
# configmap.yaml
apiVersion: v1
kind: ConfigMap
metadata:
  name: ultrallm-config
  namespace: ultrallm
data:
  config.yaml: |
    database:
      db_type: postgres
      url: "${DATABASE_URL}"

    server:
      host: "0.0.0.0"
      port: 4000

    auth:
      jwt_secret: "${JWT_SECRET}"
      master_key: "${MASTER_KEY}"

    model_list:
      - model_name: "gpt-4"
        litellm_params:
          model: "openai/gpt-4"
          api_key: "${OPENAI_API_KEY}"

    metrics:
      backend: "prometheus"
      prometheus:
        enabled: true
        endpoint: "/metrics"
```

### Deployment

```yaml
# deployment.yaml
apiVersion: apps/v1
kind: Deployment
metadata:
  name: ultrallm
  namespace: ultrallm
spec:
  replicas: 3
  selector:
    matchLabels:
      app: ultrallm
  template:
    metadata:
      labels:
        app: ultrallm
    spec:
      containers:
        - name: ultrallm
          image: ultrallm/ultrallm:latest
          ports:
            - containerPort: 4000
          env:
            - name: JWT_SECRET
              valueFrom:
                secretKeyRef:
                  name: ultrallm-secrets
                  key: jwt-secret
            - name: MASTER_KEY
              valueFrom:
                secretKeyRef:
                  name: ultrallm-secrets
                  key: master-key
            - name: OPENAI_API_KEY
              valueFrom:
                secretKeyRef:
                  name: ultrallm-secrets
                  key: openai-api-key
            - name: DATABASE_URL
              valueFrom:
                secretKeyRef:
                  name: ultrallm-secrets
                  key: database-url
          volumeMounts:
            - name: config
              mountPath: /app/config.yaml
              subPath: config.yaml
          resources:
            requests:
              cpu: 250m
              memory: 256Mi
            limits:
              cpu: 1000m
              memory: 1Gi
          livenessProbe:
            httpGet:
              path: /health
              port: 4000
            initialDelaySeconds: 10
            periodSeconds: 30
          readinessProbe:
            httpGet:
              path: /ready
              port: 4000
            initialDelaySeconds: 5
            periodSeconds: 10
      volumes:
        - name: config
          configMap:
            name: ultrallm-config
```

### Service

```yaml
# service.yaml
apiVersion: v1
kind: Service
metadata:
  name: ultrallm
  namespace: ultrallm
spec:
  selector:
    app: ultrallm
  ports:
    - port: 80
      targetPort: 4000
  type: ClusterIP
```

### HPA

```yaml
# hpa.yaml
apiVersion: autoscaling/v2
kind: HorizontalPodAutoscaler
metadata:
  name: ultrallm
  namespace: ultrallm
spec:
  scaleTargetRef:
    apiVersion: apps/v1
    kind: Deployment
    name: ultrallm
  minReplicas: 3
  maxReplicas: 20
  metrics:
    - type: Resource
      resource:
        name: cpu
        target:
          type: Utilization
          averageUtilization: 70
    - type: Resource
      resource:
        name: memory
        target:
          type: Utilization
          averageUtilization: 80
```

### Ingress

```yaml
# ingress.yaml
apiVersion: networking.k8s.io/v1
kind: Ingress
metadata:
  name: ultrallm
  namespace: ultrallm
  annotations:
    kubernetes.io/ingress.class: nginx
    cert-manager.io/cluster-issuer: letsencrypt-prod
spec:
  tls:
    - hosts:
        - api.yourdomain.com
      secretName: ultrallm-tls
  rules:
    - host: api.yourdomain.com
      http:
        paths:
          - path: /
            pathType: Prefix
            backend:
              service:
                name: ultrallm
                port:
                  number: 80
```

### Network Policy

```yaml
# networkpolicy.yaml
apiVersion: networking.k8s.io/v1
kind: NetworkPolicy
metadata:
  name: ultrallm
  namespace: ultrallm
spec:
  podSelector:
    matchLabels:
      app: ultrallm
  policyTypes:
    - Ingress
    - Egress
  ingress:
    - from:
        - namespaceSelector:
            matchLabels:
              name: ingress-nginx
      ports:
        - port: 4000
  egress:
    - to:
        - podSelector:
            matchLabels:
              app: postgres
      ports:
        - port: 5432
    - to:
        - podSelector:
            matchLabels:
              app: redis
      ports:
        - port: 6379
    - to:  # Allow outbound to LLM providers
        - ipBlock:
            cidr: 0.0.0.0/0
      ports:
        - port: 443
```

## Pod security

The committed `deployment.yaml` is hardened by default — match these settings in any custom manifest:

```yaml
spec:
  securityContext:
    runAsNonRoot: true
    runAsUser: 1000
    fsGroup: 1000
  containers:
    - name: ultrallm
      securityContext:
        allowPrivilegeEscalation: false
        readOnlyRootFilesystem: true
        capabilities:
          drop: ["ALL"]
```

It also disables backtraces (`RUST_BACKTRACE=0`) and pins `RUST_LOG=ultrallm=info,tower_http=info` — never `debug`/`trace` in production, as verbose logs can leak sensitive data. The metrics port (`9090`) is separate from the API port (`4000`); scrape `/metrics` from there. Run `ultrallm doctor` against your ConfigMap to audit these before rollout (see the [Production Guide](production.md)).

## Verifying signed images

Container images at `ghcr.io/<org>/ultrallm` are cosign-signed and carry SBOM + SLSA provenance attestations. Verify the image and pin to its digest before deploying:

```bash
cosign verify ghcr.io/<org>/ultrallm@<digest> \
  --certificate-identity-regexp 'https://github.com/.*/.github/workflows/docker.yml@.*' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com

gh attestation verify oci://ghcr.io/<org>/ultrallm@<digest> --owner <org>
```

To enforce this at admission time, use a policy controller (Sigstore policy-controller, Kyverno, or Connaisseur) so the cluster only admits cosign-verified digests. Then reference the digest in `kustomization.yaml`:

```yaml
images:
  - name: ultrallm
    newName: ghcr.io/<org>/ultrallm
    digest: sha256:<digest>   # pin to a verified digest, not a mutable tag
```

See [Supply-Chain Provenance](../../../docs/PROVENANCE.md).

## Air-gapped clusters

For disconnected clusters, build and load the [distroless air-gapped image](docker.md#air-gapped-distroless-image) into your in-cluster registry. It defaults to `--offline` and has no shell, so rely on the HTTP `livenessProbe`/`readinessProbe` already defined in `deployment.yaml` (distroless cannot run `kubectl exec ... -- curl`). See [Air-Gapped Operation](../../../docs/AIRGAP.md).

## Helm Chart

Coming soon! For now, use Kustomize:

```bash
kubectl apply -k deployment/kubernetes/
```

## Monitoring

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
    - port: http
      path: /metrics
      interval: 30s
```

## Troubleshooting

### View Logs

```bash
kubectl logs -n ultrallm -l app=ultrallm -f
```

### Describe Pod

```bash
kubectl describe pod -n ultrallm -l app=ultrallm
```

### Exec into Pod

```bash
kubectl exec -n ultrallm -it deployment/ultrallm -- /bin/bash
```

### Check HPA

```bash
kubectl get hpa -n ultrallm
```
