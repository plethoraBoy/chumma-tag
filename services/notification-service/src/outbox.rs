//! Push outbox dispatcher.
//!
//! Events are written in the same transaction as the inbox row, then claimed
//! with `FOR UPDATE SKIP LOCKED` so several instances can drain the queue.

use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

use chummatag_contracts::NotificationItem;

use crate::{AppState, PushError};

pub struct DispatchOutcome {
    pub processed: usize,
    pub failed: usize,
}

const MAX_ATTEMPTS: i32 = 10;

/// Seconds to wait before re-attempting a failed push: 10s doubling per
/// attempt, capped at one hour.
pub fn retry_delay_seconds(attempts: i32) -> i64 {
    let shift = attempts.clamp(0, 12) as u32;
    (10i64 << shift).min(3600)
}

/// Raw row from `notifications.notifications` for push delivery.
type PushNotificationRow = (String, String, String, Option<DateTime<Utc>>, DateTime<Utc>);

pub async fn dispatch_pending(state: &AppState) -> anyhow::Result<DispatchOutcome> {
    let mut tx = state.pool.begin().await?;
    let rows: Vec<(Uuid, Value, i32)> = sqlx::query_as(
        "SELECT id, payload, attempts FROM notifications.outbox_events
         WHERE processed_at IS NULL AND attempts < $1
           AND (next_attempt_at IS NULL OR next_attempt_at <= now())
         ORDER BY created_at LIMIT 20
         FOR UPDATE SKIP LOCKED",
    )
    .bind(MAX_ATTEMPTS)
    .fetch_all(&mut *tx)
    .await?;

    let mut processed = 0;
    let mut failed = 0;
    for (id, payload, attempts) in rows {
        match deliver(state, &payload).await {
            Ok(()) => {
                sqlx::query(
                    "UPDATE notifications.outbox_events
                     SET processed_at = now(), attempts = attempts + 1 WHERE id = $1",
                )
                .bind(id)
                .execute(&mut *tx)
                .await?;
                processed += 1;
            }
            Err(err) => {
                sqlx::query(
                    "UPDATE notifications.outbox_events
                     SET attempts = attempts + 1, last_error = $2,
                         next_attempt_at = now() + make_interval(secs => $3)
                     WHERE id = $1",
                )
                .bind(id)
                .bind(&err)
                .bind(retry_delay_seconds(attempts) as f64)
                .execute(&mut *tx)
                .await?;
                failed += 1;
                tracing::warn!(event_id = %id, error = %err, "push delivery failed");
            }
        }
    }
    tx.commit().await?;
    Ok(DispatchOutcome { processed, failed })
}

async fn deliver(state: &AppState, payload: &Value) -> Result<(), String> {
    let notification_id = payload["notification_id"]
        .as_str()
        .and_then(|s| s.parse::<Uuid>().ok())
        .ok_or("malformed push payload")?;
    let user_id = payload["user_id"]
        .as_str()
        .and_then(|s| s.parse::<Uuid>().ok())
        .ok_or("malformed push payload")?;

    let row: Option<PushNotificationRow> = sqlx::query_as(
        "SELECT kind, title, body, read_at, created_at
             FROM notifications.notifications WHERE id = $1 AND user_id = $2",
    )
    .bind(notification_id)
    .bind(user_id)
    .fetch_optional(&state.pool)
    .await
    .map_err(|e| e.to_string())?;
    // Purged or already gone: nothing left to push.
    let Some((kind, title, body, read_at, created_at)) = row else {
        return Ok(());
    };

    let tokens: Vec<(String, String)> = sqlx::query_as(
        "SELECT token, platform FROM notifications.device_tokens
         WHERE user_id = $1 AND revoked_at IS NULL",
    )
    .bind(user_id)
    .fetch_all(&state.pool)
    .await
    .map_err(|e| e.to_string())?;
    if tokens.is_empty() {
        return Ok(());
    }

    let item = NotificationItem {
        id: notification_id,
        kind,
        title,
        body,
        read_at,
        created_at,
    };
    let mut errors = Vec::new();
    for (token, platform) in tokens {
        match state.push.send(&token, &platform, &item).await {
            Ok(()) => {}
            Err(PushError::Unregistered(reason)) => {
                // A dead token is not worth retrying: revoke it so the next
                // event does not keep paying for the same failure. The device
                // revives it by registering again.
                sqlx::query(
                    "UPDATE notifications.device_tokens SET revoked_at = now()
                     WHERE token = $1 AND revoked_at IS NULL",
                )
                .bind(&token)
                .execute(&state.pool)
                .await
                .map_err(|e| e.to_string())?;
                tracing::info!(platform, error = %reason, "revoked an unregistered push token");
            }
            Err(PushError::Retryable(reason)) => errors.push(format!("{platform}: {reason}")),
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

/// Drain the outbox every 10 seconds while the service runs.
pub fn spawn_worker(state: AppState) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(10));
        loop {
            tick.tick().await;
            match dispatch_pending(&state).await {
                Ok(outcome) if outcome.processed > 0 || outcome.failed > 0 => {
                    tracing::info!(
                        processed = outcome.processed,
                        failed = outcome.failed,
                        "push outbox drained"
                    );
                }
                Ok(_) => {}
                Err(err) => tracing::warn!(error = %err, "push outbox dispatch failed"),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_delay_doubles_and_is_capped() {
        assert_eq!(retry_delay_seconds(0), 10);
        assert_eq!(retry_delay_seconds(1), 20);
        assert_eq!(retry_delay_seconds(5), 320);
        assert_eq!(retry_delay_seconds(20), 3600, "never longer than an hour");
    }
}
