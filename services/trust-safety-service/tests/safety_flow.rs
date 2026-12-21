//! Trust & safety integration tests against real PostgreSQL: blocks,
//! reports, moderation, restrictions, appeals, settings and erasure.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use chummatag_authentication::{AuthUser, TokenService};
use chummatag_common::ApiError;
use chummatag_contracts::{
    AppealRequest, BlockRequest, CreateRestrictionAdminRequest, ReportCategory, ReportRequest,
    ResolveAppealAdminRequest, ResolveReportAdminRequest, RestrictionRequest,
    UpdateSafetySettingsRequest,
};
use chummatag_platform_adapters::MatchCloser;
use chummatag_test_utils::TestDb;
use chummatag_trust_safety::handlers::{
    appeal, block, get_settings, internal_block_check, internal_create_restriction,
    internal_list_reports, internal_purge, internal_resolve_appeal, internal_resolve_report,
    list_blocks, my_restrictions, report, unblock, update_settings, AdminListQuery,
};
use chummatag_trust_safety::AppState;
use uuid::Uuid;

struct CountingCloser {
    calls: AtomicUsize,
}

#[async_trait]
impl MatchCloser for CountingCloser {
    async fn close_between(&self, _user_a: Uuid, _user_b: Uuid) -> Result<(), ApiError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

async fn setup() -> Option<(TestDb, AppState, Arc<CountingCloser>)> {
    if !chummatag_test_utils::db_available().await {
        return None;
    }
    let db = TestDb::create().await.expect("test database");
    let settings = chummatag_config::Settings::load().expect("settings");
    let tokens = TokenService::from_settings(&settings).expect("tokens");
    let closer = Arc::new(CountingCloser {
        calls: AtomicUsize::new(0),
    });
    let state = AppState {
        pool: db.pool.clone(),
        settings: Arc::new(settings),
        tokens,
        matches: Some(closer.clone()),
    };
    Some((db, state, closer))
}

fn auth(user_id: Uuid) -> AuthUser {
    AuthUser {
        user_id,
        session_id: Uuid::new_v4(),
        roles: vec!["user".into()],
    }
}

async fn new_user(pool: &sqlx::PgPool) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO identity.users (id, phone) VALUES ($1, $2)")
        .bind(id)
        .bind(format!("+1{}", id.simple()))
        .execute(pool)
        .await
        .unwrap();
    id
}

#[tokio::test]
async fn block_is_symmetric_listed_and_closes_connections() {
    let Some((db, state, closer)) = setup().await else {
        return;
    };
    let (a, b) = (new_user(&state.pool).await, new_user(&state.pool).await);

    let _ = block(
        axum::extract::State(state.clone()),
        auth(a),
        axum::Json(BlockRequest { user_id: b }),
    )
    .await
    .unwrap();
    assert_eq!(closer.calls.load(Ordering::SeqCst), 1);

    // Enforcement is symmetric even though the row is one-directional.
    for (x, y) in [(a, b), (b, a)] {
        let check = internal_block_check(
            axum::extract::State(state.clone()),
            axum::extract::Path((x, y)),
        )
        .await
        .unwrap()
        .0;
        assert!(check.blocked);
    }

    let listed = list_blocks(axum::extract::State(state.clone()), auth(a))
        .await
        .unwrap()
        .0;
    assert_eq!(listed.users.len(), 1);
    assert_eq!(listed.users[0].user_id, b);

    // Repeat blocking is idempotent (and the unique row is kept).
    let _ = block(
        axum::extract::State(state.clone()),
        auth(a),
        axum::Json(BlockRequest { user_id: b }),
    )
    .await
    .unwrap();
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM trust_safety.blocks")
        .fetch_one(&state.pool)
        .await
        .unwrap();
    assert_eq!(rows, 1);

    let _ = unblock(
        axum::extract::State(state.clone()),
        auth(a),
        axum::extract::Path(b),
    )
    .await
    .unwrap();
    let check = internal_block_check(
        axum::extract::State(state.clone()),
        axum::extract::Path((a, b)),
    )
    .await
    .unwrap()
    .0;
    assert!(!check.blocked);

    // Self-blocks are rejected.
    let err = block(
        axum::extract::State(state.clone()),
        auth(a),
        axum::Json(BlockRequest { user_id: a }),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, ApiError::Unprocessable(_)));

    db.drop().await.unwrap();
}

