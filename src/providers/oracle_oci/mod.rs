//! Oracle OCI GenAI Provider
//!
//! Provides integration with Oracle Cloud Infrastructure Generative AI service.
//! Uses OCI Signature V4 authentication (similar to AWS Signature V4).

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

use crate::providers::ProviderTrait;

/// Oracle OCI GenAI provider
pub struct OracleOCIProvider {
    client: Client,
    region: String,
    compartment_id: String,
    model_id: String,
    // OCI authentication parameters
    user_ocid: String,
    tenancy_ocid: String,
    fingerprint: String,
    private_key_pem: String,
}

/// OCI GenAI chat request
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct OciChatRequest {
    compartment_id: String,
    serving_mode: ServingMode,
    chat_request: ChatRequestDetails,
}

/// Serving mode for the model
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ServingMode {
    serving_type: String,
    model_id: String,
}

/// Chat request details
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ChatRequestDetails {
    api_format: String,
    messages: Vec<OciMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_p: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_k: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    frequency_penalty: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    presence_penalty: Option<f32>,
}

/// OCI message format
#[derive(Debug, Serialize, Deserialize)]
struct OciMessage {
    role: String,
    content: Vec<OciContent>,
}

/// OCI content block
#[derive(Debug, Serialize, Deserialize)]
struct OciContent {
    #[serde(rename = "type")]
    content_type: String,
    text: String,
}

/// OCI chat response
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OciChatResponse {
    model_id: String,
    model_version: Option<String>,
    chat_response: ChatResponseDetails,
}

/// Chat response details
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChatResponseDetails {
    api_format: String,
    choices: Vec<OciChoice>,
    #[serde(default)]
    usage: Option<OciUsage>,
    time_created: Option<String>,
}

/// OCI choice
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OciChoice {
    index: u32,
    message: OciResponseMessage,
    finish_reason: Option<String>,
    #[serde(default)]
    logprobs: Option<Value>,
}

/// OCI response message
#[derive(Debug, Deserialize)]
struct OciResponseMessage {
    role: String,
    content: Vec<OciContent>,
}

/// OCI usage
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OciUsage {
    prompt_tokens: u64,
    completion_tokens: u64,
    total_tokens: u64,
}

/// Available OCI GenAI models
const OCI_MODELS: &[&str] = &[
    "cohere.command-r-plus",
    "cohere.command-r-16k",
    "cohere.command",
    "cohere.command-light",
    "meta.llama-3-70b-instruct",
    "meta.llama-3.1-70b-instruct",
    "meta.llama-3.1-405b-instruct",
];

impl OracleOCIProvider {
    /// Create a new Oracle OCI GenAI provider
    pub fn new(
        region: String,
        compartment_id: String,
        model_id: String,
        user_ocid: String,
        tenancy_ocid: String,
        fingerprint: String,
        private_key_pem: String,
    ) -> Result<Self> {
        let client = Client::builder()
            .timeout(Duration::from_secs(120))
            .build()
            .context("Failed to create HTTP client for Oracle OCI")?;

        Ok(Self {
            client,
            region,
            compartment_id,
            model_id,
            user_ocid,
            tenancy_ocid,
            fingerprint,
            private_key_pem,
        })
    }

    /// Create from environment variables
    pub fn from_env() -> Result<Self> {
        let region = std::env::var("OCI_REGION").context("OCI_REGION not set")?;

        let compartment_id =
            std::env::var("OCI_COMPARTMENT_ID").context("OCI_COMPARTMENT_ID not set")?;

        let model_id =
            std::env::var("OCI_MODEL_ID").unwrap_or_else(|_| "cohere.command-r-plus".to_string());

        let user_ocid = std::env::var("OCI_USER_OCID").context("OCI_USER_OCID not set")?;

        let tenancy_ocid = std::env::var("OCI_TENANCY_OCID").context("OCI_TENANCY_OCID not set")?;

        let fingerprint = std::env::var("OCI_FINGERPRINT").context("OCI_FINGERPRINT not set")?;

        // Read private key from file or env
        let private_key_pem = if let Ok(key_file) = std::env::var("OCI_PRIVATE_KEY_FILE") {
            std::fs::read_to_string(&key_file).context("Failed to read OCI private key file")?
        } else {
            std::env::var("OCI_PRIVATE_KEY")
                .context("OCI_PRIVATE_KEY or OCI_PRIVATE_KEY_FILE not set")?
        };

        Self::new(
            region,
            compartment_id,
            model_id,
            user_ocid,
            tenancy_ocid,
            fingerprint,
            private_key_pem,
        )
    }

