//! Fixture tests for `streaming::chunks::chunk_stream` and the Anthropic
//! provider, run against a tiny local HTTP server so the code under test sees
//! real `reqwest::Response` bodies (split across TCP writes, CRLF, keepalive
//! comments, truncated bodies).

use futures_util::StreamExt;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

use ultrallm::providers::anthropic::AnthropicProvider;
use ultrallm::providers::ProviderTrait;
use ultrallm::streaming::chunks::chunk_stream;

// ---------------------------------------------------------------------------
// Recorded-style upstream bodies
// ---------------------------------------------------------------------------

const ANTHROPIC_TEXT: &str = "event: message_start
data: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_01Text\",\"type\":\"message\",\"role\":\"assistant\",\"content\":[],\"model\":\"claude-sonnet-4-5\",\"stop_reason\":null,\"stop_sequence\":null,\"usage\":{\"input_tokens\":25,\"cache_creation_input_tokens\":0,\"cache_read_input_tokens\":100,\"output_tokens\":1}}}

event: content_block_start
data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}

event: ping
data: {\"type\": \"ping\"}

event: content_block_delta
data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hello\"}}

event: content_block_delta
data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\" there!\"}}

event: content_block_stop
data: {\"type\":\"content_block_stop\",\"index\":0}

event: message_delta
data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\",\"stop_sequence\":null},\"usage\":{\"output_tokens\":12}}

event: message_stop
data: {\"type\":\"message_stop\"}

";

const ANTHROPIC_TOOL_USE: &str = "event: message_start
data: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_01Tool\",\"type\":\"message\",\"role\":\"assistant\",\"content\":[],\"model\":\"claude-sonnet-4-5\",\"stop_reason\":null,\"usage\":{\"input_tokens\":472,\"output_tokens\":2}}}

event: content_block_start
data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}

event: content_block_delta
data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Let me check.\"}}

event: content_block_stop
data: {\"type\":\"content_block_stop\",\"index\":0}

event: content_block_start
data: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_01A\",\"name\":\"get_weather\",\"input\":{}}}

event: content_block_delta
data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"\"}}

event: content_block_delta
data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"city\\\": \\\"San\"}}

event: content_block_delta
data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\" Francisco\\\", \\\"unit\\\"\"}}

event: content_block_delta
data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\": \\\"c\\\"}\"}}

event: content_block_stop
data: {\"type\":\"content_block_stop\",\"index\":1}

event: content_block_start
data: {\"type\":\"content_block_start\",\"index\":2,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_01B\",\"name\":\"get_time\",\"input\":{}}}

event: content_block_delta
data: {\"type\":\"content_block_delta\",\"index\":2,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"tz\\\":\\\"PST\\\"}\"}}

event: content_block_stop
data: {\"type\":\"content_block_stop\",\"index\":2}

event: message_delta
data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\",\"stop_sequence\":null},\"usage\":{\"output_tokens\":89}}

event: message_stop
data: {\"type\":\"message_stop\"}

";

const ANTHROPIC_THINKING: &str = "event: message_start
data: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_01Think\",\"type\":\"message\",\"role\":\"assistant\",\"content\":[],\"usage\":{\"input_tokens\":30,\"output_tokens\":1}}}

event: content_block_start
data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\"}}

event: content_block_delta
data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"Let me work\"}}

event: content_block_delta
data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\" this out.\"}}

event: content_block_delta
data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"signature_delta\",\"signature\":\"EqQBCgIYAhIM1gbcDa9GJwZA2b3h\"}}

event: content_block_stop
data: {\"type\":\"content_block_stop\",\"index\":0}

event: content_block_start
data: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}

event: content_block_delta
data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"42\"}}

event: content_block_stop
data: {\"type\":\"content_block_stop\",\"index\":1}

event: message_delta
data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"max_tokens\"},\"usage\":{\"output_tokens\":50}}

event: message_stop
data: {\"type\":\"message_stop\"}

";

const ANTHROPIC_MIDSTREAM_ERROR: &str = "event: message_start
data: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_01Err\",\"usage\":{\"input_tokens\":5,\"output_tokens\":1}}}

event: content_block_delta
data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Partial\"}}

event: error
data: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}

event: content_block_delta
data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"never\"}}

";

const OPENAI_TOOL_CALLS: &str = "data: {\"id\":\"chatcmpl-1\",\"object\":\"chat.completion.chunk\",\"created\":1700000000,\"model\":\"gpt-4o\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":null,\"tool_calls\":[{\"index\":0,\"id\":\"call_a\",\"type\":\"function\",\"function\":{\"name\":\"get_weather\",\"arguments\":\"\"}}]},\"finish_reason\":null}]}

data: {\"id\":\"chatcmpl-1\",\"object\":\"chat.completion.chunk\",\"created\":1700000000,\"model\":\"gpt-4o\",\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"{\\\"ci\"}}]},\"finish_reason\":null}]}

data: {\"id\":\"chatcmpl-1\",\"object\":\"chat.completion.chunk\",\"created\":1700000000,\"model\":\"gpt-4o\",\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"ty\\\":\\\"Paris\\\"}\"}}]},\"finish_reason\":null}]}

data: {\"id\":\"chatcmpl-1\",\"object\":\"chat.completion.chunk\",\"created\":1700000000,\"model\":\"gpt-4o\",\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":1,\"id\":\"call_b\",\"type\":\"function\",\"function\":{\"name\":\"get_time\",\"arguments\":\"{}\"}}]},\"finish_reason\":null}]}

data: {\"id\":\"chatcmpl-1\",\"object\":\"chat.completion.chunk\",\"created\":1700000000,\"model\":\"gpt-4o\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"tool_calls\"}]}

data: {\"id\":\"chatcmpl-1\",\"object\":\"chat.completion.chunk\",\"created\":1700000000,\"model\":\"gpt-4o\",\"choices\":[],\"usage\":{\"prompt_tokens\":80,\"completion_tokens\":30,\"total_tokens\":110,\"prompt_tokens_details\":{\"cached_tokens\":64},\"completion_tokens_details\":{\"reasoning_tokens\":0}}}

data: [DONE]

";

/// OpenRouter-style: CRLF line endings, keepalive comments, `reasoning` field,
/// usage on the finish chunk.
const OPENAI_CRLF_KEEPALIVE: &str = ": OPENROUTER PROCESSING\r\n\r\ndata: {\"id\":\"gen-1\",\"model\":\"deepseek/deepseek-r1\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"\",\"reasoning\":\"Hmm.\"},\"finish_reason\":null}]}\r\n\r\n: OPENROUTER PROCESSING\r\n\r\ndata: {\"id\":\"gen-1\",\"model\":\"deepseek/deepseek-r1\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hi\"},\"finish_reason\":null}]}\r\n\r\ndata: {\"id\":\"gen-1\",\"model\":\"deepseek/deepseek-r1\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"\"},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":9,\"completion_tokens\":20,\"total_tokens\":29,\"completion_tokens_details\":{\"reasoning_tokens\":12}}}\r\n\r\ndata: [DONE]\r\n\r\n";

// ---------------------------------------------------------------------------
// Tiny HTTP server
// ---------------------------------------------------------------------------

/// What the fake upstream sends back.
struct Reply {
    content_type: &'static str,
    /// Body pieces, each written (and flushed) separately.
    pieces: Vec<Vec<u8>>,
    /// Declare a Content-Length larger than what is sent, then hang up, to
    /// produce a transport error mid-body.
    truncate: bool,
    status: u16,
}

impl Reply {
    fn sse(body: &str, piece: usize) -> Self {
        Self {
            content_type: "text/event-stream",
            pieces: body.as_bytes().chunks(piece).map(<[u8]>::to_vec).collect(),
            truncate: false,
            status: 200,
        }
    }
}

/// A request captured by the fake server.
struct Captured {
    head: String,
    body: Value,
}

/// Serve one request; returns the base URL and a receiver for the request.
async fn serve(reply: Reply) -> (String, oneshot::Receiver<Captured>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = oneshot::channel();
    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        // Read the request head and Content-Length body.
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        let head_end = loop {
            let n = sock.read(&mut tmp).await.unwrap();
            buf.extend_from_slice(&tmp[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
            assert!(n > 0, "client closed before sending a request");
        };
        let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
        let len = head
            .lines()
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.eq_ignore_ascii_case("content-length")
                    .then(|| v.trim().parse::<usize>().ok())?
            })
            .unwrap_or(0);
        while buf.len() < head_end + len {
            let n = sock.read(&mut tmp).await.unwrap();
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
        }
        let body = serde_json::from_slice(&buf[head_end..]).unwrap_or(Value::Null);
        let _ = tx.send(Captured { head, body });

        let total: usize = reply.pieces.iter().map(Vec::len).sum();
        let length_header = if reply.truncate {
            format!("Content-Length: {}\r\n", total + 1000)
        } else {
            String::new()
        };
        let reason = if reply.status == 200 { "OK" } else { "Error" };
        let response_head = format!(
            "HTTP/1.1 {} {}\r\nContent-Type: {}\r\n{}Connection: close\r\n\r\n",
            reply.status, reason, reply.content_type, length_header
        );
        sock.write_all(response_head.as_bytes()).await.unwrap();
        for piece in reply.pieces {
            if sock.write_all(&piece).await.is_err() {
                return;
            }
            let _ = sock.flush().await;
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        let _ = sock.shutdown().await;
    });
    (format!("http://{addr}"), rx)
}

async fn get(url: &str) -> reqwest::Response {
    reqwest::Client::new().get(url).send().await.unwrap()
}

async fn collect(provider: &str, reply: Reply) -> Vec<Result<Value, String>> {
    let (url, _rx) = serve(reply).await;
    let response = get(&url).await;
    let stream = chunk_stream(provider, response, "test-model");
    tokio::time::timeout(
        Duration::from_secs(10),
        stream.map(|r| r.map_err(|e| e.to_string())).collect(),
    )
    .await
    .expect("stream did not terminate")
}

fn oks(items: &[Result<Value, String>]) -> Vec<Value> {
    items
        .iter()
        .map(|r| r.clone().expect("unexpected Err item"))
        .collect()
}

fn content(chunks: &[Value]) -> String {
    chunks
        .iter()
        .filter_map(|c| c["choices"].get(0)?["delta"]["content"].as_str())
        .collect()
}

fn reasoning(chunks: &[Value]) -> String {
    chunks
        .iter()
        .filter_map(|c| c["choices"].get(0)?["delta"]["reasoning_content"].as_str())
        .collect()
}

/// Accumulate streamed tool calls the way an OpenAI client does.
fn tool_calls(chunks: &[Value]) -> Vec<(String, String, String)> {
    let mut calls: Vec<(String, String, String)> = Vec::new();
    for c in chunks {
        let Some(deltas) = c["choices"]
            .get(0)
            .and_then(|ch| ch["delta"]["tool_calls"].as_array())
        else {
            continue;
        };
        for d in deltas {
            let i = d["index"].as_u64().expect("tool call delta without index") as usize;
            while calls.len() <= i {
                calls.push(Default::default());
            }
            if let Some(id) = d["id"].as_str() {
                calls[i].0 = id.to_string();
            }
            if let Some(name) = d["function"]["name"].as_str() {
                calls[i].1.push_str(name);
            }
            if let Some(args) = d["function"]["arguments"].as_str() {
                calls[i].2.push_str(args);
            }
        }
    }
    calls
}

fn finish_reasons(chunks: &[Value]) -> Vec<String> {
    chunks
        .iter()
        .filter_map(|c| {
            c["choices"].get(0)?["finish_reason"]
                .as_str()
                .map(String::from)
        })
        .collect()
}

fn usage(chunks: &[Value]) -> Value {
    chunks
        .iter()
        .rev()
        .find_map(|c| c.get("usage").filter(|u| u.is_object()).cloned())
        .expect("no usage chunk")
}

fn assert_chunk_shape(chunks: &[Value]) {
    for c in chunks {
        assert_eq!(c["object"], "chat.completion.chunk", "{c}");
        assert!(c["id"].as_str().is_some_and(|s| !s.is_empty()), "{c}");
        assert!(c["created"].is_number(), "{c}");
        assert!(c["model"].is_string(), "{c}");
        assert!(c["choices"].is_array(), "{c}");
    }
}

// ---------------------------------------------------------------------------
// chunk_stream fixtures
// ---------------------------------------------------------------------------

#[tokio::test]
async fn anthropic_text_stream() {
    // 7-byte pieces split SSE lines, fields and JSON across TCP writes.
    let items = collect("anthropic", Reply::sse(ANTHROPIC_TEXT, 7)).await;
    let chunks = oks(&items);
    assert_chunk_shape(&chunks);
    assert_eq!(chunks[0]["choices"][0]["delta"]["role"], "assistant");
    assert_eq!(chunks[0]["id"], "msg_01Text");
    assert_eq!(chunks[0]["model"], "test-model");
    assert_eq!(content(&chunks), "Hello there!");
    assert_eq!(finish_reasons(&chunks), vec!["stop"]);
    let u = usage(&chunks);
    assert_eq!(u["prompt_tokens"], 125);
    assert_eq!(u["completion_tokens"], 12);
    assert_eq!(u["total_tokens"], 137);
    assert_eq!(u["prompt_tokens_details"]["cached_tokens"], 100);
    // usage chunk is last and has no choices
    assert_eq!(chunks.last().unwrap()["choices"], json!([]));
}

#[tokio::test]
async fn anthropic_tool_use_with_split_input_json() {
    let items = collect("anthropic", Reply::sse(ANTHROPIC_TOOL_USE, 13)).await;
    let chunks = oks(&items);
    assert_chunk_shape(&chunks);
    assert_eq!(content(&chunks), "Let me check.");
    let calls = tool_calls(&chunks);
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].0, "toolu_01A");
    assert_eq!(calls[0].1, "get_weather");
    let args: Value = serde_json::from_str(&calls[0].2).unwrap();
    assert_eq!(args, json!({"city": "San Francisco", "unit": "c"}));
    assert_eq!(
        calls[1],
        (
            "toolu_01B".into(),
            "get_time".into(),
            "{\"tz\":\"PST\"}".into()
        )
    );
    // The first tool-call delta carries id, type and name.
    let first = chunks
        .iter()
        .find(|c| c["choices"][0]["delta"]["tool_calls"].is_array())
        .unwrap();
    assert_eq!(
        first["choices"][0]["delta"]["tool_calls"][0]["type"],
        "function"
    );
    assert_eq!(finish_reasons(&chunks), vec!["tool_calls"]);
    assert_eq!(usage(&chunks)["completion_tokens"], 89);
}

#[tokio::test]
async fn anthropic_thinking_stream() {
    let items = collect("anthropic", Reply::sse(ANTHROPIC_THINKING, 64)).await;
    let chunks = oks(&items);
    assert_eq!(reasoning(&chunks), "Let me work this out.");
    assert_eq!(content(&chunks), "42");
    let sig = chunks
        .iter()
        .find_map(|c| c["choices"].get(0)?["delta"]["thinking_blocks"][0]["signature"].as_str())
        .unwrap();
    assert_eq!(sig, "EqQBCgIYAhIM1gbcDa9GJwZA2b3h");
    assert_eq!(finish_reasons(&chunks), vec!["length"]);
}

#[tokio::test]
async fn anthropic_midstream_error_event() {
    let items = collect("anthropic", Reply::sse(ANTHROPIC_MIDSTREAM_ERROR, 32)).await;
    let last = items.last().unwrap();
    let err = last.as_ref().unwrap_err();
    assert!(
        err.contains("overloaded_error") && err.contains("Overloaded"),
        "{err}"
    );
    let chunks: Vec<Value> = items.iter().filter_map(|r| r.clone().ok()).collect();
    assert_eq!(content(&chunks), "Partial");
    assert_eq!(items.iter().filter(|r| r.is_err()).count(), 1);
}

#[tokio::test]
async fn anthropic_truncated_transport() {
    // Half the body, then the server hangs up while Content-Length promised more.
    let half = &ANTHROPIC_TEXT[..ANTHROPIC_TEXT.len() / 2];
    let reply = Reply {
        truncate: true,
        ..Reply::sse(half, 50)
    };
    let items = collect("anthropic", reply).await;
    assert!(
        items.last().unwrap().is_err(),
        "expected an Err item, got {items:?}"
    );
    assert_eq!(items.iter().filter(|r| r.is_err()).count(), 1);
}

#[tokio::test]
async fn anthropic_stream_cut_without_message_stop() {
    // Clean EOF but no message_delta/message_stop: reported as truncated.
    let cut = ANTHROPIC_TEXT.split("event: message_delta").next().unwrap();
    let items = collect("anthropic", Reply::sse(cut, 40)).await;
    let err = items.last().unwrap().as_ref().unwrap_err();
    assert!(err.contains("truncated"), "{err}");
}

#[tokio::test]
async fn openai_tool_calls_streamed_in_pieces_with_usage() {
    let items = collect("openai", Reply::sse(OPENAI_TOOL_CALLS, 11)).await;
    let chunks = oks(&items);
    assert_chunk_shape(&chunks);
    let calls = tool_calls(&chunks);
    assert_eq!(calls.len(), 2);
    assert_eq!(
        calls[0],
        (
            "call_a".into(),
            "get_weather".into(),
            "{\"city\":\"Paris\"}".into()
        )
    );
    assert_eq!(calls[1], ("call_b".into(), "get_time".into(), "{}".into()));
    assert_eq!(finish_reasons(&chunks), vec!["tool_calls"]);
    let u = usage(&chunks);
    assert_eq!(u["total_tokens"], 110);
    assert_eq!(u["prompt_tokens_details"]["cached_tokens"], 64);
    assert_eq!(u["completion_tokens_details"]["reasoning_tokens"], 0);
    assert_eq!(chunks[0]["model"], "gpt-4o");
}

#[tokio::test]
async fn openai_crlf_keepalive_and_reasoning_alias() {
    let items = collect("openrouter", Reply::sse(OPENAI_CRLF_KEEPALIVE, 5)).await;
    let chunks = oks(&items);
    assert_chunk_shape(&chunks);
    assert_eq!(reasoning(&chunks), "Hmm.");
    assert_eq!(content(&chunks), "Hi");
    assert_eq!(finish_reasons(&chunks), vec!["stop"]);
    let u = usage(&chunks);
    assert_eq!(u["completion_tokens_details"]["reasoning_tokens"], 12);
    assert_eq!(u["prompt_tokens_details"]["cached_tokens"], 0);
}

#[tokio::test]
async fn openai_midstream_error_payload() {
    let body = "data: {\"id\":\"c\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"a\"},\"finish_reason\":null}]}\n\n\
                data: {\"error\":{\"message\":\"upstream rate limited\",\"code\":429}}\n\n\
                data: [DONE]\n\n";
    let items = collect("groq", Reply::sse(body, 16)).await;
    assert_eq!(items.len(), 2);
    assert_eq!(content(&oks(&items[..1])), "a");
    assert!(items[1]
        .as_ref()
        .unwrap_err()
        .contains("upstream rate limited"));
}

#[tokio::test]
async fn non_success_status_is_an_error() {
    let reply = Reply {
        status: 529,
        content_type: "application/json",
        ..Reply::sse(
            "{\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\"}}",
            1024,
        )
    };
    let items = collect("anthropic", reply).await;
    assert_eq!(items.len(), 1);
    let err = items[0].as_ref().unwrap_err();
    assert!(
        err.contains("529") && err.contains("overloaded_error"),
        "{err}"
    );
}

#[tokio::test]
async fn ollama_ndjson_stream() {
    let body = "{\"model\":\"llama3.2\",\"created_at\":\"2025-01-01T00:00:00Z\",\"message\":{\"role\":\"assistant\",\"content\":\"Hel\"},\"done\":false}\n\
                {\"model\":\"llama3.2\",\"created_at\":\"2025-01-01T00:00:00Z\",\"message\":{\"role\":\"assistant\",\"content\":\"lo\"},\"done\":false}\n\
                {\"model\":\"llama3.2\",\"created_at\":\"2025-01-01T00:00:00Z\",\"message\":{\"role\":\"assistant\",\"content\":\"\"},\"done\":true,\"done_reason\":\"stop\",\"prompt_eval_count\":26,\"eval_count\":3}\n";
    let reply = Reply {
        content_type: "application/x-ndjson",
        ..Reply::sse(body, 9)
    };
    let items = collect("ollama", reply).await;
    let chunks = oks(&items);
    assert_chunk_shape(&chunks);
    assert_eq!(content(&chunks), "Hello");
    assert_eq!(finish_reasons(&chunks), vec!["stop"]);
    assert_eq!(usage(&chunks)["total_tokens"], 29);
}

#[tokio::test]
async fn unsupported_native_provider_is_an_error() {
    let items = collect("bedrock", Reply::sse("irrelevant", 64)).await;
    assert_eq!(items.len(), 1);
    assert!(items[0].as_ref().unwrap_err().contains("bedrock"));
}

// ---------------------------------------------------------------------------
// Anthropic provider against the fake upstream
// ---------------------------------------------------------------------------

fn agent_params(stream: bool) -> HashMap<String, Value> {
    serde_json::from_value(json!({
        "model": "anthropic/claude-sonnet-4-5",
        "max_completion_tokens": 2048,
        "stream": stream,
        "tools": [{"type": "function", "function": {
            "name": "get_weather",
            "description": "Weather",
            "parameters": {"type": "object", "properties": {"city": {"type": "string"}}}
        }}],
        "tool_choice": "auto"
    }))
    .unwrap()
}

fn agent_messages() -> Value {
    json!([
        {"role": "system", "content": "Be brief."},
        {"role": "user", "content": [
            {"type": "text", "text": "What's in this picture, and the weather?"},
            {"type": "image_url", "image_url": {"url": "data:image/jpeg;base64,/9j/4AAQ"}}
        ]}
    ])
}

#[tokio::test]
async fn provider_stream_request_and_translation() {
    let (url, rx) = serve(Reply::sse(ANTHROPIC_TOOL_USE, 17)).await;
    let provider = AnthropicProvider::new("sk-test".into(), Some(format!("{url}/v1")));
    let response = provider
        .chat_completion_stream(agent_messages(), agent_params(true))
        .await
        .unwrap()
        .expect("streaming response");

    let captured = rx.await.unwrap();
    let head = captured.head.to_ascii_lowercase();
    assert!(head.starts_with("post /v1/messages "), "{head}");
    assert!(head.contains("x-api-key: sk-test"));
    assert!(head.contains("anthropic-version: 2023-06-01"));
    assert!(!head.contains("anthropic-beta"));
    let body = &captured.body;
    assert_eq!(body["stream"], true);
    assert_eq!(body["model"], "claude-sonnet-4-5");
    assert_eq!(body["max_tokens"], 2048);
    assert_eq!(body["system"], "Be brief.");
    assert_eq!(body["tool_choice"], json!({"type": "auto"}));
    assert_eq!(
        body["tools"][0]["input_schema"]["properties"]["city"]["type"],
        "string"
    );
    assert_eq!(
        body["messages"][0]["content"][1],
        json!({"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": "/9j/4AAQ"}})
    );

    let chunks: Vec<Value> =
        chunk_stream(provider.get_provider_name(), response, "claude-sonnet-4-5")
            .map(|r| r.unwrap())
            .collect()
            .await;
    assert_eq!(tool_calls(&chunks).len(), 2);
    assert_eq!(finish_reasons(&chunks), vec!["tool_calls"]);
}

#[tokio::test]
async fn provider_non_streaming_round_trip() {
    let response_body = json!({
        "id": "msg_01XYZ",
        "type": "message",
        "role": "assistant",
        "model": "claude-sonnet-4-5",
        "content": [
            {"type": "text", "text": "Checking the weather."},
            {"type": "tool_use", "id": "toolu_01", "name": "get_weather", "input": {"city": "Oslo"}}
        ],
        "stop_reason": "tool_use",
        "usage": {"input_tokens": 40, "output_tokens": 15, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 300}
    });
    let reply = Reply {
        content_type: "application/json",
        ..Reply::sse(&response_body.to_string(), 4096)
    };
    let (url, rx) = serve(reply).await;
    let provider = AnthropicProvider::new("sk-test".into(), Some(format!("{url}/v1")));
    let mut params = agent_params(false);
    params.insert("anthropic_beta".into(), json!("some-beta-2025-01-01"));
    let out = ProviderTrait::chat_completion(&provider, agent_messages(), params)
        .await
        .unwrap();

    let captured = rx.await.unwrap();
    assert!(captured
        .head
        .to_ascii_lowercase()
        .contains("anthropic-beta: some-beta-2025-01-01"));
    assert!(captured.body.get("stream").is_none());

    assert_eq!(out["object"], "chat.completion");
    let msg = &out["choices"][0]["message"];
    assert_eq!(msg["content"], "Checking the weather.");
    assert_eq!(msg["tool_calls"][0]["id"], "toolu_01");
    assert_eq!(msg["tool_calls"][0]["function"]["name"], "get_weather");
    assert_eq!(
        msg["tool_calls"][0]["function"]["arguments"],
        "{\"city\":\"Oslo\"}"
    );
    assert_eq!(out["choices"][0]["finish_reason"], "tool_calls");
    assert_eq!(out["usage"]["prompt_tokens"], 340);
    assert_eq!(out["usage"]["completion_tokens"], 15);
    assert_eq!(out["usage"]["prompt_tokens_details"]["cached_tokens"], 0);
    assert_eq!(out["usage"]["cache_creation_input_tokens"], 300);
}
