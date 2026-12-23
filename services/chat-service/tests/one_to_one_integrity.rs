//! One-to-one integrity enforced by PostgreSQL itself: exactly two owners,
//! exactly two participants, unique active conversations per pair, immutable
//! ownership, and owner-only messages/attachments.

use std::sync::Arc;

use chummatag_authentication::TokenService;
use chummatag_chat::handlers::internal_create_conversation;
use chummatag_chat::{AppState, ChatEnvelope};
use chummatag_contracts::InternalCreateConversationRequest;
use chummatag_test_utils::TestDb;
use tokio::sync::broadcast;
use uuid::Uuid;

struct Setup {
    db: TestDb,
    state: AppState,
}

async fn setup() -> Option<Setup> {
    if !chummatag_test_utils::db_available().await {
        return None;
    }
    let db = TestDb::create().await.expect("test database");
    let settings = chummatag_config::Settings::load().expect("settings");
    let tokens = TokenService::from_settings(&settings).expect("tokens");
    let (events, _) = broadcast::channel::<ChatEnvelope>(64);
    let state = AppState {
        pool: db.pool.clone(),
        settings: Arc::new(settings),
        tokens,
        profiles: None,
        events,
    };
    Some(Setup { db, state })
}

/// Insert a match row the way the matching service would own it, so the
/// chat service's match validation has a real source of truth to read.
async fn create_match(state: &AppState, a: Uuid, b: Uuid, status: &str) -> Uuid {
    let match_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO matching.matches (id, pair_id, user_a, user_b, status)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(match_id)
    .bind(Uuid::now_v7())
    .bind(a.min(b))
    .bind(a.max(b))
    .bind(status)
    .execute(&state.pool)
    .await
    .expect("match row");
    match_id
}

async fn open(state: &AppState, a: Uuid, b: Uuid) -> Uuid {
    let match_id = create_match(state, a, b, "active").await;
    let (a, b) = (a.min(b), a.max(b));
    internal_create_conversation(
        axum::extract::State(state.clone()),
        chummatag_common::ApiJson(InternalCreateConversationRequest {
            match_id,
            user_a: a,
            user_b: b,
        }),
    )
    .await
    .expect("conversation created")
    .0["id"]
        .as_str()
        .and_then(|s| s.parse().ok())
        .expect("conversation id")
}

async fn try_open(
    state: &AppState,
    match_id: Uuid,
    a: Uuid,
    b: Uuid,
) -> Result<Uuid, chummatag_common::ApiError> {
    internal_create_conversation(
        axum::extract::State(state.clone()),
        chummatag_common::ApiJson(InternalCreateConversationRequest {
            match_id,
            user_a: a,
            user_b: b,
        }),
    )
    .await
    .map(|body| {
        body.0["id"]
            .as_str()
            .and_then(|s| s.parse().ok())
            .expect("conversation id")
    })
}

#[tokio::test]
async fn a_foreign_participant_cannot_be_added() {
    let Some(Setup { db, state }) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let conversation = open(&state, a, b).await;

    let outsider = Uuid::new_v4();
    let result = sqlx::query(
        "INSERT INTO messaging.conversation_participants (conversation_id, user_id)
         VALUES ($1, $2)",
    )
    .bind(conversation)
    .bind(outsider)
    .execute(&state.pool)
    .await;
    assert!(result.is_err(), "a third participant must be rejected");

    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM messaging.conversation_participants WHERE conversation_id = $1",
    )
    .bind(conversation)
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(count, 2);
    db.drop().await.unwrap();
}

#[tokio::test]
async fn a_participant_cannot_be_removed() {
    let Some(Setup { db, state }) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let conversation = open(&state, a, b).await;

    let result = sqlx::query(
        "DELETE FROM messaging.conversation_participants
         WHERE conversation_id = $1 AND user_id = $2",
    )
    .bind(conversation)
    .bind(a)
    .execute(&state.pool)
    .await;
    assert!(
        result.is_err(),
        "a conversation must keep exactly two participants"
    );
    db.drop().await.unwrap();
}

