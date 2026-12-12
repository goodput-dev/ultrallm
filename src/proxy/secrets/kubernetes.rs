//! Kubernetes Secrets provider
//!
//! Retrieves secrets from Kubernetes Secrets, either via:
//! 1. Reading mounted secret files in /var/run/secrets/kubernetes.io/serviceaccount/
//! 2. Reading from /etc/secrets/* (common mount path)
//! 3. Kubernetes API (if in-cluster credentials are available)

use super::{Secret, SecretProvider};
use anyhow::{Context, Result};
use async_trait::async_trait;
use std::path::{Path, PathBuf};

/// Kubernetes Secrets provider
pub struct K8sSecretProvider {
    namespace: String,
    secret_paths: Vec<PathBuf>,
    in_cluster: bool,
}

impl K8sSecretProvider {
    /// Create a new Kubernetes Secrets provider
    ///
    /// # Arguments
    /// * `namespace` - Kubernetes namespace (defaults to reading from service account)
    pub async fn new(namespace: Option<&str>) -> Result<Self> {
        let namespace = namespace
            .map(String::from)
            .or_else(Self::read_namespace_from_pod)
            .or_else(|| std::env::var("K8S_NAMESPACE").ok())
            .unwrap_or_else(|| "default".to_string());

        let in_cluster = Self::is_running_in_cluster();

        // Common paths where Kubernetes secrets are mounted
        let secret_paths = vec![
            PathBuf::from("/var/run/secrets"),
            PathBuf::from("/etc/secrets"),
            PathBuf::from("/secrets"),
        ];

        Ok(Self {
            namespace,
            secret_paths,
            in_cluster,
        })
    }

    /// Check if running inside a Kubernetes cluster
    fn is_running_in_cluster() -> bool {
        Path::new("/var/run/secrets/kubernetes.io/serviceaccount").exists()
    }

    /// Read the namespace from the pod's service account
    fn read_namespace_from_pod() -> Option<String> {
        std::fs::read_to_string("/var/run/secrets/kubernetes.io/serviceaccount/namespace")
            .ok()
            .map(|s| s.trim().to_string())
    }

    /// Find a secret file in the mounted secret paths
    fn find_secret_file(&self, key: &str) -> Option<PathBuf> {
        // Try multiple naming conventions:
        // 1. Direct key name (e.g., "database_password")
        // 2. Uppercase with underscores (e.g., "DATABASE_PASSWORD")
        // 3. Lowercase with dashes (e.g., "database-password")

        let variants = vec![
            key.to_string(),
            key.to_uppercase(),
            key.to_lowercase(),
            key.replace('_', "-"),
            key.replace('-', "_"),
        ];

        for base_path in &self.secret_paths {
            for variant in &variants {
                let secret_path = base_path.join(variant);
                if secret_path.exists() && secret_path.is_file() {
                    return Some(secret_path);
                }
            }
        }

        None
    }

    /// Read a secret from a mounted file
    fn read_secret_file(&self, path: &Path) -> Result<Secret> {
        let value = std::fs::read_to_string(path)
            .with_context(|| format!("Failed to read secret file: {:?}", path))?;

        // Kubernetes secrets often have trailing newlines
        let value = value.trim().to_string();

        let mut metadata = std::collections::HashMap::new();
        metadata.insert("source".to_string(), "kubernetes-file".to_string());
        metadata.insert("path".to_string(), path.display().to_string());

        // Get file modification time as version indicator
        if let Ok(metadata_fs) = std::fs::metadata(path) {
            if let Ok(modified) = metadata_fs.modified() {
                if let Ok(duration) = modified.duration_since(std::time::UNIX_EPOCH) {
                    metadata.insert("modified".to_string(), duration.as_secs().to_string());
                }
            }
        }

        Ok(Secret {
            value,
            retrieved_at: chrono::Utc::now(),
            expires_at: None,
            version: None,
            metadata,
        })
    }
}

#[async_trait]
impl SecretProvider for K8sSecretProvider {
    async fn get_secret(&self, key: &str) -> Result<Option<Secret>> {
        // Try to find and read the secret file
        if let Some(secret_path) = self.find_secret_file(key) {
            tracing::debug!("Found Kubernetes secret file: {:?}", secret_path);
            match self.read_secret_file(&secret_path) {
                Ok(secret) => {
                    tracing::info!("Retrieved secret '{}' from Kubernetes file", key);
                    return Ok(Some(secret));
                }
                Err(e) => {
                    tracing::warn!("Failed to read Kubernetes secret file: {}", e);
                    return Err(e);
                }
            }
        }

        tracing::debug!("Kubernetes secret '{}' not found in mounted paths", key);
        Ok(None)
    }

    async fn is_available(&self) -> bool {
        // Provider is available if we're in a K8s cluster or if secret paths exist
        if self.in_cluster {
            tracing::debug!("Kubernetes Secrets provider available (in-cluster)");
            return true;
        }

        for path in &self.secret_paths {
            if path.exists() {
                tracing::debug!(
                    "Kubernetes Secrets provider available (mounted secrets at {:?})",
                    path
                );
                return true;
            }
        }

        tracing::debug!("Kubernetes Secrets provider not available");
        false
    }

    fn name(&self) -> &str {
        "Kubernetes Secrets"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;
    use tempfile::TempDir;

    #[tokio::test]
    async fn test_read_secret_from_file() {
        // Create a temporary directory with a secret file
        let temp_dir = TempDir::new().unwrap();
        let secret_path = temp_dir.path().join("test_secret");

        let mut file = fs::File::create(&secret_path).unwrap();
        file.write_all(b"secret-value-123\n").unwrap();
        drop(file);

        let provider = K8sSecretProvider {
            namespace: "default".to_string(),
            secret_paths: vec![temp_dir.path().to_path_buf()],
            in_cluster: false,
        };

        let secret = provider.get_secret("test_secret").await.unwrap();
        assert!(secret.is_some());
        assert_eq!(secret.unwrap().value, "secret-value-123");
    }

    #[tokio::test]
    async fn test_secret_not_found() {
        let temp_dir = TempDir::new().unwrap();

        let provider = K8sSecretProvider {
            namespace: "default".to_string(),
            secret_paths: vec![temp_dir.path().to_path_buf()],
            in_cluster: false,
        };

        let secret = provider.get_secret("nonexistent_secret").await.unwrap();
        assert!(secret.is_none());
    }

    #[tokio::test]
    async fn test_case_insensitive_lookup() {
        let temp_dir = TempDir::new().unwrap();

        // Create secret with uppercase name
        let secret_path = temp_dir.path().join("DATABASE_PASSWORD");
        let mut file = fs::File::create(&secret_path).unwrap();
        file.write_all(b"db-pass-123").unwrap();
        drop(file);

        let provider = K8sSecretProvider {
            namespace: "default".to_string(),
            secret_paths: vec![temp_dir.path().to_path_buf()],
            in_cluster: false,
        };

        // Try to retrieve with lowercase
        let secret = provider.get_secret("database_password").await.unwrap();
        assert!(secret.is_some());
        assert_eq!(secret.unwrap().value, "db-pass-123");
    }

    #[tokio::test]
    async fn test_is_available() {
        let temp_dir = TempDir::new().unwrap();

        let provider = K8sSecretProvider {
            namespace: "default".to_string(),
            secret_paths: vec![temp_dir.path().to_path_buf()],
            in_cluster: false,
        };

        assert!(provider.is_available().await);
    }

    #[test]
    fn test_is_running_in_cluster() {
        // This will be false in test environment
        let in_cluster = K8sSecretProvider::is_running_in_cluster();
        assert!(!in_cluster);
    }
}
