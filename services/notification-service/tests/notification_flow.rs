//! Notification integration tests against real PostgreSQL: inbox, idempotency,
//! preferences, device tokens, push dispatch and erasure.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::http::{HeaderMap, HeaderValue};
use chummatag_authentication::{AuthUser, TokenService};
use chummatag_contracts::{
    InternalNotifyRequest, NotificationItem, RegisterDeviceRequest,
    UpdateNotificationPreferencesRequest,
};
use chummatag_notification::handlers::{
    get_preferences, internal_notify, internal_purge, list, mark_read, read_all, register_device,
    revoke_device, update_preferences,
};
use chummatag_notification::{outbox, AppState, PushError, PushSender};
use chummatag_test_utils::TestDb;
use uuid::Uuid;

#[derive(Default)]
struct RecordingPush {
    sent: Mutex<Vec<String>>,
    calls: AtomicUsize,
}

#[async_trait]
impl PushSender for RecordingPush {
    async fn send(
        &self,
        token: &str,
        _platform: &str,
        _notification: &NotificationItem,
    ) -> Result<(), PushError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.sent.lock().unwrap().push(token.to_string());
        Ok(())
    }
}

/// A sender that always fails the same way, for retry policy tests.
struct FailingPush(PushError);

#[async_trait]
impl PushSender for FailingPush {
    async fn send(
        &self,
        _token: &str,
        _platform: &str,
        _notification: &NotificationItem,
    ) -> Result<(), PushError> {
        Err(self.0.clone())
    }
}

async fn setup() -> Option<(TestDb, AppState, Arc<RecordingPush>)> {
    if !chummatag_test_utils::db_available().await {
        return None;
    }
    let db = TestDb::create().await.expect("test database");
    let settings = chummatag_config::Settings::load().expect("settings");
    let tokens = TokenService::from_settings(&settings).expect("tokens");
    let push = Arc::new(RecordingPush::default());
    let state = AppState {
        pool: db.pool.clone(),
        settings: Arc::new(settings),
        tokens,
        push: push.clone(),
    };
    Some((db, state, push))
}

fn auth(user_id: Uuid) -> AuthUser {
    AuthUser {
        user_id,
        session_id: Uuid::new_v4(),
        roles: vec!["user".into()],
    }
}

fn notify_body(user_id: Uuid, kind: &str) -> InternalNotifyRequest {
    InternalNotifyRequest {
        user_id,
        kind: kind.into(),
        title: "Hello".into(),
        body: "World".into(),
        data: serde_json::json!({}),
    }
}

fn headers(key: Option<&str>) -> HeaderMap {
    let mut map = HeaderMap::new();
    if let Some(key) = key {
        map.insert("x-idempotency-key", HeaderValue::from_str(key).unwrap());
    }
    map
}

#[tokio::test]
async fn notify_is_idempotent_and_pushes_to_active_devices() {
    let Some((db, state, push)) = setup().await else {
        return;
    };
    let user = Uuid::new_v4();

    let _ = register_device(
        axum::extract::State(state.clone()),
        auth(user),
        chummatag_common::ApiJson(RegisterDeviceRequest {
            platform: "android".into(),
            token: "device-token-1".into(),
            device_name: Some("Pixel".into()),
        }),
    )
    .await
    .unwrap();

    for _ in 0..2 {
        let _ = internal_notify(
            axum::extract::State(state.clone()),
            headers(Some("event-1")),
            chummatag_common::ApiJson(notify_body(user, "match")),
        )
        .await
        .unwrap();
    }
    let rows: i64 =
        sqlx::query_scalar("SELECT count(*) FROM notifications.notifications WHERE user_id = $1")
            .bind(user)
            .fetch_one(&state.pool)
            .await
            .unwrap();
    assert_eq!(rows, 1, "retries with the same key must not duplicate");
    let events: i64 = sqlx::query_scalar("SELECT count(*) FROM notifications.outbox_events")
        .fetch_one(&state.pool)
        .await
        .unwrap();
    assert_eq!(events, 1);

    let outcome = outbox::dispatch_pending(&state).await.unwrap();
    assert_eq!((outcome.processed, outcome.failed), (1, 0));
    assert_eq!(push.calls.load(Ordering::SeqCst), 1);
    assert_eq!(push.sent.lock().unwrap().as_slice(), ["device-token-1"]);

    // Nothing left to drain.
    let outcome = outbox::dispatch_pending(&state).await.unwrap();
    assert_eq!(outcome.processed, 0);

    db.drop().await.unwrap();
}

