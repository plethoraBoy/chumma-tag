//! Identity handlers.

use axum::extract::{Path, State};
use axum::Json;
use chrono::{DateTime, Datelike, NaiveDate, Utc};
use rand::RngCore;
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use chummatag_authentication::{generate_otp, hash_otp, verify_otp as verify_otp_code, AuthUser};
use chummatag_common::{normalize_phone, ApiError, ApiResult};
use chummatag_contracts::{
    mask_phone, AuthTokens, DeleteAccountRequest, LogoutRequest, MeResponse, OnboardingState,
    RefreshRequest, RequestOtpRequest, RequestOtpResponse, SessionInfo, SetBirthdateRequest,
    UserSummary, VerifyOtpRequest, VerifyOtpResponse,
};

use crate::AppState;

const OTP_TTL_MINUTES: i64 = 10;
const OTP_MAX_PER_10_MIN: i64 = 3;
const OTP_MAX_PER_HOUR: i64 = 8;

fn token_hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

fn random_token() -> String {
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    hex::encode(bytes)
}

fn mask_and_summary(user_id: Uuid, phone: &str, adult: bool, status: &str) -> UserSummary {
    UserSummary {
        id: user_id,
        phone_masked: mask_phone(phone),
        adult_verified: adult,
        status: status.to_string(),
        display_name: None,
    }
}

async fn insert_refresh_token(
    state: &AppState,
    session_id: Uuid,
    user_id: Uuid,
    ttl_days: i64,
) -> ApiResult<String> {
    let token = random_token();
    sqlx::query(
        "INSERT INTO identity.refresh_tokens (id, session_id, user_id, token_hash, expires_at)
         VALUES ($1, $2, $3, $4, now() + make_interval(days => $5))",
    )
    .bind(Uuid::now_v7())
    .bind(session_id)
    .bind(user_id)
    .bind(token_hash(&token))
    .bind(ttl_days as i32)
    .execute(&state.pool)
    .await?;
    Ok(token)
}

async fn issue_tokens(state: &AppState, session_id: Uuid, user_id: Uuid) -> ApiResult<AuthTokens> {
    let (access_token, expires_in) =
        state
            .tokens
            .issue_access(user_id, session_id, &["user".to_string()])?;
    let refresh_token = insert_refresh_token(
        state,
        session_id,
        user_id,
        state.settings.refresh_token_ttl_days,
    )
    .await?;
    Ok(AuthTokens {
        access_token,
        refresh_token,
        expires_in_seconds: expires_in,
        token_type: "Bearer".into(),
    })
}

pub async fn request_otp(
    State(state): State<AppState>,
    Json(body): Json<RequestOtpRequest>,
) -> ApiResult<Json<RequestOtpResponse>> {
    let phone = normalize_phone(&body.phone).map_err(ApiError::bad_request)?;

    let (recent, hourly): (i64, i64) = sqlx::query_as(
        "SELECT
            count(*) FILTER (WHERE created_at > now() - interval '10 minutes'),
            count(*) FILTER (WHERE created_at > now() - interval '1 hour')
         FROM identity.otp_requests WHERE phone = $1",
    )
    .bind(&phone)
    .fetch_one(&state.pool)
    .await?;
    if recent >= OTP_MAX_PER_10_MIN || hourly >= OTP_MAX_PER_HOUR {
        return Err(ApiError::too_many(
            "too many codes requested for this number; try again later",
        ));
    }

    // A developer-set code keeps local testing deterministic; production
    // rejects this configuration at startup (see Settings::validate).
    let code = state
        .settings
        .dev_otp_code
        .clone()
        .filter(|_| state.settings.app_env.is_development())
        .unwrap_or_else(generate_otp);
    let code_hash = hash_otp(&state.settings.jwt_secret, &code);

    sqlx::query(
        "INSERT INTO identity.otp_requests (id, phone, code_hash, expires_at)
         VALUES ($1, $2, $3, now() + make_interval(mins => $4))",
    )
    .bind(Uuid::now_v7())
    .bind(&phone)
    .bind(&code_hash)
    .bind(OTP_TTL_MINUTES as i32)
    .execute(&state.pool)
    .await?;

    // Delivery adapter: development logs the code; production would hand it
    // to an SMS provider (never returned in the response).
    tracing::info!(phone = %phone, "OTP issued (development delivery)");

    Ok(Json(RequestOtpResponse {
        expires_in_seconds: OTP_TTL_MINUTES * 60,
        dev_code: state
            .settings
            .app_env
            .is_development()
            .then(|| code.clone()),
    }))
}

