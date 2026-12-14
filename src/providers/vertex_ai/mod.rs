//! Google Vertex AI provider.
//!
//! - Gemini and other Model Garden models: Vertex's OpenAI-compatible endpoint
//!   `POST https://{location}-aiplatform.googleapis.com/v1/projects/{project}/locations/{location}/endpoints/openapi/chat/completions`
//!   with model `google/<model>` (plain and SSE streaming).
//!   <https://cloud.google.com/vertex-ai/generative-ai/docs/multimodal/call-vertex-using-openai-library>
//! - `vertex_ai/claude-*`: Anthropic on Vertex, `:rawPredict` / `:streamRawPredict` on
//!   `publishers/anthropic/models/{model}` with `anthropic_version: vertex-2023-10-16`.
//!   <https://cloud.google.com/vertex-ai/generative-ai/docs/partner-models/claude>
//! - Embeddings (`text-embedding-*`, `text-multilingual-embedding-*`, `gemini-embedding-*`):
//!   `publishers/google/models/{model}:predict`.
//!   <https://cloud.google.com/vertex-ai/generative-ai/docs/model-reference/text-embeddings-api>
//!
//! Auth: a service-account key (`vertex_credentials` as JSON or a file path,
//! or GOOGLE_APPLICATION_CREDENTIALS) is exchanged for an OAuth access token
//! (RS256 JWT bearer grant at the key's `token_uri`), or an `authorized_user`
//! credential (gcloud ADC) is refreshed; tokens are cached until shortly
//! before expiry. A static access token may be given as `api_key` instead.

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::providers::anthropic::{anthropic_response_to_openai, build_anthropic_request};
use crate::providers::error::ProviderError;
use crate::providers::helpers::{openai_chat_body, send_checked, send_json, RequestOptions};
use crate::providers::registry::ProviderConfig;
use crate::providers::{http_client, ProviderTrait};

/// OAuth scope requested for Vertex AI.
pub const CLOUD_PLATFORM_SCOPE: &str = "https://www.googleapis.com/auth/cloud-platform";
/// Google's OAuth token endpoint (used when a credential names none).
pub const GOOGLE_TOKEN_URI: &str = "https://oauth2.googleapis.com/token";
/// Anthropic version string for Claude on Vertex.
pub const VERTEX_ANTHROPIC_VERSION: &str = "vertex-2023-10-16";

/// Where the access token comes from.
#[derive(Clone)]
pub enum VertexAuth {
    /// A ready access token (`api_key`).
    StaticToken(String),
    /// A Google credential file (service account or authorized user).
    Credentials(Arc<GoogleCredentials>),
}

/// A parsed Google credential JSON.
#[derive(Debug, Clone)]
pub enum GoogleCredentials {
    ServiceAccount {
        client_email: String,
        private_key: String,
        token_uri: String,
        project_id: Option<String>,
    },
    AuthorizedUser {
        client_id: String,
        client_secret: String,
        refresh_token: String,
        token_uri: String,
        project_id: Option<String>,
    },
}

impl GoogleCredentials {
    /// Parse a credential from JSON text, or from the file a path points to.
    pub fn load(json_or_path: &str) -> Result<Self> {
        let text = if json_or_path.trim_start().starts_with('{') {
            json_or_path.to_string()
        } else {
            std::fs::read_to_string(json_or_path.trim())
                .with_context(|| format!("reading Vertex credentials file {json_or_path}"))?
        };
        let v: Value = serde_json::from_str(&text).context("Vertex credentials are not JSON")?;
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        let token_uri = s("token_uri").unwrap_or_else(|| GOOGLE_TOKEN_URI.to_string());
        match s("type").as_deref() {
            Some("service_account") => Ok(Self::ServiceAccount {
                client_email: s("client_email").ok_or_else(|| anyhow!("service account JSON has no client_email"))?,
                private_key: s("private_key").ok_or_else(|| anyhow!("service account JSON has no private_key"))?,
                token_uri,
                project_id: s("project_id"),
            }),
            Some("authorized_user") => Ok(Self::AuthorizedUser {
                client_id: s("client_id").ok_or_else(|| anyhow!("authorized_user JSON has no client_id"))?,
                client_secret: s("client_secret").ok_or_else(|| anyhow!("authorized_user JSON has no client_secret"))?,
                refresh_token: s("refresh_token").ok_or_else(|| anyhow!("authorized_user JSON has no refresh_token"))?,
                token_uri,
                project_id: s("quota_project_id"),
            }),
            other => Err(anyhow!(
                "unsupported Google credential type {:?} (service_account and authorized_user are supported)",
                other
            )),
        }
    }

