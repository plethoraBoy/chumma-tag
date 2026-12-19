//! Access tokens: issue locally, verify locally or against Supabase JWKS.

use std::sync::Arc;

use chrono::Utc;
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use chummatag_common::ApiError;
use chummatag_config::{AuthMode, Settings};

use crate::supabase::SupabaseVerifier;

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
    mode: AuthMode,
    supabase: Option<SupabaseVerifier>,
}

impl TokenService {
    pub fn from_settings(settings: &Settings) -> anyhow::Result<Self> {
        let supabase = match settings.auth_mode {
            AuthMode::Supabase => Some(SupabaseVerifier::new(
                settings.supabase_url.clone(),
                settings.supabase_jwt_secret.clone(),
            )?),
            AuthMode::Local => None,
        };
        Ok(Self {
            inner: Arc::new(TokenInner {
                issuer: settings.jwt_issuer.clone(),
                audience: settings.jwt_audience.clone(),
                secret: settings.jwt_secret.clone(),
                access_ttl_minutes: settings.access_token_ttl_minutes,
                mode: settings.auth_mode.clone(),
                supabase,
            }),
        })
    }

    pub fn ttl_seconds(&self) -> i64 {
        self.inner.access_ttl_minutes * 60
    }

    /// Issue a signed access token for a mobile user session.
    pub fn issue_access(
        &self,
        user_id: Uuid,
        session_id: Uuid,
        roles: &[String],
    ) -> Result<(String, i64), ApiError> {
        let now = Utc::now().timestamp();
        let claims = Claims {
            sub: user_id.to_string(),
            sid: session_id.to_string(),
            roles: roles.to_vec(),
            iss: self.inner.issuer.clone(),
            aud: self.inner.audience.clone(),
            exp: now + self.ttl_seconds(),
            iat: now,
            jti: Uuid::new_v4().to_string(),
        };
        let token = jsonwebtoken::encode(
            &Header::default(),
            &claims,
            &EncodingKey::from_secret(self.inner.secret.as_bytes()),
        )
        .map_err(|e| ApiError::Internal(anyhow::Error::new(e)))?;
        Ok((token, self.ttl_seconds()))
    }

    /// Issue an admin-console access token (separate audience).
    pub fn issue_admin_access(
        &self,
        admin_id: Uuid,
        session_id: Uuid,
        role: &str,
    ) -> Result<(String, i64), ApiError> {
        let now = Utc::now().timestamp();
        let claims = Claims {
            sub: admin_id.to_string(),
            sid: session_id.to_string(),
            roles: vec![role.to_string()],
            iss: self.inner.issuer.clone(),
            aud: ADMIN_AUDIENCE.to_string(),
            exp: now + self.ttl_seconds(),
            iat: now,
            jti: Uuid::new_v4().to_string(),
        };
        let token = jsonwebtoken::encode(
            &Header::default(),
            &claims,
            &EncodingKey::from_secret(self.inner.secret.as_bytes()),
        )
        .map_err(|e| ApiError::Internal(anyhow::Error::new(e)))?;
        Ok((token, self.ttl_seconds()))
    }

    /// Validate an access token. In `local` mode tokens must be our own HS256
    /// tokens; in `supabase` mode they must come from the Supabase project.
    pub async fn validate_access(&self, token: &str) -> Result<Claims, ApiError> {
        match self.inner.mode {
            AuthMode::Local => {
                let mut validation = Validation::new(Algorithm::HS256);
                validation.set_issuer(&[self.inner.issuer.clone()]);
                validation.set_audience(&[self.inner.audience.clone()]);
                let data = jsonwebtoken::decode::<Claims>(
                    token,
                    &DecodingKey::from_secret(self.inner.secret.as_bytes()),
                    &validation,
                )
                .map_err(|e| ApiError::unauthorized(format!("invalid access token: {e}")))?;
                Ok(data.claims)
            }
            AuthMode::Supabase => {
                let verifier = self
                    .inner
                    .supabase
                    .as_ref()
                    .ok_or_else(|| ApiError::unauthorized("supabase auth not configured"))?;
                verifier.verify(token).await
            }
        }
    }
}
