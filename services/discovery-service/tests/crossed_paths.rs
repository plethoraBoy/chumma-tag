//! Crossed-path cards honor blocks symmetrically, against real PostgreSQL.

use std::sync::Arc;

use axum::extract::State;
use chummatag_authentication::{AuthUser, TokenService};
use chummatag_discovery::handlers::crossed_paths;
use chummatag_discovery::AppState;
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
    };
    Some((db, state))
}

fn auth(user_id: Uuid) -> AuthUser {
    AuthUser {
        user_id,
        session_id: Uuid::new_v4(),
        roles: vec!["user".into()],
    }
}

async fn confirmed_pair(state: &AppState, a: Uuid, b: Uuid) -> Uuid {
    let id = Uuid::now_v7();
    let (low, high) = (a.min(b), a.max(b));
    sqlx::query(
        "INSERT INTO discovery.encounter_pairs
            (id, card_id, user_a, user_b, session_a, session_b, status, confirmed_at, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, 'confirmed', now(), now() + interval '10 minutes')",
    )
    .bind(id)
    .bind(Uuid::now_v7())
    .bind(low)
    .bind(high)
    .bind(Uuid::now_v7())
    .bind(Uuid::now_v7())
    .execute(&state.pool)
    .await
    .unwrap();
    id
}

#[tokio::test]
async fn a_block_hides_an_existing_pair_from_crossed_paths() {
    let Some((db, state)) = setup().await else {
        return;
    };
    let (a, b, c) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let blocked_pair = confirmed_pair(&state, a, b).await;
    let visible_pair = confirmed_pair(&state, a, c).await;

    // Either direction of a block hides the pair.
    sqlx::query("INSERT INTO trust_safety.blocks (id, blocker_id, blocked_id) VALUES ($1, $2, $3)")
        .bind(Uuid::now_v7())
        .bind(b)
        .bind(a)
        .execute(&db.pool)
        .await
        .unwrap();

    let cards = crossed_paths(State(state), auth(a)).await.unwrap().0.cards;
    assert_eq!(cards.len(), 1, "the blocked pair is hidden");
    assert_eq!(cards[0].pair_id, visible_pair);
    assert!(cards.iter().all(|card| card.pair_id != blocked_pair));

    db.drop().await.unwrap();
}
