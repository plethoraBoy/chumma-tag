//! Notification REST handlers: inbox, device tokens, preferences and the
//! internal notify/purge API used by peer services.

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::Json;
use chrono::{DateTime, Utc};
use serde_json::json;
use uuid::Uuid;

use chummatag_authentication::AuthUser;
use chummatag_common::{
    validation::{self, FieldLimits, TextPurpose},
    ApiError, ApiJson, ApiResult,
};
use chummatag_contracts::{
    InternalNotifyRequest, NotificationItem, NotificationListResponse, NotificationPreferences,
    RegisterDeviceRequest, UpdateNotificationPreferencesRequest,
};

use crate::AppState;

pub const NOTIFY_KINDS: &[&str] = &["match", "message", "safety", "social"];

/// Raw row from `notifications.notifications` for the inbox list.
type NotificationRow = (
    Uuid,
    String,
    String,
    String,
    Option<DateTime<Utc>>,
    DateTime<Utc>,
);

fn preference_column(kind: &str) -> Option<&'static str> {
    match kind {
        "match" => Some("matches"),
        "message" => Some("messages"),
        "safety" => Some("safety"),
        "social" => Some("social"),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Inbox
// ---------------------------------------------------------------------------

pub async fn list(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<NotificationListResponse>> {
    let rows: Vec<NotificationRow> = sqlx::query_as(
        "SELECT id, kind, title, body, read_at, created_at
             FROM notifications.notifications
             WHERE user_id = $1 ORDER BY created_at DESC LIMIT 50",
    )
    .bind(user.user_id)
    .fetch_all(&state.pool)
    .await?;
    let unread_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM notifications.notifications
         WHERE user_id = $1 AND read_at IS NULL",
    )
    .bind(user.user_id)
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(NotificationListResponse {
        notifications: rows
            .into_iter()
            .map(|r| NotificationItem {
                id: r.0,
                kind: r.1,
                title: r.2,
                body: r.3,
                read_at: r.4,
                created_at: r.5,
            })
            .collect(),
        unread_count,
    }))
}

pub async fn mark_read(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    let updated = sqlx::query(
        "UPDATE notifications.notifications SET read_at = now()
         WHERE id = $1 AND user_id = $2 AND read_at IS NULL",
    )
    .bind(id)
    .bind(user.user_id)
    .execute(&state.pool)
    .await?;
    if updated.rows_affected() == 0 {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM notifications.notifications WHERE id = $1 AND user_id = $2)",
        )
        .bind(id)
        .bind(user.user_id)
        .fetch_one(&state.pool)
        .await?;
        if !exists {
            return Err(ApiError::not_found("notification not found"));
        }
    }
    Ok(Json(json!({ "ok": true })))
}

pub async fn read_all(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<serde_json::Value>> {
    let updated = sqlx::query(
        "UPDATE notifications.notifications SET read_at = now()
         WHERE user_id = $1 AND read_at IS NULL",
    )
    .bind(user.user_id)
    .execute(&state.pool)
    .await?;
    Ok(Json(
        json!({ "ok": true, "marked": updated.rows_affected() }),
    ))
}

// ---------------------------------------------------------------------------
// Device tokens
// ---------------------------------------------------------------------------

pub async fn register_device(
    State(state): State<AppState>,
    user: AuthUser,
    ApiJson(body): ApiJson<RegisterDeviceRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    if !["android", "ios", "desktop", "test"].contains(&body.platform.as_str()) {
        return Err(ApiError::unprocessable("unknown platform"));
    }
    let token = body.token.trim();
    if token.is_empty()
        || token.len() > 4096
        || token.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(ApiError::unprocessable("invalid device token"));
    }
    let device_name = body
        .device_name
        .as_deref()
        .map(|name| {
            validation::validate_text(name, TextPurpose::DeviceName, FieldLimits::required(1, 80))
                .map(|validated| validated.value)
        })
        .transpose()?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO notifications.device_tokens (id, user_id, platform, token, device_name)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (token) DO UPDATE SET
            user_id = EXCLUDED.user_id,
            platform = EXCLUDED.platform,
            device_name = COALESCE(EXCLUDED.device_name, notifications.device_tokens.device_name),
            last_seen_at = now(),
            revoked_at = NULL
         RETURNING id",
    )
    .bind(Uuid::now_v7())
    .bind(user.user_id)
    .bind(&body.platform)
    .bind(token)
    .bind(device_name.as_deref())
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(json!({ "id": id })))
}

pub async fn revoke_device(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    let updated = sqlx::query(
        "UPDATE notifications.device_tokens SET revoked_at = now()
         WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL",
    )
    .bind(id)
    .bind(user.user_id)
    .execute(&state.pool)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(ApiError::not_found("device not found"));
    }
    Ok(Json(json!({ "ok": true })))
}

// ---------------------------------------------------------------------------
// Preferences
// ---------------------------------------------------------------------------

