//! Access tokens: one flow for every environment. The identity service issues
//! HS256 tokens; every service (and the WebSocket handshake) verifies them with
//! a pinned algorithm, issuer, audience and expiry. There is no second token
//! dialect to confuse.

use std::sync::Arc;

use chrono::Utc;
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use chummatag_common::ApiError;
use chummatag_config::Settings;

pub const ADMIN_AUDIENCE: &str = "chummatag-admin";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    pub sub: String,
    pub sid: String,
    #[serde(default)]
    pub roles: Vec<String>,
    pub iss: String,
    pub aud: String,
    pub exp: i64,
    pub iat: i64,
    pub jti: String,
}

#[derive(Clone)]
pub struct TokenService {
    inner: Arc<TokenInner>,
}

struct TokenInner {
    issuer: String,
    audience: String,
    secret: String,
    access_ttl_minutes: i64,
}

impl TokenService {
    pub fn from_settings(settings: &Settings) -> anyhow::Result<Self> {
        if settings.jwt_secret.trim().is_empty() {
            anyhow::bail!("JWT_SECRET must not be empty");
        }
        Ok(Self {
            inner: Arc::new(TokenInner {
                issuer: settings.jwt_issuer.clone(),
                audience: settings.jwt_audience.clone(),
                secret: settings.jwt_secret.clone(),
                access_ttl_minutes: settings.access_token_ttl_minutes,
            }),
        })
    }

    pub fn ttl_seconds(&self) -> i64 {
        self.inner.access_ttl_minutes * 60
    }

    fn encode(&self, claims: &Claims) -> Result<String, ApiError> {
        jsonwebtoken::encode(
            &Header::new(Algorithm::HS256),
            claims,
            &EncodingKey::from_secret(self.inner.secret.as_bytes()),
        )
        .map_err(|e| ApiError::Internal(anyhow::Error::new(e)))
    }

    fn base_claims(
        &self,
        subject: Uuid,
        session_id: Uuid,
        roles: &[String],
        audience: &str,
    ) -> Claims {
        let now = Utc::now().timestamp();
        Claims {
            sub: subject.to_string(),
            sid: session_id.to_string(),
            roles: roles.to_vec(),
            iss: self.inner.issuer.clone(),
            aud: audience.to_string(),
            exp: now + self.ttl_seconds(),
            iat: now,
            jti: Uuid::new_v4().to_string(),
        }
    }

    /// Issue a signed access token for a mobile user session.
    pub fn issue_access(
        &self,
        user_id: Uuid,
        session_id: Uuid,
        roles: &[String],
    ) -> Result<(String, i64), ApiError> {
        let claims = self.base_claims(user_id, session_id, roles, &self.inner.audience);
        Ok((self.encode(&claims)?, self.ttl_seconds()))
    }

    /// Issue an admin-console access token (separate audience).
    pub fn issue_admin_access(
        &self,
        admin_id: Uuid,
        session_id: Uuid,
        role: &str,
    ) -> Result<(String, i64), ApiError> {
        let claims = self.base_claims(admin_id, session_id, &[role.to_string()], ADMIN_AUDIENCE);
        Ok((self.encode(&claims)?, self.ttl_seconds()))
    }

    /// Validate an access token: pinned HS256, issuer, audience and expiry.
    pub async fn validate_access(&self, token: &str) -> Result<Claims, ApiError> {
        let mut validation = Validation::new(Algorithm::HS256);
        validation.set_issuer(&[self.inner.issuer.as_str()]);
        validation.set_audience(&[self.inner.audience.as_str()]);
        validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        validation.leeway = 30;
        jsonwebtoken::decode::<Claims>(
            token,
            &DecodingKey::from_secret(self.inner.secret.as_bytes()),
            &validation,
        )
        .map(|data| data.claims)
        .map_err(|_| ApiError::unauthorized("invalid or expired access token"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service(secret: &str, ttl: i64) -> TokenService {
        TokenService {
            inner: Arc::new(TokenInner {
                issuer: "test-issuer".into(),
                audience: "test-audience".into(),
                secret: secret.into(),
                access_ttl_minutes: ttl,
            }),
        }
    }

    #[tokio::test]
    async fn round_trip_keeps_claims() {
        let tokens = service("a-test-secret-that-is-long-enough", 15);
        let user = Uuid::now_v7();
        let session = Uuid::now_v7();
        let (token, ttl) = tokens
            .issue_access(user, session, &["user".into()])
            .unwrap();
        assert_eq!(ttl, 900);
        let claims = tokens.validate_access(&token).await.unwrap();
        assert_eq!(claims.sub, user.to_string());
        assert_eq!(claims.sid, session.to_string());
        assert_eq!(claims.aud, "test-audience");
        assert_eq!(claims.iss, "test-issuer");
    }

    #[tokio::test]
    async fn rejects_wrong_secret_issuer_and_audience() {
        let issuer = service("a-test-secret-that-is-long-enough", 15);
        let (token, _) = issuer
            .issue_access(Uuid::now_v7(), Uuid::now_v7(), &[])
            .unwrap();

        let other_secret = service("another-test-secret-that-is-long-enough", 15);
        assert!(other_secret.validate_access(&token).await.is_err());

        let other_issuer = TokenService {
            inner: Arc::new(TokenInner {
                issuer: "someone-else".into(),
                audience: "test-audience".into(),
                secret: "a-test-secret-that-is-long-enough".into(),
                access_ttl_minutes: 15,
            }),
        };
        assert!(other_issuer.validate_access(&token).await.is_err());

        let other_audience = TokenService {
            inner: Arc::new(TokenInner {
                issuer: "test-issuer".into(),
                audience: "another-audience".into(),
                secret: "a-test-secret-that-is-long-enough".into(),
                access_ttl_minutes: 15,
            }),
        };
        assert!(other_audience.validate_access(&token).await.is_err());
    }

    #[tokio::test]
    async fn rejects_expired_tokens() {
        let tokens = service("a-test-secret-that-is-long-enough", 15);
        let now = Utc::now().timestamp();
        let claims = Claims {
            sub: Uuid::now_v7().to_string(),
            sid: Uuid::now_v7().to_string(),
            roles: vec![],
            iss: "test-issuer".into(),
            aud: "test-audience".into(),
            exp: now - 3600,
            iat: now - 7200,
            jti: Uuid::new_v4().to_string(),
        };
        let token = jsonwebtoken::encode(
            &Header::new(Algorithm::HS256),
            &claims,
            &EncodingKey::from_secret(b"a-test-secret-that-is-long-enough"),
        )
        .unwrap();
        assert!(tokens.validate_access(&token).await.is_err());
    }
}
