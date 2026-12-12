//! ChatGPT (OpenAI account) sign-in specifics: the auth.openai.com endpoints,
//! the loopback redirect the Codex client registration allows, and reading the
//! ChatGPT account/plan claims from the id_token.

use serde_json::Value;

use super::oauth::OAuthClient;

pub const OPENAI_AUTHORIZE_URL: &str = "https://auth.openai.com/oauth/authorize";
pub const OPENAI_TOKEN_URL: &str = "https://auth.openai.com/oauth/token";

/// Client id of OpenAI's Codex CLI OAuth registration (from openai/codex,
/// Apache-2.0; Zed's `openai_subscribed` reuses it).
///
/// **Belongs to OpenAI.** Whether a third-party app may sign users in with it
/// needs legal/ToS review. It is never used implicitly: pass it (or a client
/// id OpenAI registered for you) to [`OAuthClient::chatgpt`].
pub const OPENAI_CODEX_CLIENT_ID: &str = "app_EMoamEEZ73f0CkXaXp7hrann";

/// Scopes for ChatGPT subscription access. Codex additionally requests
/// `api.connectors.read api.connectors.invoke`; they are omitted to keep the
/// access token small.
pub const CHATGPT_SCOPES: &[&str] = &["openid", "profile", "email", "offline_access"];

/// The Codex registration only accepts these loopback redirects
/// (`http://localhost:1455/auth/callback`, fallback port 1457).
pub const CHATGPT_REDIRECT_HOST: &str = "localhost";
pub const CHATGPT_REDIRECT_PORTS: &[u16] = &[1455, 1457];
pub const CHATGPT_REDIRECT_PATH: &str = "/auth/callback";

impl OAuthClient {
    /// ChatGPT-subscription sign-in client. `originator` identifies the calling
    /// app to OpenAI (Codex sends `codex_cli_rs`, Zed sends `zed`).
    pub fn chatgpt(client_id: impl Into<String>, originator: &str) -> Self {
        OAuthClient::new(OPENAI_AUTHORIZE_URL, OPENAI_TOKEN_URL, client_id)
            .with_scopes(CHATGPT_SCOPES.iter().copied())
            .with_redirect(
                CHATGPT_REDIRECT_HOST,
                CHATGPT_REDIRECT_PORTS.to_vec(),
                CHATGPT_REDIRECT_PATH,
            )
            .with_authorize_param("id_token_add_organizations", "true")
            .with_authorize_param("codex_cli_simplified_flow", "true")
            .with_authorize_param("originator", originator)
    }
}

/// ChatGPT-specific claims from an OpenAI id_token / access token.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatGptClaims {
    /// Sent as the `chatgpt-account-id` header to the Codex backend.
    pub account_id: Option<String>,
    /// `free`, `plus`, `pro`, `team`, `business`, `enterprise`, `edu`, ...
    pub plan_type: Option<String>,
    pub user_id: Option<String>,
}

impl ChatGptClaims {
    /// Extract from a decoded claims object; `None` when it carries no ChatGPT
    /// claims at all (i.e. it is not an OpenAI token).
    pub fn from_claims(claims: &Value) -> Option<Self> {
        let auth = claims.get("https://api.openai.com/auth");
        let pick = |key: &str| {
            auth.and_then(|a| a.get(key))
                .or_else(|| claims.get(key))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        let out = Self {
            account_id: pick("chatgpt_account_id"),
            plan_type: pick("chatgpt_plan_type"),
            user_id: pick("chatgpt_user_id").or_else(|| {
                auth.and_then(|a| a.get("user_id"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
            }),
        };
        (out != Self::default()).then_some(out)
    }

    /// Decode (without verification) and extract from a JWT.
    pub fn from_jwt(jwt: &str) -> Option<Self> {
        super::token::decode_jwt_claims_unverified(jwt).and_then(|c| Self::from_claims(&c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn preset_authorize_url() {
        let c = OAuthClient::chatgpt("my-client", "deputyos");
        let url = c
            .authorize_url_for("http://localhost:1455/auth/callback", "chal", "st", None)
            .unwrap();
        let q: std::collections::HashMap<String, String> = url::Url::parse(&url)
            .unwrap()
            .query_pairs()
            .into_owned()
            .collect();
        assert!(url.starts_with(OPENAI_AUTHORIZE_URL));
        assert_eq!(q["client_id"], "my-client");
        assert_eq!(q["scope"], "openid profile email offline_access");
        assert_eq!(q["originator"], "deputyos");
        assert_eq!(q["codex_cli_simplified_flow"], "true");
        assert_eq!(c.redirect_ports, vec![1455, 1457]);
    }

    #[test]
    fn claims() {
        let c = ChatGptClaims::from_claims(&json!({
            "https://api.openai.com/auth": {"chatgpt_account_id": "a", "chatgpt_plan_type": "pro"}
        }))
        .unwrap();
        assert_eq!(c.account_id.as_deref(), Some("a"));
        assert_eq!(c.plan_type.as_deref(), Some("pro"));
        assert_eq!(
            ChatGptClaims::from_claims(&json!({"chatgpt_account_id": "top"}))
                .unwrap()
                .account_id
                .as_deref(),
            Some("top")
        );
        assert!(ChatGptClaims::from_claims(&json!({"sub": "x"})).is_none());
        let jwt = super::super::token::fake_jwt(&json!({"chatgpt_account_id": "j"}));
        assert_eq!(
            ChatGptClaims::from_jwt(&jwt).unwrap().account_id.as_deref(),
            Some("j")
        );
    }
}
