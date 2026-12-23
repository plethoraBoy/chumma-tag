//! Uniform error envelope shared by every service.
//!
//! Every failure leaves the API as `{"error": {"code": "...", "message": "..."}}`
//! with an appropriate HTTP status, so clients never have to parse prose.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};

pub type ApiResult<T> = Result<T, ApiError>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorBody {
    pub error: ErrorDetail,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorDetail {
    pub code: String,
    pub message: String,
}

/// The single error type services return from handlers.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("{0}")]
    BadRequest(String),
    #[error("{0}")]
    Unauthorized(String),
    #[error("{0}")]
    Forbidden(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Conflict(String),
    #[error("{0}")]
    Unprocessable(String),
    #[error("{0}")]
    TooManyRequests(String),
    #[error("{0}")]
    Unavailable(String),
    /// A typed validation failure: the envelope's `code` is the stable
    /// [`chummatag_validation::ValidationCode`] string.
    #[error("{0}")]
    Validation(chummatag_validation::ValidationIssue),
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

impl ApiError {
    pub fn bad_request(msg: impl Into<String>) -> Self {
        Self::BadRequest(msg.into())
    }
    pub fn unauthorized(msg: impl Into<String>) -> Self {
        Self::Unauthorized(msg.into())
    }
    pub fn forbidden(msg: impl Into<String>) -> Self {
        Self::Forbidden(msg.into())
    }
    pub fn not_found(msg: impl Into<String>) -> Self {
        Self::NotFound(msg.into())
    }
    pub fn conflict(msg: impl Into<String>) -> Self {
        Self::Conflict(msg.into())
    }
    pub fn unprocessable(msg: impl Into<String>) -> Self {
        Self::Unprocessable(msg.into())
    }
    pub fn too_many(msg: impl Into<String>) -> Self {
        Self::TooManyRequests(msg.into())
    }
    pub fn unavailable(msg: impl Into<String>) -> Self {
        Self::Unavailable(msg.into())
    }

    pub fn status(&self) -> StatusCode {
        match self {
            ApiError::BadRequest(_) => StatusCode::BAD_REQUEST,
            ApiError::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            ApiError::Forbidden(_) => StatusCode::FORBIDDEN,
            ApiError::NotFound(_) => StatusCode::NOT_FOUND,
            ApiError::Conflict(_) => StatusCode::CONFLICT,
            ApiError::Unprocessable(_) => StatusCode::UNPROCESSABLE_ENTITY,
            ApiError::TooManyRequests(_) => StatusCode::TOO_MANY_REQUESTS,
            ApiError::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
            ApiError::Validation(issue) => match issue.code {
                chummatag_validation::ValidationCode::PayloadTooLarge => {
                    StatusCode::PAYLOAD_TOO_LARGE
                }
                chummatag_validation::ValidationCode::Duplicate => StatusCode::CONFLICT,
                _ => match issue.code.category() {
                    chummatag_validation::ValidationCategory::Malformed => StatusCode::BAD_REQUEST,
                    _ => StatusCode::UNPROCESSABLE_ENTITY,
                },
            },
            ApiError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            ApiError::BadRequest(_) => "bad_request",
            ApiError::Unauthorized(_) => "unauthorized",
            ApiError::Forbidden(_) => "forbidden",
            ApiError::NotFound(_) => "not_found",
            ApiError::Conflict(_) => "conflict",
            ApiError::Unprocessable(_) => "unprocessable",
            ApiError::TooManyRequests(_) => "rate_limited",
            ApiError::Unavailable(_) => "unavailable",
            ApiError::Validation(issue) => issue.code.as_str(),
            ApiError::Internal(_) => "internal",
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = self.status();
        let message = match &self {
            // Never leak internal failure details to clients; log them instead.
            ApiError::Internal(err) => {
                tracing::error!(error = %err, "internal error");
                "Something went wrong on our side.".to_string()
            }
            other => other.to_string(),
        };
        let body = ErrorBody {
            error: ErrorDetail {
                code: self.code().to_string(),
                message,
            },
        };
        (status, Json(body)).into_response()
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(err: sqlx::Error) -> Self {
        ApiError::Internal(anyhow::Error::new(err))
    }
}

impl From<serde_json::Error> for ApiError {
    fn from(err: serde_json::Error) -> Self {
        ApiError::Internal(anyhow::Error::new(err))
    }
}

impl From<chummatag_validation::ValidationIssue> for ApiError {
    fn from(issue: chummatag_validation::ValidationIssue) -> Self {
        ApiError::Validation(issue)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chummatag_validation::{ValidationCode, ValidationIssue};

    #[test]
    fn validation_issues_keep_their_code_and_status() {
        let issue = ValidationIssue::new(ValidationCode::WrongContentType, "not a name")
            .for_field("display_name");
        let error = ApiError::from(issue);
        assert_eq!(error.code(), "validation.wrong_content_type");
        assert_eq!(error.status(), StatusCode::UNPROCESSABLE_ENTITY);

        let malformed = ApiError::from(ValidationIssue::new(
            ValidationCode::InvalidEncoding,
            "bad bytes",
        ));
        assert_eq!(malformed.status(), StatusCode::BAD_REQUEST);
        let security = ApiError::from(ValidationIssue::new(
            ValidationCode::MaliciousMarkup,
            "script",
        ));
        assert_eq!(security.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let oversized = ApiError::from(ValidationIssue::new(
            ValidationCode::PayloadTooLarge,
            "too big",
        ));
        assert_eq!(oversized.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }
}
