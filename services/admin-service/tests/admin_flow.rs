//! Admin console tests: hashed sessions, TOTP login with lockout, CSRF,
//! RBAC and audit logging.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::extract::{Extension, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use chummatag_admin::backend::{AccountStatus, EvidenceContent, IdentityAdmin, ModerationApi};
use chummatag_admin::bootstrap::{ensure_bootstrap_admin, DEV_MFA_SECRET};
use chummatag_admin::handlers::{
    evidence, login, report_detail, reports, resolve_report, set_account_status, LoginForm,
    ResolveReportForm, SetStatusForm, StatusFilter,
};
use chummatag_admin::html::escape;
use chummatag_admin::session::{self, AdminUser};
use chummatag_admin::AppState;
use chummatag_authentication::totp;
use chummatag_common::ApiError;
use chummatag_contracts::{
    AdminRole, AppealView, CreateRestrictionAdminRequest, ModerationReport, ReportEvidenceView,
    ResolveAppealAdminRequest, ResolveReportAdminRequest, RestrictionView,
};
use chummatag_test_utils::TestDb;
use uuid::Uuid;

// ---------------------------------------------------------------------------
// Stubs
// ---------------------------------------------------------------------------

#[derive(Default)]
struct RecordingModeration {
    resolved: Mutex<Vec<(Uuid, ResolveReportAdminRequest)>>,
    /// (status, search, limit, offset) of each list call.
    listed: Mutex<Vec<(String, String, i64, i64)>>,
    /// How many reports list_reports pretends the queue holds.
    total: usize,
    /// Evidence returned for any report.
    evidence: Mutex<Vec<ReportEvidenceView>>,
    /// (evidence id, actor id) of each content read.
    content_reads: Mutex<Vec<(Uuid, Uuid)>>,
}

impl RecordingModeration {
    fn with_reports(total: usize) -> Self {
        Self {
            total,
            ..Default::default()
        }
    }
}