    /// Get the OCI GenAI API URL
    fn get_api_url(&self) -> String {
        format!(
            "https://inference.generativeai.{}.oci.oraclecloud.com/20231130/actions/chat",
            self.region
        )
    }

    /// Sign a request using OCI Signature V4
    /// Note: This is a simplified implementation. For production, use the official OCI SDK.
    fn sign_request(&self, method: &str, url: &str, body: &[u8], date: &str) -> Result<String> {
        use hmac::{Hmac, Mac};
        use sha2::Sha256;

        type HmacSha256 = Hmac<Sha256>;

        // Parse URL
        let parsed_url = url::Url::parse(url)?;
        let host = parsed_url
            .host_str()
            .ok_or_else(|| anyhow!("No host in URL"))?;
        let path = parsed_url.path();

        // Calculate body hash
        let body_hash = {
            use sha2::Digest;
            let mut hasher = Sha256::new();
            hasher.update(body);
            base64::Engine::encode(
                &base64::engine::general_purpose::STANDARD,
                hasher.finalize(),
            )
        };

        // Build signing string
        let signing_string = format!(
            "(request-target): {} {}\ndate: {}\nhost: {}\nx-content-sha256: {}",
            method.to_lowercase(),
            path,
            date,
            host,
            body_hash
        );

        // For proper RSA signing, we would use the rsa crate with the private key
        // This is a placeholder that won't actually work with OCI
        // In production, use: oci-common-rs or proper RSA signing
        let signature_placeholder = {
            let mut mac = HmacSha256::new_from_slice(self.private_key_pem.as_bytes())?;
            mac.update(signing_string.as_bytes());
            base64::Engine::encode(
                &base64::engine::general_purpose::STANDARD,
                mac.finalize().into_bytes(),
            )
        };

        // Build authorization header
        let key_id = format!(
            "{}/{}/{}",
            self.tenancy_ocid, self.user_ocid, self.fingerprint
        );

        let auth_header = format!(
            r#"Signature version="1",keyId="{}",algorithm="rsa-sha256",headers="(request-target) date host x-content-sha256",signature="{}""#,
            key_id, signature_placeholder
        );

        Ok(auth_header)
    }

    /// Convert OpenAI messages to OCI format
    fn convert_messages(&self, messages: &Value) -> Result<Vec<OciMessage>> {
        let messages_arr = messages
            .as_array()
            .ok_or_else(|| anyhow!("messages must be an array"))?;

        let mut oci_messages = Vec::new();

        for msg in messages_arr {
            let role = msg["role"]
                .as_str()
                .ok_or_else(|| anyhow!("message missing role"))?;
            let content = msg["content"]
                .as_str()
                .ok_or_else(|| anyhow!("message missing content"))?;

            // Map OpenAI roles to OCI roles
            let oci_role = match role {
                "system" => "SYSTEM",
                "user" => "USER",
                "assistant" => "ASSISTANT",
                _ => "USER",
            };

            oci_messages.push(OciMessage {
                role: oci_role.to_string(),
                content: vec![OciContent {
                    content_type: "TEXT".to_string(),
                    text: content.to_string(),
                }],
            });
        }

        Ok(oci_messages)
    }
}

