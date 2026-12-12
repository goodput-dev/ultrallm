#![cfg(feature = "server")]
//! Vertex AI through the real proxy against wiremock: service-account JWT
//! exchange at the key's `token_uri`, the cached access token on every call,
//! Gemini via the OpenAI-compatible endpoint, Claude via rawPredict /
//! streamRawPredict, and text embeddings via `:predict`.
//!
//! The RSA key is generated per run with the `openssl` CLI; no key material
//! is stored in the repository.

mod common;

use common::*;
use serde_json::{json, Value};
use std::process::Command;
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

/// A fresh RSA key pair as (private PKCS#8 PEM, public PEM).
fn rsa_keypair() -> (String, String) {
    let dir = std::env::temp_dir().join(format!("ultrallm-vertex-{}", random_secret("k")));
    std::fs::create_dir_all(&dir).unwrap();
    let key = dir.join("key.pem");
    let status = Command::new("openssl")
        .args([
            "genpkey",
            "-algorithm",
            "RSA",
            "-pkeyopt",
            "rsa_keygen_bits:2048",
            "-out",
        ])
        .arg(&key)
        .status()
        .expect("openssl CLI is needed for this test");
    assert!(status.success());
    let public = Command::new("openssl")
        .args(["pkey", "-pubout", "-in"])
        .arg(&key)
        .output()
        .unwrap();
    assert!(public.status.success());
    let private = std::fs::read_to_string(&key).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    (private, String::from_utf8(public.stdout).unwrap())
}

/// Checks the token request is a JWT-bearer grant whose assertion is signed by
/// the service account's key and carries the right claims.
struct JwtGrant {
    public_pem: String,
    client_email: String,
    token_uri: String,
}

impl wiremock::Match for JwtGrant {
    fn matches(&self, req: &Request) -> bool {
        let form: Vec<(String, String)> = url::form_urlencoded::parse(&req.body)
            .into_owned()
            .collect();
        let get = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        if get("grant_type").as_deref() != Some("urn:ietf:params:oauth:grant-type:jwt-bearer") {
            return false;
        }
        let Some(assertion) = get("assertion") else {
            return false;
        };
        let key = jsonwebtoken::DecodingKey::from_rsa_pem(self.public_pem.as_bytes()).unwrap();
        let mut validation = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::RS256);
        validation.set_audience(&[self.token_uri.as_str()]);
        validation.set_issuer(&[self.client_email.as_str()]);
        match jsonwebtoken::decode::<Value>(&assertion, &key, &validation) {
            Ok(data) => data.claims["scope"] == "https://www.googleapis.com/auth/cloud-platform",
            Err(_) => false,
        }
    }
}

fn chat(model: &str, stream: bool) -> Value {
    json!({"model": model, "stream": stream, "max_tokens": 32, "messages": [
        {"role": "system", "content": "Be brief."},
        {"role": "user", "content": "Hi"}
    ]})
}