#[async_trait]
impl ModerationApi for RecordingModeration {
    async fn list_reports(
        &self,
        status: &str,
        search: &str,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<ModerationReport>, ApiError> {
        self.listed
            .lock()
            .unwrap()
            .push((status.to_string(), search.to_string(), limit, offset));
        Ok((0..self.total)
            .skip(offset as usize)
            .take(limit as usize)
            .map(|_| ModerationReport {
                id: Uuid::new_v4(),
                reporter_id: Uuid::new_v4(),
                target_user_id: Uuid::new_v4(),
                category: "harassment".into(),
                details: None,
                status: "open".into(),
                created_at: chrono::Utc::now(),
                resolved_at: None,
                resolution: None,
                severity: "medium".into(),
            })
            .collect())
    }
    async fn get_report(&self, report_id: Uuid) -> Result<ModerationReport, ApiError> {
        Ok(ModerationReport {
            id: report_id,
            reporter_id: Uuid::new_v4(),
            target_user_id: Uuid::new_v4(),
            category: "harassment".into(),
            details: Some("threatening messages".into()),
            status: "open".into(),
            created_at: chrono::Utc::now(),
            resolved_at: None,
            resolution: None,
            severity: "high".into(),
        })
    }
    async fn report_evidence(&self, _report_id: Uuid) -> Result<Vec<ReportEvidenceView>, ApiError> {
        Ok(self.evidence.lock().unwrap().clone())
    }
    async fn evidence_content(
        &self,
        evidence_id: Uuid,
        actor_id: Uuid,
    ) -> Result<EvidenceContent, ApiError> {
        self.content_reads
            .lock()
            .unwrap()
            .push((evidence_id, actor_id));
        Ok(EvidenceContent {
            mime: "image/png".into(),
            sha256: "deadbeef".into(),
            bytes: b"png-data".to_vec(),
        })
    }
    async fn resolve_report(
        &self,
        report_id: Uuid,
        request: &ResolveReportAdminRequest,
    ) -> Result<(), ApiError> {
        self.resolved
            .lock()
            .unwrap()
            .push((report_id, request.clone()));
        Ok(())
    }
    async fn create_restriction(
        &self,
        _request: &CreateRestrictionAdminRequest,
    ) -> Result<RestrictionView, ApiError> {
        Err(ApiError::unavailable("not stubbed"))
    }
    async fn user_restrictions(&self, _user_id: Uuid) -> Result<Vec<RestrictionView>, ApiError> {
        Ok(vec![])
    }
    async fn list_appeals(&self, _status: &str) -> Result<Vec<AppealView>, ApiError> {
        Ok(vec![])
    }
    async fn resolve_appeal(
        &self,
        _appeal_id: Uuid,
        _request: &ResolveAppealAdminRequest,
    ) -> Result<(), ApiError> {
        Ok(())
    }
}

#[derive(Default)]
struct RecordingIdentity {
    statuses: Mutex<Vec<(Uuid, String)>>,
}

#[async_trait]
impl IdentityAdmin for RecordingIdentity {
    async fn account_status(&self, _user_id: Uuid) -> Result<AccountStatus, ApiError> {
        Ok(AccountStatus {
            status: "active".into(),
            adult_verified: true,
        })
    }
    async fn set_status(
        &self,
        user_id: Uuid,
        status: &str,
        _reason: Option<&str>,
    ) -> Result<(), ApiError> {
        self.statuses
            .lock()
            .unwrap()
            .push((user_id, status.to_string()));
        Ok(())
    }
}

async fn setup() -> Option<(TestDb, AppState)> {
    if !chummatag_test_utils::db_available().await {
        return None;
    }
    let db = TestDb::create().await.expect("test database");
    let settings = chummatag_config::Settings::load().expect("settings");
    ensure_bootstrap_admin(&db.pool, &settings)
        .await
        .expect("bootstrap admin");
    let state = AppState {
        pool: db.pool.clone(),
        settings: Arc::new(settings),
        moderation: None,
        identity: None,
    };
    Some((db, state))
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn login_form(password: &str) -> LoginForm {
    LoginForm {
        email: "admin@chummatag.local".into(),
        password: password.into(),
        mfa_code: totp::code_at(DEV_MFA_SECRET, now_secs()).unwrap(),
    }
}

fn admin(role: AdminRole, csrf: &str) -> AdminUser {
    AdminUser {
        admin_id: Uuid::new_v4(),
        email: "mod@chummatag.local".into(),
        display_name: "Mod".into(),
        role,
        csrf: csrf.into(),
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[tokio::test]
async fn session_tokens_are_hashed_and_csrf_is_derived() {
    let Some((db, state)) = setup().await else {
        return;
    };
    let admin_id: Uuid = sqlx::query_scalar("SELECT id FROM platform.admin_accounts LIMIT 1")
        .fetch_one(&state.pool)
        .await
        .unwrap();

    let (token, cookie) = session::create_session(&state.pool, admin_id, false)
        .await
        .unwrap();
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Lax"));
    assert!(
        !cookie.contains("Secure"),
        "no Secure flag outside production"
    );

    let stored: String =
        sqlx::query_scalar("SELECT token_hash FROM platform.admin_sessions LIMIT 1")
            .fetch_one(&state.pool)
            .await
            .unwrap();
    assert_ne!(stored, token, "the raw token must never be stored");
    assert_eq!(stored, session::hash_token(&token));

    let loaded = session::load(&state.pool, &token)
        .await
        .unwrap()
        .expect("valid session");
    assert_eq!(loaded.role, AdminRole::SuperAdmin);
    assert_eq!(loaded.csrf, session::csrf_for(&token));

    // Revoked sessions stop resolving.
    session::revoke_session(&state.pool, &token).await.unwrap();
    assert!(session::load(&state.pool, &token).await.unwrap().is_none());

    db.drop().await.unwrap();
}

#[tokio::test]
async fn login_needs_password_and_totp_and_locks_out_after_failures() {
    let Some((db, state)) = setup().await else {
        return;
    };

    let response = login(
        State(state.clone()),
        HeaderMap::new(),
        chummatag_common::ApiForm(LoginForm {
            email: "admin@chummatag.local".into(),
            password: "wrong-password".into(),
            mfa_code: totp::code_at(DEV_MFA_SECRET, now_secs()).unwrap(),
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    // A bad TOTP fails even with the right password.
    let response = login(
        State(state.clone()),
        HeaderMap::new(),
        chummatag_common::ApiForm(LoginForm {
            email: "admin@chummatag.local".into(),
            password: "ChangeMe-Admin-1!".into(),
            mfa_code: "000000".into(),
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    // Four more failures lock the account, even for a correct login.
    for _ in 0..3 {
        let _ = login(
            State(state.clone()),
            HeaderMap::new(),
            chummatag_common::ApiForm(LoginForm {
                email: "admin@chummatag.local".into(),
                password: "wrong-password".into(),
                mfa_code: totp::code_at(DEV_MFA_SECRET, now_secs()).unwrap(),
            }),
        )
        .await;
    }
    let locked = login(
        State(state.clone()),
        HeaderMap::new(),
        chummatag_common::ApiForm(login_form("ChangeMe-Admin-1!")),
    )
    .await;
    assert_eq!(locked.status(), StatusCode::UNAUTHORIZED);
    assert!(locked.headers().get(header::SET_COOKIE).is_none());

    // Clear the lock as an operator would, then a correct login succeeds.
    sqlx::query("UPDATE platform.admin_accounts SET locked_until = NULL, failed_attempts = 0")
        .execute(&state.pool)
        .await
        .unwrap();
    let ok = login(
        State(state.clone()),
        HeaderMap::new(),
        chummatag_common::ApiForm(login_form("ChangeMe-Admin-1!")),
    )
    .await;
    assert_eq!(ok.status(), StatusCode::SEE_OTHER);
    assert!(ok.headers().get(header::SET_COOKIE).is_some());
    let sessions: i64 = sqlx::query_scalar("SELECT count(*) FROM platform.admin_sessions")
        .fetch_one(&state.pool)
        .await
        .unwrap();
    assert_eq!(sessions, 1);

    db.drop().await.unwrap();
}

#[tokio::test]
async fn moderator_resolution_requires_csrf_and_writes_audit() {
    let Some((db, mut state)) = setup().await else {
        return;
    };
    let moderation = Arc::new(RecordingModeration::default());
    state.moderation = Some(moderation.clone());
    let report_id = Uuid::new_v4();
    let target = Uuid::new_v4();
    let moderator = admin(AdminRole::Moderator, "correct-csrf");

    // Wrong CSRF token is rejected before anything else happens.
    let err = resolve_report(
        State(state.clone()),
        Extension(moderator.clone()),
        Path(report_id),
        chummatag_common::ApiForm(ResolveReportForm {
            csrf: "forged".into(),
            user_id: target,
            resolution: "dismissed".into(),
            notes: None,
            restriction_action: None,
            restriction_reason: None,
            expires_at: None,
        }),
    )
    .await
    .unwrap_err();
    assert!(matches!(
        err,
        chummatag_admin::handlers::AdminError::Page(StatusCode::FORBIDDEN, _)
    ));
    assert!(moderation.resolved.lock().unwrap().is_empty());

    let response = resolve_report(
        State(state.clone()),
        Extension(moderator.clone()),
        Path(report_id),
        chummatag_common::ApiForm(ResolveReportForm {
            csrf: "correct-csrf".into(),
            user_id: target,
            resolution: "action_taken".into(),
            notes: Some("confirmed".into()),
            restriction_action: Some("suspend".into()),
            restriction_reason: Some("harassment".into()),
            expires_at: None,
        }),
    )
    .await
    .unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);

    {
        let recorded = moderation.resolved.lock().unwrap();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].0, report_id);
        assert_eq!(recorded[0].1.resolver_id, moderator.admin_id);
        let restriction = recorded[0].1.restriction.as_ref().expect("restriction");
        assert_eq!(restriction.user_id, target);
        assert_eq!(restriction.action, "suspend");
    }

    let audit: (String, String) = sqlx::query_as(
        "SELECT action, actor_email FROM platform.audit_logs ORDER BY created_at DESC LIMIT 1",
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(audit.0, "report.resolve");
    assert_eq!(audit.1, moderator.email);

    db.drop().await.unwrap();
}

#[tokio::test]
async fn auditor_cannot_moderate_or_change_status() {
    let Some((db, mut state)) = setup().await else {
        return;
    };
    state.identity = Some(Arc::new(RecordingIdentity::default()));
    let auditor = admin(AdminRole::Auditor, "csrf-value");

    let err = resolve_report(
        State(state.clone()),
        Extension(auditor.clone()),
        Path(Uuid::new_v4()),
        chummatag_common::ApiForm(ResolveReportForm {
            csrf: "csrf-value".into(),
            user_id: Uuid::new_v4(),
            resolution: "dismissed".into(),
            notes: None,
            restriction_action: None,
            restriction_reason: None,
            expires_at: None,
        }),
    )
    .await
    .unwrap_err();
    // CSRF passes (it matches), but RBAC rejects before the API is used.
    assert!(matches!(
        err,
        chummatag_admin::handlers::AdminError::Page(StatusCode::FORBIDDEN, _)
    ));

    let err = set_account_status(
        State(state.clone()),
        Extension(auditor),
        Path(Uuid::new_v4()),
        chummatag_common::ApiForm(SetStatusForm {
            csrf: "csrf-value".into(),
            status: "banned".into(),
            reason: None,
        }),
    )
    .await
    .unwrap_err();
    assert!(matches!(
        err,
        chummatag_admin::handlers::AdminError::Page(StatusCode::FORBIDDEN, _)
    ));

    db.drop().await.unwrap();
}

#[test]
fn html_escaping_neutralizes_injection() {
    assert_eq!(
        escape(r#"<script>alert("x")</script> & 'quote'"#),
        "&lt;script&gt;alert(&quot;x&quot;)&lt;/script&gt; &amp; &#39;quote&#39;"
    );
}

#[tokio::test]
async fn reports_page_searches_and_paginates() {
    let Some((db, state)) = setup().await else {
        return;
    };
    let moderation = Arc::new(RecordingModeration::with_reports(80));
    let state = AppState {
        moderation: Some(moderation.clone()),
        ..state
    };

    let response = reports(
        State(state.clone()),
        Extension(admin(AdminRole::Moderator, "csrf")),
        Query(StatusFilter {
            status: Some("open".into()),
            q: Some("threats & co".into()),
            page: Some(2),
        }),
    )
    .await
    .unwrap();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let body = String::from_utf8(bytes.to_vec()).unwrap();

    assert!(
        body.contains(r#"value="threats &amp; co""#),
        "the search is kept and escaped"
    );
    assert!(body.contains("Page 2"));
    assert!(body.contains("Previous"));
    assert!(body.contains("Next"), "80 reports leave a fourth page");
    assert!(
        body.contains("q=threats+%26+co"),
        "pager links encode the search safely"
    );

    let listed = moderation.listed.lock().unwrap().clone();
    assert_eq!(
        listed,
        vec![("open".to_string(), "threats & co".to_string(), 26, 25)]
    );

    db.drop().await.unwrap();
}

#[tokio::test]
async fn evidence_views_are_audited_and_served_safely() {
    let Some((db, mut state)) = setup().await else {
        return;
    };
    let moderation = Arc::new(RecordingModeration::default());
    let report_id = Uuid::new_v4();
    let evidence_id = Uuid::new_v4();
    moderation
        .evidence
        .lock()
        .unwrap()
        .push(ReportEvidenceView {
            id: evidence_id,
            report_id,
            submitted_by: Uuid::new_v4(),
            mime: "image/png".into(),
            size_bytes: 8,
            sha256: "a".repeat(64),
            created_at: chrono::Utc::now(),
        });
    state.moderation = Some(moderation.clone());
    let moderator = admin(AdminRole::Moderator, "csrf");

    // The report page lists the evidence without exposing its bytes.
    let response = report_detail(
        State(state.clone()),
        Extension(moderator.clone()),
        Path(report_id),
    )
    .await
    .unwrap();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let body = String::from_utf8(bytes.to_vec()).unwrap();
    assert!(body.contains(&format!("/admin/evidence/{evidence_id}")));
    assert!(body.contains("threatening messages"));
    assert!(!body.contains("png-data"));

    // Viewing serves hardened headers and names the person in the custody log.
    let response = evidence(
        State(state.clone()),
        Extension(moderator.clone()),
        Path(evidence_id),
    )
    .await
    .unwrap();
    assert_eq!(
        response.headers().get(header::CONTENT_TYPE).unwrap(),
        "image/png"
    );
    assert_eq!(
        response
            .headers()
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .unwrap(),
        "nosniff"
    );
    assert_eq!(
        response.headers().get(header::CACHE_CONTROL).unwrap(),
        "no-store"
    );
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(bytes.as_ref(), b"png-data");
    assert_eq!(
        moderation.content_reads.lock().unwrap().as_slice(),
        &[(evidence_id, moderator.admin_id)]
    );

    // The console audit trail records who opened which evidence.
    let audit: (String, Option<String>) = sqlx::query_as(
        "SELECT action, target FROM platform.audit_logs ORDER BY created_at DESC LIMIT 1",
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(audit.0, "admin.evidence.viewed");
    assert_eq!(audit.1.as_deref(), Some(evidence_id.to_string().as_str()));

    db.drop().await.unwrap();
}

#[tokio::test]
async fn mfa_recovery_rotates_the_secret_revokes_sessions_and_audits() {
    let Some((db, _state)) = setup().await else {
        return;
    };
    let email = "admin@chummatag.local";
    let before: String =
        sqlx::query_scalar("SELECT mfa_secret FROM platform.admin_accounts WHERE email = $1")
            .bind(email)
            .fetch_one(&db.pool)
            .await
            .unwrap();

    // A real authenticated session and active lockout must not survive recovery.
    let admin_id: Uuid =
        sqlx::query_scalar("SELECT id FROM platform.admin_accounts WHERE email = $1")
            .bind(email)
            .fetch_one(&db.pool)
            .await
            .unwrap();
    let (session_token, _) = session::create_session(&db.pool, admin_id, false)
        .await
        .expect("create session");
    assert!(session::load(&db.pool, &session_token)
        .await
        .unwrap()
        .is_some());
    sqlx::query(
        "UPDATE platform.admin_accounts
         SET failed_attempts = 4, locked_until = now() + interval '15 minutes'
         WHERE id = $1",
    )
    .bind(admin_id)
    .execute(&db.pool)
    .await
    .unwrap();

    let reset = chummatag_admin::recovery::reset_admin_mfa(&db.pool, " ADMIN@CHUMMATAG.LOCAL ")
        .await
        .expect("reset");
    let now = now_secs();
    let old_code = totp::code_at(&before, now).unwrap();
    let new_code = totp::code_at(&reset.secret, now).unwrap();
    assert!(
        !totp::verify(&reset.secret, &old_code, now),
        "the old authenticator is invalid"
    );
    assert!(
        totp::verify(&reset.secret, &new_code, now),
        "the new authenticator is valid"
    );
    assert!(
        session::load(&db.pool, &session_token)
            .await
            .unwrap()
            .is_none(),
        "recovery revokes the existing session"
    );

    let old_login = login(
        State(_state.clone()),
        HeaderMap::new(),
        chummatag_common::ApiForm(LoginForm {
            email: email.into(),
            password: "ChangeMe-Admin-1!".into(),
            mfa_code: old_code,
        }),
    )
    .await;
    assert_eq!(
        old_login.status(),
        StatusCode::UNAUTHORIZED,
        "old MFA cannot log in"
    );
    let new_login = login(
        State(_state.clone()),
        HeaderMap::new(),
        chummatag_common::ApiForm(LoginForm {
            email: email.into(),
            password: "ChangeMe-Admin-1!".into(),
            mfa_code: new_code,
        }),
    )
    .await;
    assert_eq!(
        new_login.status(),
        StatusCode::SEE_OTHER,
        "new MFA can log in"
    );

    assert_ne!(reset.secret, before, "the secret rotates");
    assert_eq!(reset.sessions_revoked, 1);

    let (secret, reset_at, locked, failed): (
        String,
        Option<chrono::DateTime<chrono::Utc>>,
        Option<chrono::DateTime<chrono::Utc>>,
        i32,
    ) = sqlx::query_as(
        "SELECT mfa_secret, mfa_reset_at, locked_until, failed_attempts
         FROM platform.admin_accounts WHERE email = $1",
    )
    .bind(email)
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!(secret, reset.secret);
    assert!(reset_at.is_some(), "the reset is recorded");
    assert!(locked.is_none(), "a lockout is cleared");
    assert_eq!(failed, 0);

    let action: String = sqlx::query_scalar(
        "SELECT action FROM platform.audit_logs WHERE target = $1 ORDER BY created_at DESC LIMIT 1",
    )
    .bind(email)
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!(action, "admin.mfa.reset");

    assert!(
        chummatag_admin::recovery::reset_admin_mfa(&db.pool, "nobody@example.com")
            .await
            .is_err(),
        "an unknown admin cannot be reset"
    );
    db.drop().await.unwrap();
}
