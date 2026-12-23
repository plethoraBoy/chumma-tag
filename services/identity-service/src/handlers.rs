//! Identity handlers.

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::Json;
use chrono::{DateTime, Datelike, NaiveDate, Utc};
use rand::RngCore;
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use chummatag_authentication::{generate_otp, hash_otp, verify_otp as verify_otp_code, AuthUser};
use chummatag_common::{
    validate_phone,
    validation::{self, FieldLimits, TextPurpose, ValidationCode, ValidationIssue},
    ApiError, ApiJson, ApiResult,
};
use chummatag_contracts::{
    mask_phone, AuthTokens, DeleteAccountRequest, LogoutRequest, MeResponse, OnboardingState,
    RefreshRequest, RequestOtpRequest, RequestOtpResponse, SessionInfo, SetBirthdateRequest,
    UserSummary, VerifyOtpRequest, VerifyOtpResponse,
};

use std::net::IpAddr;

use crate::AppState;

const OTP_TTL_MINUTES: i64 = 10;
const OTP_MAX_PER_10_MIN: i64 = 3;
const OTP_MAX_PER_HOUR: i64 = 8;
const OTP_MAX_PER_IP_10_MIN: i64 = 10;
const OTP_MAX_PER_IP_HOUR: i64 = 30;

/// Raw row from `identity.device_sessions` for the active-session list:
/// `(id, device_name, platform, created_at, last_seen_at)`.
type DeviceSessionRow = (
    Uuid,
    Option<String>,
    Option<String>,
    DateTime<Utc>,
    DateTime<Utc>,
);

/// The client address, only from the header the gateway sets after stripping
/// any client-supplied value. Direct callers without the header simply are not
/// IP-limited (the per-phone limits still apply).
fn client_ip(headers: &HeaderMap) -> Option<IpAddr> {
    headers
        .get("x-client-ip")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .and_then(|v| v.parse::<IpAddr>().ok())
}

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

