//! Read-only platform-level authorization checks.
//!
//! In this single-database MVP, services keep all writes and business data in
//! their own schema, but a few *authorization facts* are shared reads:
//! account status (identity) and blocks (trust_safety). Those two tables are
//! the platform's security boundary; every service must enforce them before
//! acting. All mutations still go through the owning service.

use sqlx::postgres::PgPool;
use uuid::Uuid;

/// True when either user blocked the other. Blocking is symmetric for
/// enforcement even though the row is one-directional.
pub async fn blocks_between(pool: &PgPool, a: Uuid, b: Uuid) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1 FROM trust_safety.blocks
            WHERE (blocker_id = $1 AND blocked_id = $2)
               OR (blocker_id = $2 AND blocked_id = $1)
         )",
    )
    .bind(a)
    .bind(b)
    .fetch_one(pool)
    .await
}

/// True when the account is active (not suspended/banned/deleted).
pub async fn account_is_active(pool: &PgPool, user_id: Uuid) -> Result<bool, sqlx::Error> {
    let status: Option<String> =
        sqlx::query_scalar("SELECT status FROM identity.users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(pool)
            .await?;
    Ok(matches!(
        status.as_deref(),
        Some("active") | Some("restricted")
    ))
}

/// Every user with a block in either direction involving `user_id`. Services
/// use this to hide matches, conversations and cards involving a blocked pair.
pub async fn blocked_user_ids(pool: &PgPool, user_id: Uuid) -> Result<Vec<Uuid>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT CASE WHEN blocker_id = $1 THEN blocked_id ELSE blocker_id END
         FROM trust_safety.blocks
         WHERE blocker_id = $1 OR blocked_id = $1",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await
}

/// Matching capabilities blocked by a moderation action.
pub const MATCHING_RESTRICTIONS: &[&str] = &["ban", "suspend", "restrict_matching"];

/// Messaging capabilities blocked by a moderation action.
pub const MESSAGING_RESTRICTIONS: &[&str] = &["ban", "suspend", "restrict_messaging"];

/// The strongest active restriction for a capability, if any. `ban` and
/// `suspend` outrank the capability-specific actions. Expired and revoked
/// restrictions are ignored, so enforcement follows the expiry automatically.
pub async fn active_restriction(
    pool: &PgPool,
    user_id: Uuid,
    actions: &[&str],
) -> Result<Option<String>, sqlx::Error> {
    let actions: Vec<String> = actions.iter().map(|a| a.to_string()).collect();
    sqlx::query_scalar(
        "SELECT action FROM trust_safety.restrictions
         WHERE user_id = $1 AND action = ANY($2)
           AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at > now())
         ORDER BY CASE action WHEN 'ban' THEN 0 WHEN 'suspend' THEN 1 ELSE 2 END
         LIMIT 1",
    )
    .bind(user_id)
    .bind(&actions)
    .fetch_optional(pool)
    .await
}
