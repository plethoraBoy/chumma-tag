//! Offline admin MFA recovery.
//!
//! When an admin loses their authenticator there is intentionally no
//! in-console path back in: the console cannot vouch for someone who cannot
//! log in. An operator with database access runs the recovery command from
//! the deployment host. It rotates the TOTP secret, clears lockout state,
//! revokes every session of that admin and writes an audit-log entry.

use sqlx::postgres::PgPool;
use uuid::Uuid;

use chummatag_authentication::totp;

pub struct MfaReset {
    pub email: String,
    /// The new base32 TOTP secret, to enroll immediately.
    pub secret: String,
    pub sessions_revoked: u64,
}

/// Parse `reset-mfa --email <email> [--yes]` out of the process arguments.
/// Returns `None` when the command is not `reset-mfa` at all.
pub fn parse_reset_args(args: &[String]) -> Option<Result<(String, bool), String>> {
    if args.get(1).map(String::as_str) != Some("reset-mfa") {
        return None;
    }
    let mut email = None;
    let mut confirmed = false;
    let mut rest = args.iter().skip(2);
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--email" => email = rest.next().cloned(),
            "--yes" => confirmed = true,
            other => return Some(Err(format!("unknown argument {other}"))),
        }
    }
    Some(match email {
        Some(email) if email.contains('@') => Ok((email, confirmed)),
        Some(_) => Err("--email needs an email address".into()),
        None => Err("--email <address> is required".into()),
    })
}

/// Rotate one admin's MFA secret and revoke their sessions, atomically and
/// with an audit entry. Returns the new secret for enrollment.
pub async fn reset_admin_mfa(pool: &PgPool, email: &str) -> anyhow::Result<MfaReset> {
    let email = email.trim().to_ascii_lowercase();
    let secret = totp::generate_secret();
    let mut tx = pool.begin().await?;
    let row: Option<(Uuid,)> =
        sqlx::query_as("SELECT id FROM platform.admin_accounts WHERE email = $1 FOR UPDATE")
            .bind(&email)
            .fetch_optional(&mut *tx)
            .await?;
    let Some((admin_id,)) = row else {
        anyhow::bail!("no admin account with email {email}");
    };
    sqlx::query(
        "UPDATE platform.admin_accounts
         SET mfa_secret = $2, mfa_last_used_step = NULL, mfa_reset_at = now(),
             failed_attempts = 0, locked_until = NULL
         WHERE id = $1",
    )
    .bind(admin_id)
    .bind(&secret)
    .execute(&mut *tx)
    .await?;
    let sessions_revoked = sqlx::query(
        "UPDATE platform.admin_sessions SET revoked_at = now()
         WHERE admin_id = $1 AND revoked_at IS NULL",
    )
    .bind(admin_id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    sqlx::query(
        "INSERT INTO platform.audit_logs (id, actor_id, actor_email, action, target, details)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(Uuid::now_v7())
    .bind(Uuid::nil())
    .bind("offline-cli")
    .bind("admin.mfa.reset")
    .bind(&email)
    .bind(serde_json::json!({ "via": "offline-cli", "sessions_revoked": sessions_revoked }))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(MfaReset {
        email,
        secret,
        sessions_revoked,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn reset_args_are_strict_and_need_an_email() {
        assert!(parse_reset_args(&args(&["admin-service"])).is_none());
        assert!(matches!(
            parse_reset_args(&args(&["admin-service", "reset-mfa"])),
            Some(Err(_))
        ));
        assert!(matches!(
            parse_reset_args(&args(&["admin-service", "reset-mfa", "--email", "ops"])),
            Some(Err(_))
        ));
        assert!(matches!(
            parse_reset_args(&args(&["admin-service", "reset-mfa", "--bogus"])),
            Some(Err(_))
        ));
        assert!(matches!(
            parse_reset_args(&args(&[
                "admin-service",
                "reset-mfa",
                "--email",
                "ops@chummatag.com"
            ])),
            Some(Ok((email, false))) if email == "ops@chummatag.com"
        ));
        assert!(matches!(
            parse_reset_args(&args(&[
                "admin-service",
                "reset-mfa",
                "--email",
                "ops@chummatag.com",
                "--yes"
            ])),
            Some(Ok((_, true)))
        ));
    }
}