/// Persist a security-relevant auth event. Never contains tokens, codes or
/// phone numbers; `user_id` is anonymized by the deletion workflow.
async fn record_auth_event(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    user_id: Option<Uuid>,
    event: &str,
    details: serde_json::Value,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO identity.auth_events (id, user_id, event, details)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(Uuid::now_v7())
    .bind(user_id)
    .bind(event)
    .bind(details)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Insert a refresh token inside an open transaction and return the raw token.
async fn insert_refresh_token(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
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
    .execute(&mut **tx)
    .await?;
    Ok(token)
}

fn auth_tokens(
    state: &AppState,
    session_id: Uuid,
    user_id: Uuid,
    refresh_token: String,
) -> ApiResult<AuthTokens> {
    let (access_token, expires_in) =
        state
            .tokens
            .issue_access(user_id, session_id, &["user".to_string()])?;
    Ok(AuthTokens {
        access_token,
        refresh_token,
        expires_in_seconds: expires_in,
        token_type: "Bearer".into(),
    })
}

pub async fn request_otp(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiJson(body): ApiJson<RequestOtpRequest>,
) -> ApiResult<Json<RequestOtpResponse>> {
    let phone = validate_phone(&body.phone, None)?.e164;
    let ip = client_ip(&headers);

    // Housekeeping: expired codes are useless; keep a one-day forensic window.
    sqlx::query("DELETE FROM identity.otp_requests WHERE expires_at < now() - interval '1 day'")
        .execute(&state.pool)
        .await?;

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

    if let Some(ip) = ip {
        let (recent, hourly): (i64, i64) = sqlx::query_as(
            "SELECT
                count(*) FILTER (WHERE created_at > now() - interval '10 minutes'),
                count(*) FILTER (WHERE created_at > now() - interval '1 hour')
             FROM identity.otp_requests WHERE requested_ip = $1",
        )
        .bind(ip.to_string())
        .fetch_one(&state.pool)
        .await?;
        if recent >= OTP_MAX_PER_IP_10_MIN || hourly >= OTP_MAX_PER_IP_HOUR {
            return Err(ApiError::too_many(
                "too many codes requested from this network; try again later",
            ));
        }
    }

    // A developer-set code keeps local testing deterministic; production
    // rejects this configuration at startup (see Settings::validate).
    let code = state
        .settings
        .dev_otp_code
        .clone()
        .filter(|_| state.settings.app_env.is_development())
        .unwrap_or_else(generate_otp);
    let code_hash = hash_otp(&state.settings.otp_pepper, &code);
    let otp_id = Uuid::now_v7();

    sqlx::query(
        "INSERT INTO identity.otp_requests (id, phone, code_hash, expires_at, requested_ip)
         VALUES ($1, $2, $3, now() + make_interval(mins => $4), $5)",
    )
    .bind(otp_id)
    .bind(&phone)
    .bind(&code_hash)
    .bind(OTP_TTL_MINUTES as i32)
    .bind(ip.map(|ip| ip.to_string()))
    .execute(&state.pool)
    .await?;

    if let Err(err) = state.sms.send_code(&phone, &code).await {
        // The code was never delivered: remove it so it cannot be guessed and
        // does not count against the rate limit.
        let _ = sqlx::query("DELETE FROM identity.otp_requests WHERE id = $1")
            .bind(otp_id)
            .execute(&state.pool)
            .await;
        return Err(err);
    }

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
    ApiJson(body): ApiJson<VerifyOtpRequest>,
) -> ApiResult<Json<VerifyOtpResponse>> {
    let phone = validate_phone(&body.phone, None)?.e164;
    let code = validation::validate_otp_code(&body.code)?;
    let device_name = body
        .device_name
        .as_deref()
        .map(|name| {
            validation::validate_text(name, TextPurpose::DeviceName, FieldLimits::required(1, 80))
                .map(|validated| validated.value)
        })
        .transpose()?;
    if let Some(platform) = body.platform.as_deref() {
        if !["android", "ios", "desktop", "test"].contains(&platform) {
            return Err(ValidationIssue::new(
                ValidationCode::UnsupportedValue,
                "platform must be android, ios, desktop or test",
            )
            .into());
        }
    }

    let mut tx = state.pool.begin().await?;

    // Atomically claim one attempt on the newest live code. The row lock makes
    // concurrent verifications serialize: only one can consume the code, and no
    // request can skip the attempt limit.
    let row: Option<(Uuid, String)> = sqlx::query_as(
        "UPDATE identity.otp_requests SET attempts = attempts + 1
         WHERE id = (
             SELECT id FROM identity.otp_requests
             WHERE phone = $1 AND consumed_at IS NULL AND expires_at > now()
             ORDER BY created_at DESC
             LIMIT 1
             FOR UPDATE
         ) AND attempts < max_attempts
         RETURNING id, code_hash",
    )
    .bind(&phone)
    .fetch_optional(&mut *tx)
    .await?;

    let Some((otp_id, code_hash)) = row else {
        tx.rollback().await?;
        return Err(ApiError::unauthorized(
            "code is invalid or has expired; request a new one",
        ));
    };
    if !verify_otp_code(&state.settings.otp_pepper, &code, &code_hash) {
        // Keep the attempt increment: brute force is bounded even across retries.
        tx.commit().await?;
        return Err(ApiError::unauthorized("incorrect code"));
    }
    // Consume exactly this code; the lock makes it single-use.
    let consumed = sqlx::query(
        "UPDATE identity.otp_requests SET consumed_at = now()
         WHERE id = $1 AND consumed_at IS NULL",
    )
    .bind(otp_id)
    .execute(&mut *tx)
    .await?;
    if consumed.rows_affected() != 1 {
        tx.rollback().await?;
        return Err(ApiError::unauthorized("code already used"));
    }

    // Find or create the account. The upsert makes concurrent first logins for
    // the same number safe: exactly one row exists and the lock serializes them.
    let inserted = sqlx::query(
        "INSERT INTO identity.users (id, phone) VALUES ($1, $2)
         ON CONFLICT (phone) DO NOTHING",
    )
    .bind(Uuid::now_v7())
    .bind(&phone)
    .execute(&mut *tx)
    .await?;
    let (user_id, adult, status, birthdate): (Uuid, bool, String, Option<NaiveDate>) =
        sqlx::query_as(
            "SELECT id, adult_verified, status, birthdate FROM identity.users
             WHERE phone = $1 FOR UPDATE",
        )
        .bind(&phone)
        .fetch_one(&mut *tx)
        .await?;
    if inserted.rows_affected() == 1 {
        sqlx::query(
            "INSERT INTO identity.consent_records (id, user_id, kind, version, granted)
             VALUES ($1, $2, 'terms_of_service', '1.0', TRUE),
                    ($3, $2, 'privacy_policy', '1.0', TRUE)",
        )
        .bind(Uuid::now_v7())
        .bind(user_id)
        .bind(Uuid::now_v7())
        .execute(&mut *tx)
        .await?;
    }
    if matches!(status.as_str(), "suspended" | "banned" | "deleted") {
        // Roll back so the code is not consumed by an account that cannot sign in.
        tx.rollback().await?;
        return Err(ApiError::forbidden("this account cannot sign in"));
    }

    let session_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO identity.device_sessions (id, user_id, device_name, platform)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(session_id)
    .bind(user_id)
    .bind(device_name.as_deref())
    .bind(body.platform.as_deref())
    .execute(&mut *tx)
    .await?;

    let refresh_token = insert_refresh_token(
        &mut tx,
        session_id,
        user_id,
        state.settings.refresh_token_ttl_days,
    )
    .await?;
    record_auth_event(
        &mut tx,
        Some(user_id),
        "session.created",
        json!({ "session_id": session_id }),
    )
    .await?;
    tx.commit().await?;

    let tokens = auth_tokens(&state, session_id, user_id, refresh_token)?;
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
    ApiJson(body): ApiJson<RefreshRequest>,
) -> ApiResult<Json<AuthTokens>> {
    validation::cross::secret_token(&body.refresh_token, 512)?;
    let hash = token_hash(&body.refresh_token);
    let mut tx = state.pool.begin().await?;

    // Atomically claim the presented token. The row lock means exactly one
    // concurrent refresh can succeed; the loser re-reads the row after the
    // winner commits and is treated as a replay.
    let claimed: Option<(Uuid, Uuid, Uuid)> = sqlx::query_as(
        "UPDATE identity.refresh_tokens r SET revoked_at = now()
         FROM identity.device_sessions s
         WHERE r.token_hash = $1 AND r.revoked_at IS NULL AND r.expires_at > now()
           AND s.id = r.session_id AND s.revoked_at IS NULL
         RETURNING r.id, r.session_id, r.user_id",
    )
    .bind(&hash)
    .fetch_optional(&mut *tx)
    .await?;

    let Some((token_id, session_id, user_id)) = claimed else {
        // Replay of an already-rotated token means it may have been stolen:
        // revoke the whole session and record it.
        let replay: Option<Uuid> = sqlx::query_scalar(
            "SELECT session_id FROM identity.refresh_tokens
             WHERE token_hash = $1 AND replaced_by IS NOT NULL",
        )
        .bind(&hash)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(session_id) = replay {
            sqlx::query("UPDATE identity.device_sessions SET revoked_at = now() WHERE id = $1")
                .bind(session_id)
                .execute(&mut *tx)
                .await?;
            record_auth_event(
                &mut tx,
                None,
                "refresh_token.reuse_detected",
                json!({ "session_id": session_id }),
            )
            .await?;
            tx.commit().await?;
            tracing::warn!(%session_id, "refresh token reuse detected; session revoked");
            return Err(ApiError::unauthorized("refresh token already used"));
        }
        tx.rollback().await?;
        return Err(ApiError::unauthorized("invalid refresh token"));
    };

    let new_id = Uuid::now_v7();
    let new_token = random_token();
    sqlx::query(
        "INSERT INTO identity.refresh_tokens (id, session_id, user_id, token_hash, expires_at)
         VALUES ($1, $2, $3, $4, now() + make_interval(days => $5))",
    )
    .bind(new_id)
    .bind(session_id)
    .bind(user_id)
    .bind(token_hash(&new_token))
    .bind(state.settings.refresh_token_ttl_days as i32)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE identity.refresh_tokens SET replaced_by = $2 WHERE id = $1")
        .bind(token_id)
        .bind(new_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    Ok(Json(auth_tokens(&state, session_id, user_id, new_token)?))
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
    ApiJson(body): ApiJson<LogoutRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    if let Some(refresh) = &body.refresh_token {
        validation::cross::secret_token(refresh, 512)?;
    }
    let mut tx = state.pool.begin().await?;
    let revoked: Vec<Uuid> = if body.all_sessions {
        sqlx::query_scalar(
            "UPDATE identity.device_sessions SET revoked_at = now()
             WHERE user_id = $1 AND revoked_at IS NULL RETURNING id",
        )
        .bind(user.user_id)
        .fetch_all(&mut *tx)
        .await?
    } else {
        sqlx::query_scalar(
            "UPDATE identity.device_sessions SET revoked_at = now()
             WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL RETURNING id",
        )
        .bind(user.session_id)
        .bind(user.user_id)
        .fetch_all(&mut *tx)
        .await?
    };
    // Every refresh token of a revoked session dies with it.
    sqlx::query(
        "UPDATE identity.refresh_tokens SET revoked_at = now()
         WHERE session_id = ANY($1) AND revoked_at IS NULL",
    )
    .bind(&revoked)
    .execute(&mut *tx)
    .await?;
    if let Some(refresh) = &body.refresh_token {
        sqlx::query("UPDATE identity.refresh_tokens SET revoked_at = now() WHERE token_hash = $1")
            .bind(token_hash(refresh))
            .execute(&mut *tx)
            .await?;
    }
    record_auth_event(
        &mut tx,
        Some(user.user_id),
        "session.revoked",
        json!({ "sessions": revoked, "all_sessions": body.all_sessions }),
    )
    .await?;
    tx.commit().await?;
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
    ApiJson(body): ApiJson<SetBirthdateRequest>,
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
    let rows: Vec<DeviceSessionRow> = sqlx::query_as(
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
    let mut tx = state.pool.begin().await?;
    let revoked: Option<Uuid> = sqlx::query_scalar(
        "UPDATE identity.device_sessions SET revoked_at = now()
         WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL RETURNING id",
    )
    .bind(id)
    .bind(user.user_id)
    .fetch_optional(&mut *tx)
    .await?;
    if revoked.is_none() {
        tx.rollback().await?;
        return Err(ApiError::not_found("session not found"));
    }
    sqlx::query(
        "UPDATE identity.refresh_tokens SET revoked_at = now()
         WHERE session_id = $1 AND revoked_at IS NULL",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    record_auth_event(
        &mut tx,
        Some(user.user_id),
        "session.revoked",
        json!({ "sessions": [id], "by": "user" }),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

/// Services that own user data and expose an internal purge endpoint.
const DELETION_SERVICES: &[(&str, &str)] = &[
    ("profile", "PROFILE_SERVICE_URL"),
    ("matching", "MATCHING_SERVICE_URL"),
    ("chat", "CHAT_SERVICE_URL"),
    ("trust-safety", "TRUST_SAFETY_SERVICE_URL"),
    ("notification", "NOTIFICATION_SERVICE_URL"),
    ("discovery", "DISCOVERY_SERVICE_URL"),
];

async fn dispatch_deletion_task(
    client: &reqwest::Client,
    state: &AppState,
    service: &str,
    env_key: &str,
    user_id: Uuid,
) -> Result<(), String> {
    let Some(base) = std::env::var(env_key).ok().filter(|v| !v.trim().is_empty()) else {
        return Err(format!("{service} service URL is not configured"));
    };
    let Some(token) = state.settings.internal_credential("identity-service") else {
        return Err(format!(
            "identity-service internal credential is not configured for {service}"
        ));
    };
    let url = format!(
        "{}/internal/users/{}/data",
        base.trim_end_matches('/'),
        user_id
    );
    match client
        .delete(url)
        .header("x-internal-token", token)
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => Ok(()),
        Ok(resp) => Err(format!("{service} returned {}", resp.status())),
        Err(err) => Err(format!("{service} unreachable: {err}")),
    }
}

/// Drive one deletion job: dispatch unfinished per-service erasure tasks and
/// close the job only after every service acknowledged. Idempotent.
pub async fn process_deletion_job(state: &AppState, job_id: Uuid) -> ApiResult<bool> {
    let job: Option<(Option<Uuid>,)> = sqlx::query_as(
        "SELECT subject_id FROM identity.deletion_jobs
         WHERE id = $1 AND completed_at IS NULL",
    )
    .bind(job_id)
    .fetch_optional(&state.pool)
    .await?;
    let Some((subject,)) = job else {
        return Ok(true);
    };

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|err| ApiError::Internal(anyhow::Error::new(err)))?;
    let mut last_error: Option<String> = None;

    if let Some(user_id) = subject {
        let tasks: Vec<(String,)> = sqlx::query_as(
            "SELECT service FROM identity.deletion_tasks
             WHERE job_id = $1 AND state <> 'acknowledged' ORDER BY service",
        )
        .bind(job_id)
        .fetch_all(&state.pool)
        .await?;
        for (service,) in tasks {
            let env_key = DELETION_SERVICES
                .iter()
                .find(|(name, _)| *name == service)
                .map(|(_, key)| *key);
            let outcome = match env_key {
                Some(key) => dispatch_deletion_task(&client, state, &service, key, user_id).await,
                None => Err(format!("unknown deletion service {service}")),
            };
            match outcome {
                Ok(()) => {
                    sqlx::query(
                        "UPDATE identity.deletion_tasks
                         SET state = 'acknowledged', acknowledged_at = now(),
                             attempts = attempts + 1, last_error = NULL
                         WHERE job_id = $1 AND service = $2",
                    )
                    .bind(job_id)
                    .bind(&service)
                    .execute(&state.pool)
                    .await?;
                }
                Err(err) => {
                    last_error = Some(err.clone());
                    sqlx::query(
                        "UPDATE identity.deletion_tasks
                         SET state = 'failed', attempts = attempts + 1, last_error = $3
                         WHERE job_id = $1 AND service = $2",
                    )
                    .bind(job_id)
                    .bind(&service)
                    .bind(&err)
                    .execute(&state.pool)
                    .await?;
                }
            }
        }
    }

    let unfinished: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM identity.deletion_tasks
         WHERE job_id = $1 AND state <> 'acknowledged'",
    )
    .bind(job_id)
    .fetch_one(&state.pool)
    .await?;

    if unfinished == 0 {
        // Every service acknowledged: erase what identity still holds, drop the
        // subject mapping and close the job.
        let mut tx = state.pool.begin().await?;
        if let Some(user_id) = subject {
            sqlx::query("DELETE FROM identity.users WHERE id = $1")
                .bind(user_id)
                .execute(&mut *tx)
                .await?;
            sqlx::query("UPDATE identity.auth_events SET user_id = NULL WHERE user_id = $1")
                .bind(user_id)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query(
            "UPDATE identity.deletion_jobs
             SET state = 'completed', completed_at = now(), subject_id = NULL, last_error = NULL
             WHERE id = $1",
        )
        .bind(job_id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        tracing::info!(%job_id, "account deletion completed");
        Ok(true)
    } else {
        let attempts: i32 =
            sqlx::query_scalar("SELECT attempts FROM identity.deletion_jobs WHERE id = $1")
                .bind(job_id)
                .fetch_one(&state.pool)
                .await?;
        // Exponential backoff, capped at one hour.
        let backoff_minutes = 2_i64.pow(attempts.clamp(0, 5) as u32).min(60);
        sqlx::query(
            "UPDATE identity.deletion_jobs
             SET state = CASE WHEN $2::text IS NULL THEN 'erasure_in_progress'
                              ELSE 'retry_required' END,
                 attempts = attempts + 1,
                 last_error = $2,
                 next_attempt_at = now() + make_interval(mins => $3)
             WHERE id = $1",
        )
        .bind(job_id)
        .bind(&last_error)
        .bind(backoff_minutes as i32)
        .execute(&state.pool)
        .await?;
        Ok(false)
    }
}

async fn process_pending_deletions(state: &AppState) -> ApiResult<()> {
    // Completed records are non-identifying and expire.
    sqlx::query(
        "DELETE FROM identity.deletion_jobs
         WHERE completed_at < now() - interval '30 days'",
    )
    .execute(&state.pool)
    .await?;
    let jobs: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM identity.deletion_jobs
         WHERE completed_at IS NULL AND next_attempt_at <= now()
         ORDER BY next_attempt_at LIMIT 20",
    )
    .fetch_all(&state.pool)
    .await?;
    for job_id in jobs {
        if let Err(err) = process_deletion_job(state, job_id).await {
            tracing::warn!(%job_id, error = %err, "deletion job pass failed");
        }
    }
    Ok(())
}

/// Background retry loop for deletion jobs. Durable: the state lives in
/// PostgreSQL, so a restart resumes where it stopped.
pub fn spawn_deletion_worker(state: AppState) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(30));
        loop {
            ticker.tick().await;
            if let Err(err) = process_pending_deletions(&state).await {
                tracing::warn!(error = %err, "deletion worker pass failed");
            }
        }
    });
}