#[tokio::test]
async fn a_conversation_cannot_exist_without_participants() {
    let Some(Setup { db, state }) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let (a, b) = (a.min(b), a.max(b));
    let mut tx = state.pool.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO messaging.conversations (id, match_id, user_a, user_b)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(Uuid::now_v7())
    .bind(Uuid::now_v7())
    .bind(a)
    .bind(b)
    .execute(&mut *tx)
    .await
    .unwrap();
    let commit = tx.commit().await;
    assert!(commit.is_err(), "deferred check must abort the commit");
    db.drop().await.unwrap();
}

#[tokio::test]
async fn owners_are_immutable() {
    let Some(Setup { db, state }) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let conversation = open(&state, a, b).await;

    let result = sqlx::query("UPDATE messaging.conversations SET user_a = $2 WHERE id = $1")
        .bind(conversation)
        .bind(Uuid::new_v4())
        .execute(&state.pool)
        .await;
    assert!(result.is_err(), "ownership is immutable");
    db.drop().await.unwrap();
}

#[tokio::test]
async fn at_most_one_active_conversation_per_pair() {
    let Some(Setup { db, state }) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let first = open(&state, a, b).await;
    // A different match for the same pair resolves to the same conversation.
    let second = open(&state, a, b).await;
    assert_eq!(first, second);
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM messaging.conversations WHERE status = 'active'
           AND user_a = $1 AND user_b = $2",
    )
    .bind(a.min(b))
    .bind(a.max(b))
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(count, 1);
    db.drop().await.unwrap();
}

#[tokio::test]
async fn concurrent_creation_yields_exactly_one_conversation() {
    let Some(Setup { db, state }) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let (s1, s2) = (state.clone(), state.clone());
    let (r1, r2) = tokio::join!(
        tokio::spawn(async move { open(&s1, a, b).await }),
        tokio::spawn(async move { open(&s2, a, b).await })
    );
    let (id1, id2) = (r1.unwrap(), r2.unwrap());
    assert_eq!(
        id1, id2,
        "concurrent requests must converge on one conversation"
    );
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM messaging.conversations WHERE user_a = $1 AND user_b = $2",
    )
    .bind(a.min(b))
    .bind(a.max(b))
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(count, 1);
    db.drop().await.unwrap();
}

#[tokio::test]
async fn a_message_sender_must_be_an_owner() {
    let Some(Setup { db, state }) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let conversation = open(&state, a, b).await;
    let outsider = Uuid::new_v4();
    let result = sqlx::query(
        "INSERT INTO messaging.messages (id, conversation_id, sender_id, kind, body)
         VALUES ($1, $2, $3, 'text', 'hi')",
    )
    .bind(Uuid::now_v7())
    .bind(conversation)
    .bind(outsider)
    .execute(&state.pool)
    .await;
    assert!(result.is_err(), "only the two owners can write messages");
    db.drop().await.unwrap();
}

#[tokio::test]
async fn a_conversation_requires_an_existing_match() {
    let Some(Setup { db, state }) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let result = try_open(&state, Uuid::now_v7(), a, b).await;
    assert!(result.is_err(), "no match means no conversation");
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM messaging.conversations")
        .fetch_one(&state.pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
    db.drop().await.unwrap();
}

#[tokio::test]
async fn a_conversation_rejects_an_unmatched_match() {
    let Some(Setup { db, state }) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let match_id = create_match(&state, a, b, "unmatched").await;
    let result = try_open(&state, match_id, a, b).await;
    assert!(
        result.is_err(),
        "an unmatched match cannot open a conversation"
    );
    db.drop().await.unwrap();
}

#[tokio::test]
async fn a_conversation_rejects_a_match_for_another_pair() {
    let Some(Setup { db, state }) = setup().await else {
        return;
    };
    let (a, b, c) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let match_id = create_match(&state, a, b, "active").await;
    let result = try_open(&state, match_id, a, c).await;
    assert!(
        result.is_err(),
        "a match only authorizes its own two participants"
    );
    db.drop().await.unwrap();
}
