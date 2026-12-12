//! UltraLLM library
//!
//! This library provides the core functionality for the UltraLLM proxy server.
//! It exposes the main modules for testing and integration purposes.

#[cfg(feature = "embedded")]
pub mod embedded;
#[cfg(feature = "enterprise")]
pub mod enterprise;
#[cfg(feature = "plugins")]
pub mod plugins;
pub mod providers;
#[cfg(feature = "server")]
pub mod proxy;
pub mod streaming;
pub mod utils;
#[cfg(feature = "server")]
pub mod webhooks;
