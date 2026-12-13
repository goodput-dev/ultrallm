//! Guardrails backed by vendor HTTP APIs.
//!
//! - `presidio`: Microsoft Presidio analyzer (`POST /analyze`) and anonymizer
//!   (`POST /anonymize`), self-hosted. Masks PII by default.
//! - `lakera_v2` (alias `lakera`): Lakera Guard `POST /v2/guard`.
//! - `openai_moderation`: OpenAI `POST /v1/moderations`.
//! - `azure/text_moderations` (alias `azure_content_safety`): Azure AI Content Safety
//!   `POST /contentsafety/text:analyze`.
//!
//! A vendor error (network, non-2xx, unparseable body) is returned as `Err`; the
//! manager then fails the request with 503, or lets it through when the guardrail sets
//! `fail_open: true`.

mod azure_content_safety;
mod lakera;
mod openai_moderation;
mod presidio;

pub use azure_content_safety::AzureContentSafetyGuardrail;
pub use lakera::LakeraGuardrail;
pub use openai_moderation::OpenAIModerationGuardrail;
pub use presidio::PresidioGuardrail;

use std::time::Duration;

/// Default timeout for vendor calls.
pub const DEFAULT_TIMEOUT_MS: u64 = 10_000;

pub(crate) fn http_client(timeout_ms: Option<u64>) -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_millis(
            timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS),
        ))
        .build()
        .expect("reqwest client")
}

/// Reads a non-2xx response into an error.
pub(crate) async fn vendor_error(vendor: &str, resp: reqwest::Response) -> anyhow::Error {
    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    let body: String = body.chars().take(300).collect();
    anyhow::anyhow!("{vendor} returned HTTP {status}: {body}")
}
