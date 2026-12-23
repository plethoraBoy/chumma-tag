//! Trust & safety handlers: blocks, reports, restrictions, appeals, settings
//! and the internal moderation API used by the admin service.

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderName, HeaderValue};
use axum::response::Response;
use axum::Json;
use base64::Engine;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use chummatag_authentication::AuthUser;
use chummatag_common::{
    validation::{self, FieldLimits, TextPurpose},
    ApiError, ApiJson, ApiResult,
};
use chummatag_contracts::{
    AddTrustedContactRequest, AppealListResponse, AppealRequest, AppealView, BlockCheckResponse,
    BlockRequest, BlockedUser, BlockedUsersResponse, CreateRestrictionAdminRequest,
    EvidenceSubmitRequest, EvidenceSubmitted, ModerationReport, MyReportView, MyReportsResponse,
    ReportAcknowledged, ReportEvidenceView, ReportRequest, ResolveAppealAdminRequest,
    ResolveCheckInRequest, ResolveReportAdminRequest, RestrictionListResponse, RestrictionView,
    SafetyCheckIn, SafetyCheckInsResponse, SafetySettings, StartCheckInRequest, TrustedContact,
    TrustedContactsResponse, UpdateSafetySettingsRequest,
};

use crate::AppState;

pub const RESTRICTION_ACTIONS: &[&str] = &[
    "warn",
    "restrict_matching",
    "restrict_messaging",
    "suspend",
    "ban",
];

/// Raw row from `trust_safety.reports` for the reporter's own list.
type MyReportRow = (
    Uuid,
    String,
    String,
    String,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
);

/// Raw row from `trust_safety.reports` for the moderation queue.
type ModerationReportRow = (
    Uuid,
    Uuid,
    Uuid,
    String,
    Option<String>,
    String,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
    Option<String>,
    String,
);

fn moderation_report(r: ModerationReportRow) -> ModerationReport {
    ModerationReport {
        id: r.0,
        reporter_id: r.1,
        target_user_id: r.2,
        category: r.3,
        details: r.4,
        status: r.5,
        created_at: r.6,
        resolved_at: r.7,
        resolution: r.8,
        severity: r.9,
    }
}

fn validate_action(action: &str) -> ApiResult<()> {
    if RESTRICTION_ACTIONS.contains(&action) {
        Ok(())
    } else {
        Err(ApiError::unprocessable(format!(
            "unknown restriction action '{action}'"
        )))
    }
}

fn validate_expiry(expires_at: Option<DateTime<Utc>>) -> ApiResult<()> {
    if expires_at.is_some_and(|expiry| expiry <= Utc::now()) {
        return Err(ApiError::unprocessable(
            "a restriction expiry must be in the future",
        ));
    }
    Ok(())
}

type RestrictionRow = (
    Uuid,
    Uuid,
    String,
    String,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
);

fn restriction_from_row(row: RestrictionRow) -> RestrictionView {
    RestrictionView {
        id: row.0,
        user_id: row.1,
        action: row.2,
        reason: row.3,
        created_at: row.4,
        expires_at: row.5,
        revoked_at: row.6,
    }
}

const RESTRICTION_SELECT: &str = "id, user_id, action, reason, created_at, expires_at, revoked_at";
const ACTIVE_RESTRICTION: &str =
    "revoked_at IS NULL AND (expires_at IS NULL OR expires_at > now())";

type AppealRow = (
    Uuid,
    Uuid,
    Uuid,
    String,
    String,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
    Option<Uuid>,
);

fn appeal_from_row(row: AppealRow) -> AppealView {
    AppealView {
        id: row.0,
        restriction_id: row.1,
        user_id: row.2,
        explanation: row.3,
        status: row.4,
        created_at: row.5,
        resolved_at: row.6,
        resolver_id: row.7,
    }
}

const APPEAL_SELECT: &str =
    "id, restriction_id, user_id, explanation, status, created_at, resolved_at, resolver_id";

// ---------------------------------------------------------------------------
// Blocks
// ---------------------------------------------------------------------------

pub async fn block(
    State(state): State<AppState>,
    user: AuthUser,
    ApiJson(body): ApiJson<BlockRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    if body.user_id == user.user_id {
        return Err(ApiError::unprocessable("you can't block yourself"));
    }
    if !chummatag_database::safety::account_is_active(&state.pool, body.user_id).await? {
        return Err(ApiError::not_found("user not found"));
    }
    sqlx::query(
        "INSERT INTO trust_safety.blocks (id, blocker_id, blocked_id)
         VALUES ($1, $2, $3) ON CONFLICT (blocker_id, blocked_id) DO NOTHING",
    )
    .bind(Uuid::now_v7())
    .bind(user.user_id)
    .bind(body.user_id)
    .execute(&state.pool)
    .await?;

    // Close any active match/conversation between the pair. This is
    // best-effort: the block row itself already blocks discovery, matching
    // and messaging, so a temporarily unreachable matching service only
    // delays the conversation cleanup.
    if let Some(matches) = &state.matches {
        if let Err(err) = matches.close_between(user.user_id, body.user_id).await {
            tracing::warn!(error = %err, "could not close matches after block");
        }
    }
    Ok(Json(json!({ "ok": true })))
}

