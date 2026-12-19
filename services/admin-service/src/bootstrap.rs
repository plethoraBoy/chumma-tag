//! First-run admin account creation.
//!
//! Development derives a usable account from `.env` defaults and logs the
//! current TOTP code so a developer can sign in. Production refuses to start
//! with development credentials: the password and MFA secret must be provided
//! explicitly.

use chummatag_authentication::{hash_password, totp};
use chummatag_config::Settings;
use sqlx::postgres::PgPool;
use uuid::Uuid;

/// Fixed development-only MFA secret (base32 "ChummaTag dev admin").
pub const DEV_MFA_SECRET: &str = "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP";

pub async fn ensure_bootstrap_admin(pool: &PgPool, settings: &Settings) -> anyhow::Result<()> {
    let email = settings.admin_bootstrap_email.trim().to_ascii_lowercase();
    let existing: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM platform.admin_accounts WHERE email = $1)",
    )
    .bind(&email)
    .fetch_one(pool)
    .await?;
    if existing {
        return Ok(());
    }

    let password = settings.admin_bootstrap_password.clone();
    let mfa_secret = std::env::var("ADMIN_BOOTSTRAP_MFA_SECRET")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| DEV_MFA_SECRET.to_string());

    if settings.app_env.is_production() {
        if password == "ChangeMe-Admin-1!" || mfa_secret == DEV_MFA_SECRET {
            anyhow::bail!(
                "refusing to create the bootstrap admin in production with development \
                 credentials: set ADMIN_BOOTSTRAP_PASSWORD and ADMIN_BOOTSTRAP_MFA_SECRET"
            );
        }
    }

    let password_hash = hash_password(&password)?;
    sqlx::query(
        "INSERT INTO platform.admin_accounts
            (id, email, display_name, password_hash, mfa_secret, role)
         VALUES ($1, $2, $3, $4, $5, 'super_admin')
         ON CONFLICT (email) DO NOTHING",
    )
    .bind(Uuid::now_v7())
    .bind(&email)
    .bind("Bootstrap Admin")
    .bind(password_hash)
    .bind(&mfa_secret)
    .execute(pool)
    .await?;

    if !settings.app_env.is_production() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let code = totp::code_at(&mfa_secret, now).unwrap_or_default();
        let expires_in = 30 - (now % 30);
        tracing::info!(
            email = %email,
            otp = %code,
            expires_in_seconds = expires_in,
            "development admin account created; current authenticator code logged"
        );
    }
    Ok(())
}