pub async fn verify_otp(
    State(state): State<AppState>,
    Json(body): Json<VerifyOtpRequest>,
) -> ApiResult<Json<VerifyOtpResponse>> {
    let phone = normalize_phone(&body.phone).map_err(ApiError::bad_request)?;
    if body.code.len() != 6 || !body.code.chars().all(|c| c.is_ascii_digit()) {
        return Err(ApiError::bad_request("code must be six digits"));
    }

    let row: Option<(Uuid, String, i32, i32)> = sqlx::query_as(
        "SELECT id, code_hash, attempts, max_attempts FROM identity.otp_requests
         WHERE phone = $1 AND consumed_at IS NULL AND expires_at > now()
         ORDER BY created_at DESC LIMIT 1",
    )
    .bind(&phone)
    .fetch_optional(&state.pool)
    .await?;

    let Some((otp_id, code_hash, attempts, max_attempts)) = row else {
        return Err(ApiError::unauthorized(
            "no active code for this number; request a new one",
        ));
    };
    if attempts >= max_attempts {
        return Err(ApiError::too_many("too many attempts; request a new code"));
    }
    if !verify_otp_code(&state.settings.jwt_secret, &body.code, &code_hash) {
        sqlx::query("UPDATE identity.otp_requests SET attempts = attempts + 1 WHERE id = $1")
            .bind(otp_id)
            .execute(&state.pool)
            .await?;
        return Err(ApiError::unauthorized("incorrect code"));
    }
    sqlx::query("UPDATE identity.otp_requests SET consumed_at = now() WHERE id = $1")
        .bind(otp_id)
        .execute(&state.pool)
        .await?;

    // Find or create the account.
    let existing: Option<(Uuid, bool, String, Option<NaiveDate>)> = sqlx::query_as(
        "SELECT id, adult_verified, status, birthdate FROM identity.users WHERE phone = $1",
    )
    .bind(&phone)
    .fetch_optional(&state.pool)
    .await?;

    let (user_id, adult, status, birthdate) = match existing {
        Some(row) => row,
        None => {
            let id = Uuid::now_v7();
            sqlx::query("INSERT INTO identity.users (id, phone) VALUES ($1, $2)")
                .bind(id)
                .bind(&phone)
                .execute(&state.pool)
                .await?;
            sqlx::query(
                "INSERT INTO identity.consent_records (id, user_id, kind, version, granted)
                 VALUES ($1, $2, 'terms_of_service', '1.0', TRUE),
                        ($3, $2, 'privacy_policy', '1.0', TRUE)",
            )
            .bind(Uuid::now_v7())
            .bind(id)
            .bind(Uuid::now_v7())
            .execute(&state.pool)
            .await?;
            (id, false, "active".to_string(), None)
        }
    };
    if matches!(status.as_str(), "suspended" | "banned" | "deleted") {
        return Err(ApiError::forbidden("this account cannot sign in"));
    }

    let session_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO identity.device_sessions (id, user_id, device_name, platform)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(session_id)
    .bind(user_id)
    .bind(body.device_name.as_deref())
    .bind(body.platform.as_deref())
    .execute(&state.pool)
    .await?;

    let tokens = issue_tokens(&state, session_id, user_id).await?;
    Ok(Json(VerifyOtpResponse {
        user: mask_and_summary(user_id, &phone, adult, &status),
        onboarding: OnboardingState {
            needs_birthdate: birthdate.is_none(),
            ..Default::default()
        },
        tokens,
    }))
}

