//! Chat integration tests against real PostgreSQL, including the
//! LISTEN/NOTIFY real-time fan-out.

use std::sync::Arc;

use async_trait::async_trait;
use chummatag_authentication::{AuthUser, TokenService};
use chummatag_chat::handlers::{
    download_attachment, internal_conversation_members, internal_create_conversation,
    internal_purge, mark_read_core, send_message_core, upload_attachment, AttachmentBody,
};
use chummatag_chat::{spawn_pg_listener, AppState, ChatEnvelope};
use chummatag_common::ApiError;
use chummatag_contracts::{
    ChatServerEvent, InternalCreateConversationRequest, InternalProfileView, MessageKind,
    SendMessageRequest,
};
use chummatag_platform_adapters::ProfileLookup;
use chummatag_test_utils::TestDb;
use tokio::sync::broadcast;
use uuid::Uuid;

struct StubProfiles;

#[async_trait]
impl ProfileLookup for StubProfiles {
    async fn profile(&self, user_id: Uuid) -> Result<InternalProfileView, ApiError> {
        Ok(InternalProfileView {
            user_id,
            display_name: format!("Peer-{}", &user_id.to_string()[..4]),
            bio: String::new(),
            avatar_url: None,
            interests: vec![],
            languages: vec![],
            age: None,
        })
    }
}

struct Setup {
    db: TestDb,
    state: AppState,
    events: broadcast::Sender<ChatEnvelope>,
}

async fn setup() -> Option<Setup> {
    if !chummatag_test_utils::db_available().await {
        return None;
    }
    let db = TestDb::create().await.expect("test database");
    let settings = chummatag_config::Settings::load().expect("settings");
    let tokens = TokenService::from_settings(&settings).expect("tokens");
    let (events, _) = broadcast::channel::<ChatEnvelope>(256);
    let state = AppState {
        pool: db.pool.clone(),
        settings: Arc::new(settings),
        tokens,
        profiles: Some(Arc::new(StubProfiles)),
        events: events.clone(),
    };
    Some(Setup { db, state, events })
}

/// Insert a match row the way the matching service would own it; the chat
/// service only reads it to authorize conversation creation.
async fn create_match(state: &AppState, a: Uuid, b: Uuid) -> Uuid {
    let match_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO matching.matches (id, pair_id, user_a, user_b)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(match_id)
    .bind(Uuid::now_v7())
    .bind(a.min(b))
    .bind(a.max(b))
    .execute(&state.pool)
    .await
    .unwrap();
    match_id
}

async fn open_conversation(state: &AppState, a: Uuid, b: Uuid) -> Uuid {
    let pair = (a.min(b), a.max(b));
    internal_create_conversation(
        axum::extract::State(state.clone()),
        chummatag_common::ApiJson(InternalCreateConversationRequest {
            match_id: create_match(state, a, b).await,
            user_a: pair.0,
            user_b: pair.1,
        }),
    )
    .await
    .unwrap()
    .0["id"]
        .as_str()
        .and_then(|s| s.parse().ok())
        .expect("conversation id")
}

fn text(body: &str) -> SendMessageRequest {
    SendMessageRequest {
        kind: MessageKind::Text,
        body: Some(body.into()),
        ciphertext: None,
        message_type: None,
        device_id: None,
        envelopes: vec![],
        attachment_id: None,
    }
}