pub async fn unblock(
    State(state): State<AppState>,
    user: AuthUser,
    Path(blocked_id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    let result =
        sqlx::query("DELETE FROM trust_safety.blocks WHERE blocker_id = $1 AND blocked_id = $2")
            .bind(user.user_id)
            .bind(blocked_id)
            .execute(&state.pool)
            .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found("you haven't blocked that user"));
    }
    Ok(Json(json!({ "ok": true })))
}

pub async fn list_blocks(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<BlockedUsersResponse>> {
    let rows: Vec<(Uuid, DateTime<Utc>)> = sqlx::query_as(
        "SELECT blocked_id, created_at FROM trust_safety.blocks
         WHERE blocker_id = $1 ORDER BY created_at DESC",
    )
    .bind(user.user_id)
    .fetch_all(&state.pool)
    .await?;
    let users = rows
        .into_iter()
        .map(|(user_id, blocked_at)| BlockedUser {
            user_id,
            blocked_at,
        })
        .collect();
    Ok(Json(BlockedUsersResponse { users }))
}

// ---------------------------------------------------------------------------
// Reports
// ---------------------------------------------------------------------------

pub async fn report(
    State(state): State<AppState>,
    user: AuthUser,
    ApiJson(body): ApiJson<ReportRequest>,
) -> ApiResult<Json<ReportAcknowledged>> {
    if body.target_user_id == user.user_id {
        return Err(ApiError::unprocessable("you can't report yourself"));
    }
    let target: Option<String> =
        sqlx::query_scalar("SELECT status FROM identity.users WHERE id = $1")
            .bind(body.target_user_id)
            .fetch_optional(&state.pool)
            .await?;
    match target.as_deref() {
        None | Some("deleted") => return Err(ApiError::not_found("user not found")),
        _ => {}
    }
    let details = body
        .details
        .as_deref()
        .map(|details| {
            validation::validate_text(
                details,
                TextPurpose::ReportDetails,
                FieldLimits::optional_multiline(2000),
            )
            .map(|validated| validated.value)
        })
        .transpose()?
        .filter(|details| !details.is_empty());
    // A conversation id on a report must belong to the reporter and the
    // reported person; otherwise a client could attach someone else's chat to
    // the moderation queue. The chat service is the authority on membership.
    if let Some(conversation_id) = body.conversation_id {
        let Some(conversations) = &state.conversations else {
            return Err(ApiError::unavailable(
                "conversation validation is not configured",
            ));
        };
        let members = conversations.members(conversation_id).await?;
        if !members.user_ids.contains(&user.user_id) {
            return Err(ApiError::forbidden("you are not part of that conversation"));
        }
        if !members.user_ids.contains(&body.target_user_id) {
            return Err(ApiError::unprocessable(
                "the reported person is not part of that conversation",
            ));
        }
    }
    // Duplicate suppression: one open report per reporter/target/category in a
    // day; the same submission returns the existing report instead of spamming.
    let existing: Option<(Uuid, String)> = sqlx::query_as(
        "SELECT id, status FROM trust_safety.reports
         WHERE reporter_id = $1 AND target_user_id = $2 AND category = $3
           AND status IN ('open','in_review','escalated')
           AND created_at > now() - interval '24 hours'
         ORDER BY created_at DESC LIMIT 1",
    )
    .bind(user.user_id)
    .bind(body.target_user_id)
    .bind(body.category.as_str())
    .fetch_optional(&state.pool)
    .await?;
    if let Some((report_id, status)) = existing {
        return Ok(Json(ReportAcknowledged { report_id, status }));
    }
    let id = Uuid::now_v7();
    let severity = body.category.severity();
    sqlx::query(
        "INSERT INTO trust_safety.reports
            (id, reporter_id, target_user_id, conversation_id, category, details, severity)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(id)
    .bind(user.user_id)
    .bind(body.target_user_id)
    .bind(body.conversation_id)
    .bind(body.category.as_str())
    .bind(details.as_deref())
    .bind(severity.as_str())
    .execute(&state.pool)
    .await?;
    tracing::info!(report_id = %id, category = body.category.as_str(), severity = severity.as_str(), "report filed");
    Ok(Json(ReportAcknowledged {
        report_id: id,
        status: "open".into(),
    }))
}

/// The reporter's own report list: status only, never moderation notes or
/// confidential evidence details.
pub async fn my_reports(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<MyReportsResponse>> {
    let rows: Vec<MyReportRow> = sqlx::query_as(
        "SELECT id, category, severity, status, created_at, resolved_at
         FROM trust_safety.reports WHERE reporter_id = $1
         ORDER BY created_at DESC LIMIT 50",
    )
    .bind(user.user_id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(MyReportsResponse {
        reports: rows
            .into_iter()
            .map(|r| MyReportView {
                id: r.0,
                category: r.1,
                severity: r.2,
                status: r.3,
                created_at: r.4,
                resolved_at: r.5,
            })
            .collect(),
    }))
}

const MAX_EVIDENCE_BYTES: usize = 10 * 1024 * 1024;

/// Attach evidence to the reporter's own report. The client has decrypted the
/// selected messages locally and the user explicitly consented to sharing
/// them; the server enforces both ownership and consent, hashes the bytes for
/// integrity and records the first chain-of-custody event.
pub async fn submit_evidence(
    State(state): State<AppState>,
    user: AuthUser,
    Path(report_id): Path<Uuid>,
    ApiJson(body): ApiJson<EvidenceSubmitRequest>,
) -> ApiResult<Json<EvidenceSubmitted>> {
    if !body.consent_shared {
        return Err(ApiError::unprocessable(
            "you must confirm sharing this evidence with moderators",
        ));
    }
    let owned: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM trust_safety.reports WHERE id = $1 AND reporter_id = $2)",
    )
    .bind(report_id)
    .bind(user.user_id)
    .fetch_one(&state.pool)
    .await?;
    if !owned {
        return Err(ApiError::not_found("report not found"));
    }
    let extension = match body.mime.as_str() {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        "text/plain" => "txt",
        _ => {
            return Err(ApiError::unprocessable(
                "evidence must be png, jpeg, webp or text",
            ))
        }
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(body.data_base64.trim())
        .map_err(|_| ApiError::bad_request("data_base64 is not valid base64"))?;
    // The declared type must match the bytes: an image must really be one, and
    // text evidence must be valid UTF-8 rather than an arbitrary binary blob.
    validation::media::validate_evidence(&body.mime, &bytes, MAX_EVIDENCE_BYTES)?;
    let sha256 = hex::encode({
        use sha2::{Digest, Sha256};
        Sha256::digest(&bytes)
    });
    let dir = std::path::PathBuf::from(&state.settings.uploads_dir).join("evidence");
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|err| ApiError::Internal(anyhow::Error::new(err)))?;
    let filename = format!("{}.{}", Uuid::now_v7(), extension);
    tokio::fs::write(dir.join(&filename), &bytes)
        .await
        .map_err(|err| ApiError::Internal(anyhow::Error::new(err)))?;
    let storage_path = format!("evidence/{filename}");
    let evidence_id = Uuid::now_v7();
    let mut tx = state.pool.begin().await?;
    sqlx::query(
        "INSERT INTO trust_safety.report_evidence
            (id, report_id, submitted_by, mime, size_bytes, sha256, storage_path, consent_shared)
         VALUES ($1, $2, $3, $4, $5, $6, $7, TRUE)",
    )
    .bind(evidence_id)
    .bind(report_id)
    .bind(user.user_id)
    .bind(&body.mime)
    .bind(bytes.len() as i64)
    .bind(&sha256)
    .bind(&storage_path)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO trust_safety.evidence_access_logs (id, evidence_id, actor_id, action)
         VALUES ($1, $2, $3, 'submitted')",
    )
    .bind(Uuid::now_v7())
    .bind(evidence_id)
    .bind(user.user_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    tracing::info!(%evidence_id, %report_id, sha256 = %sha256, "evidence submitted with consent");
    Ok(Json(EvidenceSubmitted {
        evidence_id,
        sha256,
    }))
}

// ---------------------------------------------------------------------------
// Safety settings
// ---------------------------------------------------------------------------

pub async fn get_settings(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<SafetySettings>> {
    sqlx::query(
        "INSERT INTO trust_safety.safety_settings (user_id) VALUES ($1) ON CONFLICT DO NOTHING",
    )
    .bind(user.user_id)
    .execute(&state.pool)
    .await?;
    let row: (bool, bool, DateTime<Utc>) = sqlx::query_as(
        "SELECT require_mutual_interests, paused_matching, updated_at
         FROM trust_safety.safety_settings WHERE user_id = $1",
    )
    .bind(user.user_id)
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(SafetySettings {
        user_id: user.user_id,
        require_mutual_interests: row.0,
        paused_matching: row.1,
        updated_at: row.2,
    }))
}

pub async fn update_settings(
    State(state): State<AppState>,
    user: AuthUser,
    ApiJson(body): ApiJson<UpdateSafetySettingsRequest>,
) -> ApiResult<Json<SafetySettings>> {
    if body.require_mutual_interests.is_none() && body.paused_matching.is_none() {
        return Err(ApiError::unprocessable("nothing to update"));
    }
    let row: (bool, bool, DateTime<Utc>) = sqlx::query_as(
        "INSERT INTO trust_safety.safety_settings
            (user_id, require_mutual_interests, paused_matching)
         VALUES ($1, COALESCE($2::boolean, FALSE), COALESCE($3::boolean, FALSE))
         ON CONFLICT (user_id) DO UPDATE SET
            require_mutual_interests =
                COALESCE($2::boolean, trust_safety.safety_settings.require_mutual_interests),
            paused_matching =
                COALESCE($3::boolean, trust_safety.safety_settings.paused_matching),
            updated_at = now()
         RETURNING require_mutual_interests, paused_matching, updated_at",
    )
    .bind(user.user_id)
    .bind(body.require_mutual_interests)
    .bind(body.paused_matching)
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(SafetySettings {
        user_id: user.user_id,
        require_mutual_interests: row.0,
        paused_matching: row.1,
        updated_at: row.2,
    }))
}

