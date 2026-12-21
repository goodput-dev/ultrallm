#![cfg(feature = "server")]
//! Request tags through the real HTTP path, against simllm: body `tags`,
//! `metadata.tags`, the `x-litellm-tags` / `x-ultrallm-tags` headers, `&`/`!`
//! operators and the `default` pool, on chat (plain and streamed) and `/v1/messages`.

mod common;

use common::*;
use serde_json::{json, Value};

fn tagged(sim: &Simllm, upstream: &str, tags: &[&str]) -> ultrallm::proxy::config::ModelConfig {
    let mut d = sim.deployment("chat", upstream);
    d.tags = Some(tags.iter().map(|t| t.to_string()).collect());
    d
}

fn chat(extra: Value) -> Value {
    let mut body = json!({"model": "chat", "max_tokens": 8, "messages": [
        {"role": "user", "content": "hello"}
    ]});
    body.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    body
}

async fn served_by(proxy: &Proxy, body: &Value, headers: &[(&str, &str)]) -> (u16, Value) {
    let mut req = proxy
        .client
        .post(format!("{}/v1/chat/completions", proxy.base))
        .bearer_auth(&proxy.master_key)
        .json(body);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let resp = req.send().await.unwrap();
    let status = resp.status().as_u16();
    let text = resp.text().await.unwrap();
    (
        status,
        serde_json::from_str(&text).unwrap_or(json!({"raw": text})),
    )
}

#[tokio::test]
async fn request_tags_choose_deployments() {
    let Some(sim) = Simllm::start().await else {
        return;
    };
    let proxy = Proxy::start_with(
        vec![
            tagged(&sim, "free-model", &["free"]),
            tagged(&sim, "paid-model", &["paid", "region:eu"]),
            tagged(&sim, "default-model", &["default"]),
        ],
        |config| {
            let router = config.router_settings.get_or_insert_with(Default::default);
            router.enable_tag_filtering = Some(true);
            router.num_retries = Some(0);
        },
    )
    .await;

    let model = |v: &Value| v["model"].as_str().unwrap_or_default().to_string();

    // Body `tags`.
    let (status, body) = served_by(&proxy, &chat(json!({"tags": ["free"]})), &[]).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(model(&body), "free-model");

    // `metadata.tags`.
    let (_, body) = served_by(&proxy, &chat(json!({"metadata": {"tags": ["paid"]}})), &[]).await;
    assert_eq!(model(&body), "paid-model");

    // Headers, LiteLLM's and ultrallm's, comma-separated.
    let (_, body) = served_by(
        &proxy,
        &chat(json!({})),
        &[("x-litellm-tags", "paid,other")],
    )
    .await;
    assert_eq!(model(&body), "paid-model");
    let (_, body) = served_by(&proxy, &chat(json!({})), &[("x-ultrallm-tags", "free")]).await;
    assert_eq!(model(&body), "free-model");

    // Untagged and unmatched requests go to the `default` pool.
    for extra in [json!({}), json!({"tags": ["no-such-tag"]})] {
        for _ in 0..5 {
            let (_, body) = served_by(&proxy, &chat(extra.clone()), &[]).await;
            assert_eq!(model(&body), "default-model");
        }
    }

    // `&` requires a tag; `!` excludes one.
    let (_, body) = served_by(&proxy, &chat(json!({"tags": ["&region:eu"]})), &[]).await;
    assert_eq!(model(&body), "paid-model");
    let (_, body) = served_by(&proxy, &chat(json!({"tags": ["paid", "!region:eu"]})), &[]).await;
    assert_eq!(model(&body), "default-model");

    // Nothing satisfies a required tag: a 429, as when no deployment can serve.
    let (status, body) = served_by(&proxy, &chat(json!({"tags": ["&gpu"]})), &[]).await;
    assert_eq!(status, 429, "{body}");
    assert!(body.to_string().contains("no_deployments_with_tag_routing"));

    // Streaming takes the same route.
    let resp = proxy
        .client
        .post(format!("{}/v1/chat/completions", proxy.base))
        .bearer_auth(&proxy.master_key)
        .header("x-litellm-tags", "paid")
        .json(&chat(json!({"stream": true})))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let text = resp.text().await.unwrap();
    assert!(text.contains("\"model\":\"paid-model\""), "{text}");

    // Anthropic Messages: tags in `metadata.tags` are read too (the answer names the
    // requested model, so a required tag nothing carries shows it).
    let messages = |tags: Value| {
        json!({"model": "chat", "max_tokens": 8, "metadata": {"tags": tags},
               "messages": [{"role": "user", "content": "hello"}]})
    };
    let (status, body) = proxy
        .post_json("/v1/messages", &messages(json!(["free"])))
        .await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = proxy
        .post_json("/v1/messages", &messages(json!(["&gpu"])))
        .await;
    assert_eq!(status, 429, "{body}");
}