#[tokio::test]
async fn conversation_is_created_once_and_messages_flow() {
    let Some(Setup { db, state, events }) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let match_id = create_match(&state, a, b).await;
    let pair = (a.min(b), a.max(b));

    // Idempotent internal creation.
    for _ in 0..2 {
        let body = internal_create_conversation(
            axum::extract::State(state.clone()),
            chummatag_common::ApiJson(InternalCreateConversationRequest {
                match_id,
                user_a: pair.0,
                user_b: pair.1,
            }),
        )
        .await
        .unwrap();
        assert!(body.0["id"].is_string());
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM messaging.conversations")
        .fetch_one(&state.pool)
        .await
        .unwrap();
    assert_eq!(count, 1);

    let conversation_id = open_conversation(&state, a, b).await;

    // Real-time: the LISTEN/NOTIFY bridge must deliver the message to each
    // participant (envelopes are filtered per user, so one event per user).
    spawn_pg_listener(state.pool.clone(), events.clone())
        .await
        .expect("listener starts");
    let mut rx = events.subscribe();
    let message = send_message_core(&state, conversation_id, a, text("hello there"))
        .await
        .unwrap();
    let mut seen = std::collections::HashSet::new();
    for _ in 0..2 {
        let envelope = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
            .await
            .expect("listener delivers within 5s")
            .expect("broadcast ok");
        assert_eq!(envelope.recipients.len(), 1, "one event per user");
        seen.insert(envelope.recipients[0]);
        match envelope.event {
            ChatServerEvent::Message { message: pushed } => {
                assert_eq!(pushed.id, message.id);
                assert!(pushed.envelopes.is_empty(), "no envelopes for this send");
            }
            other => panic!("unexpected event {other:?}"),
        }
    }
    assert!(seen.contains(&a) && seen.contains(&b), "both participants");

    // A non-participant cannot read or send.
    let outsider = Uuid::new_v4();
    assert!(matches!(
        send_message_core(&state, conversation_id, outsider, text("hi"))
            .await
            .unwrap_err(),
        ApiError::NotFound(_)
    ));

    db.drop().await.unwrap();
}

#[tokio::test]
async fn blocked_peer_cannot_exchange_messages() {
    let Some(Setup { db, state, .. }) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let conversation_id = open_conversation(&state, a, b).await;
    sqlx::query("INSERT INTO trust_safety.blocks (id, blocker_id, blocked_id) VALUES ($1,$2,$3)")
        .bind(Uuid::now_v7())
        .bind(a)
        .bind(b)
        .execute(&state.pool)
        .await
        .unwrap();
    for sender in [a, b] {
        assert!(matches!(
            send_message_core(&state, conversation_id, sender, text("hi"))
                .await
                .unwrap_err(),
            ApiError::Forbidden(_)
        ));
    }
    db.drop().await.unwrap();
}

#[tokio::test]
async fn read_receipts_update_unread_state() {
    let Some(Setup { db, state, .. }) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let conversation_id = open_conversation(&state, a, b).await;
    let first = send_message_core(&state, conversation_id, a, text("one"))
        .await
        .unwrap();
    let second = send_message_core(&state, conversation_id, a, text("two"))
        .await
        .unwrap();

    mark_read_core(&state, conversation_id, b, second.id)
        .await
        .unwrap();
    let unread: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM messaging.messages
         WHERE conversation_id = $1 AND sender_id <> $2 AND read_at IS NULL",
    )
    .bind(conversation_id)
    .bind(b)
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(unread, 0);
    let read: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("SELECT read_at FROM messaging.messages WHERE id = $1")
            .bind(first.id)
            .fetch_one(&state.pool)
            .await
            .unwrap();
    assert!(read.is_some());
    db.drop().await.unwrap();
}

#[tokio::test]
async fn attachments_are_validated_and_stored() {
    let Some(Setup { db, state, .. }) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let conversation_id = open_conversation(&state, a, b).await;
    let user = AuthUser {
        user_id: a,
        session_id: Uuid::new_v4(),
        roles: vec!["user".into()],
    };

    let png_1x1 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
    let response = upload_attachment(
        axum::extract::State(state.clone()),
        user.clone(),
        axum::extract::Path(conversation_id),
        chummatag_common::ApiJson(AttachmentBody {
            mime: "image/png".into(),
            data_base64: png_1x1.into(),
            encrypted: false,
        }),
    )
    .await
    .unwrap();
    assert!(response.0.url.starts_with("/media/chat/"));

    // Reject non-image mime.
    let err = upload_attachment(
        axum::extract::State(state.clone()),
        user,
        axum::extract::Path(conversation_id),
        chummatag_common::ApiJson(AttachmentBody {
            mime: "application/pdf".into(),
            data_base64: png_1x1.into(),
            encrypted: false,
        }),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, ApiError::Unprocessable(_)));

    db.drop().await.unwrap();
}

#[tokio::test]
async fn purge_erases_content_and_closes_conversations() {
    let Some(Setup { db, state, .. }) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let conversation_id = open_conversation(&state, a, b).await;
    send_message_core(&state, conversation_id, a, text("secret words"))
        .await
        .unwrap();

    let _ = internal_purge(axum::extract::State(state.clone()), axum::extract::Path(a))
        .await
        .unwrap();

    let body: Option<String> = sqlx::query_scalar(
        "SELECT body FROM messaging.messages WHERE conversation_id = $1 AND sender_id = $2",
    )
    .bind(conversation_id)
    .bind(a)
    .fetch_optional(&state.pool)
    .await
    .unwrap();
    assert_eq!(body.as_deref(), Some(""));
    let status: String =
        sqlx::query_scalar("SELECT status FROM messaging.conversations WHERE id = $1")
            .bind(conversation_id)
            .fetch_one(&state.pool)
            .await
            .unwrap();
    assert_eq!(status, "closed");
    db.drop().await.unwrap();
}

