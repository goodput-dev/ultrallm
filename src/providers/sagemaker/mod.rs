//! AWS SageMaker provider implementation
//!
//! Supports AWS SageMaker inference endpoints for hosted models.
//! Authentication uses AWS IAM credentials (access key, secret key, region).

use anyhow::{Context, Result};
use async_trait::async_trait;
use chrono::Utc;
use reqwest::{Client, ClientBuilder};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::time::Duration;

use crate::providers::{openai_models::ChatCompletionRequest, ProviderTrait};

/// AWS SageMaker provider client
pub struct SageMakerProvider {
    client: Client,
    endpoint_name: String,
    region: String,
    access_key_id: String,
    secret_access_key: String,
    session_token: Option<String>,
    inference_component_name: Option<String>,
}

impl SageMakerProvider {
    /// Create a new SageMaker provider client
    pub fn new(
        endpoint_name: String,
        region: String,
        access_key_id: String,
        secret_access_key: String,
        session_token: Option<String>,
        inference_component_name: Option<String>,
    ) -> Self {
        let client = ClientBuilder::new()
            .pool_max_idle_per_host(10)
            .timeout(Duration::from_secs(120))
            .build()
            .expect("Failed to create HTTP client");

        Self {
            client,
            endpoint_name,
            region,
            access_key_id,
            secret_access_key,
            session_token,
            inference_component_name,
        }
    }

    /// Create from model string format: "sagemaker/endpoint-name"
    pub fn from_model_string(
        model: &str,
        region: String,
        access_key_id: String,
        secret_access_key: String,
        session_token: Option<String>,
        inference_component_name: Option<String>,
    ) -> Result<Self> {
        let endpoint_name = if model.starts_with("sagemaker/") {
            model.strip_prefix("sagemaker/").unwrap()
        } else {
            model
        };

        Ok(Self::new(
            endpoint_name.to_string(),
            region,
            access_key_id,
            secret_access_key,
            session_token,
            inference_component_name,
        ))
    }

    /// Get the SageMaker runtime endpoint URL
    fn get_endpoint_url(&self) -> String {
        format!(
            "https://runtime.sagemaker.{}.amazonaws.com/endpoints/{}/invocations",
            self.region, self.endpoint_name
        )
    }

    /// Sign an AWS request using AWS Signature Version 4
    fn sign_request(
        &self,
        method: &str,
        url: &str,
        body: &[u8],
        timestamp: &str,
        date: &str,
    ) -> Result<HashMap<String, String>> {
        let host = format!("runtime.sagemaker.{}.amazonaws.com", self.region);
        let service = "sagemaker";

        // Create canonical request
        let payload_hash = hex::encode(Sha256::digest(body));

        let mut headers_to_sign = vec![
            ("content-type", "application/json"),
            ("host", &host),
            ("x-amz-content-sha256", &payload_hash),
            ("x-amz-date", timestamp),
        ];

        // Add session token header if present
        let session_token_header;
        if let Some(ref token) = self.session_token {
            session_token_header = token.clone();
            headers_to_sign.push(("x-amz-security-token", &session_token_header));
        }

        // Add inference component name if present
        let component_header;
        if let Some(ref component) = self.inference_component_name {
            component_header = component.clone();
            headers_to_sign.push(("x-amzn-sagemaker-inference-component", &component_header));
        }

        headers_to_sign.sort_by_key(|h| h.0);

        let signed_headers: String = headers_to_sign
            .iter()
            .map(|(k, _)| *k)
            .collect::<Vec<_>>()
            .join(";");

        let canonical_headers: String = headers_to_sign
            .iter()
            .map(|(k, v)| format!("{}:{}\n", k, v))
            .collect();

        // Parse URL for canonical URI and query string
        let parsed_url = url::Url::parse(url).context("Failed to parse URL")?;
        let canonical_uri = parsed_url.path();
        let canonical_querystring = parsed_url.query().unwrap_or("");

        let canonical_request = format!(
            "{}\n{}\n{}\n{}\n{}\n{}",
            method,
            canonical_uri,
            canonical_querystring,
            canonical_headers,
            signed_headers,
            payload_hash
        );

        // Create string to sign
        let credential_scope = format!("{}/{}/{}/aws4_request", date, self.region, service);
        let string_to_sign = format!(
            "AWS4-HMAC-SHA256\n{}\n{}\n{}",
            timestamp,
            credential_scope,
            hex::encode(Sha256::digest(canonical_request.as_bytes()))
        );

        // Calculate signing key
        let k_date = hmac_sha256(
            format!("AWS4{}", self.secret_access_key).as_bytes(),
            date.as_bytes(),
        );
        let k_region = hmac_sha256(&k_date, self.region.as_bytes());
        let k_service = hmac_sha256(&k_region, service.as_bytes());
        let k_signing = hmac_sha256(&k_service, b"aws4_request");

        // Calculate signature
        let signature = hex::encode(hmac_sha256(&k_signing, string_to_sign.as_bytes()));

        // Build authorization header
        let authorization = format!(
            "AWS4-HMAC-SHA256 Credential={}/{}, SignedHeaders={}, Signature={}",
            self.access_key_id, credential_scope, signed_headers, signature
        );

        let mut result = HashMap::new();
        result.insert("Authorization".to_string(), authorization);
        result.insert("x-amz-date".to_string(), timestamp.to_string());
        result.insert("x-amz-content-sha256".to_string(), payload_hash);
        if let Some(ref token) = self.session_token {
            result.insert("x-amz-security-token".to_string(), token.clone());
        }
        if let Some(ref component) = self.inference_component_name {
            result.insert(
                "x-amzn-sagemaker-inference-component".to_string(),
                component.clone(),
            );
        }

        Ok(result)
    }

