//! Admin sessions: opaque cookie tokens hashed at rest, role parsing and the
//! authentication middleware for every console page.

use axum::extract::{Request, State};
use axum::http::{header, HeaderMap};
use axum::middleware::Next;
use axum::response::{IntoResponse, Redirect, Response};
use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use chummatag_contracts::AdminRole;

use crate::AppState;

pub const SESSION_COOKIE: &str = "chummatag_admin";
pub const SESSION_TTL_HOURS: i64 = 12;

/// The logged-in admin, attached to request extensions by [`require_admin`].
#[derive(Debug, Clone)]
pub struct AdminUser {
    pub admin_id: Uuid,
    pub email: String,
    pub display_name: String,
    pub role: AdminRole,
    /// Synchronizer token derived from the session secret: a cross-site form
    /// cannot read the HttpOnly cookie, so it cannot produce this value.
    pub csrf: String,
}

pub fn role_from_str(role: &str) -> Option<AdminRole> {
    match role {
        "super_admin" => Some(AdminRole::SuperAdmin),
        "trust_safety_admin" => Some(AdminRole::TrustSafetyAdmin),
        "moderator" => Some(AdminRole::Moderator),
        "support_agent" => Some(AdminRole::SupportAgent),
        "auditor" => Some(AdminRole::Auditor),
        _ => None,
    }
}

/// A 256-bit random session token (the raw value only ever lives in the
/// cookie; the database stores its SHA-256 hash).
pub fn new_token() -> String {
    hex::encode(rand::random::<[u8; 32]>())
}

pub fn hash_token(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(token.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn csrf_for(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"chummatag-admin-csrf:");
    hasher.update(token.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(header::COOKIE)?
        .to_str()
        .ok()?
        .split(';')
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value.to_string())
}

/// Insert a session inside the caller's transaction. Login uses this so
/// MFA verification, replay-step consumption and session creation commit as
/// one unit; offline MFA recovery therefore cannot race a late session insert.
pub async fn create_session_in_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    admin_id: Uuid,
    secure_cookie: bool,
) -> Result<(String, String), sqlx::Error> {
    let token = new_token();
    sqlx::query(
        "INSERT INTO platform.admin_sessions (id, admin_id, token_hash, expires_at)
         VALUES ($1, $2, $3, now() + ($4 || ' hours')::interval)",
    )
    .bind(Uuid::now_v7())
    .bind(admin_id)
    .bind(hash_token(&token))
    .bind(SESSION_TTL_HOURS.to_string())
    .execute(&mut **tx)
    .await?;
    let cookie = format!(
        "{SESSION_COOKIE}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={}{}",
        SESSION_TTL_HOURS * 3600,
        if secure_cookie { "; Secure" } else { "" }
    );
    Ok((token, cookie))
}

/// Insert a session row and return `(raw token, cookie header value)`.
pub async fn create_session(
    pool: &sqlx::PgPool,
    admin_id: Uuid,
    secure_cookie: bool,
) -> Result<(String, String), sqlx::Error> {
    let mut tx = pool.begin().await?;
    let session = create_session_in_tx(&mut tx, admin_id, secure_cookie).await?;
    tx.commit().await?;
    Ok(session)
}

pub async fn revoke_session(pool: &sqlx::PgPool, token: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE platform.admin_sessions SET revoked_at = now() WHERE token_hash = $1")
        .bind(hash_token(token))
        .execute(pool)
        .await?;
    Ok(())
}

/// Look up a valid session and join its account.
pub async fn load(pool: &sqlx::PgPool, token: &str) -> Result<Option<AdminUser>, sqlx::Error> {
    let row: Option<(Uuid, String, String, String)> = sqlx::query_as(
        "SELECT a.id, a.email, a.display_name, a.role
         FROM platform.admin_sessions s
         JOIN platform.admin_accounts a ON a.id = s.admin_id
         WHERE s.token_hash = $1 AND s.revoked_at IS NULL AND s.expires_at > now()
           AND a.status = 'active'",
    )
    .bind(hash_token(token))
    .fetch_optional(pool)
    .await?;
    Ok(row.and_then(|(admin_id, email, display_name, role)| {
        Some(AdminUser {
            admin_id,
            email,
            display_name,
            role: role_from_str(&role)?,
            csrf: csrf_for(token),
        })
    }))
}

/// Middleware: every console page requires a valid session cookie.
pub async fn require_admin(
    State(state): State<AppState>,
    mut req: Request,
    next: Next,
) -> Response {
    let Some(token) = cookie_value(req.headers(), SESSION_COOKIE) else {
        return Redirect::to("/admin/login").into_response();
    };
    match load(&state.pool, &token).await {
        Ok(Some(admin)) => {
            req.extensions_mut().insert(admin);
            next.run(req).await
        }
        Ok(None) => Redirect::to("/admin/login").into_response(),
        Err(err) => {
            tracing::error!(error = %err, "admin session lookup failed");
            Redirect::to("/admin/login").into_response()
        }
    }
}

/// The session expiry timestamp for display on the accounts page.
pub async fn session_expiry(
    pool: &sqlx::PgPool,
    token: &str,
) -> Result<Option<DateTime<Utc>>, sqlx::Error> {
    sqlx::query_scalar("SELECT expires_at FROM platform.admin_sessions WHERE token_hash = $1")
        .bind(hash_token(token))
        .fetch_optional(pool)
        .await
}
