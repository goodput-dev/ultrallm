#![cfg(feature = "server")]
//! Session affinity through the real HTTP path, against simllm: `X-Model-Affinity`
//! (and its alias `X-Session-Id`) pins the first deployment of a session;
//! `route_on_user_only` re-routes on new user turns but never inside a tool loop
//! (OpenAI `role: tool` and Anthropic `tool_result`); a failed first pick pins the
//! deployment that served instead.

mod common;

use common::*;
use serde_json::{json, Value};
use ultrallm::proxy::config::SessionAffinitySettings;

struct Answer {
    status: u16,
    affinity: Option<String>,
    route: Option<String>,
    body: Value,
}

impl Answer {
    fn model(&self) -> String {
        self.body["model"].as_str().unwrap_or_default().to_string()
    }
}

async fn send(proxy: &Proxy, path: &str, body: &Value, headers: &[(&str, &str)]) -> Answer {
    let mut req = proxy
        .client
        .post(format!("{}{}", proxy.base, path))
        .bearer_auth(&proxy.master_key)
        .json(body);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let resp = req.send().await.unwrap();
    let header = |name: &str| {
        resp.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    };
    let affinity = header("x-ultrallm-affinity");
    let route = header("x-ultrallm-route");
    let status = resp.status().as_u16();
    let text = resp.text().await.unwrap_or_default();
    Answer {
        status,
        affinity,
        route,
        body: serde_json::from_str(&text).unwrap_or(json!({"raw": text})),
    }
}

fn chat(model: &str, messages: Value) -> Value {
    json!({"model": model, "max_tokens": 8, "messages": messages})
}

fn user(text: &str) -> Value {
    json!([{"role": "user", "content": text}])
}

#[tokio::test]
async fn sessions_stay_on_their_first_deployment() {
    let Some(sim) = Simllm::start().await else {
        return;
    };
    let proxy = Proxy::start_with(
        vec![
            sim.deployment("chat", "chat-a"),
            sim.deployment("chat", "chat-b"),
            sim.deployment("chat", "chat-c"),
            sim.deployment("flaky", "always-429"),
            sim.deployment("flaky", "flaky-ok"),
        ],
        |config| {
            let router = config.router_settings.get_or_insert_with(Default::default);
            router.routing_strategy = Some("simple-shuffle".into());
            router.num_retries = Some(2);
        },
    )
    .await;

    for header in ["x-model-affinity", "x-session-id"] {
        for n in 1..=3 {
            // Each header names its own sessions: the two are aliases, so `s-1` sent
            // either way is the same session.
            let session = &format!("{header}-{n}");
            let first = send(
                &proxy,
                "/v1/chat/completions",
                &chat("chat", user("hello")),
                &[(header, session)],
            )
            .await;
            assert_eq!(first.status, 200, "{}", first.body);
            assert_eq!(first.affinity.as_deref(), Some("new"));
            for _ in 0..8 {
                let next = send(
                    &proxy,
                    "/v1/chat/completions",
                    &chat("chat", user("and again")),
                    &[(header, session)],
                )
                .await;
                assert_eq!(next.affinity.as_deref(), Some("pinned"));
                assert_eq!(next.model(), first.model(), "{header} {session}");
            }
        }
    }

    // Without a session header there is no affinity (and no header).
    let a = send(
        &proxy,
        "/v1/chat/completions",
        &chat("chat", user("hi")),
        &[],
    )
    .await;
    assert_eq!(a.affinity, None);

    // A session whose first pick fails is pinned to the deployment that served it.
    for i in 0..4 {
        let session = format!("flaky-{i}");
        let a = send(
            &proxy,
            "/v1/chat/completions",
            &chat("flaky", user("hello")),
            &[("x-model-affinity", &session)],
        )
        .await;
        assert_eq!(a.status, 200, "{}", a.body);
        assert_eq!(a.model(), "flaky-ok");
        let b = send(
            &proxy,
            "/v1/chat/completions",
            &chat("flaky", user("hello again")),
            &[("x-model-affinity", &session)],
        )
        .await;
        assert_eq!(b.affinity.as_deref(), Some("pinned"));
        assert_eq!(b.model(), "flaky-ok");
    }
}