#[tokio::test]
async fn restricted_peer_cannot_message() {
    let Some(Setup { db, state, .. }) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let conversation_id = open_conversation(&state, a, b).await;
    sqlx::query(
        "INSERT INTO trust_safety.restrictions (id, user_id, action, reason, created_by)
         VALUES ($1, $2, 'restrict_messaging', 'test', $3)",
    )
    .bind(Uuid::now_v7())
    .bind(a)
    .bind(Uuid::now_v7())
    .execute(&state.pool)
    .await
    .unwrap();

    let err = send_message_core(&state, conversation_id, a, text("hi"))
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::Forbidden(_)));
    // The other participant is unaffected.
    send_message_core(&state, conversation_id, b, text("hi"))
        .await
        .unwrap();
    db.drop().await.unwrap();
}

fn auth(user_id: Uuid) -> AuthUser {
    AuthUser {
        user_id,
        session_id: Uuid::new_v4(),
        roles: vec!["user".into()],
    }
}

#[tokio::test]
async fn attachment_download_requires_conversation_membership() {
    let Some(Setup { db, state, .. }) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let conversation_id = open_conversation(&state, a, b).await;
    let upload = upload_attachment(
        axum::extract::State(state.clone()),
        auth(a),
        axum::extract::Path(conversation_id),
        chummatag_common::ApiJson(AttachmentBody {
            mime: "image/png".into(),
            // A real 1x1 PNG: the upload path now verifies magic numbers.
            data_base64: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==".into(),
            encrypted: false,
        }),
    )
    .await
    .unwrap()
    .0;
    let file = upload.url.rsplit('/').next().unwrap().to_string();

    // The peer participant can download...
    assert!(download_attachment(
        axum::extract::State(state.clone()),
        auth(b),
        axum::extract::Path(file.clone()),
    )
    .await
    .is_ok());
    // ...but an outsider cannot, even with the exact URL.
    assert!(matches!(
        download_attachment(
            axum::extract::State(state.clone()),
            auth(Uuid::new_v4()),
            axum::extract::Path(file.clone()),
        )
        .await,
        Err(ApiError::NotFound(_))
    ));
    // Path traversal is rejected before touching the filesystem.
    assert!(matches!(
        download_attachment(
            axum::extract::State(state.clone()),
            auth(b),
            axum::extract::Path("../identity".to_string()),
        )
        .await,
        Err(ApiError::NotFound(_))
    ));
    // After a block, the media is no longer served.
    sqlx::query("INSERT INTO trust_safety.blocks (id, blocker_id, blocked_id) VALUES ($1,$2,$3)")
        .bind(Uuid::now_v7())
        .bind(a)
        .bind(b)
        .execute(&state.pool)
        .await
        .unwrap();
    assert!(matches!(
        download_attachment(
            axum::extract::State(state.clone()),
            auth(b),
            axum::extract::Path(file.clone()),
        )
        .await,
        Err(ApiError::NotFound(_))
    ));

    let _ = tokio::fs::remove_file(
        std::path::PathBuf::from(&state.settings.uploads_dir)
            .join("chat")
            .join(file),
    )
    .await;
    db.drop().await.unwrap();
}

#[tokio::test]
async fn internal_members_lists_participants_and_404s_unknown_conversations() {
    let Some(Setup { db, state, .. }) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let conversation = open_conversation(&state, a, b).await;

    let members = internal_conversation_members(
        axum::extract::State(state.clone()),
        axum::extract::Path(conversation),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(members.conversation_id, conversation);
    let mut ids = members.user_ids;
    ids.sort();
    let mut expected = vec![a, b];
    expected.sort();
    assert_eq!(ids, expected, "both participants are listed");

    let missing = internal_conversation_members(
        axum::extract::State(state.clone()),
        axum::extract::Path(Uuid::new_v4()),
    )
    .await
    .unwrap_err();
    assert!(matches!(missing, ApiError::NotFound(_)));

    db.drop().await.unwrap();
}