    fn project_id(&self) -> Option<&str> {
        match self {
            Self::ServiceAccount { project_id, .. } | Self::AuthorizedUser { project_id, .. } => {
                project_id.as_deref()
            }
        }
    }

    fn cache_key(&self) -> String {
        match self {
            Self::ServiceAccount {
                client_email,
                token_uri,
                ..
            } => format!("sa:{client_email}:{token_uri}"),
            Self::AuthorizedUser {
                client_id,
                refresh_token,
                token_uri,
                ..
            } => {
                use sha2::Digest;
                let h = hex::encode(sha2::Sha256::digest(refresh_token.as_bytes()));
                format!("user:{client_id}:{h}:{token_uri}")
            }
        }
    }

    /// The signed JWT assertion for the service-account grant.
    #[cfg(feature = "server")]
    fn assertion(client_email: &str, private_key: &str, token_uri: &str) -> Result<String> {
        let now = chrono::Utc::now().timestamp();
        let claims = json!({
            "iss": client_email,
            "scope": CLOUD_PLATFORM_SCOPE,
            "aud": token_uri,
            "iat": now,
            "exp": now + 3600,
        });
        let key = jsonwebtoken::EncodingKey::from_rsa_pem(private_key.as_bytes())
            .context("service account private_key is not an RSA PEM key")?;
        jsonwebtoken::encode(
            &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::RS256),
            &claims,
            &key,
        )
        .context("signing the service account JWT")
    }

    #[cfg(not(feature = "server"))]
    fn assertion(_: &str, _: &str, _: &str) -> Result<String> {
        Err(anyhow!(
            "Vertex service-account auth needs ultrallm's `server` feature; pass an access token as api_key"
        ))
    }

    /// Exchange the credential for an access token: (token, lifetime).
    async fn fetch_token(&self, client: &Client) -> Result<(String, Duration)> {
        let (token_uri, form): (&str, Vec<(&str, String)>) = match self {
            Self::ServiceAccount {
                client_email,
                private_key,
                token_uri,
                ..
            } => (
                token_uri,
                vec![
                    (
                        "grant_type",
                        "urn:ietf:params:oauth:grant-type:jwt-bearer".to_string(),
                    ),
                    (
                        "assertion",
                        Self::assertion(client_email, private_key, token_uri)?,
                    ),
                ],
            ),
            Self::AuthorizedUser {
                client_id,
                client_secret,
                refresh_token,
                token_uri,
                ..
            } => (
                token_uri,
                vec![
                    ("grant_type", "refresh_token".to_string()),
                    ("client_id", client_id.clone()),
                    ("client_secret", client_secret.clone()),
                    ("refresh_token", refresh_token.clone()),
                ],
            ),
        };
        let resp = send_json(
            client.post(token_uri).form(&form),
            &RequestOptions {
                timeout: Some(Duration::from_secs(30)),
                ..Default::default()
            },
            "vertex_ai",
        )
        .await
        .context("exchanging Google credentials for an access token")?;
        let token = resp
            .get("access_token")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("Google token response has no access_token"))?
            .to_string();
        let ttl = resp
            .get("expires_in")
            .and_then(Value::as_u64)
            .unwrap_or(3600);
        Ok((token, Duration::from_secs(ttl)))
    }
}

