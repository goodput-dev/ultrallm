#![cfg(feature = "server")]
//! Request-log retention: `general_settings.maximum_spend_logs_retention_period` deletes
//! rows older than the period, at startup and on each sweep, and keeps newer rows.

use chrono::{Duration, Utc};
use std::sync::Arc;
use ultrallm::proxy::config::{GeneralSettings, PoolConfig, ProxyConfig};
use ultrallm::proxy::database::retention::sweep_request_logs;
use ultrallm::proxy::database::{DatabaseAdapter, DatabaseAdapterFactory, RequestLog};
use ultrallm::proxy::server::ProxyServer;
use uuid::Uuid;

async fn open(url: &str) -> Arc<dyn DatabaseAdapter> {
    let db = DatabaseAdapterFactory::create(url, None)
        .await
        .expect("open database");
    db.initialize().await.expect("migrate database");
    Arc::from(db)
}

fn log(age: Duration) -> RequestLog {
    RequestLog {
        id: Uuid::new_v4(),
        user_id: None,
        api_key_id: None,
        model: "retention-test".into(),
        provider: "openai".into(),
        endpoint: "/v1/chat/completions".into(),
        method: "POST".into(),
        status_code: 200,
        request_body: Some(r#"{"messages":[{"role":"user","content":"hi"}]}"#.into()),
        response_body: Some(r#"{"choices":[]}"#.into()),
        error_message: None,
        latency_ms: 5,
        input_tokens: Some(1),
        output_tokens: Some(1),
        cost: None,
        created_at: Utc::now() - age,
    }
}

async fn exists(db: &dyn DatabaseAdapter, id: Uuid) -> bool {
    db.request_logs().find_by_id(id).await.unwrap().is_some()
}

async fn sweep_keeps_new_rows_and_deletes_old(db: Arc<dyn DatabaseAdapter>) {
    let old = db
        .request_logs()
        .create(log(Duration::days(40)))
        .await
        .unwrap();
    let recent = db
        .request_logs()
        .create(log(Duration::hours(1)))
        .await
        .unwrap();
    let deleted = sweep_request_logs(db.as_ref(), Duration::days(30))
        .await
        .unwrap();
    assert!(deleted >= 1);
    assert!(!exists(db.as_ref(), old.id).await, "old row kept");
    assert!(exists(db.as_ref(), recent.id).await, "recent row deleted");
    // A second sweep has nothing of ours left to delete.
    sweep_request_logs(db.as_ref(), Duration::days(30))
        .await
        .unwrap();
    assert!(exists(db.as_ref(), recent.id).await);
}

#[tokio::test]
async fn sweep_sqlite() {
    sweep_keeps_new_rows_and_deletes_old(open("sqlite::memory:").await).await;
}

#[tokio::test]
async fn sweep_postgres_when_configured() {
    match std::env::var("DATABASE_URL") {
        Ok(url) if url.starts_with("postgres") => {
            sweep_keeps_new_rows_and_deletes_old(open(&url).await).await
        }
        _ => eprintln!("DATABASE_URL is not PostgreSQL; skipping"),
    }
}

fn config(db_url: &str, period: Option<&str>) -> ProxyConfig {
    let mut config = ProxyConfig::default_dev();
    if let Some(db) = config.ultrallm_database.as_mut() {
        db.url = db_url.to_string();
        db.pool = Some(PoolConfig {
            max_connections: Some(1),
            min_connections: Some(1),
            connect_timeout: Some(30),
            idle_timeout: None,
        });
    }
    if let Some(auth) = config.ultrallm_auth.as_mut() {
        auth.master_key = Some(format!("sk-test-{}", Uuid::new_v4().simple()));
    }
    let general = config
        .general_settings
        .get_or_insert_with(GeneralSettings::default);
    general.maximum_spend_logs_retention_period = period.map(str::to_string);
    config
}

#[tokio::test]
async fn server_sweeps_at_startup() {
    let dir = tempfile::tempdir().unwrap();
    let url = format!(
        "sqlite://{}?mode=rwc",
        dir.path().join("retention.db").display()
    );
    let (old, recent) = {
        let db = open(&url).await;
        let old = db
            .request_logs()
            .create(log(Duration::days(40)))
            .await
            .unwrap();
        let recent = db
            .request_logs()
            .create(log(Duration::hours(1)))
            .await
            .unwrap();
        (old.id, recent.id)
    };

    let _server = ProxyServer::new(config(&url, Some("30d")))
        .await
        .expect("server init");

    let db = open(&url).await;
    let mut gone = false;
    for _ in 0..100 {
        if !exists(db.as_ref(), old).await {
            gone = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(gone, "the startup sweep did not delete the old row");
    assert!(exists(db.as_ref(), recent).await, "recent row deleted");
}

#[tokio::test]
async fn server_without_retention_keeps_rows() {
    let dir = tempfile::tempdir().unwrap();
    let url = format!("sqlite://{}?mode=rwc", dir.path().join("keep.db").display());
    let old = {
        let db = open(&url).await;
        db.request_logs()
            .create(log(Duration::days(400)))
            .await
            .unwrap()
            .id
    };
    let _server = ProxyServer::new(config(&url, None))
        .await
        .expect("server init");
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(exists(open(&url).await.as_ref(), old).await);
}

#[tokio::test]
async fn invalid_retention_period_fails_startup() {
    let err = ProxyServer::new(config("sqlite::memory:", Some("thirty days")))
        .await
        .err()
        .expect("startup should fail");
    assert!(
        format!("{err:#}").contains("maximum_spend_logs_retention_period"),
        "error should name the setting: {err:#}"
    );
}