pub async fn delete_account(
    State(state): State<AppState>,
    user: AuthUser,
    ApiJson(body): ApiJson<DeleteAccountRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    if body.confirmation != "DELETE" {
        return Err(ApiError::bad_request(
            "type DELETE to confirm account deletion",
        ));
    }

    let mut tx = state.pool.begin().await?;
    let phone: Option<String> = sqlx::query_scalar(
        "SELECT phone FROM identity.users
         WHERE id = $1 AND status <> 'deleted' FOR UPDATE",
    )
    .bind(user.user_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(phone) = phone else {
        let active: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM identity.deletion_jobs
             WHERE subject_id = $1 AND completed_at IS NULL",
        )
        .bind(user.user_id)
        .fetch_optional(&mut *tx)
        .await?;
        tx.rollback().await?;
        return match active {
            Some(job_id) => Err(ApiError::conflict(format!(
                "account deletion already in progress (job {job_id})"
            ))),
            None => Err(ApiError::not_found("account not found")),
        };
    };

    // 1. Record the durable job and its per-service tasks.
    let job_id = Uuid::now_v7();
    let status_token = random_token();
    sqlx::query(
        "INSERT INTO identity.deletion_jobs (id, subject_id, status_token_hash, state)
         VALUES ($1, $2, $3, 'access_revoked')",
    )
    .bind(job_id)
    .bind(user.user_id)
    .bind(token_hash(&status_token))
    .execute(&mut *tx)
    .await?;
    for (service, _) in DELETION_SERVICES {
        sqlx::query("INSERT INTO identity.deletion_tasks (job_id, service) VALUES ($1, $2)")
            .bind(job_id)
            .bind(*service)
            .execute(&mut *tx)
            .await?;
    }

    // 2. Revoke access immediately: sessions, refresh tokens, pending OTPs.
    sqlx::query(
        "UPDATE identity.device_sessions SET revoked_at = now()
         WHERE user_id = $1 AND revoked_at IS NULL",
    )
    .bind(user.user_id)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE identity.refresh_tokens SET revoked_at = now()
         WHERE user_id = $1 AND revoked_at IS NULL",
    )
    .bind(user.user_id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM identity.otp_requests WHERE phone = $1")
        .bind(&phone)
        .execute(&mut *tx)
        .await?;

    // 3. Deactivate the account and stop it from being resolvable as a person.
    sqlx::query(
        "UPDATE identity.users
         SET status = 'deleted', deleted_at = now(), phone = 'deleted:' || id::text,
             birthdate = NULL, adult_verified = false, updated_at = now()
         WHERE id = $1",
    )
    .bind(user.user_id)
    .execute(&mut *tx)
    .await?;
    record_auth_event(
        &mut tx,
        Some(user.user_id),
        "account.deletion_requested",
        json!({ "job_id": job_id }),
    )
    .await?;
    tx.commit().await?;

    // 4. First dispatch pass. Remaining failures stay queued for the worker.
    process_deletion_job(&state, job_id).await?;

    let state_text: String =
        sqlx::query_scalar("SELECT state FROM identity.deletion_jobs WHERE id = $1")
            .bind(job_id)
            .fetch_one(&state.pool)
            .await?;
    Ok(Json(json!({
        "job_id": job_id,
        // Shown once; only its hash is stored.
        "status_token": status_token,
        "state": state_text,
        "status_hint": "GET /v1/auth/deletion/{job_id} with the x-deletion-token header",
    })))
}

