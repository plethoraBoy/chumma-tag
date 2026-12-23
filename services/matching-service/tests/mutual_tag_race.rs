//! Race-condition tests for mutual Tag matching against real PostgreSQL.
//!
//! Two concurrent Tag transactions must produce exactly one match. The
//! advisory lock serializes them; the unique constraint on matches.pair_id is
//! the backstop.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{Duration, Utc};
use chummatag_authentication::{AuthUser, TokenService};
use chummatag_common::ApiError;
use chummatag_contracts::{
    DecisionStatus, InternalCreateConversationRequest, InternalPairView, TagDecision,
    UnmatchRequest,
};
use chummatag_matching::{
    handlers::{decide, unmatch},
    outbox, AppState,
};
use chummatag_platform_adapters::ChatOpener;
use chummatag_test_utils::TestDb;
use uuid::Uuid;

async fn setup() -> Option<(TestDb, AppState)> {
    if !chummatag_test_utils::db_available().await {
        return None;
    }
    let db = TestDb::create().await.expect("test database");
    let settings = chummatag_config::Settings::load().expect("settings");
    let tokens = TokenService::from_settings(&settings).expect("tokens");
    let state = AppState {
        pool: db.pool.clone(),
        settings: Arc::new(settings),
        tokens,
        discovery: None,
        profiles: None,
        notifier: None,
        chat: None,
        social: None,
    };
    Some((db, state))
}

fn pair_between(a: Uuid, b: Uuid) -> InternalPairView {
    let (a, b) = (a.min(b), a.max(b));
    InternalPairView {
        id: Uuid::now_v7(),
        user_a: a,
        user_b: b,
        status: "confirmed".into(),
        expires_at: Utc::now() + Duration::minutes(10),
        confirmed_at: Some(Utc::now()),
    }
}

async fn match_count(state: &AppState, pair_id: Uuid) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM matching.matches WHERE pair_id = $1")
        .bind(pair_id)
        .fetch_one(&state.pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn concurrent_mutual_tags_create_exactly_one_match() {
    let Some((db, state)) = setup().await else {
        return;
    };

    // Repeat to catch scheduling-dependent races.
    for _ in 0..8 {
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let pair = pair_between(a, b);
        let (first, second) = tokio::join!(
            decide(&state, &pair, a, TagDecision::Tag),
            decide(&state, &pair, b, TagDecision::Tag),
        );
        let first = first.expect("first decision");
        let second = second.expect("second decision");
        let matched = [&first, &second]
            .iter()
            .filter(|r| r.status == DecisionStatus::Matched)
            .count();
        assert_eq!(matched, 1, "exactly one side observes the match");
        assert_eq!(
            match_count(&state, pair.id).await,
            1,
            "exactly one match row"
        );
        assert!(first.match_id.is_some() || second.match_id.is_some());

        // Idempotent retry after matching.
        let retry = decide(&state, &pair, a, TagDecision::Tag)
            .await
            .expect("retry");
        assert_eq!(retry.status, DecisionStatus::Matched);
        assert_eq!(match_count(&state, pair.id).await, 1);
    }

    db.drop().await.unwrap();
}

#[tokio::test]
async fn tag_then_skip_never_matches() {
    let Some((db, state)) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let pair = pair_between(a, b);
    let first = decide(&state, &pair, a, TagDecision::Tag).await.unwrap();
    assert_eq!(first.status, DecisionStatus::Waiting);
    let second = decide(&state, &pair, b, TagDecision::Skip).await.unwrap();
    assert_eq!(second.status, DecisionStatus::Skipped);
    assert_eq!(match_count(&state, pair.id).await, 0);
    db.drop().await.unwrap();
}

#[tokio::test]
async fn decision_cannot_be_changed() {
    let Some((db, state)) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let pair = pair_between(a, b);
    decide(&state, &pair, a, TagDecision::Skip).await.unwrap();
    let err = decide(&state, &pair, a, TagDecision::Tag)
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::Conflict(_)), "got {err:?}");
    db.drop().await.unwrap();
}

#[tokio::test]
async fn blocked_users_cannot_decide() {
    let Some((db, state)) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let pair = pair_between(a, b);
    sqlx::query("INSERT INTO trust_safety.blocks (id, blocker_id, blocked_id) VALUES ($1,$2,$3)")
        .bind(Uuid::now_v7())
        .bind(a)
        .bind(b)
        .execute(&state.pool)
        .await
        .unwrap();
    let err = decide(&state, &pair, a, TagDecision::Tag)
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::Forbidden(_)));
    let err = decide(&state, &pair, b, TagDecision::Tag)
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::Forbidden(_)));
    db.drop().await.unwrap();
}

#[tokio::test]
async fn outsider_cannot_decide_and_expired_pair_returns_expired() {
    let Some((db, state)) = setup().await else {
        return;
    };
    let (a, b, c) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let pair = pair_between(a, b);
    let err = decide(&state, &pair, c, TagDecision::Tag)
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::Forbidden(_)));

    let mut expired = pair.clone();
    expired.id = Uuid::now_v7();
    expired.expires_at = Utc::now() - Duration::minutes(1);
    let response = decide(&state, &expired, a, TagDecision::Tag).await.unwrap();
    assert_eq!(response.status, DecisionStatus::Expired);
    db.drop().await.unwrap();
}