/// Process-wide access-token cache: credential -> (token, valid until).
fn token_cache() -> &'static Mutex<HashMap<String, (String, Instant)>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (String, Instant)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// An access token for `creds`, from the cache while it has more than a
/// minute left, else freshly exchanged.
pub async fn access_token(creds: &GoogleCredentials, client: &Client) -> Result<String> {
    let key = creds.cache_key();
    if let Some((token, until)) = token_cache().lock().unwrap().get(&key) {
        if *until > Instant::now() + Duration::from_secs(60) {
            return Ok(token.clone());
        }
    }
    let (token, ttl) = creds.fetch_token(client).await?;
    token_cache()
        .lock()
        .unwrap()
        .insert(key, (token.clone(), Instant::now() + ttl));
    Ok(token)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    /// OpenAI-compatible endpoint (Gemini, Llama, Mistral, ... in Model Garden).
    OpenAiCompat,
    /// Anthropic Claude via rawPredict.
    Anthropic,
}

/// Google Vertex AI provider
pub struct VertexAIProvider {
    client: &'static Client,
    project_id: String,
    location: String,
    model_id: String,
    family: Family,
    base: String,
    auth: VertexAuth,
    opts: RequestOptions,
}

impl VertexAIProvider {
    /// A provider with a static access token.
    pub fn new(
        project_id: String,
        location: String,
        model_id: String,
        access_token: String,
    ) -> Self {
        let model_id = model_id
            .strip_prefix("vertex_ai/")
            .unwrap_or(&model_id)
            .to_string();
        let family = family_of(&model_id);
        Self {
            client: http_client::get_client(),
            base: default_base(&location),
            project_id,
            location,
            model_id,
            family,
            auth: VertexAuth::StaticToken(access_token),
            opts: RequestOptions::default(),
        }
    }

    pub fn from_model_string(
        model: &str,
        project_id: String,
        location: String,
        access_token: String,
    ) -> Result<Self> {
        Ok(Self::new(
            project_id,
            location,
            model.to_string(),
            access_token,
        ))
    }

    /// Create a provider for a deployment: `vertex_project`, `vertex_location`
    /// (default `us-central1`), `vertex_credentials` / GOOGLE_APPLICATION_CREDENTIALS
    /// or a static token in `api_key`; `api_base` overrides the endpoint host.
    pub fn from_config(cfg: &ProviderConfig) -> Result<Self> {
        let model_id = crate::providers::helpers::parse_model_id(
            &cfg.model,
            &["vertex_ai/", "vertex_ai_beta/"],
        );
        let creds = cfg
            .vertex_credentials
            .as_deref()
            .filter(|c| !c.trim().is_empty())
            .map(GoogleCredentials::load)
            .transpose()?;
        let auth = match (cfg.api_key.clone().filter(|k| !k.is_empty()), creds.clone()) {
            (Some(token), _) => VertexAuth::StaticToken(token),
            (None, Some(c)) => VertexAuth::Credentials(Arc::new(c)),
            (None, None) => {
                return Err(anyhow!(
                    "Vertex AI needs vertex_credentials (service account JSON or path), GOOGLE_APPLICATION_CREDENTIALS, or an access token as api_key"
                ))
            }
        };
        let project_id = cfg
            .vertex_project
            .clone()
            .or_else(|| cfg.param_str("project_id"))
            .or_else(|| {
                creds
                    .as_ref()
                    .and_then(|c| c.project_id().map(str::to_string))
            })
            .ok_or_else(|| {
                anyhow!("vertex_project required for Vertex AI (or VERTEXAI_PROJECT)")
            })?;
        let location = cfg
            .vertex_location
            .clone()
            .or_else(|| cfg.param_str("location"))
            .unwrap_or_else(|| "us-central1".to_string());
        let base = cfg
            .api_base
            .clone()
            .filter(|b| !b.is_empty())
            .map(|b| b.trim_end_matches('/').to_string())
            .unwrap_or_else(|| default_base(&location));
        Ok(Self {
            client: http_client::get_client(),
            family: family_of(&model_id),
            project_id,
            location,
            model_id,
            base,
            auth,
            opts: RequestOptions::from_config(cfg),
        })
    }

    async fn token(&self) -> Result<String> {
        match &self.auth {
            VertexAuth::StaticToken(t) => Ok(t.clone()),
            VertexAuth::Credentials(c) => access_token(c, self.client).await,
        }
    }