#[tokio::test]
async fn preferences_suppress_push_but_keep_the_inbox_entry() {
    let Some((db, state, push)) = setup().await else {
        return;
    };
    let user = Uuid::new_v4();
    let _ = register_device(
        axum::extract::State(state.clone()),
        auth(user),
        chummatag_common::ApiJson(RegisterDeviceRequest {
            platform: "android".into(),
            token: "device-token-2".into(),
            device_name: None,
        }),
    )
    .await
    .unwrap();
    let _ = update_preferences(
        axum::extract::State(state.clone()),
        auth(user),
        chummatag_common::ApiJson(UpdateNotificationPreferencesRequest {
            matches: Some(false),
            messages: None,
            safety: None,
            social: None,
        }),
    )
    .await
    .unwrap();

    let response = internal_notify(
        axum::extract::State(state.clone()),
        headers(Some("event-2")),
        chummatag_common::ApiJson(notify_body(user, "match")),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(response["queued"], false);
    let events: i64 = sqlx::query_scalar("SELECT count(*) FROM notifications.outbox_events")
        .fetch_one(&state.pool)
        .await
        .unwrap();
    assert_eq!(events, 0);

    // Inbox still has it.
    let inbox = list(axum::extract::State(state.clone()), auth(user))
        .await
        .unwrap()
        .0;
    assert_eq!(inbox.notifications.len(), 1);
    assert_eq!(inbox.unread_count, 1);
    assert_eq!(push.calls.load(Ordering::SeqCst), 0);

    db.drop().await.unwrap();
}

#[tokio::test]
async fn inbox_read_state_and_device_revocation() {
    let Some((db, state, push)) = setup().await else {
        return;
    };
    let user = Uuid::new_v4();
    let device = register_device(
        axum::extract::State(state.clone()),
        auth(user),
        chummatag_common::ApiJson(RegisterDeviceRequest {
            platform: "android".into(),
            token: "device-token-3".into(),
            device_name: None,
        }),
    )
    .await
    .unwrap()
    .0;
    let device_id: Uuid = device["id"].as_str().unwrap().parse().unwrap();

    let first = internal_notify(
        axum::extract::State(state.clone()),
        headers(Some("event-3a")),
        chummatag_common::ApiJson(notify_body(user, "message")),
    )
    .await
    .unwrap()
    .0;
    let _ = internal_notify(
        axum::extract::State(state.clone()),
        headers(Some("event-3b")),
        chummatag_common::ApiJson(notify_body(user, "safety")),
    )
    .await
    .unwrap();

    let notification_id: Uuid = first["id"].as_str().unwrap().parse().unwrap();
    let _ = mark_read(
        axum::extract::State(state.clone()),
        auth(user),
        axum::extract::Path(notification_id),
    )
    .await
    .unwrap();
    let inbox = list(axum::extract::State(state.clone()), auth(user))
        .await
        .unwrap()
        .0;
    assert_eq!(inbox.unread_count, 1);

    // Marking someone else's notification is a 404.
    let err = mark_read(
        axum::extract::State(state.clone()),
        auth(Uuid::new_v4()),
        axum::extract::Path(notification_id),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, chummatag_common::ApiError::NotFound(_)));

    let _ = read_all(axum::extract::State(state.clone()), auth(user))
        .await
        .unwrap();
    let inbox = list(axum::extract::State(state.clone()), auth(user))
        .await
        .unwrap()
        .0;
    assert_eq!(inbox.unread_count, 0);

    // Revoked devices get no push.
    let _ = revoke_device(
        axum::extract::State(state.clone()),
        auth(user),
        axum::extract::Path(device_id),
    )
    .await
    .unwrap();
    let _ = internal_notify(
        axum::extract::State(state.clone()),
        headers(Some("event-3c")),
        chummatag_common::ApiJson(notify_body(user, "social")),
    )
    .await
    .unwrap();
    outbox::dispatch_pending(&state).await.unwrap();
    assert_eq!(push.calls.load(Ordering::SeqCst), 0);

    db.drop().await.unwrap();
}

#[tokio::test]
async fn unknown_kind_is_rejected() {
    let Some((db, state, _)) = setup().await else {
        return;
    };
    let err = internal_notify(
        axum::extract::State(state.clone()),
        headers(None),
        chummatag_common::ApiJson(notify_body(Uuid::new_v4(), "marketing")),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, chummatag_common::ApiError::Unprocessable(_)));
    db.drop().await.unwrap();
}