#[tokio::test]
async fn match_writes_outbox_event_in_same_transaction() {
    let Some((db, state)) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let pair = pair_between(a, b);
    decide(&state, &pair, a, TagDecision::Tag).await.unwrap();
    decide(&state, &pair, b, TagDecision::Tag).await.unwrap();
    let types: Vec<String> =
        sqlx::query_scalar("SELECT event_type FROM matching.outbox_events ORDER BY created_at")
            .fetch_all(&state.pool)
            .await
            .unwrap();
    assert!(types.contains(&"match.created".to_string()), "{types:?}");
    let payload: serde_json::Value = sqlx::query_scalar(
        "SELECT payload FROM matching.outbox_events WHERE event_type = 'match.created'",
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert!(payload["match_id"].is_string());
    db.drop().await.unwrap();
}

#[tokio::test]
async fn restricted_users_cannot_decide() {
    let Some((db, state)) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let pair = pair_between(a, b);
    sqlx::query(
        "INSERT INTO trust_safety.restrictions (id, user_id, action, reason, created_by)
         VALUES ($1, $2, 'restrict_matching', 'test', $3)",
    )
    .bind(Uuid::now_v7())
    .bind(a)
    .bind(Uuid::now_v7())
    .execute(&state.pool)
    .await
    .unwrap();

    let result = decide(&state, &pair, a, TagDecision::Tag).await;
    assert!(matches!(result, Err(ApiError::Forbidden(_))));
    // The peer is unaffected.
    assert!(decide(&state, &pair, b, TagDecision::Tag).await.is_ok());

    // An expired restriction no longer applies.
    sqlx::query("UPDATE trust_safety.restrictions SET expires_at = now() - interval '1 minute'")
        .execute(&state.pool)
        .await
        .unwrap();
    assert!(decide(&state, &pair, a, TagDecision::Tag).await.is_ok());
    db.drop().await.unwrap();
}

#[tokio::test]
async fn suspended_accounts_cannot_decide() {
    let Some((db, state)) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let pair = pair_between(a, b);
    // A suspension is recorded as a restriction row; 'suspend' is part of
    // MATCHING_RESTRICTIONS, so it must block decisions like a ban does.
    sqlx::query(
        "INSERT INTO trust_safety.restrictions (id, user_id, action, reason, created_by)
         VALUES ($1, $2, 'suspend', 'test', $3)",
    )
    .bind(Uuid::now_v7())
    .bind(a)
    .bind(Uuid::now_v7())
    .execute(&state.pool)
    .await
    .unwrap();

    let result = decide(&state, &pair, a, TagDecision::Tag).await;
    assert!(matches!(result, Err(ApiError::Forbidden(_))));
    // The peer is unaffected.
    assert!(decide(&state, &pair, b, TagDecision::Tag).await.is_ok());

    // An expired suspension no longer applies.
    sqlx::query("UPDATE trust_safety.restrictions SET expires_at = now() - interval '1 minute'")
        .execute(&state.pool)
        .await
        .unwrap();
    assert!(decide(&state, &pair, a, TagDecision::Tag).await.is_ok());
    db.drop().await.unwrap();
}

struct RecordingChat {
    closed: Mutex<Vec<Uuid>>,
}

#[async_trait]
impl ChatOpener for RecordingChat {
    async fn open_conversation(
        &self,
        _request: &InternalCreateConversationRequest,
    ) -> Result<(), ApiError> {
        Ok(())
    }

    async fn close_conversation(&self, match_id: Uuid) -> Result<(), ApiError> {
        self.closed.lock().unwrap().push(match_id);
        Ok(())
    }
}

#[tokio::test]
async fn unmatch_closes_the_conversation_through_the_outbox() {
    let Some((db, state)) = setup().await else {
        return;
    };
    let chat = Arc::new(RecordingChat {
        closed: Mutex::new(Vec::new()),
    });
    let state = AppState {
        chat: Some(chat.clone()),
        ..state
    };

    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let pair = pair_between(a, b);
    decide(&state, &pair, a, TagDecision::Tag).await.unwrap();
    let matched = decide(&state, &pair, b, TagDecision::Tag).await.unwrap();
    let match_id = matched.match_id.expect("a match was created");

    let _ = unmatch(
        axum::extract::State(state.clone()),
        AuthUser {
            user_id: a,
            session_id: Uuid::new_v4(),
            roles: vec!["user".into()],
        },
        axum::extract::Path(match_id),
        chummatag_common::ApiJson(UnmatchRequest {
            reason: Some("done".into()),
        }),
    )
    .await
    .unwrap();

    // Only the unmatch event needs a consumer here.
    sqlx::query("DELETE FROM matching.outbox_events WHERE event_type <> 'match.unmatched'")
        .execute(&state.pool)
        .await
        .unwrap();
    outbox::dispatch_pending(&state).await.unwrap();
    assert_eq!(
        chat.closed.lock().unwrap().as_slice(),
        [match_id],
        "the chat conversation for the match is closed"
    );

    db.drop().await.unwrap();
}
