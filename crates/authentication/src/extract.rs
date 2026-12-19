//! Bearer-token middleware and the `AuthUser` extractor handlers use.

use axum::extract::{FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::middleware::Next;
use axum::response::Response;
use uuid::Uuid;

use chummatag_common::ApiError;

use crate::jwt::TokenService;

/// The authenticated caller, inserted by [`require_auth`].
#[derive(Debug, Clone)]
pub struct AuthUser {
    pub user_id: Uuid,
    pub session_id: Uuid,
    pub roles: Vec<String>,
}

impl AuthUser {
    pub fn is_admin(&self) -> bool {
        self.roles
            .iter()
            .any(|r| r.starts_with("admin") || r == "super_admin")
    }
}

impl<S> FromRequestParts<S> for AuthUser
where
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<AuthUser>()
            .cloned()
            .ok_or_else(|| ApiError::unauthorized("authentication required"))
    }
}

fn bearer_token(req: &Request) -> Result<&str, ApiError> {
    let header = req
        .headers()
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| ApiError::unauthorized("missing Authorization header"))?;
    header
        .strip_prefix("Bearer ")
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .ok_or_else(|| ApiError::unauthorized("expected 'Bearer <token>'"))
}

/// Verify that a session is live and its account usable. Shared by the HTTP
/// middleware and the WebSocket handshake.
pub async fn check_session(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    session_id: Uuid,
) -> Result<(), ApiError> {
    let session_ok: Option<(bool, String)> = sqlx::query_as(
        "SELECT (s.revoked_at IS NULL) AS active, u.status
         FROM identity.device_sessions s
         JOIN identity.users u ON u.id = s.user_id
         WHERE s.id = $1 AND s.user_id = $2",
    )
    .bind(session_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await?;

    match session_ok {
        Some((true, status)) if matches!(status.as_str(), "active" | "restricted") => Ok(()),
        Some((true, _)) => Err(ApiError::forbidden("account is not active")),
        Some((false, _)) => Err(ApiError::unauthorized("session has been revoked")),
        None => Err(ApiError::unauthorized("session not found")),
    }
}

/// Verify the access token, reject if the session was revoked, and attach the
/// caller. Revocation is checked against the identity schema so a stolen
/// token cannot outlive a logout for longer than its access-token TTL.
pub async fn require_auth(
    State((tokens, pool)): State<(TokenService, sqlx::PgPool)>,
    mut req: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let token = bearer_token(&req)?.to_string();
    let claims = tokens.validate_access(&token).await?;
    let user_id = Uuid::parse_str(&claims.sub)
        .map_err(|_| ApiError::unauthorized("token subject is not a user id"))?;
    let session_id = Uuid::parse_str(&claims.sid)
        .map_err(|_| ApiError::unauthorized("token session is invalid"))?;
    check_session(&pool, user_id, session_id).await?;

    req.extensions_mut().insert(AuthUser {
        user_id,
        session_id,
        roles: claims.roles,
    });
    Ok(next.run(req).await)
}