    /// Make a chat completion request
    async fn chat_completion_internal(&self, request: ChatCompletionRequest) -> Result<Value> {
        let url = self.get_endpoint_url();

        // SageMaker expects different input formats depending on the model
        // For LLM endpoints, we'll use a common chat format
        let sagemaker_request = self.convert_to_sagemaker_format(&request)?;
        let body = serde_json::to_vec(&sagemaker_request)?;

        // Get current timestamp for signing
        let now = Utc::now();
        let timestamp = now.format("%Y%m%dT%H%M%SZ").to_string();
        let date = now.format("%Y%m%d").to_string();

        // Sign the request
        let auth_headers = self.sign_request("POST", &url, &body, &timestamp, &date)?;

        let mut request_builder = self.client.post(&url);

        for (key, value) in auth_headers {
            request_builder = request_builder.header(&key, value);
        }

        let response = request_builder
            .header("Content-Type", "application/json")
            .body(body)
            .send()
            .await
            .context("Failed to send request to SageMaker")?;

        let status = response.status();
        let response_bytes = response
            .bytes()
            .await
            .context("Failed to read response from SageMaker")?;

        if !status.is_success() {
            let error_text = String::from_utf8_lossy(&response_bytes);
            return Err(anyhow::anyhow!(
                "SageMaker API request failed with status {}: {}",
                status,
                error_text
            ));
        }

        let sagemaker_response: Value = serde_json::from_slice(&response_bytes)
            .context("Failed to parse response from SageMaker")?;

        // Convert SageMaker response to OpenAI format
        self.convert_from_sagemaker_format(sagemaker_response, &request.model)
    }

    /// Convert OpenAI format request to SageMaker format
    fn convert_to_sagemaker_format(&self, request: &ChatCompletionRequest) -> Result<Value> {
        // Build prompt from messages (common format for LLM endpoints)
        let mut prompt = String::new();

        for message in &request.messages {
            let content = message.content.as_deref().unwrap_or("");
            match message.role.as_str() {
                "system" => prompt.push_str(&format!("<|system|>\n{}\n", content)),
                "user" => prompt.push_str(&format!("<|user|>\n{}\n", content)),
                "assistant" => prompt.push_str(&format!("<|assistant|>\n{}\n", content)),
                _ => prompt.push_str(&format!("{}\n", content)),
            }
        }
        prompt.push_str("<|assistant|>\n");

        let mut sagemaker_request = json!({
            "inputs": prompt,
            "parameters": {}
        });

        if let Some(temperature) = request.temperature {
            sagemaker_request["parameters"]["temperature"] = json!(temperature);
        }
        if let Some(max_tokens) = request.max_tokens {
            sagemaker_request["parameters"]["max_new_tokens"] = json!(max_tokens);
        }
        if let Some(top_p) = request.top_p {
            sagemaker_request["parameters"]["top_p"] = json!(top_p);
        }
        if let Some(stop) = &request.stop {
            sagemaker_request["parameters"]["stop"] = json!(stop);
        }

        Ok(sagemaker_request)
    }

    /// Convert SageMaker response to OpenAI format
    fn convert_from_sagemaker_format(&self, response: Value, model: &str) -> Result<Value> {
        // SageMaker responses vary by model type
        // Common formats: { "generated_text": "..." } or [{ "generated_text": "..." }]
        let content = if let Some(generated_text) = response.get("generated_text") {
            generated_text.as_str().unwrap_or("").to_string()
        } else if let Some(arr) = response.as_array() {
            arr.first()
                .and_then(|item| item.get("generated_text"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        } else if let Some(outputs) = response.get("outputs") {
            // Handle TGI-style response
            outputs.as_str().unwrap_or("").to_string()
        } else {
            // Try to extract from any top-level string
            response.as_str().unwrap_or("").to_string()
        };

        Ok(json!({
            "id": format!("chatcmpl-{}", uuid::Uuid::new_v4()),
            "object": "chat.completion",
            "created": chrono::Utc::now().timestamp(),
            "model": model,
            "choices": [{
                "index": 0,
                "message": {
                    "role": "assistant",
                    "content": content
                },
                "finish_reason": "stop"
            }],
            "usage": {
                "prompt_tokens": 0,
                "completion_tokens": 0,
                "total_tokens": 0
            }
        }))
    }
}

/// HMAC-SHA256 helper function
fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    use hmac::{Hmac, Mac};
    type HmacSha256 = Hmac<Sha256>;

    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC can take key of any size");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

#[async_trait]
impl ProviderTrait for SageMakerProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        let model = params
            .get("model")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| self.endpoint_name.clone());