#[tokio::test]
async fn report_is_queued_and_resolution_applies_restriction() {
    let Some((db, state, _)) = setup().await else {
        return;
    };
    let (a, b) = (new_user(&state.pool).await, new_user(&state.pool).await);

    let acknowledged = report(
        axum::extract::State(state.clone()),
        auth(a),
        axum::Json(ReportRequest {
            target_user_id: b,
            category: ReportCategory::Harassment,
            details: Some("sending threats".into()),
            conversation_id: None,
        }),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(acknowledged.status, "open");

    let queued = internal_list_reports(
        axum::extract::State(state.clone()),
        axum::extract::Query(AdminListQuery {
            status: Some("open".into()),
            limit: None,
        }),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].target_user_id, b);

    let admin = Uuid::new_v4();
    let resolved = internal_resolve_report(
        axum::extract::State(state.clone()),
        axum::extract::Path(acknowledged.report_id),
        axum::Json(ResolveReportAdminRequest {
            resolver_id: admin,
            resolution: "action_taken".into(),
            notes: Some("confirmed harassment".into()),
            restriction: Some(RestrictionRequest {
                user_id: b,
                action: "suspend".into(),
                reason: "harassment".into(),
                expires_at: None,
            }),
        }),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(resolved["status"], "resolved");
    assert!(resolved["restriction_id"].is_string());

    let status: String =
        sqlx::query_scalar("SELECT status FROM trust_safety.reports WHERE id = $1")
            .bind(acknowledged.report_id)
            .fetch_one(&state.pool)
            .await
            .unwrap();
    assert_eq!(status, "resolved");

    // The target now sees the active restriction.
    let mine = my_restrictions(axum::extract::State(state.clone()), auth(b))
        .await
        .unwrap()
        .0;
    assert_eq!(mine.restrictions.len(), 1);
    assert_eq!(mine.restrictions[0].action, "suspend");

    // Resolving twice is a conflict.
    let err = internal_resolve_report(
        axum::extract::State(state.clone()),
        axum::extract::Path(acknowledged.report_id),
        axum::Json(ResolveReportAdminRequest {
            resolver_id: admin,
            resolution: "dismissed".into(),
            notes: None,
            restriction: None,
        }),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, ApiError::Conflict(_)));

    db.drop().await.unwrap();
}

#[tokio::test]
async fn accepted_appeal_revokes_the_restriction() {
    let Some((db, state, _)) = setup().await else {
        return;
    };
    let user_id = new_user(&state.pool).await;
    let admin = Uuid::new_v4();

    let restriction = internal_create_restriction(
        axum::extract::State(state.clone()),
        axum::Json(CreateRestrictionAdminRequest {
            created_by: admin,
            user_id,
            action: "restrict_messaging".into(),
            reason: "spam".into(),
            expires_at: None,
        }),
    )
    .await
    .unwrap()
    .0;

    let appeal_body = appeal(
        axum::extract::State(state.clone()),
        auth(user_id),
        axum::Json(AppealRequest {
            restriction_id: restriction.id,
            explanation: "It was a misunderstanding, sorry.".into(),
        }),
    )
    .await
    .unwrap()
    .0;
    let appeal_id: Uuid = appeal_body["id"].as_str().unwrap().parse().unwrap();

    // Only one open appeal per restriction.
    let err = appeal(
        axum::extract::State(state.clone()),
        auth(user_id),
        axum::Json(AppealRequest {
            restriction_id: restriction.id,
            explanation: "again".into(),
        }),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, ApiError::Conflict(_)));

    let _ = internal_resolve_appeal(
        axum::extract::State(state.clone()),
        axum::extract::Path(appeal_id),
        axum::Json(ResolveAppealAdminRequest {
            resolver_id: admin,
            status: "accepted".into(),
        }),
    )
    .await
    .unwrap();

    let revoked: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("SELECT revoked_at FROM trust_safety.restrictions WHERE id = $1")
            .bind(restriction.id)
            .fetch_one(&state.pool)
            .await
            .unwrap();
    assert!(revoked.is_some());
    // No longer active for the user.
    let mine = my_restrictions(axum::extract::State(state.clone()), auth(user_id))
        .await
        .unwrap()
        .0;
    assert!(mine.restrictions.is_empty());

    db.drop().await.unwrap();
}