// ---------------------------------------------------------------------------
// Trusted contacts and safety check-ins
// ---------------------------------------------------------------------------

/// A user may nominate at most this many trusted contacts.
pub const MAX_TRUSTED_CONTACTS: i64 = 3;
/// Bounds of a check-in window, in minutes.
pub const MIN_CHECKIN_MINUTES: i32 = 5;
pub const MAX_CHECKIN_MINUTES: i32 = 24 * 60;

type TrustedContactRow = (Uuid, String, String, DateTime<Utc>);

fn trusted_contact_from_row(row: TrustedContactRow) -> TrustedContact {
    TrustedContact {
        id: row.0,
        name: row.1,
        phone: row.2,
        created_at: row.3,
    }
}

async fn trusted_contacts_for(
    pool: &sqlx::postgres::PgPool,
    user_id: Uuid,
) -> ApiResult<TrustedContactsResponse> {
    let rows: Vec<TrustedContactRow> = sqlx::query_as(
        "SELECT id, name, phone, created_at FROM trust_safety.trusted_contacts
         WHERE user_id = $1 ORDER BY created_at",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    Ok(TrustedContactsResponse {
        contacts: rows.into_iter().map(trusted_contact_from_row).collect(),
    })
}

pub async fn list_trusted_contacts(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<TrustedContactsResponse>> {
    Ok(Json(trusted_contacts_for(&state.pool, user.user_id).await?))
}

pub async fn add_trusted_contact(
    State(state): State<AppState>,
    user: AuthUser,
    ApiJson(body): ApiJson<AddTrustedContactRequest>,
) -> ApiResult<Json<TrustedContactsResponse>> {
    let name = validation::validate_person_name(&body.name, 80)?;
    let phone = validation::phone::parse_contact_phone(&body.phone)?;
    let mut tx = state.pool.begin().await?;
    // Serialize per user so two requests cannot both pass the cap check.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1::text, 0))")
        .bind(user.user_id.to_string())
        .execute(&mut *tx)
        .await?;
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM trust_safety.trusted_contacts WHERE user_id = $1")
            .bind(user.user_id)
            .fetch_one(&mut *tx)
            .await?;
    if count >= MAX_TRUSTED_CONTACTS {
        return Err(ApiError::unprocessable(
            "you can have at most 3 trusted contacts",
        ));
    }
    sqlx::query(
        "INSERT INTO trust_safety.trusted_contacts (id, user_id, name, phone)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(Uuid::new_v4())
    .bind(user.user_id)
    .bind(&name)
    .bind(&phone)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(trusted_contacts_for(&state.pool, user.user_id).await?))
}

pub async fn remove_trusted_contact(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<TrustedContactsResponse>> {
    sqlx::query("DELETE FROM trust_safety.trusted_contacts WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(user.user_id)
        .execute(&state.pool)
        .await?;
    Ok(Json(trusted_contacts_for(&state.pool, user.user_id).await?))
}

type CheckInRow = (
    Uuid,
    Uuid,
    Option<String>,
    DateTime<Utc>,
    String,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
);

fn checkin_from_row(row: CheckInRow) -> SafetyCheckIn {
    SafetyCheckIn {
        id: row.0,
        conversation_id: row.1,
        note: row.2,
        expected_by: row.3,
        status: row.4,
        created_at: row.5,
        resolved_at: row.6,
    }
}

/// "overdue" is derived from the server clock when the row is read, so a
/// client can never extend its own deadline.
const CHECKIN_SELECT: &str = "id, conversation_id, note, expected_by,
    CASE WHEN status = 'active' AND expected_by < now() THEN 'overdue' ELSE status END,
    created_at, resolved_at";

pub async fn list_checkins(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<SafetyCheckInsResponse>> {
    let rows: Vec<CheckInRow> = sqlx::query_as(&format!(
        "SELECT {CHECKIN_SELECT} FROM trust_safety.safety_checkins
         WHERE user_id = $1 AND status = 'active' ORDER BY expected_by"
    ))
    .bind(user.user_id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(SafetyCheckInsResponse {
        check_ins: rows.into_iter().map(checkin_from_row).collect(),
    }))
}

pub async fn start_checkin(
    State(state): State<AppState>,
    user: AuthUser,
    ApiJson(body): ApiJson<StartCheckInRequest>,
) -> ApiResult<Json<SafetyCheckIn>> {
    if !(MIN_CHECKIN_MINUTES..=MAX_CHECKIN_MINUTES).contains(&body.duration_minutes) {
        return Err(ApiError::unprocessable(
            "choose a check-in between 5 minutes and 24 hours",
        ));
    }
    let note = body
        .note
        .as_deref()
        .map(|note| {
            validation::validate_text(
                note,
                TextPurpose::Generic,
                FieldLimits::optional_multiline(500),
            )
            .map(|validated| validated.value)
        })
        .transpose()?
        .filter(|note| !note.is_empty());
    let row: Option<CheckInRow> = sqlx::query_as(&format!(
        "INSERT INTO trust_safety.safety_checkins
            (id, user_id, conversation_id, note, expected_by)
         VALUES ($1, $2, $3, $4, now() + make_interval(mins => $5))
         ON CONFLICT (user_id, conversation_id) WHERE status = 'active' DO NOTHING
         RETURNING {CHECKIN_SELECT}"
    ))
    .bind(Uuid::new_v4())
    .bind(user.user_id)
    .bind(body.conversation_id)
    .bind(note.as_deref())
    .bind(body.duration_minutes)
    .fetch_optional(&state.pool)
    .await?;
    let row =
        row.ok_or_else(|| ApiError::conflict("a check-in is already running for this chat"))?;
    Ok(Json(checkin_from_row(row)))
}

pub async fn resolve_checkin(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<ResolveCheckInRequest>,
) -> ApiResult<Json<SafetyCheckIn>> {
    if body.status != "safe" && body.status != "cancelled" {
        return Err(ApiError::unprocessable(
            "status must be 'safe' or 'cancelled'",
        ));
    }
    let row: Option<CheckInRow> = sqlx::query_as(&format!(
        "UPDATE trust_safety.safety_checkins
         SET status = $3, resolved_at = now()
         WHERE id = $1 AND user_id = $2 AND status = 'active'
         RETURNING {CHECKIN_SELECT}"
    ))
    .bind(id)
    .bind(user.user_id)
    .bind(&body.status)
    .fetch_optional(&state.pool)
    .await?;
    let row = row.ok_or_else(|| ApiError::not_found("check-in"))?;
    Ok(Json(checkin_from_row(row)))
}

// ---------------------------------------------------------------------------
// Restrictions and appeals (user-facing)
// ---------------------------------------------------------------------------

pub async fn my_restrictions(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<RestrictionListResponse>> {
    let rows: Vec<RestrictionRow> = sqlx::query_as(&format!(
        "SELECT {RESTRICTION_SELECT} FROM trust_safety.restrictions
         WHERE user_id = $1 AND {ACTIVE_RESTRICTION} ORDER BY created_at DESC"
    ))
    .bind(user.user_id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(RestrictionListResponse {
        restrictions: rows.into_iter().map(restriction_from_row).collect(),
    }))
}

pub async fn my_appeals(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<AppealListResponse>> {
    let rows: Vec<AppealRow> = sqlx::query_as(&format!(
        "SELECT {APPEAL_SELECT} FROM trust_safety.appeals
         WHERE user_id = $1 ORDER BY created_at DESC"
    ))
    .bind(user.user_id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(AppealListResponse {
        appeals: rows.into_iter().map(appeal_from_row).collect(),
    }))
}

pub async fn appeal(
    State(state): State<AppState>,
    user: AuthUser,
    ApiJson(body): ApiJson<AppealRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    let explanation = validation::validate_text(
        &body.explanation,
        TextPurpose::AppealExplanation,
        FieldLimits::multiline(1, 4000),
    )?
    .value;
    let owner: Option<Uuid> = sqlx::query_scalar(&format!(
        "SELECT user_id FROM trust_safety.restrictions
         WHERE id = $1 AND {ACTIVE_RESTRICTION}"
    ))
    .bind(body.restriction_id)
    .fetch_optional(&state.pool)
    .await?;
    if owner != Some(user.user_id) {
        return Err(ApiError::not_found("restriction not found"));
    }
    let already_open: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM trust_safety.appeals
         WHERE restriction_id = $1 AND status = 'open')",
    )
    .bind(body.restriction_id)
    .fetch_one(&state.pool)
    .await?;
    if already_open {
        return Err(ApiError::conflict(
            "you already have an open appeal for this restriction",
        ));
    }
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO trust_safety.appeals (id, restriction_id, user_id, explanation)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(id)
    .bind(body.restriction_id)
    .bind(user.user_id)
    .bind(&explanation)
    .execute(&state.pool)
    .await?;
    Ok(Json(json!({ "id": id, "status": "open" })))
}

// ---------------------------------------------------------------------------
// Internal API (admin service)
// ---------------------------------------------------------------------------

pub async fn internal_block_check(
    State(state): State<AppState>,
    Path((a, b)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<BlockCheckResponse>> {
    let blocked = chummatag_database::safety::blocks_between(&state.pool, a, b).await?;
    Ok(Json(BlockCheckResponse { blocked }))
}

#[derive(Deserialize)]
pub struct AdminListQuery {
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub limit: Option<i64>,
    #[serde(default)]
    pub offset: Option<i64>,
    /// Case-insensitive match on category, details or a user-id prefix.
    #[serde(default)]
    pub search: Option<String>,
}

pub async fn internal_list_reports(
    State(state): State<AppState>,
    Query(query): Query<AdminListQuery>,
) -> ApiResult<Json<Vec<ModerationReport>>> {
    let status = query.status.as_deref().unwrap_or("all");
    if ![
        "open",
        "in_review",
        "resolved",
        "dismissed",
        "escalated",
        "all",
    ]
    .contains(&status)
    {
        return Err(ApiError::unprocessable("unknown report status filter"));
    }
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let offset = query.offset.unwrap_or(0).max(0);
    let search = query.search.as_deref().map(str::trim).unwrap_or("");
    if search.chars().count() > 100 {
        return Err(ApiError::unprocessable("search is too long"));
    }
    if search.chars().any(|c| c.is_control()) {
        return Err(ApiError::unprocessable(
            "search contains invalid characters",
        ));
    }
    let rows: Vec<ModerationReportRow> = sqlx::query_as(
        "SELECT id, reporter_id, target_user_id, category, details, status,
                created_at, resolved_at, resolution, severity
         FROM trust_safety.reports
         WHERE ($1 = 'all' OR status = $1)
           AND ($2 = ''
                OR category ILIKE '%' || $2 || '%'
                OR coalesce(details, '') ILIKE '%' || $2 || '%'
                OR target_user_id::text ILIKE $2 || '%'
                OR reporter_id::text ILIKE $2 || '%')
         ORDER BY CASE severity WHEN 'critical' THEN 0 WHEN 'high' THEN 1
                  WHEN 'medium' THEN 2 ELSE 3 END, created_at DESC
         LIMIT $3 OFFSET $4",
    )
    .bind(status)
    .bind(search)
    .bind(limit)
    .bind(offset)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows.into_iter().map(moderation_report).collect()))
}

/// One report for the admin console's detail page.
pub async fn internal_get_report(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<ModerationReport>> {
    let row: Option<ModerationReportRow> = sqlx::query_as(
        "SELECT id, reporter_id, target_user_id, category, details, status,
                created_at, resolved_at, resolution, severity
         FROM trust_safety.reports WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;
    row.map(moderation_report)
        .map(Json)
        .ok_or_else(|| ApiError::not_found("report not found"))
}

/// Raw row from `trust_safety.report_evidence` shown to moderators.
type EvidenceRow = (Uuid, Uuid, Uuid, String, i64, String, DateTime<Utc>);

/// Evidence attached to a report, metadata only (never the bytes).
pub async fn internal_report_evidence(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Vec<ReportEvidenceView>>> {
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM trust_safety.reports WHERE id = $1)")
            .bind(id)
            .fetch_one(&state.pool)
            .await?;
    if !exists {
        return Err(ApiError::not_found("report not found"));
    }
    let rows: Vec<EvidenceRow> = sqlx::query_as(
        "SELECT id, report_id, submitted_by, mime, size_bytes, sha256, created_at
         FROM trust_safety.report_evidence WHERE report_id = $1
         ORDER BY created_at, id",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| ReportEvidenceView {
                id: r.0,
                report_id: r.1,
                submitted_by: r.2,
                mime: r.3,
                size_bytes: r.4,
                sha256: r.5,
                created_at: r.6,
            })
            .collect(),
    ))
}

#[derive(Deserialize)]
pub struct EvidenceAccessQuery {
    /// The moderator on whose behalf the admin service is reading. The
    /// internal credential authenticates the service; this identifies the
    /// person for the chain of custody.
    pub actor_id: Uuid,
}

/// Evidence bytes for a moderator, recorded as a `viewed` custody event.
pub async fn internal_evidence_content(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(query): Query<EvidenceAccessQuery>,
) -> ApiResult<Response> {
    let row: Option<(String, String, String)> = sqlx::query_as(
        "SELECT storage_path, mime, sha256 FROM trust_safety.report_evidence WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;
    let Some((storage_path, mime, sha256)) = row else {
        return Err(ApiError::not_found("evidence not found"));
    };
    let relative = std::path::Path::new(&storage_path);
    if relative.is_absolute()
        || !storage_path.starts_with("evidence/")
        || relative.components().any(|c| {
            !matches!(
                c,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        })
    {
        return Err(ApiError::not_found("evidence not found"));
    }
    let path = std::path::PathBuf::from(&state.settings.uploads_dir).join(relative);
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|err| match err.kind() {
            std::io::ErrorKind::NotFound => ApiError::not_found("evidence file not found"),
            _ => ApiError::Internal(anyhow::Error::new(err)),
        })?;
    // Serve only after the custody event is durable.
    sqlx::query(
        "INSERT INTO trust_safety.evidence_access_logs (id, evidence_id, actor_id, action)
         VALUES ($1, $2, $3, 'viewed')",
    )
    .bind(Uuid::now_v7())
    .bind(id)
    .bind(query.actor_id)
    .execute(&state.pool)
    .await?;

    let mut response = Response::new(Body::from(bytes));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&mime)
            .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream")),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("inline; filename=\"evidence-{id}\""))
            .expect("generated header is valid"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        HeaderName::from_static("content-security-policy"),
        HeaderValue::from_static("sandbox"),
    );
    if let Ok(value) = HeaderValue::from_str(&sha256) {
        headers.insert(HeaderName::from_static("x-evidence-sha256"), value);
    }
    Ok(response)
}

pub async fn internal_resolve_report(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<ResolveReportAdminRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    let status = match body.resolution.as_str() {
        "dismissed" => "dismissed",
        "action_taken" => "resolved",
        "escalated" => "escalated",
        other => {
            return Err(ApiError::unprocessable(format!(
                "unknown resolution '{other}' (use dismissed, action_taken or escalated)"
            )))
        }
    };
    if let Some(restriction) = &body.restriction {
        validate_action(&restriction.action)?;
        validation::validate_text(
            &restriction.reason,
            TextPurpose::AdminNote,
            FieldLimits::required(1, 1000),
        )?;
        validate_expiry(restriction.expires_at)?;
    }
    let notes = body
        .notes
        .as_deref()
        .map(|notes| {
            validation::validate_text(notes, TextPurpose::AdminNote, FieldLimits::optional(2000))
                .map(|validated| validated.value)
        })
        .transpose()?
        .filter(|notes| !notes.is_empty());

    let mut tx = state.pool.begin().await?;
    let current: Option<String> =
        sqlx::query_scalar("SELECT status FROM trust_safety.reports WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    let Some(current) = current else {
        return Err(ApiError::not_found("report not found"));
    };
    if matches!(current.as_str(), "resolved" | "dismissed") {
        return Err(ApiError::conflict("this report is already resolved"));
    }
    sqlx::query(
        "UPDATE trust_safety.reports
         SET status = $2, resolution = $3, resolver_id = $4,
             resolved_at = CASE WHEN $2 IN ('resolved','dismissed') THEN now() ELSE NULL END
         WHERE id = $1",
    )
    .bind(id)
    .bind(status)
    .bind(notes.as_deref().unwrap_or(&body.resolution))
    .bind(body.resolver_id)
    .execute(&mut *tx)
    .await?;
    let mut restriction_id = None;
    if let Some(restriction) = body.restriction {
        let new_id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO trust_safety.restrictions
                (id, user_id, action, reason, created_by, expires_at)
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(new_id)
        .bind(restriction.user_id)
        .bind(&restriction.action)
        .bind(restriction.reason.trim())
        .bind(body.resolver_id)
        .bind(restriction.expires_at)
        .execute(&mut *tx)
        .await?;
        restriction_id = Some(new_id);
    }
    tx.commit().await?;
    Ok(Json(json!({
        "ok": true,
        "status": status,
        "restriction_id": restriction_id,
    })))
}

pub async fn internal_create_restriction(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<CreateRestrictionAdminRequest>,
) -> ApiResult<Json<RestrictionView>> {
    validate_action(&body.action)?;
    validation::validate_text(
        &body.reason,
        TextPurpose::AdminNote,
        FieldLimits::required(1, 1000),
    )?;
    validate_expiry(body.expires_at)?;
    if !chummatag_database::safety::account_is_active(&state.pool, body.user_id).await? {
        // Only refuse if the account does not exist at all; banned/deleted
        // accounts are looked up explicitly below.
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM identity.users WHERE id = $1)")
                .bind(body.user_id)
                .fetch_one(&state.pool)
                .await?;
        if !exists {
            return Err(ApiError::not_found("user not found"));
        }
    }
    let row: RestrictionRow = sqlx::query_as(&format!(
        "INSERT INTO trust_safety.restrictions
            (id, user_id, action, reason, created_by, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6)
         RETURNING {RESTRICTION_SELECT}"
    ))
    .bind(Uuid::now_v7())
    .bind(body.user_id)
    .bind(&body.action)
    .bind(body.reason.trim())
    .bind(body.created_by)
    .bind(body.expires_at)
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(restriction_from_row(row)))
}

