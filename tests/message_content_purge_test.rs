#![cfg(feature = "server")]
//! One-time cleanup of stored message content for `turn_off_message_logging`.
//!
//! Request logs written before every endpoint honoured the setting can hold prompt and
//! response text. On start with the setting on, that content is cleared once; the
//! `admin purge-message-content` command clears it on demand.

use ultrallm::proxy::database::{
    purge_message_content_on_startup, DatabaseAdapter, DatabaseAdapterFactory, RequestLog,
};
use uuid::Uuid;

async fn sqlite_db() -> Box<dyn DatabaseAdapter> {
    let db = DatabaseAdapterFactory::create("sqlite::memory:", None)
        .await
        .expect("create database");
    db.initialize().await.expect("migrations");
    db
}

async fn insert_log(
    db: &dyn DatabaseAdapter,
    request: Option<&str>,
    response: Option<&str>,
) -> Uuid {
    let id = Uuid::new_v4();
    db.request_logs()
        .create(RequestLog {
            id,
            user_id: None,
            api_key_id: None,
            model: "gpt-4o".into(),
            provider: "openai".into(),
            endpoint: "/v1/embeddings".into(),
            method: "POST".into(),
            status_code: 200,
            request_body: request.map(str::to_string),
            response_body: response.map(str::to_string),
            error_message: None,
            latency_ms: 12,
            input_tokens: Some(3),
            output_tokens: Some(4),
            cost: None,
            created_at: chrono::Utc::now(),
        })
        .await
        .expect("insert log");
    id
}

async fn bodies(
    db: &dyn DatabaseAdapter,
    id: Uuid,
) -> (Option<String>, Option<String>, Option<i32>) {
    let log = db
        .request_logs()
        .find_by_id(id)
        .await
        .expect("find")
        .expect("log exists");
    (log.request_body, log.response_body, log.input_tokens)
}

#[tokio::test]
async fn startup_clears_content_when_message_logging_is_off() {
    let db = sqlite_db().await;
    let with_content = insert_log(
        db.as_ref(),
        Some(r#"{"input":"a stored prompt"}"#),
        Some(r#"{"data":[{"embedding":[0.1]}]}"#),
    )
    .await;
    let empty = insert_log(db.as_ref(), None, None).await;

    let cleared = purge_message_content_on_startup(db.as_ref(), true)
        .await
        .expect("purge");
    assert_eq!(cleared, Some(1));

    let (req, resp, tokens) = bodies(db.as_ref(), with_content).await;
    assert_eq!((req, resp), (None, None));
    assert_eq!(tokens, Some(3), "metadata is kept");
    assert_eq!(bodies(db.as_ref(), empty).await.0, None);
    assert_eq!(
        db.request_logs().count().await.unwrap(),
        2,
        "no rows deleted"
    );
}

#[tokio::test]
async fn startup_leaves_content_when_setting_is_off() {
    let db = sqlite_db().await;
    let id = insert_log(db.as_ref(), Some("prompt"), Some("answer")).await;

    let cleared = purge_message_content_on_startup(db.as_ref(), false)
        .await
        .expect("purge");
    assert_eq!(cleared, None);
    let (req, resp, _) = bodies(db.as_ref(), id).await;
    assert!(req.is_some() && resp.is_some());

    // No marker was recorded, so turning the setting on later still runs the cleanup.
    let cleared = purge_message_content_on_startup(db.as_ref(), true)
        .await
        .expect("purge");
    assert_eq!(cleared, Some(1));
}

#[tokio::test]
async fn startup_cleanup_runs_once() {
    let db = sqlite_db().await;
    insert_log(db.as_ref(), Some("prompt"), None).await;
    assert_eq!(
        purge_message_content_on_startup(db.as_ref(), true)
            .await
            .unwrap(),
        Some(1)
    );

    // Second start: the marker is recorded, so nothing runs, even for new rows.
    let later = insert_log(db.as_ref(), Some("kept"), None).await;
    assert_eq!(
        purge_message_content_on_startup(db.as_ref(), true)
            .await
            .unwrap(),
        None
    );
    assert_eq!(bodies(db.as_ref(), later).await.0.as_deref(), Some("kept"));
}

#[tokio::test]
async fn manual_purge_is_idempotent() {
    let db = sqlite_db().await;
    insert_log(db.as_ref(), Some("prompt"), Some("answer")).await;
    insert_log(db.as_ref(), None, Some("answer")).await;
    insert_log(db.as_ref(), None, None).await;

    let logs = db.request_logs();
    assert_eq!(logs.count_with_message_content().await.unwrap(), 2);
    assert_eq!(logs.purge_message_content().await.unwrap(), 2);
    assert_eq!(logs.count_with_message_content().await.unwrap(), 0);
    assert_eq!(logs.purge_message_content().await.unwrap(), 0);

    // The manual command records the marker, so the startup step does not repeat it.
    assert_eq!(
        purge_message_content_on_startup(db.as_ref(), true)
            .await
            .unwrap(),
        None
    );
}

/// Same behaviour on PostgreSQL when `DATABASE_URL` points at one (as in CI).
#[tokio::test]
async fn purge_on_postgres() {
    let Ok(url) = std::env::var("DATABASE_URL") else {
        return;
    };
    if !url.starts_with("postgres") {
        return;
    }
    let db = DatabaseAdapterFactory::create(&url, None)
        .await
        .expect("connect");
    db.initialize().await.expect("migrations");

    // Manual purge clears content and records the marker.
    let id = insert_log(db.as_ref(), Some("prompt"), Some("answer")).await;
    let logs = db.request_logs();
    assert!(logs.purge_message_content().await.unwrap() >= 1);
    assert_eq!(logs.purge_message_content().await.unwrap(), 0);
    let (req, resp, tokens) = bodies(db.as_ref(), id).await;
    assert_eq!((req, resp, tokens), (None, None, Some(3)));

    // With the marker recorded, the startup step is a no-op.
    let later = insert_log(db.as_ref(), Some("kept"), None).await;
    assert_eq!(
        purge_message_content_on_startup(db.as_ref(), true)
            .await
            .unwrap(),
        None
    );
    assert_eq!(bodies(db.as_ref(), later).await.0.as_deref(), Some("kept"));
    // Setting off: untouched.
    assert_eq!(
        purge_message_content_on_startup(db.as_ref(), false)
            .await
            .unwrap(),
        None
    );
    assert_eq!(bodies(db.as_ref(), later).await.0.as_deref(), Some("kept"));
}