pub async fn refresh(
    State(state): State<AppState>,
    Json(body): Json<RefreshRequest>,
) -> ApiResult<Json<AuthTokens>> {
    let hash = token_hash(&body.refresh_token);
    let row: Option<(Uuid, Uuid, Uuid, Option<Uuid>, bool)> = sqlx::query_as(
        "SELECT r.id, r.session_id, r.user_id, r.replaced_by,
                (r.revoked_at IS NULL AND r.expires_at > now() AND s.revoked_at IS NULL) AS usable
         FROM identity.refresh_tokens r
         JOIN identity.device_sessions s ON s.id = r.session_id
         WHERE r.token_hash = $1",
    )
    .bind(&hash)
    .fetch_optional(&state.pool)
    .await?;

    let Some((token_id, session_id, user_id, replaced_by, usable)) = row else {
        return Err(ApiError::unauthorized("invalid refresh token"));
    };

    if replaced_by.is_some() {
        // Token reuse: someone replayed an old token. Kill the whole session.
        sqlx::query("UPDATE identity.device_sessions SET revoked_at = now() WHERE id = $1")
            .bind(session_id)
            .execute(&state.pool)
            .await?;
        tracing::warn!(%session_id, "refresh token reuse detected; session revoked");
        return Err(ApiError::unauthorized("refresh token already used"));
    }
    if !usable {
        return Err(ApiError::unauthorized("refresh token expired or revoked"));
    }

    let new_token = insert_refresh_token(
        &state,
        session_id,
        user_id,
        state.settings.refresh_token_ttl_days,
    )
    .await?;
    sqlx::query(
        "UPDATE identity.refresh_tokens SET revoked_at = now(),
         replaced_by = (SELECT id FROM identity.refresh_tokens WHERE token_hash = $2)
         WHERE id = $1",
    )
    .bind(token_id)
    .bind(token_hash(&new_token))
    .execute(&state.pool)
    .await?;

    let (access_token, expires_in) =
        state
            .tokens
            .issue_access(user_id, session_id, &["user".to_string()])?;
    Ok(Json(AuthTokens {
        access_token,
        refresh_token: new_token,
        expires_in_seconds: expires_in,
        token_type: "Bearer".into(),
    }))
}

pub async fn me(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<MeResponse>> {
    let row: Option<(String, bool, String, Option<NaiveDate>)> = sqlx::query_as(
        "SELECT phone, adult_verified, status, birthdate FROM identity.users WHERE id = $1",
    )
    .bind(user.user_id)
    .fetch_optional(&state.pool)
    .await?;
    let (phone, adult, status, birthdate) =
        row.ok_or_else(|| ApiError::not_found("account not found"))?;
    Ok(Json(MeResponse {
        user: mask_and_summary(user.user_id, &phone, adult, &status),
        onboarding: OnboardingState {
            needs_birthdate: birthdate.is_none(),
            ..Default::default()
        },
    }))
}

pub async fn logout(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<LogoutRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    if body.all_sessions {
        sqlx::query("UPDATE identity.device_sessions SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL")
            .bind(user.user_id)
            .execute(&state.pool)
            .await?;
    } else {
        sqlx::query("UPDATE identity.device_sessions SET revoked_at = now() WHERE id = $1")
            .bind(user.session_id)
            .execute(&state.pool)
            .await?;
    }
    if let Some(refresh) = body.refresh_token {
        sqlx::query("UPDATE identity.refresh_tokens SET revoked_at = now() WHERE token_hash = $1")
            .bind(token_hash(&refresh))
            .execute(&state.pool)
            .await?;
    }
    Ok(Json(json!({ "ok": true })))
}

pub fn age_years(birthdate: NaiveDate, today: NaiveDate) -> i32 {
    let mut years = today.year() - birthdate.year();
    if (today.month(), today.day()) < (birthdate.month(), birthdate.day()) {
        years -= 1;
    }
    years
}

pub async fn set_birthdate(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<SetBirthdateRequest>,
) -> ApiResult<Json<MeResponse>> {
    let today = Utc::now().date_naive();
    if body.birthdate > today {
        return Err(ApiError::unprocessable("birthdate cannot be in the future"));
    }
    let age = age_years(body.birthdate, today);
    if age < 18 {
        return Err(ApiError::forbidden(
            "ChummaTag is for adults (18+). We can't verify your age from this date.",
        ));
    }
    if age > 120 {
        return Err(ApiError::unprocessable("please enter a valid birthdate"));
    }
    sqlx::query(
        "UPDATE identity.users SET birthdate = $1, adult_verified = TRUE, updated_at = now()
         WHERE id = $2",
    )
    .bind(body.birthdate)
    .bind(user.user_id)
    .execute(&state.pool)
    .await?;
    me(State(state), user).await
}

pub async fn list_sessions(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<Vec<SessionInfo>>> {
    let rows: Vec<(
        Uuid,
        Option<String>,
        Option<String>,
        DateTime<Utc>,
        DateTime<Utc>,
    )> = sqlx::query_as(
        "SELECT id, device_name, platform, created_at, last_seen_at
             FROM identity.device_sessions
             WHERE user_id = $1 AND revoked_at IS NULL
             ORDER BY last_seen_at DESC",
    )
    .bind(user.user_id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(
                |(id, device_name, platform, created_at, last_seen_at)| SessionInfo {
                    id,
                    device_name,
                    platform,
                    created_at,
                    last_seen_at,
                    current: id == user.session_id,
                },
            )
            .collect(),
    ))
}

pub async fn revoke_session(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    let result = sqlx::query(
        "UPDATE identity.device_sessions SET revoked_at = now()
         WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL",
    )
    .bind(id)
    .bind(user.user_id)
    .execute(&state.pool)
    .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found("session not found"));
    }
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete_account(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<DeleteAccountRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    if body.confirmation != "DELETE" {
        return Err(ApiError::bad_request(
            "type DELETE to confirm account deletion",
        ));
    }
    let mut tx = state.pool.begin().await?;
    sqlx::query(
        "UPDATE identity.device_sessions SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL",
    )
    .bind(user.user_id)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE identity.users SET status = 'deleted', deleted_at = now(),
         phone = 'deleted:' || id::text, updated_at = now() WHERE id = $1",
    )
    .bind(user.user_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    // Best effort cross-service purge; failures are logged and retried by
    // operators (see docs/security/PRIVACY_MODEL.md).
    let client = reqwest::Client::new();
    for (service, key) in [
        ("profile", "PROFILE_SERVICE_URL"),
        ("matching", "MATCHING_SERVICE_URL"),
        ("chat", "CHAT_SERVICE_URL"),
        ("trust-safety", "TRUST_SAFETY_SERVICE_URL"),
        ("notification", "NOTIFICATION_SERVICE_URL"),
    ] {
        let Some(base) = std::env::var(key).ok().filter(|v| !v.is_empty()) else {
            continue;
        };
        let url = format!("{base}/internal/users/{}/data", user.user_id);
        let request = client
            .delete(&url)
            .header("x-internal-token", &state.settings.internal_service_token)
            .timeout(std::time::Duration::from_secs(5))
            .send()
            .await;
        match request {
            Ok(resp) if resp.status().is_success() => {}
            Ok(resp) => tracing::warn!(service, status = %resp.status(), "purge call failed"),
            Err(err) => tracing::warn!(service, error = %err, "purge call unreachable"),
        }
    }

    Ok(Json(
        json!({ "ok": true, "note": "your account has been deleted" }),
    ))
}

