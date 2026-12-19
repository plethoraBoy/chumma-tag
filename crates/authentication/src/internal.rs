//! Service-to-service authentication. Internal routes are never exposed
//! through the public gateway; they require the shared internal token.

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;

use chummatag_common::ApiError;

use crate::otp::constant_time_eq;

#[derive(Debug, Clone)]
pub struct InternalCaller;

pub async fn require_internal(
    State(expected): State<String>,
    req: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let provided = req
        .headers()
        .get("x-internal-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if provided.is_empty() || !constant_time_eq(provided.as_bytes(), expected.as_bytes()) {
        return Err(ApiError::unauthorized("invalid internal service token"));
    }
    Ok(next.run(req).await)
}
