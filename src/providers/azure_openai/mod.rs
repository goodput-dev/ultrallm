//! Azure OpenAI provider.
//!
//! `azure/<deployment>` calls
//! `{api_base}/openai/deployments/{deployment}/{chat/completions|embeddings|images/generations|...}?api-version=...`
//! with the `api-key` header, or `Authorization: Bearer` when an Entra ID
//! token (`azure_ad_token` / `AZURE_AD_TOKEN`) is configured instead of a key.
//! Request and response bodies are OpenAI's.
//! Reference: <https://learn.microsoft.com/azure/ai-services/openai/reference>.

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::providers::helpers::{
    openai_audio_form, openai_chat_body, openai_embedding_body, openai_model_body, send_checked,
    send_json, send_raw, RequestOptions,
};
use crate::providers::registry::ProviderConfig;
use crate::providers::{http_client, AudioFile, ProviderTrait, RawResponse};

/// API version used when neither the deployment nor AZURE_API_VERSION sets
/// one (LiteLLM's `AZURE_DEFAULT_API_VERSION`, litellm/__init__.py, 2026-12).
pub const AZURE_DEFAULT_API_VERSION: &str = "2025-02-01-preview";

#[derive(Debug, Clone)]
enum AzureAuth {
    ApiKey(String),
    Bearer(String),
}

/// Azure OpenAI provider client
pub struct AzureOpenAIProvider {
    client: &'static Client,
    auth: AzureAuth,
    api_base: String,
    deployment_name: String,
    api_version: String,
    opts: RequestOptions,
}

impl AzureOpenAIProvider {
    /// Create a client for `deployment_name` at `api_base` with an `api-key`.
    pub fn new(
        api_key: String,
        api_base: String,
        deployment_name: String,
        api_version: Option<String>,
    ) -> Self {
        Self {
            client: http_client::get_client(),
            auth: AzureAuth::ApiKey(api_key),
            api_base: api_base.trim_end_matches('/').to_string(),
            deployment_name,
            api_version: api_version.unwrap_or_else(|| AZURE_DEFAULT_API_VERSION.to_string()),
            opts: RequestOptions::default(),
        }
    }

    /// Create from model string format: "azure/deployment-name"
    pub fn from_model_string(
        model: &str,
        api_key: String,
        api_base: String,
        api_version: Option<String>,
    ) -> Result<Self> {
        let deployment =
            crate::providers::helpers::parse_model_id(model, &["azure/", "azure_openai/"]);
        Ok(Self::new(api_key, api_base, deployment, api_version))
    }

    /// Create a provider for a deployment.
    pub fn from_config(cfg: &ProviderConfig) -> Result<Self> {
        let api_base = cfg
            .api_base
            .clone()
            .filter(|b| !b.is_empty())
            .ok_or_else(|| anyhow!("api_base required for Azure OpenAI (or AZURE_API_BASE)"))?;
        let auth = match (
            cfg.api_key.clone().filter(|k| !k.is_empty()),
            cfg.azure_ad_token.clone(),
        ) {
            (Some(key), _) => AzureAuth::ApiKey(key),
            (None, Some(token)) => AzureAuth::Bearer(token),
            (None, None) => {
                return Err(anyhow!(
                    "Azure OpenAI needs api_key (AZURE_API_KEY) or azure_ad_token (AZURE_AD_TOKEN)"
                ))
            }
        };
        let api_version = cfg
            .api_version
            .clone()
            .or_else(|| cfg.param_str("api_version"))
            .unwrap_or_else(|| AZURE_DEFAULT_API_VERSION.to_string());
        Ok(Self {
            client: http_client::get_client(),
            auth,
            api_base: api_base.trim_end_matches('/').to_string(),
            deployment_name: crate::providers::helpers::parse_model_id(
                &cfg.model,
                &["azure/", "azure_openai/"],
            ),
            api_version,
            opts: RequestOptions::from_config(cfg),
        })
    }

    /// The deployment URL for an operation (`chat/completions`, `embeddings`, ...).
    pub fn url(&self, operation: &str) -> String {
        format!(
            "{}/openai/deployments/{}/{}?api-version={}",
            self.api_base, self.deployment_name, operation, self.api_version
        )
    }

