#![cfg(feature = "server")]
//! `GET /health` reports how long the server has been up, as seconds and as text.
//! The admin UI's Health page renders `uptime_seconds`; before v0.2.1 the field was
//! missing and the page showed "NaN".

use serde_json::Value;
use ultrallm::proxy::config::{PoolConfig, ProxyConfig};
use ultrallm::proxy::server::ProxyServer;

#[tokio::test]
async fn health_reports_uptime() {
    let mut config = ProxyConfig::default_dev();
    if let Some(db) = config.ultrallm_database.as_mut() {
        db.url = "sqlite::memory:".to_string();
        db.pool = Some(PoolConfig {
            max_connections: Some(1),
            min_connections: Some(1),
            connect_timeout: Some(30),
            idle_timeout: None,
        });
    }
    if let Some(auth) = config.ultrallm_auth.as_mut() {
        auth.master_key = Some(format!(
            "sk-master-{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        ));
    }
    let server = ProxyServer::new(config).await.expect("server init");
    let app = server.create_router();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let body: Value = reqwest::get(format!("http://{addr}/health"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(body["status"], "healthy");
    let secs = body["uptime_seconds"]
        .as_u64()
        .expect("uptime_seconds is a number");
    assert!(secs < 600, "uptime of a fresh server: {secs}");
    let text = body["uptime"].as_str().expect("uptime is a string");
    assert!(
        text.ends_with('s') && text != "unknown",
        "uptime text: {text}"
    );
}
