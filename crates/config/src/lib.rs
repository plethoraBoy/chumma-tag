//! Environment-driven configuration for every service.
//!
//! One [`Settings`] type is loaded from the process environment (and `.env` in
//! development). Parsing is strict: an unknown `APP_ENV`, `AUTH_MODE` or
//! `SMS_PROVIDER` value is a startup error, never a silent fallback, and a
//! production process refuses to boot with development credentials.

use std::collections::BTreeMap;
use std::env;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppEnv {
    Development,
    Test,
    Production,
}

impl AppEnv {
    /// Strict parse. Unknown values are rejected instead of defaulting to
    /// development, so a typo like `APP_ENV=prodction` cannot disable the
    /// production safety rails.
    pub fn parse(raw: &str) -> Result<Self, anyhow::Error> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "development" | "dev" => Ok(Self::Development),
            "test" | "testing" => Ok(Self::Test),
            "production" | "prod" => Ok(Self::Production),
            other => anyhow::bail!(
                "APP_ENV must be one of development, test, production (got {other:?})"
            ),
        }
    }

    pub fn is_production(&self) -> bool {
        matches!(self, Self::Production)
    }

    pub fn is_development(&self) -> bool {
        matches!(self, Self::Development)
    }
}

/// How sign-in codes reach the user. Access tokens are always issued and
/// verified by the identity service itself (one consistent token flow);
/// this only selects OTP delivery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthMode {
    /// Development provider: the code is logged (and echoed in development).
    Local,
    /// Real SMS delivery through the configured provider.
    Sms,
}

impl AuthMode {
    pub fn parse(raw: &str) -> Result<Self, anyhow::Error> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "local" => Ok(Self::Local),
            "sms" => Ok(Self::Sms),
            other => anyhow::bail!("AUTH_MODE must be one of local, sms (got {other:?})"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SmsProvider {
    /// Development provider: writes the message to the log.
    Log,
    /// Twilio Programmable Messaging (HTTP API).
    Twilio,
}

impl SmsProvider {
    pub fn parse(raw: &str) -> Result<Self, anyhow::Error> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "log" => Ok(Self::Log),
            "twilio" => Ok(Self::Twilio),
            other => anyhow::bail!("SMS_PROVIDER must be one of log, twilio (got {other:?})"),
        }
    }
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
    /// Pepper mixed into stored OTP hashes. Must be independent from the JWT
    /// secret in production.
    pub otp_pepper: String,
    /// Per-caller service-to-service credentials, keyed by the service that
    /// presents them (see [`INTERNAL_CALLERS`]).
    pub internal_credentials: BTreeMap<String, String>,
    pub sms_provider: SmsProvider,
    pub twilio_account_sid: Option<String>,
    pub twilio_auth_token: Option<String>,
    pub twilio_from_number: Option<String>,
    pub fcm_mode: String,
    pub fcm_credentials_path: Option<String>,
    pub uploads_dir: String,
    pub encounter_token_ttl_seconds: i64,
    pub encounter_pair_ttl_minutes: i64,
    pub encounter_tag_ttl_minutes: i64,
    pub admin_bootstrap_email: String,
    pub admin_bootstrap_password: String,
    pub admin_bootstrap_mfa_secret: Option<String>,
}

pub const DEV_JWT_SECRET: &str = "dev-only-jwt-secret-change-me-0123456789abcdef";
pub const DEV_ADMIN_PASSWORD: &str = "ChangeMe-Admin-1!";
pub const DEV_ADMIN_MFA_SECRET: &str = "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP";
pub const DEV_DATABASE_PASSWORD: &str = "chummatag_dev_password";

/// Services that call other services over the internal API. Each one has its
/// own credential; a receiver holds only the credentials of the callers its
/// internal routes accept.
pub const INTERNAL_CALLERS: &[&str] = &[
    "admin-service",
    "chat-service",
    "discovery-service",
    "identity-service",
    "matching-service",
    "trust-safety-service",
];

/// Environment variable holding `service`'s internal credential, e.g.
/// `INTERNAL_CREDENTIAL_CHAT_SERVICE`.
pub fn internal_credential_env_key(service: &str) -> String {
    format!(
        "INTERNAL_CREDENTIAL_{}",
        service.to_ascii_uppercase().replace('-', "_")
    )
}

/// Development-only credential for `service`. Distinct per caller so local
/// services still authenticate to each other; production rejects it.
pub fn dev_internal_credential(service: &str) -> String {
    format!("dev-internal-{service}-token-change-me")
}

