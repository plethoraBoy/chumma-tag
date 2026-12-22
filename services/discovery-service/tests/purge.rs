//! Internal purge erases a person's discovery data (sessions, rotating
//! tokens and encounter pairs) against real PostgreSQL.

use std::sync::Arc;

use axum::extract::{Path, State};
use chummatag_authentication::TokenService;
use chummatag_discovery::handlers::internal_purge;
use chummatag_discovery::AppState;
use chummatag_test_utils::TestDb;
use uuid::Uuid;

#[tokio::test]
async fn purge_erases_sessions_tokens_and_pairs() {
    if !chummatag_test_utils::db_available().await {
        return;
    }
    let db = TestDb::create().await.expect("test database");
    let settings = chummatag_config::Settings::load().expect("settings");
    let tokens = TokenService::from_settings(&settings).expect("tokens");
    let state = AppState {
        pool: db.pool.clone(),
        settings: Arc::new(settings),
        tokens,
    };

    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let (low, high) = (a.min(b), a.max(b));
    let session = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO discovery.encounter_sessions (id, user_id, expires_at, secret)
         VALUES ($1, $2, now() + interval '10 minutes', 'test-secret')",
    )
    .bind(session)
    .bind(a)
    .execute(&db.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO discovery.rotating_encounter_tokens
            (id, session_id, user_id, token_hash, epoch, expires_at)
         VALUES ($1, $2, $3, $4, 1, now() + interval '2 minutes')",
    )
    .bind(Uuid::now_v7())
    .bind(session)
    .bind(a)
    .bind(Uuid::new_v4().to_string())
    .execute(&db.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO discovery.encounter_pairs
            (id, card_id, user_a, user_b, session_a, session_b, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, now() + interval '10 minutes')",
    )
    .bind(Uuid::now_v7())
    .bind(Uuid::now_v7())
    .bind(low)
    .bind(high)
    .bind(session)
    .bind(Uuid::now_v7())
    .execute(&db.pool)
    .await
    .unwrap();

    let _ = internal_purge(State(state), Path(a)).await.expect("purge");

    let sessions: i64 =
        sqlx::query_scalar("SELECT count(*) FROM discovery.encounter_sessions WHERE user_id = $1")
            .bind(a)
            .fetch_one(&db.pool)
            .await
            .unwrap();
    let tokens: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM discovery.rotating_encounter_tokens WHERE user_id = $1",
    )
    .bind(a)
    .fetch_one(&db.pool)
    .await
    .unwrap();
    let pairs: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM discovery.encounter_pairs WHERE user_a = $1 OR user_b = $1",
    )
    .bind(a)
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!((sessions, tokens, pairs), (0, 0, 0));

    // Idempotent: a retried deletion job must not fail.
    let state2 = AppState {
        pool: db.pool.clone(),
        settings: Arc::new(chummatag_config::Settings::load().expect("settings")),
        tokens: TokenService::from_settings(&chummatag_config::Settings::load().expect("settings"))
            .expect("tokens"),
    };
    let _ = internal_purge(State(state2), Path(a))
        .await
        .expect("purge retry");
    db.drop().await.unwrap();
}