#[tokio::test]
async fn safety_settings_round_trip() {
    let Some((db, state, _)) = setup().await else {
        return;
    };
    let user_id = new_user(&state.pool).await;

    let defaults = get_settings(axum::extract::State(state.clone()), auth(user_id))
        .await
        .unwrap()
        .0;
    assert!(!defaults.paused_matching && !defaults.require_mutual_interests);

    let updated = update_settings(
        axum::extract::State(state.clone()),
        auth(user_id),
        axum::Json(UpdateSafetySettingsRequest {
            require_mutual_interests: Some(true),
            paused_matching: Some(true),
        }),
    )
    .await
    .unwrap()
    .0;
    assert!(updated.paused_matching && updated.require_mutual_interests);

    // Partial update keeps the other value.
    let partial = update_settings(
        axum::extract::State(state.clone()),
        auth(user_id),
        axum::Json(UpdateSafetySettingsRequest {
            require_mutual_interests: None,
            paused_matching: Some(false),
        }),
    )
    .await
    .unwrap()
    .0;
    assert!(partial.require_mutual_interests && !partial.paused_matching);

    let empty = update_settings(
        axum::extract::State(state.clone()),
        auth(user_id),
        axum::Json(UpdateSafetySettingsRequest {
            require_mutual_interests: None,
            paused_matching: None,
        }),
    )
    .await
    .unwrap_err();
    assert!(matches!(empty, ApiError::Unprocessable(_)));

    db.drop().await.unwrap();
}

#[tokio::test]
async fn purge_removes_all_safety_data_for_a_user() {
    let Some((db, state, _)) = setup().await else {
        return;
    };
    let (a, b) = (new_user(&state.pool).await, new_user(&state.pool).await);
    let admin = Uuid::new_v4();

    let _ = block(
        axum::extract::State(state.clone()),
        auth(a),
        axum::Json(BlockRequest { user_id: b }),
    )
    .await
    .unwrap();
    let _ = report(
        axum::extract::State(state.clone()),
        auth(b),
        axum::Json(ReportRequest {
            target_user_id: a,
            category: ReportCategory::Spam,
            details: None,
            conversation_id: None,
        }),
    )
    .await
    .unwrap();
    let restriction = internal_create_restriction(
        axum::extract::State(state.clone()),
        axum::Json(CreateRestrictionAdminRequest {
            created_by: admin,
            user_id: b,
            action: "warn".into(),
            reason: "spam".into(),
            expires_at: None,
        }),
    )
    .await
    .unwrap()
    .0;
    let _ = appeal(
        axum::extract::State(state.clone()),
        auth(b),
        axum::Json(AppealRequest {
            restriction_id: restriction.id,
            explanation: "please".into(),
        }),
    )
    .await
    .unwrap();
    let _ = update_settings(
        axum::extract::State(state.clone()),
        auth(b),
        axum::Json(UpdateSafetySettingsRequest {
            require_mutual_interests: None,
            paused_matching: Some(true),
        }),
    )
    .await
    .unwrap();

    let _ = internal_purge(axum::extract::State(state.clone()), axum::extract::Path(b))
        .await
        .unwrap();

    for (table, user_column) in [
        ("trust_safety.blocks", "blocker_id"),
        ("trust_safety.blocks", "blocked_id"),
        ("trust_safety.reports", "reporter_id"),
        ("trust_safety.reports", "target_user_id"),
        ("trust_safety.restrictions", "user_id"),
        ("trust_safety.appeals", "user_id"),
        ("trust_safety.safety_settings", "user_id"),
    ] {
        let count: i64 = sqlx::query_scalar(&format!(
            "SELECT count(*) FROM {table} WHERE {user_column} = $1"
        ))
        .bind(b)
        .fetch_one(&state.pool)
        .await
        .unwrap();
        assert_eq!(
            count, 0,
            "{table}.{user_column} still has rows for the purged user"
        );
    }

    db.drop().await.unwrap();
}
