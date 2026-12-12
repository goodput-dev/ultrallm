# Secrets Management

UltraLLM provides a comprehensive secrets management system with support for multiple providers and automatic fallback.

## Overview

The secrets management system supports:

- **Multiple Providers**: HashiCorp Vault, AWS Secrets Manager, Kubernetes Secrets, Environment Variables
- **Automatic Fallback**: If one provider fails, automatically try the next
- **Caching**: Reduce provider calls with configurable TTL
- **Secret Rotation**: Support for updating secrets without downtime
- **Unified API**: Same interface regardless of backend

## Supported Providers

### 1. Environment Variables

The simplest provider - reads from environment variables.

**Use Case**: Local development, simple deployments, CI/CD

**Configuration**:
```rust
let config = SecretsConfig {
    env_fallback: true,
    ..Default::default()
};
```

**Usage**:
```bash
export DATABASE_PASSWORD="my-password"
export JWT_SECRET="my-secret"
```

### 2. HashiCorp Vault

Enterprise-grade secrets management with versioning, audit logging, and dynamic secrets.

**Use Case**: Production deployments, enterprise environments

**Prerequisites**:
- Vault server running and accessible
- Valid Vault token
- KV v2 secrets engine enabled

**Configuration**:
```rust
let config = SecretsConfig {
    vault_enabled: true,
    vault_addr: Some("http://vault.internal:8200".to_string()),
    vault_token: Some("hvs.xxx".to_string()),
    vault_mount_path: Some("secret".to_string()),
    ..Default::default()
};
```

**Store secrets in Vault**:
```bash
# Simple secret
vault kv put secret/database_password value="secure-password"

# With metadata
vault kv put secret/jwt_secret \
    value="production-jwt-secret" \
    description="JWT signing key" \
    rotation_schedule="quarterly"

# Path-based organization
vault kv put secret/ultrallm/prod/openai_api_key value="sk-..."
```

**Retrieve secrets**:
```rust
let manager = SecretsManager::new(config).await?;
let secret = manager.require_secret("database_password").await?;
println!("Password: {}", secret.value);
```

### 3. Kubernetes Secrets

Reads secrets mounted in the pod filesystem.

**Use Case**: Kubernetes deployments

**Prerequisites**:
- Running in a Kubernetes cluster OR
- Secrets mounted at `/secrets` or `/etc/secrets`

**Configuration**:
```rust
let config = SecretsConfig {
    k8s_enabled: true,
    k8s_namespace: Some("ultrallm".to_string()),
    ..Default::default()
};
```

**Create Kubernetes secret**:
```bash
kubectl create secret generic ultrallm-secrets \
  --from-literal=database-password="secure-password" \
  --from-literal=jwt-secret="production-jwt-secret" \
  --from-literal=openai-api-key="sk-..." \
  -n ultrallm
```

**Mount in deployment**:
```yaml
apiVersion: apps/v1
kind: Deployment
metadata:
  name: ultrallm
spec:
  template:
    spec:
      containers:
      - name: ultrallm
        volumeMounts:
        - name: secrets
          mountPath: /secrets
          readOnly: true
      volumes:
      - name: secrets
        secret:
          secretName: ultrallm-secrets
```

### 4. AWS Secrets Manager

Cloud-native secrets management with automatic rotation and fine-grained access control.

**Use Case**: AWS deployments, EKS, Lambda

**Prerequisites**:
- AWS account with Secrets Manager access
- IAM credentials with `secretsmanager:GetSecretValue` permission
- Secrets stored in AWS Secrets Manager

**Configuration**:
```rust
let config = SecretsConfig {
    aws_enabled: true,
    aws_region: Some("us-east-1".to_string()),
    aws_access_key_id: Some(std::env::var("AWS_ACCESS_KEY_ID").ok()),
    aws_secret_access_key: Some(std::env::var("AWS_SECRET_ACCESS_KEY").ok()),
    aws_secret_prefix: Some("ultrallm/".to_string()),
    ..Default::default()
};
```

**YAML Configuration**:
```yaml
secrets:
  aws_enabled: true
  aws_region: ${AWS_REGION:-us-east-1}
  aws_access_key_id: ${AWS_ACCESS_KEY_ID}
  aws_secret_access_key: ${AWS_SECRET_ACCESS_KEY}
  aws_secret_prefix: "ultrallm/"
```