async fn ensure_preferences(state: &AppState, user_id: Uuid) -> ApiResult<()> {
    sqlx::query(
        "INSERT INTO notifications.notification_preferences (user_id)
         VALUES ($1) ON CONFLICT DO NOTHING",
    )
    .bind(user_id)
    .execute(&state.pool)
    .await?;
    Ok(())
}

pub async fn get_preferences(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<NotificationPreferences>> {
    ensure_preferences(&state, user.user_id).await?;
    let row: (bool, bool, bool, bool, DateTime<Utc>) = sqlx::query_as(
        "SELECT matches, messages, safety, social, updated_at
         FROM notifications.notification_preferences WHERE user_id = $1",
    )
    .bind(user.user_id)
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(NotificationPreferences {
        matches: row.0,
        messages: row.1,
        safety: row.2,
        social: row.3,
        updated_at: row.4,
    }))
}

pub async fn update_preferences(
    State(state): State<AppState>,
    user: AuthUser,
    ApiJson(body): ApiJson<UpdateNotificationPreferencesRequest>,
) -> ApiResult<Json<NotificationPreferences>> {
    if body.matches.is_none()
        && body.messages.is_none()
        && body.safety.is_none()
        && body.social.is_none()
    {
        return Err(ApiError::unprocessable("nothing to update"));
    }
    ensure_preferences(&state, user.user_id).await?;
    let row: (bool, bool, bool, bool, DateTime<Utc>) = sqlx::query_as(
        "UPDATE notifications.notification_preferences SET
            matches  = COALESCE($2::boolean, matches),
            messages = COALESCE($3::boolean, messages),
            safety   = COALESCE($4::boolean, safety),
            social   = COALESCE($5::boolean, social),
            updated_at = now()
         WHERE user_id = $1
         RETURNING matches, messages, safety, social, updated_at",
    )
    .bind(user.user_id)
    .bind(body.matches)
    .bind(body.messages)
    .bind(body.safety)
    .bind(body.social)
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(NotificationPreferences {
        matches: row.0,
        messages: row.1,
        safety: row.2,
        social: row.3,
        updated_at: row.4,
    }))
}

// ---------------------------------------------------------------------------
// Internal API
// ---------------------------------------------------------------------------

pub async fn internal_notify(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiJson(body): ApiJson<InternalNotifyRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    if !NOTIFY_KINDS.contains(&body.kind.as_str()) {
        return Err(ApiError::unprocessable("unknown notification kind"));
    }
    let title = validation::validate_text(
        &body.title,
        TextPurpose::Generic,
        FieldLimits::required(1, 200),
    )?
    .value;
    let notification_body = validation::validate_text(
        &body.body,
        TextPurpose::Generic,
        FieldLimits::multiline(1, 2000),
    )?
    .value;
    let key = headers
        .get("x-idempotency-key")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|key| !key.is_empty() && key.len() <= 200)
        .filter(|key| !key.chars().any(char::is_control));

    let mut tx = state.pool.begin().await?;
    let id: Option<Uuid> = sqlx::query_scalar(
        "INSERT INTO notifications.notifications
            (id, user_id, kind, title, body, data, idempotency_key)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (idempotency_key) WHERE idempotency_key IS NOT NULL DO NOTHING
         RETURNING id",
    )
    .bind(Uuid::now_v7())
    .bind(body.user_id)
    .bind(&body.kind)
    .bind(&title)
    .bind(&notification_body)
    .bind(&body.data)
    .bind(key)
    .fetch_optional(&mut *tx)
    .await?;

    let Some(id) = id else {
        // A retry of an already accepted notification.
        tx.rollback().await?;
        return Ok(Json(json!({ "duplicate": true })));
    };

    // Push is suppressed by the user's preference, but the inbox entry stays.
    let column = preference_column(&body.kind).expect("validated kind");
    let enabled: bool = sqlx::query_scalar(&format!(
        "SELECT COALESCE(
            (SELECT {column} FROM notifications.notification_preferences WHERE user_id = $1),
            TRUE)"
    ))
    .bind(body.user_id)
    .fetch_one(&mut *tx)
    .await?;
    if enabled {
        sqlx::query(
            "INSERT INTO notifications.outbox_events
                (id, event_type, payload, idempotency_key)
             VALUES ($1, 'push', $2, $3)
             ON CONFLICT (idempotency_key) WHERE idempotency_key IS NOT NULL DO NOTHING",
        )
        .bind(Uuid::now_v7())
        .bind(json!({ "notification_id": id, "user_id": body.user_id }))
        .bind(key.map(|k| format!("push:{k}")))
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(Json(json!({ "id": id, "queued": enabled })))
}

pub async fn internal_purge(
    State(state): State<AppState>,
    Path(user_id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    let mut tx = state.pool.begin().await?;
    sqlx::query("DELETE FROM notifications.device_tokens WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM notifications.notification_preferences WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM notifications.notifications WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM notifications.outbox_events WHERE payload->>'user_id' = $1::text")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}