fn load_internal_credentials(app_env: &AppEnv) -> BTreeMap<String, String> {
    let mut credentials = BTreeMap::new();
    for service in INTERNAL_CALLERS {
        if let Some(value) = var(&internal_credential_env_key(service)) {
            credentials.insert((*service).to_string(), value);
        } else if !app_env.is_production() {
            credentials.insert((*service).to_string(), dev_internal_credential(service));
        }
    }
    credentials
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

/// A value that looks like a development placeholder rather than a real
/// independently generated secret.
fn looks_placeholder(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    lower.contains("change-me")
        || lower.contains("changeme")
        || lower.contains("dev-only")
        || lower.contains("dev-internal")
        || lower.contains("placeholder")
        || lower.contains("example")
        || value == DEV_JWT_SECRET
        || value == DEV_ADMIN_PASSWORD
        || value == DEV_ADMIN_MFA_SECRET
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
        let key = format!("{}_DATABASE_URL", service.to_uppercase().replace('-', "_"));
        std::env::var(&key)
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| self.database_url.clone())
    }

    /// The credential `caller` presents on internal calls. Non-production
    /// environments fall back to a per-caller development value; production
    /// only ever returns an explicitly configured strong credential.
    pub fn internal_credential(&self, caller: &str) -> Option<&str> {
        self.internal_credentials.get(caller).map(String::as_str)
    }

    pub fn from_env() -> Result<Self, anyhow::Error> {
        let app_env = AppEnv::parse(&var_or("APP_ENV", "development"))?;
        let database_url = var("DATABASE_URL")
            .ok_or_else(|| anyhow::anyhow!("DATABASE_URL is required (see .env.example)"))?;
        let auth_mode = AuthMode::parse(&var_or("AUTH_MODE", "local"))?;
        let sms_provider = SmsProvider::parse(&var_or("SMS_PROVIDER", "log"))?;
        let jwt_secret = var_or("JWT_SECRET", DEV_JWT_SECRET);
        // Development may reuse the JWT secret as the OTP pepper; production
        // must supply an independent value (enforced in `validate`).
        let otp_pepper = var("OTP_PEPPER").unwrap_or_else(|| jwt_secret.clone());

        let settings = Self {
            log_level: var_or("LOG_LEVEL", "info"),
            database_max_connections: var_i64("DATABASE_MAX_CONNECTIONS", 10)? as u32,
            seed_dev_data: var_bool("SEED_DEV_DATA", app_env.is_development()),
            jwt_issuer: var_or("JWT_ISSUER", "chummatag-local"),
            jwt_audience: var_or("JWT_AUDIENCE", "chummatag-mobile"),
            access_token_ttl_minutes: var_i64("ACCESS_TOKEN_TTL_MINUTES", 15)?,
            refresh_token_ttl_days: var_i64("REFRESH_TOKEN_TTL_DAYS", 30)?,
            dev_otp_code: var("DEV_OTP_CODE"),
            otp_pepper,
            internal_credentials: load_internal_credentials(&app_env),
            sms_provider,
            twilio_account_sid: var("TWILIO_ACCOUNT_SID"),
            twilio_auth_token: var("TWILIO_AUTH_TOKEN"),
            twilio_from_number: var("TWILIO_FROM_NUMBER"),
            fcm_mode: var_or("FCM_MODE", "log"),
            fcm_credentials_path: var("FCM_CREDENTIALS_PATH"),
            uploads_dir: var_or("UPLOADS_DIR", "./data/uploads"),
            encounter_token_ttl_seconds: var_i64("ENCOUNTER_TOKEN_TTL_SECONDS", 120)?,
            encounter_pair_ttl_minutes: var_i64("ENCOUNTER_PAIR_TTL_MINUTES", 10)?,
            encounter_tag_ttl_minutes: var_i64("ENCOUNTER_TAG_TTL_MINUTES", 30)?,
            admin_bootstrap_email: var_or("ADMIN_BOOTSTRAP_EMAIL", "admin@chummatag.local"),
            admin_bootstrap_password: var_or("ADMIN_BOOTSTRAP_PASSWORD", DEV_ADMIN_PASSWORD),
            admin_bootstrap_mfa_secret: var("ADMIN_BOOTSTRAP_MFA_SECRET"),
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
        if self.access_token_ttl_minutes <= 0 || self.refresh_token_ttl_days <= 0 {
            anyhow::bail!("token lifetimes must be positive");
        }
        if !(self.database_url.starts_with("postgres://")
            || self.database_url.starts_with("postgresql://"))
        {
            anyhow::bail!("DATABASE_URL must be a postgres:// or postgresql:// URL");
        }
        if self.database_max_connections == 0 {
            anyhow::bail!("DATABASE_MAX_CONNECTIONS must be at least 1");
        }
        if !self.app_env.is_production() {
            return Ok(());
        }

        if self.auth_mode != AuthMode::Sms {
            anyhow::bail!(
                "refusing to start: APP_ENV=production requires AUTH_MODE=sms \
                 (development OTP delivery is never allowed in production)"
            );
        }
        if self.sms_provider == SmsProvider::Log {
            anyhow::bail!(
                "refusing to start: SMS_PROVIDER=log only logs codes; \
                 configure a real provider (e.g. twilio) in production"
            );
        }
        if self.sms_provider == SmsProvider::Twilio
            && (self.twilio_account_sid.is_none()
                || self.twilio_auth_token.is_none()
                || self.twilio_from_number.is_none())
        {
            anyhow::bail!(
                "refusing to start: SMS_PROVIDER=twilio requires TWILIO_ACCOUNT_SID, \
                 TWILIO_AUTH_TOKEN and TWILIO_FROM_NUMBER"
            );
        }
        if self.jwt_secret.len() < 32 || looks_placeholder(&self.jwt_secret) {
            anyhow::bail!(
                "refusing to start: JWT_SECRET must be a strong, independently generated \
                 secret of at least 32 characters (no development default)"
            );
        }
        if self.otp_pepper.len() < 32
            || looks_placeholder(&self.otp_pepper)
            || self.otp_pepper == self.jwt_secret
        {
            anyhow::bail!(
                "refusing to start: OTP_PEPPER must be a strong secret of at least 32 \
                 characters, independent from JWT_SECRET"
            );
        }
        let mut seen_credentials = std::collections::BTreeSet::new();
        for (service, credential) in &self.internal_credentials {
            if credential.len() < 32 || looks_placeholder(credential) {
                anyhow::bail!(
                    "refusing to start: {} must be a strong, independently \
                     generated secret of at least 32 characters",
                    internal_credential_env_key(service)
                );
            }
            if !seen_credentials.insert(credential) {
                anyhow::bail!(
                    "refusing to start: {} reuses another service's internal \
                     credential; every caller needs its own secret",
                    internal_credential_env_key(service)
                );
            }
        }
        if self.dev_otp_code.is_some() {
            anyhow::bail!("refusing to start: DEV_OTP_CODE must not be set in production");
        }
        if self.seed_dev_data {
            anyhow::bail!("refusing to start: SEED_DEV_DATA must be false in production");
        }
        if self.admin_bootstrap_password.len() < 12
            || looks_placeholder(&self.admin_bootstrap_password)
        {
            anyhow::bail!(
                "refusing to start: ADMIN_BOOTSTRAP_PASSWORD must be a strong password \
                 (at least 12 characters, not the development default)"
            );
        }
        if self.admin_bootstrap_mfa_secret.as_deref() == Some(DEV_ADMIN_MFA_SECRET) {
            anyhow::bail!(
                "refusing to start: ADMIN_BOOTSTRAP_MFA_SECRET must not be the \
                 development MFA seed"
            );
        }
        if self.database_url.contains(DEV_DATABASE_PASSWORD) {
            anyhow::bail!(
                "refusing to start: DATABASE_URL contains the development database password"
            );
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

    fn base(app_env: AppEnv) -> Settings {
        Settings {
            app_env,
            log_level: "info".into(),
            database_url: "postgres://owner@localhost/chummatag".into(),
            database_max_connections: 5,
            seed_dev_data: false,
            auth_mode: AuthMode::Sms,
            jwt_secret: "a-strong-independent-jwt-secret-0123456789".into(),
            jwt_issuer: "i".into(),
            jwt_audience: "a".into(),
            access_token_ttl_minutes: 15,
            refresh_token_ttl_days: 30,
            dev_otp_code: None,
            otp_pepper: "another-strong-independent-pepper-987654321".into(),
            internal_credentials: INTERNAL_CALLERS
                .iter()
                .map(|service| {
                    (
                        (*service).to_string(),
                        format!("a-strong-{service}-internal-credential-0123456789"),
                    )
                })
                .collect(),
            sms_provider: SmsProvider::Twilio,
            twilio_account_sid: Some("AC123".into()),
            twilio_auth_token: Some("token".into()),
            twilio_from_number: Some("+15550001111".into()),
            fcm_mode: "log".into(),
            fcm_credentials_path: None,
            uploads_dir: "./data/uploads".into(),
            encounter_token_ttl_seconds: 120,
            encounter_pair_ttl_minutes: 10,
            encounter_tag_ttl_minutes: 30,
            admin_bootstrap_email: "admin@example.com".into(),
            admin_bootstrap_password: "a-strong-admin-password".into(),
            admin_bootstrap_mfa_secret: None,
        }
    }

    #[test]
    fn app_env_rejects_unknown_values() {
        assert!(AppEnv::parse("prodction").is_err());
        assert!(AppEnv::parse("").is_err());
        assert_eq!(AppEnv::parse("prod").unwrap(), AppEnv::Production);
        assert_eq!(AppEnv::parse("Development").unwrap(), AppEnv::Development);
    }

    #[test]
    fn auth_and_sms_modes_reject_unknown_values() {
        assert!(AuthMode::parse("supabse").is_err());
        assert!(SmsProvider::parse("twilo").is_err());
        assert_eq!(AuthMode::parse("sms").unwrap(), AuthMode::Sms);
        assert_eq!(SmsProvider::parse("twilio").unwrap(), SmsProvider::Twilio);
    }

    #[test]
    fn production_rejects_development_auth() {
        let mut s = base(AppEnv::Production);
        s.auth_mode = AuthMode::Local;
        assert!(s.validate().is_err());
    }

    #[test]
    fn production_rejects_log_sms_provider() {
        let mut s = base(AppEnv::Production);
        s.sms_provider = SmsProvider::Log;
        assert!(s.validate().is_err());
    }

    #[test]
    fn production_rejects_weak_or_reused_secrets() {
        for mutate in [
            (|s: &mut Settings| s.jwt_secret = DEV_JWT_SECRET.into()) as fn(&mut Settings),
            |s: &mut Settings| s.jwt_secret = "short".into(),
            |s: &mut Settings| s.otp_pepper = s.jwt_secret.clone(),
            |s: &mut Settings| {
                s.internal_credentials.insert(
                    "chat-service".into(),
                    dev_internal_credential("chat-service"),
                );
            },
            |s: &mut Settings| {
                s.internal_credentials.insert(
                    "chat-service".into(),
                    s.internal_credentials["matching-service"].clone(),
                );
            },
            |s: &mut Settings| s.admin_bootstrap_password = DEV_ADMIN_PASSWORD.into(),
            |s: &mut Settings| s.dev_otp_code = Some("123456".into()),
            |s: &mut Settings| s.seed_dev_data = true,
            |s: &mut Settings| {
                s.database_url = format!("postgres://u:{}@db/x", DEV_DATABASE_PASSWORD)
            },
        ] {
            let mut s = base(AppEnv::Production);
            mutate(&mut s);
            assert!(s.validate().is_err(), "expected rejection for {s:?}");
        }
    }

    #[test]
    fn production_accepts_a_complete_configuration() {
        assert!(base(AppEnv::Production).validate().is_ok());
    }

    #[test]
    fn development_accepts_defaults() {
        let mut s = base(AppEnv::Development);
        s.auth_mode = AuthMode::Local;
        s.sms_provider = SmsProvider::Log;
        s.jwt_secret = DEV_JWT_SECRET.into();
        s.otp_pepper = DEV_JWT_SECRET.into();
        s.internal_credentials = INTERNAL_CALLERS
            .iter()
            .map(|service| ((*service).to_string(), dev_internal_credential(service)))
            .collect();
        s.dev_otp_code = Some("246810".into());
        s.admin_bootstrap_password = DEV_ADMIN_PASSWORD.into();
        s.seed_dev_data = true;
        assert!(s.validate().is_ok());
    }

    #[test]
    fn internal_credentials_are_named_and_defaulted_per_caller() {
        assert_eq!(
            internal_credential_env_key("trust-safety-service"),
            "INTERNAL_CREDENTIAL_TRUST_SAFETY_SERVICE"
        );
        let defaults: std::collections::BTreeSet<_> = INTERNAL_CALLERS
            .iter()
            .map(|s| dev_internal_credential(s))
            .collect();
        assert_eq!(
            defaults.len(),
            INTERNAL_CALLERS.len(),
            "one distinct default per caller"
        );
        let s = base(AppEnv::Development);
        assert_eq!(
            s.internal_credential("chat-service"),
            Some("a-strong-chat-service-internal-credential-0123456789")
        );
        assert_eq!(s.internal_credential("unknown-service"), None);
    }

    #[test]
    fn database_url_scheme_is_validated() {
        let mut s = base(AppEnv::Development);
        s.database_url = "mysql://nope".into();
        assert!(s.validate().is_err());
    }

    #[test]
    fn service_database_url_prefers_the_service_variable() {
        let s = base(AppEnv::Development);
        let key = "CHUMMATAG_TEST_SERVICE_DATABASE_URL";
        std::env::remove_var(key);
        assert_eq!(s.database_url_for("chummatag-test-service"), s.database_url);
        std::env::set_var(key, "postgres://service");
        assert_eq!(
            s.database_url_for("chummatag-test-service"),
            "postgres://service"
        );
        std::env::remove_var(key);
    }
}
