//! OpenAI provider implementation (also any OpenAI-compatible server via
//! `openai/<model>` + `api_base`, as in LiteLLM).

use anyhow::Result;
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashMap;

use super::helpers::{
    bearer, join_url, openai_audio_form, openai_chat_body, openai_embedding_body,
    openai_model_body, parse_model_id, send_checked, send_json, send_raw, RequestOptions,
};
use super::registry::ProviderConfig;
use super::{http_client, AudioFile, ProviderTrait, RawResponse};

/// Default OpenAI API base.
pub const OPENAI_API_BASE: &str = "https://api.openai.com/v1";

/// Prefixes stripped from the deployment model (one level).
pub const OPENAI_PREFIXES: &[&str] = &["openai/", "custom_openai/", "text-completion-openai/"];

/// OpenAI provider client
pub struct OpenAIProvider {
    client: &'static Client,
    api_key: String,
    api_base: String,
    /// The upstream model (deployment model with `openai/` stripped). Empty
    /// for instances built with [`OpenAIProvider::new`] (no deployment), in
    /// which case the caller must pass `model` in params.
    model: String,
    opts: RequestOptions,
}

impl OpenAIProvider {
    /// Create a client without a deployment model (callers pass `model` in params).
    pub fn new(api_key: String, api_base: Option<String>) -> Self {
        Self {
            client: http_client::get_client(),
            api_key,
            api_base: api_base
                .unwrap_or_else(|| OPENAI_API_BASE.to_string())
                .trim_end_matches('/')
                .to_string(),
            model: String::new(),
            opts: RequestOptions::default(),
        }
    }

    /// Create a provider for a deployment.
    pub fn from_config(cfg: &ProviderConfig) -> Result<Self> {
        let api_base = cfg
            .api_base
            .clone()
            .filter(|b| !b.trim().is_empty())
            .unwrap_or_else(|| OPENAI_API_BASE.to_string())
            .trim_end_matches('/')
            .to_string();
        // A custom api_base (vLLM, LM Studio, ...) often needs no key.
        let api_key = if api_base == OPENAI_API_BASE {
            cfg.require_api_key("openai")?
        } else {
            cfg.api_key.clone().unwrap_or_default()
        };
        let mut opts = RequestOptions::from_config(cfg);
        if let Some(org) = &cfg.organization {
            opts = opts.with_header("OpenAI-Organization", org.clone());
        }
        Ok(Self {
            client: http_client::get_client(),
            api_key,
            api_base,
            model: parse_model_id(&cfg.model, OPENAI_PREFIXES),
            opts,
        })
    }

    /// The model sent upstream.
    pub fn model(&self) -> &str {
        &self.model
    }

    /// The API base requests go to.
    pub fn api_base(&self) -> &str {
        &self.api_base
    }

    fn model_for(&self, params: &HashMap<String, Value>) -> Result<String> {
        if !self.model.is_empty() {
            return Ok(self.model.clone());
        }
        params
            .get("model")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| anyhow::anyhow!("openai: no model configured for this deployment"))
    }

    fn post(&self, path: &str, body: &Value) -> reqwest::RequestBuilder {
        bearer(
            self.client.post(join_url(&self.api_base, path)),
            &self.api_key,
        )
        .json(body)
    }
}

#[async_trait]
impl ProviderTrait for OpenAIProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        let model = self.model_for(&params)?;
        let body = openai_chat_body(&model, messages, &params, false);
        send_json(self.post("chat/completions", &body), &self.opts, "openai").await
    }

    async fn chat_completion_stream(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Option<reqwest::Response>> {
        let model = self.model_for(&params)?;
        let body = openai_chat_body(&model, messages, &params, true);
        send_checked(
            self.post("chat/completions", &body),
            &self.opts,
            "openai",
            true,
        )
        .await
        .map(Some)
    }

    async fn embedding(&self, input: Value, params: HashMap<String, Value>) -> Result<Value> {
        let model = self.model_for(&params)?;
        let body = openai_embedding_body(&model, input, &params);
        send_json(self.post("embeddings", &body), &self.opts, "openai").await
    }

    async fn image_generation(&self, params: HashMap<String, Value>) -> Result<Value> {
        let body = openai_model_body(&self.model, &params);
        send_json(self.post("images/generations", &body), &self.opts, "openai").await
    }

    async fn audio_speech(&self, params: HashMap<String, Value>) -> Result<RawResponse> {
        let body = openai_model_body(&self.model, &params);
        send_raw(self.post("audio/speech", &body), &self.opts, "openai").await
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
        let form = openai_audio_form(&self.model, file, fields)?;
        send_raw(
            bearer(
                self.client.post(join_url(&self.api_base, op)),
                &self.api_key,
            )
            .multipart(form),
            &self.opts,
            "openai",
        )
        .await
    }

    async fn list_models(&self) -> Result<Value> {
        let builder = bearer(
            self.client.get(join_url(&self.api_base, "models")),
            &self.api_key,
        );
        send_json(builder, &self.opts, "openai").await
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": self.model,
            "provider": "openai",
            "api_base": self.api_base,
            "supports_streaming": true,
            "supports_function_calling": true,
            "supports_vision": true
        })
    }

    fn get_provider_name(&self) -> &str {
        "openai"
    }

    fn supports_streaming(&self) -> bool {
        true
    }
}
