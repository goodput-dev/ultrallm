//! Session affinity: the first deployment picked for a session is reused for later
//! requests of that session, like Plano's `X-Model-Affinity`
//! (<https://docs.planoai.dev/guides/llm_router.html>, read 2026-12-19).
//!
//! - A client names its session with the `X-Model-Affinity` header (`X-Session-Id` is
//!   accepted as an alias). Sessions are scoped to the caller's API key and to the model
//!   the request asked for, so one session can use several models.
//! - The first successful request pins the deployment that served it (and, for an
//!   auto-router alias, the matched route). Later requests go to that deployment while
//!   the pin is fresh: `session_ttl_seconds` (default 600) since it was last used.
//! - With `route_on_user_only: true` a request that starts a new user turn is routed
//!   afresh (and re-pinned); requests inside a tool loop (the last message is an OpenAI
//!   `role: tool` result or an Anthropic `tool_result` block) stay on the pin.
//! - A pinned deployment that fails is handled by the normal retries and fallbacks; the
//!   deployment that then serves the request becomes the new pin.
//! - Pins live in memory, in an LRU of `session_max_entries` (default 10000) per process.
//!   Sharing them across replicas through Redis is tracked in issue #45.

use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::RouteMatch;
pub use crate::proxy::config::SessionAffinitySettings;

/// Session headers, in order of precedence.
pub const SESSION_HEADERS: &[&str] = &["x-model-affinity", "x-session-id"];

/// Response header saying what affinity did: `pinned` (the pin was used), `new` (first
/// request of the session), `repicked` (a new user turn was routed afresh).
pub const AFFINITY_HEADER: &str = "x-ultrallm-affinity";

/// What a session is pinned to.
#[derive(Debug, Clone, PartialEq)]
pub struct Pin {
    /// Model group that served the session.
    pub model_group: String,
    /// Deployment that served it.
    pub deployment_id: String,
    /// Fallback groups that went with the decision (an auto-router route's pool).
    pub fallbacks: Vec<String>,
    /// The auto-router's decision, when the session asked for a router alias.
    pub route: Option<RouteMatch>,
}

/// What affinity did for a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AffinityOutcome {
    /// The pin was used.
    Pinned,
    /// No pin yet: routed normally, pinned on success.
    New,
    /// A new user turn under `route_on_user_only`: routed afresh, re-pinned on success.
    Repicked,
}

impl AffinityOutcome {
    pub fn as_str(&self) -> &'static str {
        match self {
            AffinityOutcome::Pinned => "pinned",
            AffinityOutcome::New => "new",
            AffinityOutcome::Repicked => "repicked",
        }
    }
}

/// The session of one request, passed to the router in `RouteOptions`.
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    /// Store key: API key, requested model and session id.
    pub key: String,
    pub outcome: AffinityOutcome,
    /// The deployment to prefer (the pin's), when it is used.
    pub preferred_deployment: Option<String>,
}

struct Entry {
    pin: Pin,
    last_used: Instant,
    seq: u64,
}

struct Inner {
    entries: HashMap<String, Entry>,
    /// Use order: `seq` -> key; the smallest is the least recently used.
    order: BTreeMap<u64, String>,
    next_seq: u64,
}

/// In-memory LRU of session pins.
pub struct AffinityStore {
    settings: SessionAffinitySettings,
    inner: Mutex<Inner>,
}

impl AffinityStore {
    pub fn new(settings: SessionAffinitySettings) -> Self {
        Self {
            settings,
            inner: Mutex::new(Inner {
                entries: HashMap::new(),
                order: BTreeMap::new(),
                next_seq: 0,
            }),
        }
    }

    pub fn settings(&self) -> &SessionAffinitySettings {
        &self.settings
    }

    fn ttl(&self) -> Duration {
        Duration::from_secs(self.settings.session_ttl_seconds)
    }

    /// The fresh pin for `key`, marking it used.
    pub fn get(&self, key: &str) -> Option<Pin> {
        let mut inner = self.inner.lock().expect("affinity store");
        let ttl = self.ttl();
        let expired = inner
            .entries
            .get(key)
            .map(|e| e.last_used.elapsed() > ttl)?;
        if expired {
            if let Some(e) = inner.entries.remove(key) {
                inner.order.remove(&e.seq);
            }
            return None;
        }
        let seq = inner.next_seq;
        inner.next_seq += 1;
        let entry = inner.entries.get_mut(key)?;
        let old = std::mem::replace(&mut entry.seq, seq);
        entry.last_used = Instant::now();
        let pin = entry.pin.clone();
        inner.order.remove(&old);
        inner.order.insert(seq, key.to_string());
        Some(pin)
    }