pub async fn internal_user_status(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    let row: Option<(String, bool, Option<NaiveDate>)> = sqlx::query_as(
        "SELECT status, adult_verified, birthdate FROM identity.users WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;
    let (status, adult_verified, birthdate) =
        row.ok_or_else(|| ApiError::not_found("user not found"))?;
    Ok(Json(json!({
        "user_id": id,
        "status": status,
        "adult_verified": adult_verified,
        "birthdate": birthdate,
        // The derived age, so peer services never have to interpret a birthdate.
        "age": birthdate.map(|date| age_years(date, Utc::now().date_naive())),
    })))
}

/// Internal: the admin service changes an account's platform status. Every
/// change is logged; suspending or banning also revokes all sessions.
pub async fn internal_set_status(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<chummatag_contracts::InternalSetStatusRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    if !["active", "restricted", "suspended", "banned"].contains(&body.status.as_str()) {
        return Err(ApiError::unprocessable("invalid account status"));
    }
    let mut tx = state.pool.begin().await?;
    let updated = sqlx::query(
        "UPDATE identity.users SET status = $2, updated_at = now()
         WHERE id = $1 AND status <> 'deleted'",
    )
    .bind(id)
    .bind(&body.status)
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(ApiError::not_found("user not found"));
    }
    if matches!(body.status.as_str(), "suspended" | "banned") {
        sqlx::query(
            "UPDATE identity.device_sessions SET revoked_at = now()
             WHERE user_id = $1 AND revoked_at IS NULL",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    tracing::warn!(
        user_id = %id,
        status = %body.status,
        reason = body.reason.as_deref().unwrap_or(""),
        "account status changed by admin"
    );
    Ok(Json(json!({ "ok": true, "status": body.status })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn age_math_handles_birthdays() {
        let d = |y, m, day| NaiveDate::from_ymd_opt(y, m, day).unwrap();
        assert_eq!(age_years(d(2000, 6, 15), d(2026, 6, 14)), 25);
        assert_eq!(age_years(d(2000, 6, 15), d(2026, 6, 15)), 26);
        assert_eq!(age_years(d(2008, 12, 31), d(2026, 12, 17)), 17);
    }
}
