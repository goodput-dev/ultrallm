//! Metrics endpoints

use axum::{
    extract::State,
    http::{header, StatusCode},
    response::{IntoResponse, Response},
};
use prometheus::{Encoder, TextEncoder};

use crate::proxy::server::AppState;

/// Prometheus metrics endpoint
pub async fn prometheus_metrics(State(state): State<AppState>) -> impl IntoResponse {
    // Check if Prometheus backend is available
    let registry = match state.metrics_service.registry() {
        Some(r) => r,
        None => {
            return (
                StatusCode::NOT_FOUND,
                "Prometheus metrics not available (different backend configured)".to_string(),
            )
                .into_response();
        }
    };

    let encoder = TextEncoder::new();
    let metric_families = registry.gather();

    let mut buffer = Vec::new();
    if let Err(e) = encoder.encode(&metric_families, &mut buffer) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Failed to encode metrics: {}", e),
        )
            .into_response();
    }

    let output = String::from_utf8(buffer)
        .unwrap_or_else(|_| "Failed to convert metrics to string".to_string());

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/plain; version=0.0.4")
        .body(output)
        .unwrap()
        .into_response()
}