    /// Pin `key`, dropping the least recently used sessions when full.
    pub fn put(&self, key: &str, pin: Pin) {
        let mut inner = self.inner.lock().expect("affinity store");
        let seq = inner.next_seq;
        inner.next_seq += 1;
        if let Some(old) = inner.entries.remove(key) {
            inner.order.remove(&old.seq);
        }
        let max = self.settings.session_max_entries.max(1);
        while inner.entries.len() >= max {
            let Some((_, oldest)) = inner.order.pop_first() else {
                break;
            };
            inner.entries.remove(&oldest);
        }
        inner.order.insert(seq, key.to_string());
        inner.entries.insert(
            key.to_string(),
            Entry {
                pin,
                last_used: Instant::now(),
                seq,
            },
        );
    }

    pub fn len(&self) -> usize {
        self.inner.lock().expect("affinity store").entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The session id from the request headers, if any.
pub fn session_id(headers: &axum::http::HeaderMap) -> Option<String> {
    SESSION_HEADERS.iter().find_map(|h| {
        headers
            .get(*h)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(|v| v.chars().take(256).collect())
    })
}

/// Store key for a session: scoped to the caller and the requested model.
pub fn session_key(caller: &str, requested_model: &str, session: &str) -> String {
    format!("{caller}\u{1f}{requested_model}\u{1f}{session}")
}

/// Whether the request continues a tool loop: its last message is an OpenAI tool
/// result (`role: tool`, or legacy `role: function`) or an Anthropic user message
/// carrying `tool_result` blocks.
pub fn in_tool_loop(messages: &Value) -> bool {
    let Some(last) = messages.as_array().and_then(|m| m.last()) else {
        return false;
    };
    match last.get("role").and_then(Value::as_str) {
        Some("tool") | Some("function") => true,
        Some("user") => last
            .get("content")
            .and_then(Value::as_array)
            .is_some_and(|parts| {
                parts
                    .iter()
                    .any(|p| p.get("type").and_then(Value::as_str) == Some("tool_result"))
            }),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn pin(d: &str) -> Pin {
        Pin {
            model_group: "gpt".into(),
            deployment_id: d.into(),
            fallbacks: vec![],
            route: None,
        }
    }

    fn store(ttl: u64, max: usize) -> AffinityStore {
        AffinityStore::new(SessionAffinitySettings {
            session_ttl_seconds: ttl,
            session_max_entries: max,
            ..Default::default()
        })
    }

    #[test]
    fn pins_expire_after_the_ttl() {
        let s = store(0, 10);
        s.put("k", pin("a"));
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(s.get("k"), None);
        assert!(s.is_empty());

        let s = store(600, 10);
        s.put("k", pin("a"));
        assert_eq!(s.get("k").unwrap().deployment_id, "a");
        s.put("k", pin("b"));
        assert_eq!(s.get("k").unwrap().deployment_id, "b");
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn least_recently_used_session_is_dropped_first() {
        let s = store(600, 2);
        s.put("one", pin("a"));
        s.put("two", pin("b"));
        assert!(s.get("one").is_some()); // `two` is now the least recently used
        s.put("three", pin("c"));
        assert!(s.get("two").is_none());
        assert!(s.get("one").is_some());
        assert!(s.get("three").is_some());
        assert_eq!(s.len(), 2);
    }

    #[test]
    fn session_headers_and_alias() {
        let mut h = axum::http::HeaderMap::new();
        assert_eq!(session_id(&h), None);
        h.insert("x-session-id", "s-2".parse().unwrap());
        assert_eq!(session_id(&h).as_deref(), Some("s-2"));
        h.insert("x-model-affinity", "s-1".parse().unwrap());
        assert_eq!(session_id(&h).as_deref(), Some("s-1"));
    }

    #[test]
    fn tool_loops_are_detected_for_openai_and_anthropic() {
        assert!(!in_tool_loop(&json!([{"role": "user", "content": "hi"}])));
        assert!(in_tool_loop(&json!([
            {"role": "user", "content": "weather?"},
            {"role": "assistant", "tool_calls": [{"id": "c1", "type": "function",
             "function": {"name": "w", "arguments": "{}"}}]},
            {"role": "tool", "tool_call_id": "c1", "content": "sunny"}
        ])));
        assert!(in_tool_loop(&json!([
            {"role": "user", "content": "weather?"},
            {"role": "assistant", "content": [{"type": "tool_use", "id": "t1", "name": "w", "input": {}}]},
            {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t1", "content": "sunny"}]}
        ])));
        assert!(!in_tool_loop(&json!([
            {"role": "user", "content": [{"type": "text", "text": "thanks, and tomorrow?"}]}
        ])));
        assert!(!in_tool_loop(&json!([])));
    }
}