#[async_trait]
impl ProviderTrait for OracleOCIProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        // Extract parameters
        let max_tokens = params
            .get("max_tokens")
            .and_then(|v| v.as_u64())
            .map(|v| v as u32);

        let temperature = params
            .get("temperature")
            .and_then(|v| v.as_f64())
            .map(|v| v as f32);

        let top_p = params
            .get("top_p")
            .and_then(|v| v.as_f64())
            .map(|v| v as f32);

        let top_k = params
            .get("top_k")
            .and_then(|v| v.as_u64())
            .map(|v| v as u32);

        let model = params
            .get("model")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| self.model_id.clone());

        let oci_messages = self.convert_messages(&messages)?;

        let request = OciChatRequest {
            compartment_id: self.compartment_id.clone(),
            serving_mode: ServingMode {
                serving_type: "ON_DEMAND".to_string(),
                model_id: model.clone(),
            },
            chat_request: ChatRequestDetails {
                api_format: "COHERE".to_string(), // or "GENERIC" based on model
                messages: oci_messages,
                max_tokens,
                temperature,
                top_p,
                top_k,
                frequency_penalty: params
                    .get("frequency_penalty")
                    .and_then(|v| v.as_f64())
                    .map(|v| v as f32),
                presence_penalty: params
                    .get("presence_penalty")
                    .and_then(|v| v.as_f64())
                    .map(|v| v as f32),
            },
        };

        let body = serde_json::to_vec(&request)?;
        let url = self.get_api_url();
        let date = chrono::Utc::now()
            .format("%a, %d %b %Y %H:%M:%S GMT")
            .to_string();

        // Calculate body hash
        let body_hash = {
            use sha2::Digest;
            let mut hasher = sha2::Sha256::new();
            hasher.update(&body);
            base64::Engine::encode(
                &base64::engine::general_purpose::STANDARD,
                hasher.finalize(),
            )
        };

        let auth_header = self.sign_request("POST", &url, &body, &date)?;

        let response = self
            .client
            .post(&url)
            .header("Authorization", auth_header)
            .header("date", &date)
            .header("x-content-sha256", body_hash)
            .header("Content-Type", "application/json")
            .body(body)
            .send()
            .await
            .context("Failed to send OCI GenAI request")?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow!("OCI GenAI error ({}): {}", status, error_text));
        }

        let oci_response: OciChatResponse = response
            .json()
            .await
            .context("Failed to parse OCI GenAI response")?;

        // Convert to OpenAI format
        let choices: Vec<Value> = oci_response
            .chat_response
            .choices
            .iter()
            .map(|choice| {
                let content = choice
                    .message
                    .content
                    .first()
                    .map(|c| c.text.clone())
                    .unwrap_or_default();

                json!({
                    "index": choice.index,
                    "message": {
                        "role": "assistant",
                        "content": content,
                    },
                    "finish_reason": choice.finish_reason.as_deref().unwrap_or("stop"),
                })
            })
            .collect();

        let usage = oci_response.chat_response.usage.map(|u| {
            json!({
                "prompt_tokens": u.prompt_tokens,
                "completion_tokens": u.completion_tokens,
                "total_tokens": u.total_tokens,
            })
        });

        Ok(json!({
            "id": format!("oci-{}", uuid::Uuid::new_v4()),
            "object": "chat.completion",
            "created": chrono::Utc::now().timestamp(),
            "model": model,
            "choices": choices,
            "usage": usage,
        }))
    }

    async fn embedding(&self, input: Value, params: HashMap<String, Value>) -> Result<Value> {
        let model = params
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or("cohere.embed-english-v3.0");

        // Convert input to array of strings
        let inputs: Vec<String> = match &input {
            Value::String(s) => vec![s.clone()],
            Value::Array(arr) => arr
                .iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect(),
            _ => return Err(anyhow!("Invalid input format for embeddings")),
        };

        let url = format!(
            "https://inference.generativeai.{}.oci.oraclecloud.com/20231130/actions/embedText",
            self.region
        );

        let request = json!({
            "compartmentId": self.compartment_id,
            "servingMode": {
                "servingType": "ON_DEMAND",
                "modelId": model,
            },
            "inputs": inputs,
            "inputType": "SEARCH_DOCUMENT",
        });

        let body = serde_json::to_vec(&request)?;
        let date = chrono::Utc::now()
            .format("%a, %d %b %Y %H:%M:%S GMT")
            .to_string();

        let body_hash = {
            use sha2::Digest;
            let mut hasher = sha2::Sha256::new();
            hasher.update(&body);
            base64::Engine::encode(
                &base64::engine::general_purpose::STANDARD,
                hasher.finalize(),
            )
        };

        let auth_header = self.sign_request("POST", &url, &body, &date)?;

        let response = self
            .client
            .post(&url)
            .header("Authorization", auth_header)
            .header("date", &date)
            .header("x-content-sha256", body_hash)
            .header("Content-Type", "application/json")
            .body(body)
            .send()
            .await
            .context("Failed to send OCI embeddings request")?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow!("OCI embeddings error ({}): {}", status, error_text));
        }

        let oci_response: Value = response.json().await?;

        let embeddings_data = oci_response["embeddings"]
            .as_array()
            .ok_or_else(|| anyhow!("No embeddings in response"))?;

        let embeddings: Vec<Value> = embeddings_data
            .iter()
            .enumerate()
            .map(|(i, e)| {
                json!({
                    "object": "embedding",
                    "index": i,
                    "embedding": e,
                })
            })
            .collect();

        Ok(json!({
            "object": "list",
            "data": embeddings,
            "model": model,
            "usage": {
                "prompt_tokens": inputs.iter().map(|s| s.split_whitespace().count()).sum::<usize>(),
                "total_tokens": inputs.iter().map(|s| s.split_whitespace().count()).sum::<usize>(),
            },
        }))
    }

    async fn list_models(&self) -> Result<Value> {
        // Return static list of available OCI GenAI models
        let models: Vec<Value> = OCI_MODELS
            .iter()
            .map(|model| {
                json!({
                    "id": model,
                    "object": "model",
                    "created": chrono::Utc::now().timestamp(),
                    "owned_by": "oracle",
                })
            })
            .collect();

        Ok(json!({
            "object": "list",
            "data": models,
        }))
    }

    fn get_model_info(&self) -> Value {
        json!({
            "model_id": self.model_id,
            "provider": "oracle_oci",
            "region": self.region,
            "compartment_id": self.compartment_id,
        })
    }

    fn get_provider_name(&self) -> &str {
        "oracle_oci"
    }

    fn supports_streaming(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_convert_messages() {
        let provider = OracleOCIProvider {
            client: Client::new(),
            region: "us-chicago-1".to_string(),
            compartment_id: "test".to_string(),
            model_id: "cohere.command-r-plus".to_string(),
            user_ocid: "test".to_string(),
            tenancy_ocid: "test".to_string(),
            fingerprint: "test".to_string(),
            private_key_pem: "test".to_string(),
        };

        let messages = json!([
            {"role": "system", "content": "You are a helpful assistant."},
            {"role": "user", "content": "Hello!"},
        ]);

        let converted = provider.convert_messages(&messages).unwrap();
        assert_eq!(converted.len(), 2);
        assert_eq!(converted[0].role, "SYSTEM");
        assert_eq!(converted[1].role, "USER");
    }

    #[test]
    fn test_api_url() {
        let provider = OracleOCIProvider {
            client: Client::new(),
            region: "us-chicago-1".to_string(),
            compartment_id: "test".to_string(),
            model_id: "cohere.command-r-plus".to_string(),
            user_ocid: "test".to_string(),
            tenancy_ocid: "test".to_string(),
            fingerprint: "test".to_string(),
            private_key_pem: "test".to_string(),
        };

        let url = provider.get_api_url();
        assert_eq!(
            url,
            "https://inference.generativeai.us-chicago-1.oci.oraclecloud.com/20231130/actions/chat"
        );
    }

    #[test]
    fn test_oci_models() {
        assert!(OCI_MODELS.contains(&"cohere.command-r-plus"));
        assert!(OCI_MODELS.contains(&"meta.llama-3.1-70b-instruct"));
    }
}