#[tokio::test]
async fn vertex_service_account_gemini_claude_embeddings() {
    let upstream = MockServer::start().await;
    let (private_pem, public_pem) = rsa_keypair();
    let client_email = format!(
        "{}@proj-a.iam.gserviceaccount.com",
        random_secret("sa").to_lowercase()
    );
    let token_uri = format!("{}/token", upstream.uri());
    let access_token = random_secret("ya29");
    let sa = json!({
        "type": "service_account",
        "project_id": "proj-a",
        "private_key_id": "k1",
        "private_key": private_pem,
        "client_email": client_email,
        "token_uri": token_uri,
    });

    // One token exchange for every call below (the token is cached).
    Mock::given(method("POST"))
        .and(path("/token"))
        .and(JwtGrant {
            public_pem,
            client_email: client_email.clone(),
            token_uri: token_uri.clone(),
        })
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": access_token, "expires_in": 3599, "token_type": "Bearer"
        })))
        .expect(1)
        .mount(&upstream)
        .await;

    let bearer = format!("Bearer {access_token}");
    let base = "/v1/projects/proj-a/locations";

    // Gemini: OpenAI-compatible endpoint, model `google/<model>`.
    Mock::given(method("POST"))
        .and(path(format!(
            "{base}/us-central1/endpoints/openapi/chat/completions"
        )))
        .and(header("authorization", bearer.as_str()))
        .and(body_partial_json(
            json!({"model": "google/gemini-2.5-flash", "stream": false}),
        ))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(openai_chat_response(
                "google/gemini-2.5-flash",
                "Hello from Gemini",
            )),
        )
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path(format!(
            "{base}/us-central1/endpoints/openapi/chat/completions"
        )))
        .and(header("authorization", bearer.as_str()))
        .and(body_partial_json(
            json!({"model": "google/gemini-2.5-flash", "stream": true}),
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(openai_sse("google/gemini-2.5-flash", &["Gem", "ini"])),
        )
        .expect(1)
        .mount(&upstream)
        .await;

    // Claude: Anthropic body with anthropic_version, no model field.
    let claude_path =
        format!("{base}/us-east5/publishers/anthropic/models/claude-sonnet-4-5@20250929");
    Mock::given(method("POST"))
        .and(path(format!("{claude_path}:rawPredict")))
        .and(header("authorization", bearer.as_str()))
        .and(body_partial_json(json!({
            "anthropic_version": "vertex-2023-10-16",
            "system": "Be brief.",
            "max_tokens": 32,
            "messages": [{"role": "user", "content": [{"type": "text", "text": "Hi"}]}]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "msg_v1", "type": "message", "role": "assistant",
            "model": "claude-sonnet-4-5@20250929",
            "content": [{"type": "text", "text": "Hello from Claude"}],
            "stop_reason": "end_turn",
            "usage": {"input_tokens": 9, "output_tokens": 4}
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    let claude_sse = [
        ("message_start", json!({"type": "message_start", "message": {"id": "msg_v2", "type": "message", "role": "assistant", "model": "claude-sonnet-4-5@20250929", "content": [], "usage": {"input_tokens": 9, "output_tokens": 1}}})),
        ("content_block_start", json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}})),
        ("content_block_delta", json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "Clau"}})),
        ("content_block_delta", json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "de"}})),
        ("content_block_stop", json!({"type": "content_block_stop", "index": 0})),
        ("message_delta", json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 3}})),
        ("message_stop", json!({"type": "message_stop"})),
    ]
    .iter()
    .map(|(e, d)| format!("event: {e}\ndata: {d}\n\n"))
    .collect::<String>();
    Mock::given(method("POST"))
        .and(path(format!("{claude_path}:streamRawPredict")))
        .and(header("authorization", bearer.as_str()))
        .and(body_partial_json(
            json!({"anthropic_version": "vertex-2023-10-16", "stream": true}),
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(claude_sse),
        )
        .expect(1)
        .mount(&upstream)
        .await;

    // Embeddings: :predict with instances / outputDimensionality.
    Mock::given(method("POST"))
        .and(path(format!(
            "{base}/us-central1/publishers/google/models/text-embedding-005:predict"
        )))
        .and(header("authorization", bearer.as_str()))
        .and(body_partial_json(json!({
            "instances": [{"content": "a"}, {"content": "b"}],
            "parameters": {"outputDimensionality": 2}
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "predictions": [
                {"embeddings": {"values": [0.1, 0.2], "statistics": {"token_count": 1}}},
                {"embeddings": {"values": [0.3, 0.4], "statistics": {"token_count": 2}}}
            ]
        })))
        .expect(1)
        .mount(&upstream)
        .await;

    let creds = sa.to_string();
    let proxy = Proxy::start(vec![
        deployment(
            "gemini",
            json!({"model": "vertex_ai/gemini-2.5-flash", "vertex_credentials": creds,
                   "vertex_location": "us-central1", "api_base": upstream.uri()}),
        ),
        deployment(
            "claude",
            json!({"model": "vertex_ai/claude-sonnet-4-5@20250929", "vertex_credentials": creds,
                   "vertex_project": "proj-a", "vertex_location": "us-east5", "api_base": upstream.uri()}),
        ),
        deployment(
            "embed",
            json!({"model": "vertex_ai/text-embedding-005", "vertex_credentials": sa,
                   "api_base": upstream.uri()}),
        ),
    ])
    .await;

    let (status, body) = proxy
        .post_json("/v1/chat/completions", &chat("gemini", false))
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body["choices"][0]["message"]["content"],
        "Hello from Gemini"
    );

    let resp = proxy
        .post("/v1/chat/completions", &chat("gemini", true))
        .await;
    assert_eq!(resp.status().as_u16(), 200);
    assert_eq!(sse_text(&resp.text().await.unwrap()), "Gemini");

    let (status, body) = proxy
        .post_json("/v1/chat/completions", &chat("claude", false))
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body["choices"][0]["message"]["content"],
        "Hello from Claude"
    );
    assert_eq!(body["choices"][0]["finish_reason"], "stop");
    assert_eq!(body["usage"]["prompt_tokens"], 9);

    let resp = proxy
        .post("/v1/chat/completions", &chat("claude", true))
        .await;
    assert_eq!(resp.status().as_u16(), 200);
    let text = resp.text().await.unwrap();
    assert_eq!(sse_text(&text), "Claude", "{text}");
    assert!(text.contains("\"finish_reason\":\"stop\""), "{text}");

    let (status, body) = proxy
        .post_json(
            "/v1/embeddings",
            &json!({"model": "embed", "input": ["a", "b"], "dimensions": 2}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["data"][1]["embedding"], json!([0.3, 0.4]));
    assert_eq!(body["usage"]["prompt_tokens"], 3);
}

#[tokio::test]
async fn vertex_static_token_and_upstream_error() {
    let upstream = MockServer::start().await;
    let token = random_secret("ya29");
    Mock::given(method("POST"))
        .and(path("/v1/projects/proj-b/locations/europe-west4/endpoints/openapi/chat/completions"))
        .and(header("authorization", format!("Bearer {token}").as_str()))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!([{"error": {
            "code": 400,
            "message": "The input token count (2000000) exceeds the maximum number of tokens allowed (1048576).",
            "status": "INVALID_ARGUMENT"
        }}])))
        .expect(1)
        .mount(&upstream)
        .await;
    let proxy = Proxy::start(vec![deployment(
        "gemini",
        json!({"model": "vertex_ai/gemini-2.5-pro", "api_key": token, "vertex_project": "proj-b",
               "vertex_location": "europe-west4", "api_base": upstream.uri()}),
    )])
    .await;
    let (status, body) = proxy
        .post_json("/v1/chat/completions", &chat("gemini", false))
        .await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["error"]["code"], "context_length_exceeded", "{body}");
}