    fn location_path(&self) -> String {
        format!(
            "{}/v1/projects/{}/locations/{}",
            self.base, self.project_id, self.location
        )
    }

    /// OpenAI-compatible chat URL.
    pub fn openai_chat_url(&self) -> String {
        format!(
            "{}/endpoints/openapi/chat/completions",
            self.location_path()
        )
    }

    /// Anthropic rawPredict / streamRawPredict URL.
    pub fn anthropic_url(&self, stream: bool) -> String {
        format!(
            "{}/publishers/anthropic/models/{}:{}",
            self.location_path(),
            self.model_id,
            if stream {
                "streamRawPredict"
            } else {
                "rawPredict"
            }
        )
    }

    /// Model name for the OpenAI-compatible endpoint (`google/<model>` unless
    /// the deployment already names a publisher).
    fn openai_model(&self) -> String {
        if self.model_id.contains('/') {
            self.model_id.clone()
        } else {
            format!("google/{}", self.model_id)
        }
    }

    fn anthropic_body(
        &self,
        messages: &Value,
        params: &HashMap<String, Value>,
        stream: bool,
    ) -> Result<Value> {
        let mut params = params.clone();
        params.insert("model".into(), json!(self.model_id));
        let mut body = build_anthropic_request(messages, &params, stream)?;
        if let Some(obj) = body.as_object_mut() {
            obj.remove("model");
            obj.insert("anthropic_version".into(), json!(VERTEX_ANTHROPIC_VERSION));
        }
        Ok(body)
    }

    async fn post(&self, url: String, body: &Value) -> Result<reqwest::RequestBuilder> {
        Ok(self
            .client
            .post(url)
            .bearer_auth(self.token().await?)
            .json(body))
    }
}

fn default_base(location: &str) -> String {
    if location == "global" {
        "https://aiplatform.googleapis.com".to_string()
    } else {
        format!("https://{location}-aiplatform.googleapis.com")
    }
}

fn family_of(model: &str) -> Family {
    if model.starts_with("claude") {
        Family::Anthropic
    } else {
        Family::OpenAiCompat
    }
}

