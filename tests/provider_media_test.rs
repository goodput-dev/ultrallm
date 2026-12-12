#![cfg(feature = "server")]
//! Images and audio through the real proxy: `/v1/images/generations`,
//! `/v1/audio/speech`, `/v1/audio/transcriptions` and `/v1/audio/translations`
//! are routed to the deployment's provider (OpenAI, Azure, OpenAI-compatible)
//! and checked against wiremock mocks of each wire format.

mod common;

use common::*;
use serde_json::json;
use wiremock::matchers::{body_partial_json, header, method, path, query_param};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

/// Multipart body checks: every `needle` must appear in the raw body.
struct BodyContains(Vec<Vec<u8>>);

impl wiremock::Match for BodyContains {
    fn matches(&self, req: &Request) -> bool {
        self.0
            .iter()
            .all(|n| req.body.windows(n.len()).any(|w| w == n.as_slice()))
    }
}

fn form_field(name: &str, value: &str) -> Vec<u8> {
    format!("name=\"{name}\"\r\n\r\n{value}\r\n").into_bytes()
}

async fn multipart(proxy: &Proxy, path: &str, form: reqwest::multipart::Form) -> reqwest::Response {
    proxy
        .client
        .post(format!("{}{}", proxy.base, path))
        .bearer_auth(&proxy.master_key)
        .multipart(form)
        .send()
        .await
        .unwrap()
}