#[tokio::test]
async fn purge_removes_tokens_inbox_preferences_and_events() {
    let Some((db, state, _)) = setup().await else {
        return;
    };
    let user = Uuid::new_v4();
    let _ = register_device(
        axum::extract::State(state.clone()),
        auth(user),
        chummatag_common::ApiJson(RegisterDeviceRequest {
            platform: "test".into(),
            token: "device-token-4".into(),
            device_name: None,
        }),
    )
    .await
    .unwrap();
    let _ = internal_notify(
        axum::extract::State(state.clone()),
        headers(Some("event-4")),
        chummatag_common::ApiJson(notify_body(user, "match")),
    )
    .await
    .unwrap();
    let _ = get_preferences(axum::extract::State(state.clone()), auth(user))
        .await
        .unwrap();

    let _ = internal_purge(
        axum::extract::State(state.clone()),
        axum::extract::Path(user),
    )
    .await
    .unwrap();

    for table in [
        "notifications.device_tokens",
        "notifications.notifications",
        "notifications.notification_preferences",
    ] {
        let count: i64 =
            sqlx::query_scalar(&format!("SELECT count(*) FROM {table} WHERE user_id = $1"))
                .bind(user)
                .fetch_one(&state.pool)
                .await
                .unwrap();
        assert_eq!(count, 0, "{table} still has rows for the purged user");
    }
    let events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM notifications.outbox_events WHERE payload->>'user_id' = $1",
    )
    .bind(user.to_string())
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(events, 0, "outbox still has events for the purged user");

    db.drop().await.unwrap();
}

#[tokio::test]
async fn retryable_push_failures_back_off_before_retrying() {
    let Some((db, state, _)) = setup().await else {
        return;
    };
    let user = Uuid::new_v4();
    let _ = register_device(
        axum::extract::State(state.clone()),
        auth(user),
        chummatag_common::ApiJson(RegisterDeviceRequest {
            platform: "android".into(),
            token: "t-retry".into(),
            device_name: None,
        }),
    )
    .await
    .unwrap();
    let _ = internal_notify(
        axum::extract::State(state.clone()),
        headers(None),
        chummatag_common::ApiJson(notify_body(user, "match")),
    )
    .await
    .unwrap();

    let state = AppState {
        push: Arc::new(FailingPush(PushError::Retryable("quota".into()))),
        ..state
    };
    let outcome = outbox::dispatch_pending(&state).await.unwrap();
    assert_eq!((outcome.processed, outcome.failed), (0, 1));
    let (attempts, due): (i32, Option<chrono::DateTime<chrono::Utc>>) =
        sqlx::query_as("SELECT attempts, next_attempt_at FROM notifications.outbox_events")
            .fetch_one(&state.pool)
            .await
            .unwrap();
    assert_eq!(attempts, 1);
    assert!(
        due.unwrap() > chrono::Utc::now(),
        "a failed push waits before its next attempt"
    );

    // Not due yet: nothing is claimed.
    let outcome = outbox::dispatch_pending(&state).await.unwrap();
    assert_eq!((outcome.processed, outcome.failed), (0, 0));

    db.drop().await.unwrap();
}

#[tokio::test]
async fn unregistered_push_tokens_are_revoked_and_the_event_closes() {
    let Some((db, state, _)) = setup().await else {
        return;
    };
    let user = Uuid::new_v4();
    let _ = register_device(
        axum::extract::State(state.clone()),
        auth(user),
        chummatag_common::ApiJson(RegisterDeviceRequest {
            platform: "android".into(),
            token: "t-dead".into(),
            device_name: None,
        }),
    )
    .await
    .unwrap();
    let _ = internal_notify(
        axum::extract::State(state.clone()),
        headers(None),
        chummatag_common::ApiJson(notify_body(user, "match")),
    )
    .await
    .unwrap();

    let state = AppState {
        push: Arc::new(FailingPush(PushError::Unregistered("gone".into()))),
        ..state
    };
    let outcome = outbox::dispatch_pending(&state).await.unwrap();
    assert_eq!(
        (outcome.processed, outcome.failed),
        (1, 0),
        "a dead token is not retried"
    );
    let revoked: Option<chrono::DateTime<chrono::Utc>> = sqlx::query_scalar(
        "SELECT revoked_at FROM notifications.device_tokens WHERE token = 't-dead'",
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert!(revoked.is_some(), "the dead token is revoked");
    let processed: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("SELECT processed_at FROM notifications.outbox_events")
            .fetch_one(&state.pool)
            .await
            .unwrap();
    assert!(processed.is_some(), "the event does not stay pending");

    db.drop().await.unwrap();
}
