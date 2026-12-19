//! Supabase Auth token verification: HS256 with the project JWT secret when
//! configured, otherwise RS256/ES256 via the project's published JWKS.

use std::time::{Duration, Instant};

use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use tokio::sync::RwLock;

use chummatag_common::ApiError;

use crate::jwt::Claims;

pub struct SupabaseVerifier {
    project_url: Option<String>,
    jwt_secret: Option<String>,
    jwks: RwLock<Option<CachedJwks>>,
    http: reqwest::Client,
}

struct CachedJwks {
    keys: jsonwebtoken::jwk::JwkSet,
    fetched_at: Instant,
}

const JWKS_TTL: Duration = Duration::from_secs(300);

impl SupabaseVerifier {
    pub fn new(project_url: Option<String>, jwt_secret: Option<String>) -> anyhow::Result<Self> {
        if project_url.is_none() && jwt_secret.is_none() {
            anyhow::bail!("supabase auth requires SUPABASE_URL (for JWKS) or SUPABASE_JWT_SECRET");
        }
        Ok(Self {
            project_url,
            jwt_secret,
            jwks: RwLock::new(None),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .build()?,
        })
    }

    pub async fn verify(&self, token: &str) -> Result<Claims, ApiError> {
        if let Some(secret) = &self.jwt_secret {
            let mut validation = Validation::new(Algorithm::HS256);
            validation.validate_aud = false;
            return jsonwebtoken::decode::<Claims>(
                token,
                &DecodingKey::from_secret(secret.as_bytes()),
                &validation,
            )
            .map(|d| d.claims)
            .map_err(|e| ApiError::unauthorized(format!("invalid token: {e}")));
        }

        let header = jsonwebtoken::decode_header(token)
            .map_err(|e| ApiError::unauthorized(format!("invalid token header: {e}")))?;
        let kid = header
            .kid
            .ok_or_else(|| ApiError::unauthorized("token has no key id"))?;
        let jwks = self.jwks().await?;
        let jwk = jwks
            .keys
            .iter()
            .find(|k| k.common.key_id.as_deref() == Some(kid.as_str()))
            .ok_or_else(|| ApiError::unauthorized("unknown signing key"))?;
        let key = DecodingKey::from_jwk(jwk)
            .map_err(|e| ApiError::unauthorized(format!("bad signing key: {e}")))?;
        let mut validation = Validation::new(header.alg);
        validation.validate_aud = false;
        jsonwebtoken::decode::<Claims>(token, &key, &validation)
            .map(|d| d.claims)
            .map_err(|e| ApiError::unauthorized(format!("invalid token: {e}")))
    }

    async fn jwks(&self) -> Result<jsonwebtoken::jwk::JwkSet, ApiError> {
        {
            let guard = self.jwks.read().await;
            if let Some(cached) = guard.as_ref() {
                if cached.fetched_at.elapsed() < JWKS_TTL {
                    return Ok(cached.keys.clone());
                }
            }
        }
        let base = self
            .project_url
            .as_ref()
            .ok_or_else(|| ApiError::unauthorized("supabase project url not configured"))?;
        let url = format!(
            "{}/auth/v1/.well-known/jwks.json",
            base.trim_end_matches('/')
        );
        let keys: jsonwebtoken::jwk::JwkSet = self
            .http
            .get(&url)
            .send()
            .await
            .map_err(|e| ApiError::unavailable(format!("cannot fetch supabase jwks: {e}")))?
            .error_for_status()
            .map_err(|e| ApiError::unavailable(format!("supabase jwks request failed: {e}")))?
            .json()
            .await
            .map_err(|e| ApiError::unavailable(format!("supabase jwks malformed: {e}")))?;
        let mut guard = self.jwks.write().await;
        *guard = Some(CachedJwks {
            keys: keys.clone(),
            fetched_at: Instant::now(),
        });
        Ok(keys)
    }
}
