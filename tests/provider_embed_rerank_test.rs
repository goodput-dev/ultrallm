#![cfg(feature = "server")]
//! Embeddings and rerank through the real proxy against wiremock mocks of
//! Voyage, Jina, Together, Cohere and OpenAI: parameter passthrough, request
//! shape, response normalisation, the `/rerank` and `/v2/rerank` aliases and
//! upstream error statuses.

mod common;

use common::*;
use serde_json::json;
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn voyage_embeddings_and_rerank() {
    let upstream = MockServer::start().await;
    let key = random_secret("pa");
    let auth = format!("Bearer {key}");
    Mock::given(method("POST"))
        .and(path("/v1/embeddings"))
        .and(header("authorization", auth.as_str()))
        .and(body_partial_json(json!({
            "model": "voyage-3.5", "input": ["a", "b"], "input_type": "query", "output_dimension": 256
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "object": "list",
            "data": [{"object": "embedding", "embedding": [0.1], "index": 0},
                     {"object": "embedding", "embedding": [0.2], "index": 1}],
            "model": "voyage-3.5", "usage": {"total_tokens": 2}
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/rerank"))
        .and(header("authorization", auth.as_str()))
        .and(body_partial_json(json!({
            "model": "rerank-2.5", "query": "capital of France",
            "documents": ["Paris is the capital.", "Berlin is in Germany."],
            "top_k": 1, "return_documents": true
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "object": "list",
            "data": [{"relevance_score": 0.93, "index": 0, "document": "Paris is the capital."}],
            "model": "rerank-2.5", "usage": {"total_tokens": 20}
        })))
        .expect(1)
        .mount(&upstream)
        .await;

    let base = format!("{}/v1", upstream.uri());
    let proxy = Proxy::start(vec![
        deployment(
            "voyage-embed",
            json!({"model": "voyage/voyage-3.5", "api_key": key, "api_base": base}),
        ),
        deployment(
            "voyage-rerank",
            json!({"model": "voyage/rerank-2.5", "api_key": key, "api_base": base}),
        ),
    ])
    .await;

    let (status, body) = proxy
        .post_json(
            "/v1/embeddings",
            &json!({"model": "voyage-embed", "input": ["a", "b"], "input_type": "query",
                    "dimensions": 256, "metadata": {"x": 1}}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["data"][1]["embedding"], json!([0.2]));
    let sent = received_bodies(&upstream).await;
    assert!(sent[0].get("metadata").is_none());
    assert!(sent[0].get("dimensions").is_none());

    let (status, body) = proxy
        .post_json(
            "/v1/rerank",
            &json!({"model": "voyage-rerank", "query": "capital of France",
                    "documents": ["Paris is the capital.", {"text": "Berlin is in Germany."}],
                    "top_n": 1, "return_documents": true}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["results"][0]["index"], 0);
    assert_eq!(body["results"][0]["relevance_score"], 0.93);
    assert_eq!(
        body["results"][0]["document"]["text"],
        "Paris is the capital."
    );
    assert_eq!(body["meta"]["billed_units"]["total_tokens"], 20);
}

#[tokio::test]
async fn jina_together_cohere_rerank_and_aliases() {
    let upstream = MockServer::start().await;
    let jina_key = random_secret("jina");
    let together_key = random_secret("tg");
    let cohere_key = random_secret("co");
    Mock::given(method("POST"))
        .and(path("/jina/v1/rerank"))
        .and(header(
            "authorization",
            format!("Bearer {jina_key}").as_str(),
        ))
        .and(body_partial_json(json!({
            "model": "jina-reranker-v2-base-multilingual", "query": "q",
            "documents": ["d0", "d1"], "top_n": 2
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "model": "jina-reranker-v2-base-multilingual", "usage": {"total_tokens": 8},
            "results": [{"index": 1, "relevance_score": 0.8, "document": {"text": "d1"}},
                        {"index": 0, "relevance_score": 0.1, "document": {"text": "d0"}}]
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path("/together/v1/rerank"))
        .and(header(
            "authorization",
            format!("Bearer {together_key}").as_str(),
        ))
        .and(body_partial_json(json!({
            "model": "Salesforce/Llama-Rank-V1", "query": "q",
            "documents": [{"title": "t0", "text": "d0"}], "rank_fields": ["title", "text"]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "rr-1", "object": "rerank", "model": "Salesforce/Llama-Rank-V1",
            "results": [{"index": 0, "relevance_score": 0.5, "document": null}],
            "usage": {"total_tokens": 5}
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path("/v2/rerank"))
        .and(header(
            "authorization",
            format!("Bearer {cohere_key}").as_str(),
        ))
        .respond_with(ResponseTemplate::new(429).set_body_json(json!({"message": "rate limited"})))
        .expect(1..) // the router retries 429s
        .mount(&upstream)
        .await;

    let proxy = Proxy::start(vec![
        deployment(
            "jina",
            json!({"model": "jina_ai/jina-reranker-v2-base-multilingual", "api_key": jina_key,
                   "api_base": format!("{}/jina/v1", upstream.uri())}),
        ),
        deployment(
            "together",
            json!({"model": "together_ai/Salesforce/Llama-Rank-V1", "api_key": together_key,
                   "api_base": format!("{}/together/v1", upstream.uri())}),
        ),
        deployment(
            "cohere",
            json!({"model": "cohere/rerank-v3.5", "api_key": cohere_key, "api_base": upstream.uri()}),
        ),
    ])
    .await;

    let (status, body) = proxy
        .post_json(
            "/v1/rerank",
            &json!({"model": "jina", "query": "q", "documents": ["d0", "d1"], "top_n": 2}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["results"][0]["index"], 1);
    assert_eq!(body["results"][0]["document"]["text"], "d1");

    // /rerank alias, object documents and rank_fields passthrough.
    let (status, body) = proxy
        .post_json(
            "/rerank",
            &json!({"model": "together", "query": "q", "documents": [{"title": "t0", "text": "d0"}],
                    "rank_fields": ["title", "text"]}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["id"], "rr-1");
    assert_eq!(body["results"][0]["relevance_score"], 0.5);

    // /v2/rerank alias; the upstream 429 stays a 429.
    let (status, body) = proxy
        .post_json(
            "/v2/rerank",
            &json!({"model": "cohere", "query": "q", "documents": ["d0"]}),
        )
        .await;
    assert_eq!(status, 429, "{body}");
    assert_eq!(body["error"]["type"], "rate_limit_error", "{body}");
}

#[tokio::test]
async fn openai_embeddings_forward_user_and_keep_error_status() {
    let upstream = MockServer::start().await;
    let key = random_secret("sk");
    Mock::given(method("POST"))
        .and(path("/v1/embeddings"))
        .and(body_partial_json(json!({
            "model": "text-embedding-3-small", "input": "hi", "user": "end-user-1",
            "encoding_format": "float", "dimensions": 64
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "object": "list", "data": [{"object": "embedding", "embedding": [0.5], "index": 0}],
            "model": "text-embedding-3-small", "usage": {"prompt_tokens": 1, "total_tokens": 1}
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/embeddings"))
        .and(body_partial_json(json!({"input": "too long"})))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({"error": {
            "message": "This model's maximum context length is 8192 tokens, however you requested 9000 tokens.",
            "type": "invalid_request_error", "param": null, "code": "context_length_exceeded"
        }})))
        .expect(1)
        .mount(&upstream)
        .await;
    let proxy = Proxy::start(vec![deployment(
        "embed",
        json!({"model": "openai/text-embedding-3-small", "api_key": key, "api_base": format!("{}/v1", upstream.uri())}),
    )])
    .await;
    let (status, body) = proxy
        .post_json(
            "/v1/embeddings",
            &json!({"model": "embed", "input": "hi", "user": "end-user-1", "encoding_format": "float", "dimensions": 64}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = proxy
        .post_json(
            "/v1/embeddings",
            &json!({"model": "embed", "input": "too long"}),
        )
        .await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["error"]["code"], "context_length_exceeded");
}
