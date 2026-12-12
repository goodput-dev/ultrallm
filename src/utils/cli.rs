//! CLI argument parsing for UltraLLM

use clap::Parser;

/// UltraLLM - High-performance drop-in replacement for LiteLLM
#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
pub struct Args {
    /// Host to bind the server to
    #[arg(long, env = "HOST", default_value = "0.0.0.0")]
    pub host: String,

    /// Port to bind the server to
    #[arg(long, env = "PORT", default_value = "4000")]
    pub port: u16,

    /// Number of workers
    #[arg(long, env = "NUM_WORKERS", default_value = "1")]
    pub num_workers: u16,

    /// Path to configuration file
    #[arg(long, short = 'c')]
    pub config: Option<String>,

    /// Model name to use
    #[arg(long, short = 'm')]
    pub model: Option<String>,

    /// API base URL
    #[arg(long)]
    pub api_base: Option<String>,

    /// Enable debug mode
    #[arg(long, env = "DEBUG")]
    pub debug: bool,

    /// Enable detailed debug mode
    #[arg(long, env = "DETAILED_DEBUG")]
    pub detailed_debug: bool,

    /// Test the proxy with a chat completion request
    #[arg(long)]
    pub test: bool,

    /// Run health checks on all models
    #[arg(long)]
    pub health: bool,
}
