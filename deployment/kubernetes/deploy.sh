#!/bin/bash
# UltraLLM Kubernetes Deployment Script

set -e

NAMESPACE="${NAMESPACE:-ultrallm}"
CONTEXT="${CONTEXT:-}"
DRY_RUN="${DRY_RUN:-false}"

# Colors for output
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
NC='\033[0m' # No Color

echo -e "${GREEN}╔════════════════════════════════════════╗${NC}"
echo -e "${GREEN}║  UltraLLM Kubernetes Deployment   ║${NC}"
echo -e "${GREEN}╚════════════════════════════════════════╝${NC}"
echo ""

# Check prerequisites
check_prerequisites() {
    echo "🔍 Checking prerequisites..."

    if ! command -v kubectl &> /dev/null; then
        echo -e "${RED}❌ kubectl is not installed${NC}"
        exit 1
    fi

    echo -e "${GREEN}✅ kubectl found${NC}"

    # Check cluster connectivity
    if ! kubectl cluster-info &> /dev/null; then
        echo -e "${RED}❌ Cannot connect to Kubernetes cluster${NC}"
        exit 1
    fi

    echo -e "${GREEN}✅ Connected to Kubernetes cluster${NC}"
}

# Display cluster info
show_cluster_info() {
    echo ""
    echo "📊 Cluster Information:"
    echo "  Context: $(kubectl config current-context)"
    echo "  Cluster: $(kubectl config view --minify -o jsonpath='{.clusters[0].name}')"
    echo "  Server: $(kubectl config view --minify -o jsonpath='{.clusters[0].cluster.server}')"
    echo ""
}

# Confirm deployment
confirm_deployment() {
    if [ "$DRY_RUN" = "true" ]; then
        echo -e "${YELLOW}🔍 Dry-run mode enabled${NC}"
        return 0
    fi

    read -p "Deploy to this cluster? (yes/no): " -n 3 -r
    echo
    if [[ ! $REPLY =~ ^yes$ ]]; then
        echo -e "${RED}Deployment cancelled${NC}"
        exit 1
    fi
}

# Create namespace
create_namespace() {
    echo ""
    echo "📦 Creating namespace: $NAMESPACE"

    if [ "$DRY_RUN" = "true" ]; then
        kubectl apply -f namespace.yaml --dry-run=client
    else
        kubectl apply -f namespace.yaml
        echo -e "${GREEN}✅ Namespace created${NC}"
    fi
}

# Deploy secrets
deploy_secrets() {
    echo ""
    echo "🔐 Deploying secrets..."
    echo -e "${YELLOW}⚠️  WARNING: Update secret.yaml with actual values before production deployment${NC}"

    if [ "$DRY_RUN" = "true" ]; then
        kubectl apply -f secret.yaml --dry-run=client
    else
        kubectl apply -f secret.yaml
        echo -e "${GREEN}✅ Secrets deployed${NC}"
    fi
}

# Deploy ConfigMap
deploy_configmap() {
    echo ""
    echo "⚙️  Deploying ConfigMap..."

    if [ "$DRY_RUN" = "true" ]; then
        kubectl apply -f configmap.yaml --dry-run=client
    else
        kubectl apply -f configmap.yaml
        echo -e "${GREEN}✅ ConfigMap deployed${NC}"
    fi
}

# Deploy database (optional)
deploy_database() {
    echo ""
    read -p "Deploy PostgreSQL in-cluster? (yes/no, default: no): " -n 3 -r
    echo

    if [[ $REPLY =~ ^yes$ ]]; then
        echo "🗄️  Deploying PostgreSQL..."
        if [ "$DRY_RUN" = "true" ]; then
            kubectl apply -f postgres.yaml --dry-run=client
        else
            kubectl apply -f postgres.yaml
            echo -e "${GREEN}✅ PostgreSQL deployed${NC}"
        fi
    else
        echo -e "${YELLOW}⏭️  Skipping PostgreSQL deployment (using external database)${NC}"
    fi
}

# Deploy Redis (optional)
deploy_redis() {
    echo ""
    read -p "Deploy Redis in-cluster? (yes/no, default: no): " -n 3 -r
    echo

    if [[ $REPLY =~ ^yes$ ]]; then
        echo "💾 Deploying Redis..."
        if [ "$DRY_RUN" = "true" ]; then
            kubectl apply -f redis.yaml --dry-run=client
        else
            kubectl apply -f redis.yaml
            echo -e "${GREEN}✅ Redis deployed${NC}"
        fi
    else
        echo -e "${YELLOW}⏭️  Skipping Redis deployment${NC}"
    fi
}

# Deploy application
deploy_application() {
    echo ""
    echo "🚀 Deploying UltraLLM application..."

    FILES=(
        "serviceaccount.yaml"
        "deployment.yaml"
        "service.yaml"
        "hpa.yaml"
        "networkpolicy.yaml"
        "ingress.yaml"
    )

    for file in "${FILES[@]}"; do
        echo "  📄 Applying $file..."
        if [ "$DRY_RUN" = "true" ]; then
            kubectl apply -f "$file" --dry-run=client
        else
            kubectl apply -f "$file"
        fi
    done

    echo -e "${GREEN}✅ Application deployed${NC}"
}

# Wait for deployment
wait_for_deployment() {
    if [ "$DRY_RUN" = "true" ]; then
        return 0
    fi

    echo ""
    echo "⏳ Waiting for deployment to be ready..."
    kubectl wait --for=condition=available --timeout=300s deployment/ultrallm -n "$NAMESPACE"
    echo -e "${GREEN}✅ Deployment ready${NC}"
}

# Show deployment status
show_status() {
    if [ "$DRY_RUN" = "true" ]; then
        return 0
    fi

    echo ""
    echo "📊 Deployment Status:"
    echo ""
    kubectl get all -n "$NAMESPACE"

    echo ""
    echo "🔗 Service Endpoints:"
    kubectl get ingress -n "$NAMESPACE"

    echo ""
    echo "📝 To check logs:"
    echo "  kubectl logs -f -l app=ultrallm -n $NAMESPACE"
}

# Main deployment flow
main() {
    check_prerequisites
    show_cluster_info
    confirm_deployment
    create_namespace
    deploy_secrets
    deploy_configmap
    deploy_database
    deploy_redis
    deploy_application
    wait_for_deployment
    show_status

    echo ""
    echo -e "${GREEN}╔════════════════════════════════════════╗${NC}"
    echo -e "${GREEN}║   ✅ Deployment Complete!              ║${NC}"
    echo -e "${GREEN}╚════════════════════════════════════════╝${NC}"
    echo ""
    echo "🎉 UltraLLM is now running in Kubernetes!"
    echo ""
    echo "Next steps:"
    echo "  1. Update DNS to point to the Ingress endpoint"
    echo "  2. Configure TLS certificates"
    echo "  3. Set up monitoring and alerting"
    echo "  4. Configure backup for PostgreSQL"
    echo ""
}

# Run main function
main