**Create secrets in AWS**:
```bash
# Simple secret
aws secretsmanager create-secret \
  --name ultrallm/database-password \
  --secret-string "secure-password"

# JSON secret (multiple values)
aws secretsmanager create-secret \
  --name ultrallm/api-keys \
  --secret-string '{"openai":"sk-...","anthropic":"sk-ant-..."}'

# With description and tags
aws secretsmanager create-secret \
  --name ultrallm/jwt-secret \
  --description "JWT signing key for UltraLLM" \
  --secret-string "production-jwt-secret" \
  --tags Key=Environment,Value=production Key=Application,Value=ultrallm
```

**IAM Policy** (minimum required):
```json
{
  "Version": "2012-10-17",
  "Statement": [
    {
      "Effect": "Allow",
      "Action": [
        "secretsmanager:GetSecretValue",
        "secretsmanager:DescribeSecret"
      ],
      "Resource": "arn:aws:secretsmanager:*:*:secret:ultrallm/*"
    }
  ]
}
```

**EKS Service Account** (recommended for EKS):
```yaml
apiVersion: v1
kind: ServiceAccount
metadata:
  name: ultrallm
  annotations:
    eks.amazonaws.com/role-arn: arn:aws:iam::123456789:role/ultrallm-secrets-role
```

**Retrieve secrets**:
```rust
let manager = SecretsManager::new(config).await?;

// Get secret by name (prefix is automatically added)
let db_password = manager.require_secret("database-password").await?;

// Access JSON secret values
let api_keys = manager.require_secret("api-keys").await?;
let parsed: serde_json::Value = serde_json::from_str(&api_keys.value)?;
let openai_key = parsed["openai"].as_str().unwrap();
```

## Usage Examples

### Basic Usage

```rust
use ultrallm::proxy::secrets::{SecretsManager, SecretsConfig};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Create secrets manager with default config (env vars only)
    let config = SecretsConfig::default();
    let manager = SecretsManager::new(config).await?;

    // Get a secret
    if let Some(secret) = manager.get_secret("DATABASE_PASSWORD").await? {
        println!("Password: {}", secret.value);
    }

    // Require a secret (fails if not found)
    let jwt_secret = manager.require_secret("JWT_SECRET").await?;
    println!("JWT: {}", jwt_secret.value);

    // Get with default value
    let api_key = manager.get_secret_or(
        "OPTIONAL_API_KEY",
        "default-key".to_string()
    ).await;

    Ok(())
}
```

### Multi-Provider Setup

```rust
let config = SecretsConfig {
    // Try Vault first
    vault_enabled: true,
    vault_addr: Some("http://vault.internal:8200".to_string()),
    vault_token: Some(std::env::var("VAULT_TOKEN").ok()),
    vault_mount_path: Some("secret".to_string()),

    // Then try AWS Secrets Manager
    aws_enabled: true,
    aws_region: Some("us-east-1".to_string()),
    aws_secret_prefix: Some("ultrallm/".to_string()),

    // Fall back to Kubernetes
    k8s_enabled: true,
    k8s_namespace: Some("ultrallm".to_string()),

    // Finally use environment variables
    env_fallback: true,

    // Cache for 5 minutes
    cache_ttl: 300,
};

let manager = SecretsManager::new(config).await?;

// This will try:
// 1. Vault at secret/data/database_password
// 2. AWS Secrets Manager at ultrallm/database_password
// 3. K8s at /secrets/database_password
// 4. Environment variable DATABASE_PASSWORD
let secret = manager.get_secret("database_password").await?;
```

### Batch Retrieval

```rust
let keys = vec![
    "DATABASE_PASSWORD".to_string(),
    "JWT_SECRET".to_string(),
    "OPENAI_API_KEY".to_string(),
];

let secrets = manager.get_secrets(&keys).await?;

for (key, secret) in secrets {
    println!("{}: {}", key, secret.value);
}
```

### Cache Management

```rust
// Get cache statistics
let stats = manager.cache_stats().await;
println!("Cached: {}, Expired: {}",
    stats.get("total").unwrap(),
    stats.get("expired").unwrap()
);

// Invalidate a specific secret (e.g., after rotation)
manager.invalidate_secret("DATABASE_PASSWORD").await;

// Clear entire cache
manager.clear_cache().await;
```

### Provider Status

```rust
// List available providers
let providers = manager.list_providers().await;
println!("Available providers: {:?}", providers);
// Output: ["HashiCorp Vault", "Kubernetes Secrets", "Environment Variables"]
```

## Secret Rotation

The secrets manager supports rotation without downtime:

1. **Update the secret** in your provider (Vault, K8s)
2. **Invalidate the cache** (optional - happens automatically on TTL expiry)
3. **New requests** automatically get the updated secret