pub async fn internal_user_restrictions(
    State(state): State<AppState>,
    Path(user_id): Path<Uuid>,
) -> ApiResult<Json<RestrictionListResponse>> {
    let rows: Vec<RestrictionRow> = sqlx::query_as(&format!(
        "SELECT {RESTRICTION_SELECT} FROM trust_safety.restrictions
         WHERE user_id = $1 ORDER BY created_at DESC"
    ))
    .bind(user_id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(RestrictionListResponse {
        restrictions: rows.into_iter().map(restriction_from_row).collect(),
    }))
}

pub async fn internal_list_appeals(
    State(state): State<AppState>,
    Query(query): Query<AdminListQuery>,
) -> ApiResult<Json<AppealListResponse>> {
    let status = query.status.as_deref().unwrap_or("open");
    if !["open", "accepted", "rejected", "all"].contains(&status) {
        return Err(ApiError::unprocessable("unknown appeal status filter"));
    }
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let rows: Vec<AppealRow> = sqlx::query_as(&format!(
        "SELECT {APPEAL_SELECT} FROM trust_safety.appeals
         WHERE $1 = 'all' OR status = $1
         ORDER BY created_at DESC LIMIT $2"
    ))
    .bind(status)
    .bind(limit)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(AppealListResponse {
        appeals: rows.into_iter().map(appeal_from_row).collect(),
    }))
}