    /// Apply Azure auth to a request.
    pub fn authorize(&self, builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.auth {
            AzureAuth::ApiKey(k) => builder.header("api-key", k),
            AzureAuth::Bearer(t) => builder.bearer_auth(t),
        }
    }

    fn post(&self, operation: &str, body: &Value) -> reqwest::RequestBuilder {
        self.authorize(self.client.post(self.url(operation)))
            .json(body)
    }

    /// Per-deployment request options.
    pub fn request_options(&self) -> &RequestOptions {
        &self.opts
    }

    /// The deployment name.
    pub fn deployment(&self) -> &str {
        &self.deployment_name
    }
}

#[async_trait]
impl ProviderTrait for AzureOpenAIProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        let body = openai_chat_body(&self.deployment_name, messages, &params, false);
        send_json(
            self.post("chat/completions", &body),
            &self.opts,
            "azure_openai",
        )
        .await
    }

    async fn chat_completion_stream(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Option<reqwest::Response>> {
        let body = openai_chat_body(&self.deployment_name, messages, &params, true);
        send_checked(
            self.post("chat/completions", &body),
            &self.opts,
            "azure_openai",
            true,
        )
        .await
        .map(Some)
    }

    async fn embedding(&self, input: Value, params: HashMap<String, Value>) -> Result<Value> {
        let body = openai_embedding_body(&self.deployment_name, input, &params);
        send_json(self.post("embeddings", &body), &self.opts, "azure_openai").await
    }

    async fn image_generation(&self, params: HashMap<String, Value>) -> Result<Value> {
        let body = openai_model_body(&self.deployment_name, &params);
        send_json(
            self.post("images/generations", &body),
            &self.opts,
            "azure_openai",
        )
        .await
    }

    async fn audio_speech(&self, params: HashMap<String, Value>) -> Result<RawResponse> {
        let body = openai_model_body(&self.deployment_name, &params);
        send_raw(self.post("audio/speech", &body), &self.opts, "azure_openai").await
    }

    async fn audio_transcription(
        &self,
        translate: bool,
        file: AudioFile,
        fields: Vec<(String, String)>,
    ) -> Result<RawResponse> {
        let op = if translate {
            "audio/translations"
        } else {
            "audio/transcriptions"
        };
        let form = openai_audio_form(&self.deployment_name, file, fields)?;
        send_raw(
            self.authorize(self.client.post(self.url(op)))
                .multipart(form),
            &self.opts,
            "azure_openai",
        )
        .await
    }

    async fn list_models(&self) -> Result<Value> {
        Ok(json!({
            "object": "list",
            "data": [{
                "id": self.deployment_name,
                "object": "model",
                "owned_by": "azure-openai"
            }]
        }))
    }

    fn get_model_info(&self) -> Value {
        json!({
            "provider": "azure_openai",
            "api_base": self.api_base,
            "deployment": self.deployment_name,
            "api_version": self.api_version,
            "supports_streaming": true,
            "supports_function_calling": true,
            "supports_vision": true
        })
    }

    fn get_provider_name(&self) -> &str {
        "azure_openai"
    }

    fn supports_streaming(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_and_default_version() {
        let p = AzureOpenAIProvider::from_model_string(
            "azure/gpt-4o-prod",
            "k".into(),
            "https://myresource.openai.azure.com/".into(),
            None,
        )
        .unwrap();
        assert_eq!(
            p.url("chat/completions"),
            format!("https://myresource.openai.azure.com/openai/deployments/gpt-4o-prod/chat/completions?api-version={AZURE_DEFAULT_API_VERSION}")
        );
    }

    #[test]
    fn ad_token_when_no_key() {
        let mut cfg = ProviderConfig::for_model("azure/d");
        cfg.api_base = Some("https://r.openai.azure.com".into());
        cfg.azure_ad_token = Some("tok".into());
        let p = AzureOpenAIProvider::from_config(&cfg).unwrap();
        assert!(matches!(p.auth, AzureAuth::Bearer(_)));
        cfg.azure_ad_token = None;
        assert!(AzureOpenAIProvider::from_config(&cfg).is_err());
    }
}