```rust
// Rotate a secret
// 1. Update in Vault
// vault kv put secret/database_password value="new-password"

// 2. Invalidate cache
manager.invalidate_secret("database_password").await;

// 3. Next retrieval gets new value
let secret = manager.require_secret("database_password").await?;
```

## Configuration Integration

Integrate with the UltraLLM configuration system:

```yaml
# config.yaml
secrets:
  vault_enabled: true
  vault_addr: ${VAULT_ADDR}
  vault_token: ${VAULT_TOKEN}
  cache_ttl: 300
  env_fallback: true

database:
  url: postgresql://user:${SECRET:database_password}@localhost/ultrallm

auth:
  jwt_secret: ${SECRET:jwt_secret}

model_list:
  - model_name: gpt-4
    litellm_params:
      model: openai/gpt-4
      api_key: ${SECRET:openai_api_key}
```

## Security Best Practices

1. **Never commit secrets**: Don't put secrets in config files or code
2. **Use appropriate providers**:
   - Dev: Environment variables
   - Production: Vault or K8s Secrets
3. **Short cache TTLs**: Use 1-5 minutes for sensitive secrets
4. **Rotate regularly**: Update secrets on a schedule
5. **Audit logging**: Enable logging in Vault to track access
6. **Least privilege**: Use minimal permissions for service accounts
7. **Encryption**: Enable encryption at rest and in transit

## Troubleshooting

### Secret Not Found

```rust
// Enable debug logging
std::env::set_var("RUST_LOG", "ultrallm::proxy::secrets=debug");

// Check which providers are available
let providers = manager.list_providers().await;
println!("Available: {:?}", providers);

// Try each provider explicitly
for provider in &providers {
    println!("Trying {}", provider);
}
```

### Vault Connection Issues

```bash
# Test Vault connectivity
curl http://vault.internal:8200/v1/sys/health

# Verify token
vault token lookup

# Check permissions
vault kv get secret/database_password
```

### Kubernetes Mount Issues

```bash
# Check if secrets are mounted
kubectl exec -it <pod-name> -- ls -la /secrets

# Verify secret exists
kubectl get secret ultrallm-secrets -n ultrallm

# Check secret contents
kubectl describe secret ultrallm-secrets -n ultrallm
```

## Performance

- **Caching**: Secrets are cached to minimize provider calls
- **Default TTL**: 5 minutes (configurable)
- **Batch retrieval**: Optimize by retrieving multiple secrets at once
- **Async operations**: All operations are non-blocking

## Testing

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_secrets_manager() {
        std::env::set_var("TEST_SECRET", "test-value");

        let config = SecretsConfig::default();
        let manager = SecretsManager::new(config).await.unwrap();

        let secret = manager.get_secret("TEST_SECRET").await.unwrap();
        assert_eq!(secret.unwrap().value, "test-value");

        std::env::remove_var("TEST_SECRET");
    }
}
```

## API Reference

### SecretsManager

- `new(config)` - Create a new secrets manager
- `get_secret(key)` - Get a secret (returns Option)
- `require_secret(key)` - Get a secret or error
- `get_secret_or(key, default)` - Get a secret with fallback value
- `get_secrets(keys)` - Batch retrieval
- `clear_cache()` - Clear all cached secrets
- `invalidate_secret(key)` - Invalidate one secret
- `cache_stats()` - Get cache statistics
- `list_providers()` - List available providers

### Secret

- `value: String` - The actual secret value
- `retrieved_at: DateTime<Utc>` - When retrieved
- `expires_at: Option<DateTime<Utc>>` - Expiration time
- `version: Option<String>` - Secret version
- `metadata: HashMap<String, String>` - Additional metadata
- `is_expired()` - Check if expired

### SecretsConfig

- `vault_enabled: bool` - Enable Vault
- `vault_addr: Option<String>` - Vault server URL
- `vault_token: Option<String>` - Authentication token
- `vault_mount_path: Option<String>` - KV mount path
- `aws_enabled: bool` - Enable AWS Secrets Manager
- `aws_region: Option<String>` - AWS region
- `aws_access_key_id: Option<String>` - AWS access key (or use IAM role)
- `aws_secret_access_key: Option<String>` - AWS secret key (or use IAM role)
- `aws_secret_prefix: Option<String>` - Prefix for secret names
- `k8s_enabled: bool` - Enable Kubernetes
- `k8s_namespace: Option<String>` - K8s namespace
- `cache_ttl: i64` - Cache TTL in seconds
- `env_fallback: bool` - Use env vars as fallback