pub async fn internal_resolve_appeal(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<ResolveAppealAdminRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    if !["accepted", "rejected"].contains(&body.status.as_str()) {
        return Err(ApiError::unprocessable(
            "status must be accepted or rejected",
        ));
    }
    let mut tx = state.pool.begin().await?;
    let row: Option<(String, Uuid)> = sqlx::query_as(
        "SELECT status, restriction_id FROM trust_safety.appeals WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((current, restriction_id)) = row else {
        return Err(ApiError::not_found("appeal not found"));
    };
    if current != "open" {
        return Err(ApiError::conflict("this appeal is already resolved"));
    }
    sqlx::query(
        "UPDATE trust_safety.appeals
         SET status = $2, resolved_at = now(), resolver_id = $3 WHERE id = $1",
    )
    .bind(id)
    .bind(&body.status)
    .bind(body.resolver_id)
    .execute(&mut *tx)
    .await?;
    if body.status == "accepted" {
        sqlx::query(
            "UPDATE trust_safety.restrictions SET revoked_at = now()
             WHERE id = $1 AND revoked_at IS NULL",
        )
        .bind(restriction_id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(Json(json!({ "ok": true, "status": body.status })))
}

pub async fn internal_purge(
    State(state): State<AppState>,
    Path(user_id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    let mut tx = state.pool.begin().await?;
    // Evidence files live on disk; collect their paths before the rows go.
    let evidence_paths: Vec<String> = sqlx::query_scalar(
        "SELECT storage_path FROM trust_safety.report_evidence
         WHERE submitted_by = $1
            OR report_id IN (SELECT id FROM trust_safety.reports
                             WHERE reporter_id = $1 OR target_user_id = $1)",
    )
    .bind(user_id)
    .fetch_all(&mut *tx)
    .await?;
    // Appeals cascade with the user's restrictions, but an appeal the user
    // filed against someone else's restriction (impossible today) would not;
    // deleting by user_id first keeps erasure complete either way.
    sqlx::query("DELETE FROM trust_safety.appeals WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM trust_safety.restrictions WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    // Evidence the user submitted on another person's report is their own data
    // too; remove it explicitly (access logs cascade).
    sqlx::query("DELETE FROM trust_safety.report_evidence WHERE submitted_by = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM trust_safety.reports WHERE reporter_id = $1 OR target_user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM trust_safety.blocks WHERE blocker_id = $1 OR blocked_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM trust_safety.safety_settings WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM trust_safety.trusted_contacts WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM trust_safety.safety_checkins WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    for path in evidence_paths {
        let file = std::path::PathBuf::from(&state.settings.uploads_dir)
            .join(path.replace('/', std::path::MAIN_SEPARATOR_STR));
        match tokio::fs::remove_file(&file).await {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => tracing::warn!(error = %err, "evidence file removal failed"),
        }
    }
    Ok(Json(json!({ "ok": true })))
}