#[tokio::test]
async fn route_on_user_only_repicks_on_user_turns_not_in_tool_loops() {
    let Some(sim) = Simllm::start().await else {
        return;
    };
    let proxy = Proxy::start_with(
        vec![
            sim.deployment("embedder", "text-embedding-3-small"),
            sim.deployment("coder", "coder-model"),
            sim.deployment("writer", "writer-model"),
            sim.deployment("small", "small-model"),
            deployment(
                "auto",
                json!({
                    "model": "auto_router/agent",
                    "auto_router_default_model": "small",
                    "auto_router_embedding_model": "embedder",
                    "auto_router_config": {"routes": [
                        {"name": "coding", "models": ["coder"],
                         "utterances": ["write a python function to parse json"]},
                        {"name": "creative", "models": ["writer"],
                         "utterances": ["write a poem about the sea"]}
                    ]}
                }),
            ),
        ],
        |config| {
            config
                .router_settings
                .get_or_insert_with(Default::default)
                .session_affinity = Some(SessionAffinitySettings {
                route_on_user_only: true,
                ..Default::default()
            });
        },
    )
    .await;
    let session = [("x-model-affinity", "agent-run-1")];

    // Turn 1: a coding request, routed and pinned.
    let a = send(
        &proxy,
        "/v1/chat/completions",
        &chat("auto", user("write a python function to parse yaml")),
        &session,
    )
    .await;
    assert_eq!(a.status, 200, "{}", a.body);
    assert_eq!(a.affinity.as_deref(), Some("new"));
    assert_eq!(a.route.as_deref(), Some("coding"));
    assert_eq!(a.model(), "coder-model");

    // Inside the tool loop the pin holds, even though the latest user text now looks
    // like the creative route.
    let tool_loop = json!([
        {"role": "user", "content": "write a poem about the sea"},
        {"role": "assistant", "content": null, "tool_calls": [{"id": "call_1", "type": "function",
         "function": {"name": "read_file", "arguments": "{\"path\": \"poem.txt\"}"}}]},
        {"role": "tool", "tool_call_id": "call_1", "content": "file contents"}
    ]);
    let a = send(
        &proxy,
        "/v1/chat/completions",
        &json!({"model": "auto", "max_tokens": 8, "messages": tool_loop,
                "tools": [{"type": "function", "function": {"name": "read_file",
                           "parameters": {"type": "object", "properties": {}}}}]}),
        &session,
    )
    .await;
    assert_eq!(a.status, 200, "{}", a.body);
    assert_eq!(a.affinity.as_deref(), Some("pinned"));
    assert_eq!(a.route.as_deref(), Some("coding"));
    assert_eq!(a.model(), "coder-model");

    // Same for an Anthropic tool_result turn on /v1/messages.
    let a = send(
        &proxy,
        "/v1/messages",
        &json!({"model": "auto", "max_tokens": 8, "messages": [
            {"role": "user", "content": "write a poem about the sea"},
            {"role": "assistant", "content": [{"type": "tool_use", "id": "toolu_1",
             "name": "read_file", "input": {"path": "poem.txt"}}]},
            {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_1",
             "content": "file contents"}]}
        ], "tools": [{"name": "read_file", "input_schema": {"type": "object", "properties": {}}}]}),
        &session,
    )
    .await;
    assert_eq!(a.status, 200, "{}", a.body);
    assert_eq!(a.affinity.as_deref(), Some("pinned"));
    assert_eq!(a.route.as_deref(), Some("coding"));

    // A new user turn is routed afresh and re-pinned.
    let a = send(
        &proxy,
        "/v1/chat/completions",
        &chat("auto", user("now write a poem about the sea")),
        &session,
    )
    .await;
    assert_eq!(a.affinity.as_deref(), Some("repicked"));
    assert_eq!(a.route.as_deref(), Some("creative"));
    assert_eq!(a.model(), "writer-model");
    let tool_loop = json!([
        {"role": "user", "content": "write a python function to parse json"},
        {"role": "assistant", "content": null, "tool_calls": [{"id": "call_2", "type": "function",
         "function": {"name": "read_file", "arguments": "{}"}}]},
        {"role": "tool", "tool_call_id": "call_2", "content": "ok"}
    ]);
    let a = send(
        &proxy,
        "/v1/chat/completions",
        &json!({"model": "auto", "max_tokens": 8, "messages": tool_loop,
                "tools": [{"type": "function", "function": {"name": "read_file",
                           "parameters": {"type": "object", "properties": {}}}}]}),
        &session,
    )
    .await;
    assert_eq!(a.affinity.as_deref(), Some("pinned"));
    assert_eq!(a.model(), "writer-model");
}
