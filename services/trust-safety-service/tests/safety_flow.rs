//! Trust & safety integration tests against real PostgreSQL: blocks,
//! reports, moderation, restrictions, appeals, settings and erasure.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use chummatag_authentication::{AuthUser, TokenService};
use chummatag_common::ApiError;
use chummatag_contracts::{
    AddTrustedContactRequest, AppealRequest, BlockRequest, CreateRestrictionAdminRequest,
    EvidenceSubmitRequest, InternalConversationMembers, ReportCategory, ReportRequest,
    ResolveAppealAdminRequest, ResolveCheckInRequest, ResolveReportAdminRequest,
    RestrictionRequest, StartCheckInRequest, UpdateSafetySettingsRequest,
};
use chummatag_platform_adapters::{ConversationLookup, MatchCloser};
use chummatag_test_utils::TestDb;
use chummatag_trust_safety::handlers::{
    add_trusted_contact, appeal, block, get_settings, internal_block_check,
    internal_create_restriction, internal_evidence_content, internal_get_report,
    internal_list_reports, internal_purge, internal_report_evidence, internal_resolve_appeal,
    internal_resolve_report, list_blocks, list_checkins, list_trusted_contacts, my_restrictions,
    remove_trusted_contact, report, resolve_checkin, start_checkin, submit_evidence, unblock,
    update_settings, AdminListQuery, EvidenceAccessQuery,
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

/// Stand-in for the chat service's membership lookup.
struct MapConversations {
    members: std::collections::HashMap<Uuid, Vec<Uuid>>,
}

#[async_trait]
impl ConversationLookup for MapConversations {
    async fn members(
        &self,
        conversation_id: Uuid,
    ) -> Result<InternalConversationMembers, ApiError> {
        match self.members.get(&conversation_id) {
            Some(user_ids) => Ok(InternalConversationMembers {
                conversation_id,
                user_ids: user_ids.clone(),
            }),
            None => Err(ApiError::not_found("conversation")),
        }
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
        conversations: None,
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
        chummatag_common::ApiJson(BlockRequest { user_id: b }),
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
        chummatag_common::ApiJson(BlockRequest { user_id: b }),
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
        chummatag_common::ApiJson(BlockRequest { user_id: a }),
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
        chummatag_common::ApiJson(ReportRequest {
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
            offset: None,
            search: None,
        }),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].target_user_id, b);

    // Search matches report details, and offset pages past the row.
    let found = internal_list_reports(
        axum::extract::State(state.clone()),
        axum::extract::Query(AdminListQuery {
            status: Some("open".into()),
            limit: None,
            offset: None,
            search: Some("threats".into()),
        }),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(found.len(), 1);
    let paged = internal_list_reports(
        axum::extract::State(state.clone()),
        axum::extract::Query(AdminListQuery {
            status: Some("open".into()),
            limit: None,
            offset: Some(1),
            search: None,
        }),
    )
    .await
    .unwrap()
    .0;
    assert!(paged.is_empty(), "the second page is empty");

    let admin = Uuid::new_v4();
    let resolved = internal_resolve_report(
        axum::extract::State(state.clone()),
        axum::extract::Path(acknowledged.report_id),
        chummatag_common::ApiJson(ResolveReportAdminRequest {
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
        chummatag_common::ApiJson(ResolveReportAdminRequest {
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
        chummatag_common::ApiJson(CreateRestrictionAdminRequest {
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
        chummatag_common::ApiJson(AppealRequest {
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
        chummatag_common::ApiJson(AppealRequest {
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
        chummatag_common::ApiJson(ResolveAppealAdminRequest {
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
        chummatag_common::ApiJson(UpdateSafetySettingsRequest {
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
        chummatag_common::ApiJson(UpdateSafetySettingsRequest {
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
        chummatag_common::ApiJson(UpdateSafetySettingsRequest {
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
        chummatag_common::ApiJson(BlockRequest { user_id: b }),
    )
    .await
    .unwrap();
    let _ = report(
        axum::extract::State(state.clone()),
        auth(b),
        chummatag_common::ApiJson(ReportRequest {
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
        chummatag_common::ApiJson(CreateRestrictionAdminRequest {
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
        chummatag_common::ApiJson(AppealRequest {
            restriction_id: restriction.id,
            explanation: "please".into(),
        }),
    )
    .await
    .unwrap();
    let _ = update_settings(
        axum::extract::State(state.clone()),
        auth(b),
        chummatag_common::ApiJson(UpdateSafetySettingsRequest {
            require_mutual_interests: None,
            paused_matching: Some(true),
        }),
    )
    .await
    .unwrap();
    let _ = add_trusted_contact(
        axum::extract::State(state.clone()),
        auth(b),
        chummatag_common::ApiJson(AddTrustedContactRequest {
            name: "Mum".into(),
            phone: "+91 90000 00001".into(),
        }),
    )
    .await
    .unwrap();
    let _ = start_checkin(
        axum::extract::State(state.clone()),
        auth(b),
        chummatag_common::ApiJson(StartCheckInRequest {
            conversation_id: Uuid::new_v4(),
            duration_minutes: 30,
            note: None,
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
        ("trust_safety.trusted_contacts", "user_id"),
        ("trust_safety.safety_checkins", "user_id"),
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

#[tokio::test]
async fn trusted_contacts_and_checkins_are_persisted_and_owner_scoped() {
    let Some((db, state, _)) = setup().await else {
        return;
    };
    let owner = new_user(&state.pool).await;
    let stranger = new_user(&state.pool).await;

    // Up to three trusted contacts, listed back in creation order.
    for n in 1..=3 {
        let added = add_trusted_contact(
            axum::extract::State(state.clone()),
            auth(owner),
            chummatag_common::ApiJson(AddTrustedContactRequest {
                name: format!("Contact {n}"),
                phone: format!("+91 90000 0000{n}"),
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(added.contacts.len(), n);
    }
    let over = add_trusted_contact(
        axum::extract::State(state.clone()),
        auth(owner),
        chummatag_common::ApiJson(AddTrustedContactRequest {
            name: "Extra".into(),
            phone: "+91 90000 00009".into(),
        }),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(over, ApiError::Unprocessable(_)),
        "the cap is enforced"
    );

    // Another user can neither see nor remove them.
    let stranger_list = list_trusted_contacts(axum::extract::State(state.clone()), auth(stranger))
        .await
        .unwrap()
        .0;
    assert!(stranger_list.contacts.is_empty());
    let first_id = list_trusted_contacts(axum::extract::State(state.clone()), auth(owner))
        .await
        .unwrap()
        .0
        .contacts[0]
        .id;
    let _ = remove_trusted_contact(
        axum::extract::State(state.clone()),
        auth(stranger),
        axum::extract::Path(first_id),
    )
    .await
    .unwrap();
    let still_three = list_trusted_contacts(axum::extract::State(state.clone()), auth(owner))
        .await
        .unwrap()
        .0;
    assert_eq!(still_three.contacts.len(), 3, "a stranger cannot delete");

    let after_remove = remove_trusted_contact(
        axum::extract::State(state.clone()),
        auth(owner),
        axum::extract::Path(first_id),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(after_remove.contacts.len(), 2);

    // The server owns the deadline and allows one running check-in per chat.
    let conversation = Uuid::new_v4();
    let checkin = start_checkin(
        axum::extract::State(state.clone()),
        auth(owner),
        chummatag_common::ApiJson(StartCheckInRequest {
            conversation_id: conversation,
            duration_minutes: 30,
            note: Some("Coffee with Sam".into()),
        }),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(checkin.status, "active");
    assert!(checkin.expected_by > chrono::Utc::now());
    let duplicate = start_checkin(
        axum::extract::State(state.clone()),
        auth(owner),
        chummatag_common::ApiJson(StartCheckInRequest {
            conversation_id: conversation,
            duration_minutes: 30,
            note: None,
        }),
    )
    .await
    .unwrap_err();
    assert!(matches!(duplicate, ApiError::Conflict(_)));

    // A stranger neither sees nor resolves it.
    let stranger_checkins = list_checkins(axum::extract::State(state.clone()), auth(stranger))
        .await
        .unwrap()
        .0;
    assert!(stranger_checkins.check_ins.is_empty());
    let denied = resolve_checkin(
        axum::extract::State(state.clone()),
        auth(stranger),
        axum::extract::Path(checkin.id),
        chummatag_common::ApiJson(ResolveCheckInRequest {
            status: "safe".into(),
        }),
    )
    .await
    .unwrap_err();
    assert!(matches!(denied, ApiError::NotFound(_)));

    let mine = list_checkins(axum::extract::State(state.clone()), auth(owner))
        .await
        .unwrap()
        .0;
    assert_eq!(mine.check_ins.len(), 1);
    let resolved = resolve_checkin(
        axum::extract::State(state.clone()),
        auth(owner),
        axum::extract::Path(checkin.id),
        chummatag_common::ApiJson(ResolveCheckInRequest {
            status: "safe".into(),
        }),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(resolved.status, "safe");
    assert!(resolved.resolved_at.is_some());
    let afterwards = list_checkins(axum::extract::State(state.clone()), auth(owner))
        .await
        .unwrap()
        .0;
    assert!(
        afterwards.check_ins.is_empty(),
        "resolved check-ins are closed"
    );

    let twice = resolve_checkin(
        axum::extract::State(state.clone()),
        auth(owner),
        axum::extract::Path(checkin.id),
        chummatag_common::ApiJson(ResolveCheckInRequest {
            status: "safe".into(),
        }),
    )
    .await
    .unwrap_err();
    assert!(matches!(twice, ApiError::NotFound(_)));

    db.drop().await.unwrap();
}

#[tokio::test]
async fn a_report_conversation_must_include_the_reporter_and_target() {
    let Some((db, state, _)) = setup().await else {
        return;
    };
    let (a, b, c) = (
        new_user(&state.pool).await,
        new_user(&state.pool).await,
        new_user(&state.pool).await,
    );
    let conversation = Uuid::new_v4();
    let state = AppState {
        conversations: Some(Arc::new(MapConversations {
            members: std::collections::HashMap::from([(conversation, vec![a, b])]),
        })),
        ..state
    };
    let report_in = |reporter: Uuid, target: Uuid| {
        let state = state.clone();
        async move {
            report(
                axum::extract::State(state),
                auth(reporter),
                chummatag_common::ApiJson(ReportRequest {
                    target_user_id: target,
                    category: ReportCategory::Harassment,
                    details: None,
                    conversation_id: Some(conversation),
                }),
            )
            .await
        }
    };

    // Both people are in the conversation: accepted.
    assert!(report_in(a, b).await.is_ok());

    // A stranger cannot attach someone else's conversation to a report.
    let denied = report_in(c, b).await.unwrap_err();
    assert!(matches!(denied, ApiError::Forbidden(_)));

    // The reported person must be in the conversation too.
    let mismatched = report_in(a, c).await.unwrap_err();
    assert!(matches!(mismatched, ApiError::Unprocessable(_)));

    // An unknown conversation id is refused, not stored.
    let unknown = report(
        axum::extract::State(state.clone()),
        auth(a),
        chummatag_common::ApiJson(ReportRequest {
            target_user_id: b,
            category: ReportCategory::Spam,
            details: None,
            conversation_id: Some(Uuid::new_v4()),
        }),
    )
    .await
    .unwrap_err();
    assert!(matches!(unknown, ApiError::NotFound(_)));

    db.drop().await.unwrap();
}

#[tokio::test]
async fn evidence_is_consented_owned_and_moderator_access_is_logged() {
    use base64::Engine as _;

    let Some((db, state, _)) = setup().await else {
        return;
    };
    let (a, b) = (new_user(&state.pool).await, new_user(&state.pool).await);
    let report_id = report(
        axum::extract::State(state.clone()),
        auth(a),
        chummatag_common::ApiJson(ReportRequest {
            target_user_id: b,
            category: ReportCategory::Harassment,
            details: Some("threats".into()),
            conversation_id: None,
        }),
    )
    .await
    .unwrap()
    .0
    .report_id;

    let body = |mime: &str, consent: bool| EvidenceSubmitRequest {
        mime: mime.into(),
        data_base64: base64::engine::general_purpose::STANDARD.encode(b"hello evidence"),
        consent_shared: consent,
    };

    // Consent is mandatory, and only the reporter's own report accepts it.
    let no_consent = submit_evidence(
        axum::extract::State(state.clone()),
        auth(a),
        axum::extract::Path(report_id),
        chummatag_common::ApiJson(body("text/plain", false)),
    )
    .await
    .unwrap_err();
    assert!(matches!(no_consent, ApiError::Unprocessable(_)));
    let not_mine = submit_evidence(
        axum::extract::State(state.clone()),
        auth(b),
        axum::extract::Path(report_id),
        chummatag_common::ApiJson(body("text/plain", true)),
    )
    .await
    .unwrap_err();
    assert!(matches!(not_mine, ApiError::NotFound(_)));
    let bad_type = submit_evidence(
        axum::extract::State(state.clone()),
        auth(a),
        axum::extract::Path(report_id),
        chummatag_common::ApiJson(body("application/pdf", true)),
    )
    .await
    .unwrap_err();
    assert!(matches!(bad_type, ApiError::Unprocessable(_)));

    let submitted = submit_evidence(
        axum::extract::State(state.clone()),
        auth(a),
        axum::extract::Path(report_id),
        chummatag_common::ApiJson(body("text/plain", true)),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(submitted.sha256.len(), 64);

    // Moderators see metadata only.
    let listed = internal_report_evidence(
        axum::extract::State(state.clone()),
        axum::extract::Path(report_id),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, submitted.evidence_id);
    assert_eq!(listed[0].submitted_by, a);
    assert_eq!(listed[0].mime, "text/plain");

    // Reading the bytes records who did it in the chain of custody.
    let moderator = Uuid::new_v4();
    let response = internal_evidence_content(
        axum::extract::State(state.clone()),
        axum::extract::Path(submitted.evidence_id),
        axum::extract::Query(EvidenceAccessQuery {
            actor_id: moderator,
        }),
    )
    .await
    .unwrap();
    assert_eq!(
        response.headers().get("content-type").unwrap(),
        "text/plain"
    );
    assert_eq!(
        response.headers().get("x-content-type-options").unwrap(),
        "nosniff"
    );
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(bytes.as_ref(), b"hello evidence");
    let (action, actor): (String, Uuid) = sqlx::query_as(
        "SELECT action, actor_id FROM trust_safety.evidence_access_logs
         WHERE evidence_id = $1 ORDER BY created_at DESC LIMIT 1",
    )
    .bind(submitted.evidence_id)
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(action, "viewed");
    assert_eq!(actor, moderator);

    // Unknown evidence is a 404, never a custody event.
    let unknown = internal_evidence_content(
        axum::extract::State(state.clone()),
        axum::extract::Path(Uuid::new_v4()),
        axum::extract::Query(EvidenceAccessQuery {
            actor_id: moderator,
        }),
    )
    .await;
    assert!(matches!(unknown, Err(ApiError::NotFound(_))));

    // The console's report detail lookup returns the same report.
    let detail = internal_get_report(
        axum::extract::State(state.clone()),
        axum::extract::Path(report_id),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(detail.id, report_id);
    assert_eq!(detail.target_user_id, b);

    db.drop().await.unwrap();
}
