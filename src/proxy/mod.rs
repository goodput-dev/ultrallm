//! UltraLLM Proxy Server
//!
//! A high-performance, deployable proxy server that provides a unified API
//! for multiple LLM providers with enterprise features like authentication,
//! rate limiting, caching, and monitoring.
#![allow(dead_code)]

pub mod admin;
pub mod audit;
pub mod auth;
pub mod batch;
pub mod cache;
pub mod callbacks;
pub mod config;
pub mod cost;
pub mod database;
pub mod feedback;
pub mod governance;
pub mod guardrails;
pub mod logging;
pub mod metrics;
pub mod middleware;
pub mod observability;
pub mod pipeline;
pub mod router;
pub mod routes;
pub mod secrets;
pub mod server;
pub mod utils;

pub use config::ProxyConfig;
pub use feedback::{Feedback, FeedbackService, FeedbackType, FeedbackValue};
pub use guardrails::{Guardrail, GuardrailManager, GuardrailResult};
pub use server::ProxyServer;