        let request = ChatCompletionRequest {
            model,
            messages: serde_json::from_value(messages)?,
            temperature: params
                .get("temperature")
                .and_then(|v| v.as_f64().map(|f| f as f32)),
            top_p: params
                .get("top_p")
                .and_then(|v| v.as_f64().map(|f| f as f32)),
            n: params.get("n").and_then(|v| v.as_u64().map(|n| n as u32)),
            stream: Some(false),
            stop: params
                .get("stop")
                .and_then(|v| serde_json::from_value(v.clone()).ok()),
            max_tokens: params
                .get("max_tokens")
                .and_then(|v| v.as_u64().map(|n| n as u32)),
            presence_penalty: params
                .get("presence_penalty")
                .and_then(|v| v.as_f64().map(|f| f as f32)),
            frequency_penalty: params
                .get("frequency_penalty")
                .and_then(|v| v.as_f64().map(|f| f as f32)),
            logit_bias: params
                .get("logit_bias")
                .and_then(|v| serde_json::from_value(v.clone()).ok()),
            user: params
                .get("user")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            tools: None,
            tool_choice: None,
            parallel_tool_calls: None,
            extra_params: params.clone(),
        };

        self.chat_completion_internal(request).await
    }

    async fn chat_completion_stream(
        &self,
        _messages: Value,
        _params: HashMap<String, Value>,
    ) -> Result<Option<reqwest::Response>> {
        // SageMaker streaming requires different endpoint configuration
        // For now, return None to indicate streaming is not supported
        Ok(None)
    }

    async fn embedding(&self, input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        let input_text = if let Some(s) = input.as_str() {
            s.to_string()
        } else if let Some(arr) = input.as_array() {
            arr.first()
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        } else {
            return Err(anyhow::anyhow!("Invalid input format for embeddings"));
        };

        let url = self.get_endpoint_url();

        let sagemaker_request = json!({
            "inputs": input_text
        });
        let body = serde_json::to_vec(&sagemaker_request)?;

        let now = Utc::now();
        let timestamp = now.format("%Y%m%dT%H%M%SZ").to_string();
        let date = now.format("%Y%m%d").to_string();

        let auth_headers = self.sign_request("POST", &url, &body, &timestamp, &date)?;

        let mut request_builder = self.client.post(&url);

        for (key, value) in auth_headers {
            request_builder = request_builder.header(&key, value);
        }

        let response = request_builder
            .header("Content-Type", "application/json")
            .body(body)
            .send()
            .await
            .context("Failed to send embeddings request to SageMaker")?;

        let status = response.status();
        let response_bytes = response.bytes().await?;

        if !status.is_success() {
            let error_text = String::from_utf8_lossy(&response_bytes);
            return Err(anyhow::anyhow!(
                "SageMaker embeddings request failed with status {}: {}",
                status,
                error_text
            ));
        }

        let embeddings: Value = serde_json::from_slice(&response_bytes)?;

        // Convert to OpenAI embeddings format
        Ok(json!({
            "object": "list",
            "data": [{
                "object": "embedding",
                "index": 0,
                "embedding": embeddings
            }],
            "model": self.endpoint_name,
            "usage": {
                "prompt_tokens": 0,
                "total_tokens": 0
            }
        }))
    }

    async fn list_models(&self) -> Result<Value> {
        // SageMaker doesn't have a standard list models endpoint
        // Return information about this endpoint
        Ok(json!({
            "object": "list",
            "data": [{
                "id": format!("sagemaker/{}", self.endpoint_name),
                "object": "model",
                "owned_by": "aws-sagemaker"
            }]
        }))
    }

    fn get_model_info(&self) -> Value {
        json!({
            "provider": "sagemaker",
            "endpoint_name": self.endpoint_name,
            "region": self.region,
            "supports_streaming": false,
            "supports_function_calling": false,
            "supports_vision": false
        })
    }

    fn get_provider_name(&self) -> &str {
        "sagemaker"
    }

    fn supports_streaming(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_from_model_string() {
        let provider = SageMakerProvider::from_model_string(
            "sagemaker/my-llm-endpoint",
            "us-east-1".to_string(),
            "test-key".to_string(),
            "test-secret".to_string(),
            None,
            None,
        )
        .unwrap();

        assert_eq!(provider.endpoint_name, "my-llm-endpoint");
        assert_eq!(provider.region, "us-east-1");
    }

    #[test]
    fn test_endpoint_url() {
        let provider = SageMakerProvider::new(
            "my-endpoint".to_string(),
            "us-west-2".to_string(),
            "key".to_string(),
            "secret".to_string(),
            None,
            None,
        );

        let url = provider.get_endpoint_url();
        assert_eq!(
            url,
            "https://runtime.sagemaker.us-west-2.amazonaws.com/endpoints/my-endpoint/invocations"
        );
    }
}