#[async_trait]
impl ProviderTrait for VertexAIProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        match self.family {
            Family::Anthropic => {
                let body = self.anthropic_body(&messages, &params, false)?;
                let resp = send_json(
                    self.post(self.anthropic_url(false), &body).await?,
                    &self.opts,
                    "vertex_ai",
                )
                .await?;
                Ok(anthropic_response_to_openai(&resp, &self.model_id))
            }
            Family::OpenAiCompat => {
                let body = openai_chat_body(&self.openai_model(), messages, &params, false);
                let mut resp = send_json(
                    self.post(self.openai_chat_url(), &body).await?,
                    &self.opts,
                    "vertex_ai",
                )
                .await?;
                resp["model"] = json!(self.model_id);
                Ok(resp)
            }
        }
    }

    async fn chat_completion_stream(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Option<reqwest::Response>> {
        let (url, body) = match self.family {
            Family::Anthropic => (
                self.anthropic_url(true),
                self.anthropic_body(&messages, &params, true)?,
            ),
            Family::OpenAiCompat => (
                self.openai_chat_url(),
                openai_chat_body(&self.openai_model(), messages, &params, true),
            ),
        };
        send_checked(self.post(url, &body).await?, &self.opts, "vertex_ai", true)
            .await
            .map(Some)
    }

    fn supports_streaming(&self) -> bool {
        true
    }

    async fn embedding(&self, input: Value, params: HashMap<String, Value>) -> Result<Value> {
        if self.family == Family::Anthropic {
            return Err(
                ProviderError::Unsupported("Claude on Vertex has no embeddings".into()).into(),
            );
        }
        let texts: Vec<String> = match &input {
            Value::String(s) => vec![s.clone()],
            Value::Array(a) => a
                .iter()
                .map(|v| {
                    v.as_str()
                        .map(str::to_string)
                        .ok_or_else(|| anyhow!("Vertex embeddings take text input"))
                })
                .collect::<Result<_>>()?,
            _ => return Err(anyhow!("Vertex embeddings take text input")),
        };
        let task_type = params.get("task_type").and_then(Value::as_str);
        let instances: Vec<Value> = texts
            .iter()
            .map(|t| {
                let mut i = json!({"content": t});
                if let Some(tt) = task_type {
                    i["task_type"] = json!(tt);
                }
                i
            })
            .collect();
        let mut body = json!({"instances": instances});
        if let Some(d) = params.get("dimensions").filter(|v| !v.is_null()) {
            body["parameters"] = json!({"outputDimensionality": d});
        }
        let url = format!(
            "{}/publishers/google/models/{}:predict",
            self.location_path(),
            self.model_id
        );
        let resp = send_json(self.post(url, &body).await?, &self.opts, "vertex_ai").await?;
        let mut tokens = 0u64;
        let data: Vec<Value> = resp
            .get("predictions")
            .and_then(Value::as_array)
            .map(|ps| {
                ps.iter()
                    .enumerate()
                    .map(|(i, p)| {
                        tokens += p
                            .pointer("/embeddings/statistics/token_count")
                            .and_then(Value::as_f64)
                            .unwrap_or(0.0) as u64;
                        json!({
                            "object": "embedding",
                            "index": i,
                            "embedding": p.pointer("/embeddings/values").cloned().unwrap_or(json!([])),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(json!({
            "object": "list",
            "data": data,
            "model": self.model_id,
            "usage": {"prompt_tokens": tokens, "total_tokens": tokens}
        }))
    }

    async fn list_models(&self) -> Result<Value> {
        Ok(
            json!({"object": "list", "data": [{"id": self.model_id, "object": "model", "owned_by": "vertex_ai"}]}),
        )
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": self.model_id,
            "provider": "vertex_ai",
            "project": self.project_id,
            "location": self.location,
            "supports_streaming": true,
        })
    }

    fn get_provider_name(&self) -> &str {
        "vertex_ai"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        let p = VertexAIProvider::new(
            "proj".into(),
            "us-east5".into(),
            "vertex_ai/claude-sonnet-4@20250514".into(),
            "t".into(),
        );
        assert_eq!(
            p.anthropic_url(false),
            "https://us-east5-aiplatform.googleapis.com/v1/projects/proj/locations/us-east5/publishers/anthropic/models/claude-sonnet-4@20250514:rawPredict"
        );
        let g = VertexAIProvider::new(
            "proj".into(),
            "global".into(),
            "gemini-2.5-flash".into(),
            "t".into(),
        );
        assert_eq!(
            g.openai_chat_url(),
            "https://aiplatform.googleapis.com/v1/projects/proj/locations/global/endpoints/openapi/chat/completions"
        );
        assert_eq!(g.openai_model(), "google/gemini-2.5-flash");
    }

    #[test]
    fn credential_parsing() {
        let sa = GoogleCredentials::load(
            r#"{"type":"service_account","client_email":"a@b.iam.gserviceaccount.com","private_key":"k","project_id":"p"}"#,
        )
        .unwrap();
        assert!(
            matches!(&sa, GoogleCredentials::ServiceAccount { token_uri, .. } if token_uri == GOOGLE_TOKEN_URI)
        );
        assert_eq!(sa.project_id(), Some("p"));
        assert!(GoogleCredentials::load(r#"{"type":"external_account"}"#).is_err());
        assert!(GoogleCredentials::load("/nonexistent/path.json").is_err());
    }

    #[test]
    fn anthropic_body_for_vertex() {
        let p = VertexAIProvider::new(
            "p".into(),
            "us-east5".into(),
            "claude-3-5-haiku@20241022".into(),
            "t".into(),
        );
        let body = p
            .anthropic_body(
                &json!([{"role": "user", "content": "hi"}]),
                &HashMap::new(),
                false,
            )
            .unwrap();
        assert_eq!(body["anthropic_version"], VERTEX_ANTHROPIC_VERSION);
        assert!(body.get("model").is_none());
        assert!(body.get("max_tokens").is_some());
    }
}
