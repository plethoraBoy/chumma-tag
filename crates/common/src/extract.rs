//! Body extractors that reject with the project's error envelope.
//!
//! Axum's built-in [`axum::Json`] and [`axum::Form`] rejections are plain text
//! and leak serde internals. Services accept request bodies through [`ApiJson`]
//! (and the admin console through [`ApiForm`]) so a malformed body, an
//! unsupported content type or an oversized payload looks like every other API
//! error: `{ "error": { "code", "message" } }` with a stable `validation.*`
//! code.

use axum::extract::{FromRequest, Request};
use axum::http::StatusCode;
use axum::{Form, Json};
use serde::de::DeserializeOwned;

use chummatag_validation::{ValidationCode, ValidationIssue};

use crate::error::ApiError;

fn rejection_error(status: StatusCode) -> ApiError {
    let (code, message) = match status {
        StatusCode::PAYLOAD_TOO_LARGE => (
            ValidationCode::PayloadTooLarge,
            "the request body is too large",
        ),
        StatusCode::UNSUPPORTED_MEDIA_TYPE => (
            ValidationCode::InvalidFormat,
            "send the request body in the expected content type",
        ),
        _ => (
            ValidationCode::InvalidFormat,
            "the request body is missing fields or has the wrong shape",
        ),
    };
    ApiError::from(ValidationIssue::new(code, message))
}

/// JSON extractor with an [`ApiError`] rejection.
pub struct ApiJson<T>(pub T);

impl<S, T> FromRequest<S> for ApiJson<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Json::<T>::from_request(req, state).await {
            Ok(Json(value)) => Ok(ApiJson(value)),
            Err(rejection) => Err(rejection_error(rejection.status())),
        }
    }
}

/// URL-encoded form extractor with an [`ApiError`] rejection.
pub struct ApiForm<T>(pub T);

impl<S, T> FromRequest<S> for ApiForm<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Form::<T>::from_request(req, state).await {
            Ok(Form(value)) => Ok(ApiForm(value)),
            Err(rejection) => Err(rejection_error(rejection.status())),
        }
    }
}
