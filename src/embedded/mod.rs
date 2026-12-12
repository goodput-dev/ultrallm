//! Embedded gateway: the providers and streaming behind OpenAI Chat
//! Completions, Anthropic Messages and OpenAI Responses endpoints, as an axum
//! `Router` the host mounts. The host supplies authentication, routing,
//! credentials, admission (budgets, credits) and usage/trace sinks.

pub mod auth;
pub mod formats;
mod gateway;

pub use gateway::*;