/// Public status endpoint: the job id plus the one-time status token reveal
/// progress without keeping a person-to-job mapping.
pub async fn deletion_status(
    State(state): State<AppState>,
    Path(job_id): Path<Uuid>,
    headers: HeaderMap,
) -> ApiResult<Json<serde_json::Value>> {
    let token = headers
        .get("x-deletion-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if token.is_empty() {
        return Err(ApiError::unauthorized("deletion status token required"));
    }
    validation::cross::secret_token(token, 512)
        .map_err(|_| ApiError::unauthorized("deletion status token is malformed"))?;
    let row: Option<(String, DateTime<Utc>, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT state, requested_at, completed_at FROM identity.deletion_jobs
         WHERE id = $1 AND status_token_hash = $2",
    )
    .bind(job_id)
    .bind(token_hash(token))
    .fetch_optional(&state.pool)
    .await?;
    let Some((state_text, requested_at, completed_at)) = row else {
        return Err(ApiError::not_found("deletion job not found"));
    };
    let tasks: Vec<(String, String)> = sqlx::query_as(
        "SELECT service, state FROM identity.deletion_tasks WHERE job_id = $1 ORDER BY service",
    )
    .bind(job_id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(json!({
        "job_id": job_id,
        "state": state_text,
        "requested_at": requested_at,
        "completed_at": completed_at,
        "complete": completed_at.is_some(),
        "services": tasks
            .into_iter()
            .map(|(service, task_state)| json!({ "service": service, "state": task_state }))
            .collect::<Vec<_>>(),
    })))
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
    ApiJson(body): ApiJson<chummatag_contracts::InternalSetStatusRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    if !["active", "restricted", "suspended", "banned"].contains(&body.status.as_str()) {
        return Err(ApiError::unprocessable("invalid account status"));
    }
    let reason = body
        .reason
        .as_deref()
        .map(|reason| {
            validation::validate_text(reason, TextPurpose::AdminNote, FieldLimits::optional(500))
                .map(|validated| validated.value)
        })
        .transpose()?;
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
        reason = reason.as_deref().unwrap_or(""),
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
