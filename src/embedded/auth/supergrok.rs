//! SuperGrok (xAI subscription) sign-in preset over auth.x.ai. Endpoint
//! constants live in [`crate::providers::supergrok::oauth`].

pub use crate::providers::supergrok::oauth::*;

use super::oauth::OAuthClient;

impl OAuthClient {
    /// SuperGrok sign-in client (OIDC authorization code + PKCE, `nonce` sent,
    /// loopback redirect `http://127.0.0.1:56121/callback`).
    pub fn supergrok(client_id: impl Into<String>) -> Self {
        let mut c = OAuthClient::new(XAI_AUTHORIZE_URL, XAI_TOKEN_URL, client_id)
            .with_scopes(XAI_SCOPES.iter().copied())
            .with_redirect(
                XAI_REDIRECT_HOST,
                XAI_REDIRECT_PORTS.to_vec(),
                XAI_REDIRECT_PATH,
            );
        c.send_nonce = true;
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset() {
        let c = OAuthClient::supergrok("cid");
        let url = c
            .authorize_url_for("http://127.0.0.1:56121/callback", "ch", "st", Some("n"))
            .unwrap();
        let q: std::collections::HashMap<String, String> = url::Url::parse(&url)
            .unwrap()
            .query_pairs()
            .into_owned()
            .collect();
        assert!(url.starts_with("https://auth.x.ai/oauth2/authorize?"));
        assert_eq!(
            q["scope"],
            "openid profile email offline_access grok-cli:access api:access"
        );
        assert_eq!(q["nonce"], "n");
        assert_eq!(c.token_url, "https://auth.x.ai/oauth2/token");
    }
}
