//! Environment-driven configuration for every service.
//!
//! One [`Settings`] type is loaded from the process environment (and `.env` in
//! development). Production safety rails live here: production environments
//! refuse to boot with development authentication or placeholder secrets.

use std::env;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppEnv {
    Development,
    Test,
    Production,
}

impl AppEnv {
    pub fn from_str(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "production" | "prod" => Self::Production,
            "test" | "testing" => Self::Test,
            _ => Self::Development,
        }
    }
    pub fn is_production(&self) -> bool {
        matches!(self, Self::Production)
    }
    pub fn is_development(&self) -> bool {
        matches!(self, Self::Development)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthMode {
    /// Local OTP provider: codes are logged (and echoed in development only).
    Local,
    /// Supabase Auth: access tokens verified against the project's JWKS.
    Supabase,
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub app_env: AppEnv,
    pub log_level: String,
    pub database_url: String,
    pub database_max_connections: u32,
    pub seed_dev_data: bool,
    pub auth_mode: AuthMode,
    pub jwt_secret: String,
    pub jwt_issuer: String,
    pub jwt_audience: String,
    pub access_token_ttl_minutes: i64,
    pub refresh_token_ttl_days: i64,
    pub dev_otp_code: Option<String>,
    pub internal_service_token: String,
    pub supabase_url: Option<String>,
    pub supabase_jwt_secret: Option<String>,
    pub supabase_service_role_key: Option<String>,
    pub supabase_storage_bucket: Option<String>,
    pub fcm_mode: String,
    pub fcm_credentials_path: Option<String>,
    pub uploads_dir: String,
    pub encounter_token_ttl_seconds: i64,
    pub encounter_pair_ttl_minutes: i64,
    pub encounter_tag_ttl_minutes: i64,
    pub admin_bootstrap_email: String,
    pub admin_bootstrap_password: String,
}

fn var(name: &str) -> Option<String> {
    env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn var_or(name: &str, default: &str) -> String {
    var(name).unwrap_or_else(|| default.to_string())
}

fn var_i64(name: &str, default: i64) -> Result<i64, anyhow::Error> {
    match var(name) {
        None => Ok(default),
        Some(raw) => raw
            .parse::<i64>()
            .map_err(|_| anyhow::anyhow!("{name} must be an integer, got {raw:?}")),
    }
}

fn var_bool(name: &str, default: bool) -> bool {
    match var(name) {
        None => default,
        Some(raw) => matches!(
            raw.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
    }
}

impl Settings {
    /// Load `.env` (if present) then read configuration from the environment.
    pub fn load() -> Result<Self, anyhow::Error> {
        let _ = dotenvy::dotenv();
        Self::from_env()
    }

    /// The database URL a service should run with: its own
    /// `{SERVICE}_DATABASE_URL` (e.g. `CHAT_DATABASE_URL`) when set, else the
    /// shared `DATABASE_URL`. Migrations always use the shared owner URL.
    pub fn database_url_for(&self, service: &str) -> String {
        let key = format!(
            "{}_DATABASE_URL",
            service.to_uppercase().replace('-', "_")
        );
        std::env::var(&key)
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| self.database_url.clone())
    }

    pub fn from_env() -> Result<Self, anyhow::Error> {
        let app_env = AppEnv::from_str(&var_or("APP_ENV", "development"));
        let database_url = var("DATABASE_URL")
            .ok_or_else(|| anyhow::anyhow!("DATABASE_URL is required (see .env.example)"))?;
        let auth_mode = match var_or("AUTH_MODE", "local").to_ascii_lowercase().as_str() {
            "supabase" => AuthMode::Supabase,
            _ => AuthMode::Local,
        };
        let jwt_secret = var_or(
            "JWT_SECRET",
            "dev-only-jwt-secret-change-me-0123456789abcdef",
        );

        let settings = Self {
            log_level: var_or("LOG_LEVEL", "info"),
            database_max_connections: var_i64("DATABASE_MAX_CONNECTIONS", 10)? as u32,
            seed_dev_data: var_bool("SEED_DEV_DATA", app_env.is_development()),
            jwt_issuer: var_or("JWT_ISSUER", "chummatag-local"),
            jwt_audience: var_or("JWT_AUDIENCE", "chummatag-mobile"),
            access_token_ttl_minutes: var_i64("ACCESS_TOKEN_TTL_MINUTES", 15)?,
            refresh_token_ttl_days: var_i64("REFRESH_TOKEN_TTL_DAYS", 30)?,
            dev_otp_code: var("DEV_OTP_CODE"),
            internal_service_token: var_or(
                "INTERNAL_SERVICE_TOKEN",
                "dev-internal-token-change-me",
            ),
            supabase_url: var("SUPABASE_URL"),
            supabase_jwt_secret: var("SUPABASE_JWT_SECRET"),
            supabase_service_role_key: var("SUPABASE_SERVICE_ROLE_KEY"),
            supabase_storage_bucket: var("SUPABASE_STORAGE_BUCKET"),
            fcm_mode: var_or("FCM_MODE", "log"),
            fcm_credentials_path: var("FCM_CREDENTIALS_PATH"),
            uploads_dir: var_or("UPLOADS_DIR", "./data/uploads"),
            encounter_token_ttl_seconds: var_i64("ENCOUNTER_TOKEN_TTL_SECONDS", 120)?,
            encounter_pair_ttl_minutes: var_i64("ENCOUNTER_PAIR_TTL_MINUTES", 10)?,
            encounter_tag_ttl_minutes: var_i64("ENCOUNTER_TAG_TTL_MINUTES", 30)?,
            admin_bootstrap_email: var_or("ADMIN_BOOTSTRAP_EMAIL", "admin@chummatag.local"),
            admin_bootstrap_password: var_or("ADMIN_BOOTSTRAP_PASSWORD", "ChangeMe-Admin-1!"),
            app_env,
            database_url,
            auth_mode,
            jwt_secret,
        };
        settings.validate()?;
        Ok(settings)
    }

    /// Production safety rails. A misconfigured production process must fail
    /// loudly at startup rather than silently run with development auth.
    pub fn validate(&self) -> Result<(), anyhow::Error> {
        if !self.app_env.is_production() {
            return Ok(());
        }
        if self.auth_mode == AuthMode::Local {
            anyhow::bail!(
                "refusing to start: APP_ENV=production with AUTH_MODE=local. \
                 Configure Supabase authentication (AUTH_MODE=supabase)."
            );
        }
        if self.supabase_url.is_none() {
            anyhow::bail!("refusing to start: SUPABASE_URL is required in production");
        }
        if self.jwt_secret.contains("dev-only") || self.internal_service_token.contains("dev-") {
            anyhow::bail!(
                "refusing to start: development placeholder secrets detected in production"
            );
        }
        if self.dev_otp_code.is_some() {
            anyhow::bail!("refusing to start: DEV_OTP_CODE must not be set in production");
        }
        Ok(())
    }

    pub fn port(&self, service: &str, default: u16) -> u16 {
        let key = format!("{}_PORT", service.to_ascii_uppercase().replace('-', "_"));
        var(&key).and_then(|p| p.parse().ok()).unwrap_or(default)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn production_rejects_local_auth() {
        let s = Settings {
            app_env: AppEnv::Production,
            log_level: "info".into(),
            database_url: "postgres://x".into(),
            database_max_connections: 5,
            seed_dev_data: false,
            auth_mode: AuthMode::Local,
            jwt_secret: "production-secret-value-123".into(),
            jwt_issuer: "i".into(),
            jwt_audience: "a".into(),
            access_token_ttl_minutes: 15,
            refresh_token_ttl_days: 30,
            dev_otp_code: None,
            internal_service_token: "production-internal-token".into(),
            supabase_url: Some("https://x.supabase.co".into()),
            supabase_jwt_secret: None,
            supabase_service_role_key: None,
            supabase_storage_bucket: None,
            fcm_mode: "log".into(),
            fcm_credentials_path: None,
            uploads_dir: "./data/uploads".into(),
            encounter_token_ttl_seconds: 120,
            encounter_pair_ttl_minutes: 10,
            encounter_tag_ttl_minutes: 30,
            admin_bootstrap_email: "a@b.c".into(),
            admin_bootstrap_password: "x".into(),
        };
        assert!(s.validate().is_err());

        let mut ok = s.clone();
        ok.auth_mode = AuthMode::Supabase;
        assert!(ok.validate().is_ok());
    }

    #[test]
    fn development_accepts_defaults() {
        let s = Settings {
            app_env: AppEnv::Development,
            log_level: "info".into(),
            database_url: "postgres://x".into(),
            database_max_connections: 5,
            seed_dev_data: true,
            auth_mode: AuthMode::Local,
            jwt_secret: "dev-only".into(),
            jwt_issuer: "i".into(),
            jwt_audience: "a".into(),
            access_token_ttl_minutes: 15,
            refresh_token_ttl_days: 30,
            dev_otp_code: Some("246810".into()),
            internal_service_token: "dev-internal".into(),
            supabase_url: None,
            supabase_jwt_secret: None,
            supabase_service_role_key: None,
            supabase_storage_bucket: None,
            fcm_mode: "log".into(),
            fcm_credentials_path: None,
            uploads_dir: "./data/uploads".into(),
            encounter_token_ttl_seconds: 120,
            encounter_pair_ttl_minutes: 10,
            encounter_tag_ttl_minutes: 30,
            admin_bootstrap_email: "a@b.c".into(),
            admin_bootstrap_password: "x".into(),
        };
        assert!(s.validate().is_ok());
    }

    #[test]
    fn service_database_url_prefers_the_service_variable() {
        let s = Settings {
            app_env: AppEnv::Development,
            log_level: "info".into(),
            database_url: "postgres://owner".into(),
            database_max_connections: 5,
            seed_dev_data: true,
            auth_mode: AuthMode::Local,
            jwt_secret: "dev-only".into(),
            jwt_issuer: "i".into(),
            jwt_audience: "a".into(),
            access_token_ttl_minutes: 15,
            refresh_token_ttl_days: 30,
            dev_otp_code: None,
            internal_service_token: "dev".into(),
            supabase_url: None,
            supabase_jwt_secret: None,
            supabase_service_role_key: None,
            supabase_storage_bucket: None,
            fcm_mode: "log".into(),
            fcm_credentials_path: None,
            uploads_dir: "./data/uploads".into(),
            encounter_token_ttl_seconds: 120,
            encounter_pair_ttl_minutes: 10,
            encounter_tag_ttl_minutes: 30,
            admin_bootstrap_email: "a@b.c".into(),
            admin_bootstrap_password: "x".into(),
        };
        let key = "CHUMMATAG_TEST_SERVICE_DATABASE_URL";
        std::env::remove_var(key);
        assert_eq!(
            s.database_url_for("chummatag-test-service"),
            "postgres://owner"
        );
        std::env::set_var(key, "postgres://service");
        assert_eq!(
            s.database_url_for("chummatag-test-service"),
            "postgres://service"
        );
        std::env::remove_var(key);
    }
}