#[tokio::test]
async fn images_openai_and_azure() {
    let upstream = MockServer::start().await;
    let key = random_secret("sk");
    let azure_key = random_secret("az");
    Mock::given(method("POST"))
        .and(path("/v1/images/generations"))
        .and(header("authorization", format!("Bearer {key}").as_str()))
        .and(body_partial_json(json!({
            "model": "gpt-image-1", "prompt": "a red fox", "size": "1024x1536",
            "quality": "high", "moderation": "low", "n": 1
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "created": 1700000000, "data": [{"b64_json": "aGVsbG8="}],
            "usage": {"input_tokens": 10, "output_tokens": 100, "total_tokens": 110}
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path("/openai/deployments/dalle-prod/images/generations"))
        .and(query_param("api-version", "2024-10-21"))
        .and(header("api-key", azure_key.as_str()))
        .and(body_partial_json(json!({"model": "dalle-prod", "prompt": "a blue fox", "style": "vivid"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "created": 1700000001, "data": [{"url": "https://example.invalid/fox.png", "revised_prompt": "A blue fox"}]
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/images/generations"))
        .and(body_partial_json(json!({"prompt": "forbidden"})))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({"error": {
            "message": "Your request was rejected as a result of our safety system.",
            "type": "invalid_request_error", "param": null, "code": "content_policy_violation"
        }})))
        .expect(1)
        .mount(&upstream)
        .await;

    let proxy = Proxy::start(vec![
        deployment(
            "image",
            json!({"model": "openai/gpt-image-1", "api_key": key, "api_base": format!("{}/v1", upstream.uri())}),
        ),
        deployment(
            "azure-image",
            json!({"model": "azure/dalle-prod", "api_key": azure_key, "api_base": upstream.uri(), "api_version": "2024-10-21"}),
        ),
    ])
    .await;

    let (status, body) = proxy
        .post_json(
            "/v1/images/generations",
            &json!({"model": "image", "prompt": "a red fox", "size": "1024x1536", "quality": "high",
                    "moderation": "low", "n": 1, "metadata": {"team": "x"}}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["data"][0]["b64_json"], "aGVsbG8=");
    assert_eq!(body["usage"]["total_tokens"], 110);
    let sent = received_bodies(&upstream).await;
    assert!(
        sent[0].get("metadata").is_none(),
        "proxy-only keys stay in the proxy"
    );

    let (status, body) = proxy
        .post_json(
            "/v1/images/generations",
            &json!({"model": "azure-image", "prompt": "a blue fox", "style": "vivid"}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["data"][0]["revised_prompt"], "A blue fox");

    let (status, body) = proxy
        .post_json(
            "/v1/images/generations",
            &json!({"model": "image", "prompt": "forbidden"}),
        )
        .await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["error"]["code"], "content_policy_violation");

    let (status, _) = proxy
        .post_json(
            "/v1/images/generations",
            &json!({"model": "nope", "prompt": "x"}),
        )
        .await;
    assert_eq!(status, 400);
}

#[tokio::test]
async fn speech_returns_upstream_audio() {
    let upstream = MockServer::start().await;
    let key = random_secret("sk");
    let audio: Vec<u8> = (0u8..=255).cycle().take(4096).collect();
    Mock::given(method("POST"))
        .and(path("/v1/audio/speech"))
        .and(header("authorization", format!("Bearer {key}").as_str()))
        .and(body_partial_json(json!({
            "model": "gpt-4o-mini-tts", "input": "Hello there", "voice": "coral",
            "response_format": "opus", "instructions": "Cheerful"
        })))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "audio/opus")
                .set_body_bytes(audio.clone()),
        )
        .expect(1)
        .mount(&upstream)
        .await;
    let proxy = Proxy::start(vec![deployment(
        "tts",
        json!({"model": "openai/gpt-4o-mini-tts", "api_key": key, "api_base": format!("{}/v1", upstream.uri())}),
    )])
    .await;
    let resp = proxy
        .post(
            "/v1/audio/speech",
            &json!({"model": "tts", "input": "Hello there", "voice": "coral",
                    "response_format": "opus", "instructions": "Cheerful"}),
        )
        .await;
    assert_eq!(resp.status().as_u16(), 200);
    assert_eq!(resp.headers()["content-type"], "audio/opus");
    assert_eq!(resp.bytes().await.unwrap().to_vec(), audio);
}

#[tokio::test]
async fn transcriptions_and_translations_multipart() {
    let upstream = MockServer::start().await;
    let key = random_secret("sk");
    let groq_key = random_secret("gsk");
    let azure_key = random_secret("az");
    let audio = b"RIFF\x24\x00\x00\x00WAVEfmt fake-audio-bytes".to_vec();

    // OpenAI: text response passes through as text/plain.
    Mock::given(method("POST"))
        .and(path("/v1/audio/transcriptions"))
        .and(header("authorization", format!("Bearer {key}").as_str()))
        .and(BodyContains(vec![
            b"filename=\"clip.wav\"".to_vec(),
            audio.clone(),
            form_field("model", "whisper-1"),
            form_field("language", "en"),
            form_field("response_format", "text"),
        ]))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/plain; charset=utf-8")
                .set_body_string("hello world\n"),
        )
        .expect(1)
        .mount(&upstream)
        .await;
    // Groq (OpenAI-compatible): JSON response.
    Mock::given(method("POST"))
        .and(path("/openai/v1/audio/transcriptions"))
        .and(header(
            "authorization",
            format!("Bearer {groq_key}").as_str(),
        ))
        .and(BodyContains(vec![
            form_field("model", "whisper-large-v3"),
            audio.clone(),
        ]))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"text": "hola"})))
        .expect(1)
        .mount(&upstream)
        .await;
    // Azure translations.
    Mock::given(method("POST"))
        .and(path("/openai/deployments/whisper-prod/audio/translations"))
        .and(header("api-key", azure_key.as_str()))
        .and(BodyContains(vec![
            form_field("model", "whisper-prod"),
            audio.clone(),
        ]))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"text": "hello"})))
        .expect(1)
        .mount(&upstream)
        .await;

    let proxy = Proxy::start(vec![
        deployment(
            "whisper",
            json!({"model": "openai/whisper-1", "api_key": key, "api_base": format!("{}/v1", upstream.uri())}),
        ),
        deployment(
            "groq-whisper",
            json!({"model": "groq/whisper-large-v3", "api_key": groq_key, "api_base": format!("{}/openai/v1", upstream.uri())}),
        ),
        deployment(
            "azure-whisper",
            json!({"model": "azure/whisper-prod", "api_key": azure_key, "api_base": upstream.uri()}),
        ),
    ])
    .await;

    let file = || {
        reqwest::multipart::Part::bytes(audio.clone())
            .file_name("clip.wav")
            .mime_str("audio/wav")
            .unwrap()
    };
    let resp = multipart(
        &proxy,
        "/v1/audio/transcriptions",
        reqwest::multipart::Form::new()
            .part("file", file())
            .text("model", "whisper")
            .text("language", "en")
            .text("response_format", "text"),
    )
    .await;
    assert_eq!(resp.status().as_u16(), 200);
    assert!(resp.headers()["content-type"]
        .to_str()
        .unwrap()
        .starts_with("text/plain"));
    assert_eq!(resp.text().await.unwrap(), "hello world\n");

    let resp = multipart(
        &proxy,
        "/v1/audio/transcriptions",
        reqwest::multipart::Form::new()
            .part("file", file())
            .text("model", "groq-whisper"),
    )
    .await;
    assert_eq!(resp.status().as_u16(), 200);
    assert_eq!(
        resp.json::<serde_json::Value>().await.unwrap()["text"],
        "hola"
    );

    let resp = multipart(
        &proxy,
        "/v1/audio/translations",
        reqwest::multipart::Form::new()
            .part("file", file())
            .text("model", "azure-whisper"),
    )
    .await;
    assert_eq!(resp.status().as_u16(), 200);
    assert_eq!(
        resp.json::<serde_json::Value>().await.unwrap()["text"],
        "hello"
    );

    // Missing file is a 400 before any upstream call.
    let resp = multipart(
        &proxy,
        "/v1/audio/transcriptions",
        reqwest::multipart::Form::new().text("model", "whisper"),
    )
    .await;
    assert_eq!(resp.status().as_u16(), 400);
}
