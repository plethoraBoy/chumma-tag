//! Transactional outbox dispatcher.
//!
//! Events are written in the same transaction as the business change, then
//! dispatched here with retries. Rows are claimed with `FOR UPDATE SKIP
//! LOCKED`, so several service instances can drain the queue concurrently.

use serde_json::Value;
use uuid::Uuid;

use chummatag_contracts::{InternalCreateConversationRequest, InternalNotifyRequest};

use crate::AppState;

pub struct DispatchOutcome {
    pub processed: usize,
    pub failed: usize,
}

const MAX_ATTEMPTS: i32 = 10;

pub async fn dispatch_pending(state: &AppState) -> anyhow::Result<DispatchOutcome> {
    let mut tx = state.pool.begin().await?;
    let rows: Vec<(Uuid, String, Value, i32)> = sqlx::query_as(
        "SELECT id, event_type, payload, attempts FROM matching.outbox_events
         WHERE processed_at IS NULL AND attempts < $1
         ORDER BY created_at LIMIT 10
         FOR UPDATE SKIP LOCKED",
    )
    .bind(MAX_ATTEMPTS)
    .fetch_all(&mut *tx)
    .await?;

    let mut processed = 0;
    let mut failed = 0;
    for (id, event_type, payload, _attempts) in rows {
        match handle_event(state, &event_type, &payload, id).await {
            Ok(()) => {
                sqlx::query(
                    "UPDATE matching.outbox_events SET processed_at = now(), attempts = attempts + 1 WHERE id = $1",
                )
                .bind(id)
                .execute(&mut *tx)
                .await?;
                processed += 1;
            }
            Err(err) => {
                sqlx::query(
                    "UPDATE matching.outbox_events
                     SET attempts = attempts + 1, last_error = $2 WHERE id = $1",
                )
                .bind(id)
                .bind(err.to_string())
                .execute(&mut *tx)
                .await?;
                failed += 1;
                tracing::warn!(event = %event_type, event_id = %id, error = %err, "outbox event failed");
            }
        }
    }
    tx.commit().await?;
    Ok(DispatchOutcome { processed, failed })
}

async fn handle_event(
    state: &AppState,
    event_type: &str,
    payload: &Value,
    event_id: Uuid,
) -> Result<(), String> {
    let mut errors: Vec<String> = Vec::new();
    match event_type {
        "match.created" => {
            let match_id = payload["match_id"].as_str().and_then(|s| s.parse().ok());
            let user_a = payload["user_a"]
                .as_str()
                .and_then(|s| s.parse::<Uuid>().ok());
            let user_b = payload["user_b"]
                .as_str()
                .and_then(|s| s.parse::<Uuid>().ok());
            let (Some(match_id), Some(user_a), Some(user_b)) = (match_id, user_a, user_b) else {
                return Err("malformed match.created payload".into());
            };
            if let Some(chat) = &state.chat {
                let request = InternalCreateConversationRequest {
                    match_id,
                    user_a,
                    user_b,
                };
                if let Err(e) = chat.open_conversation(&request).await {
                    errors.push(format!("chat: {e}"));
                }
            } else {
                errors.push("chat service not configured".into());
            }
            if let Some(notifier) = &state.notifier {
                for user in [user_a, user_b] {
                    let request = InternalNotifyRequest {
                        user_id: user,
                        kind: "match".into(),
                        title: "Mutual Tag!".into(),
                        body: "Someone you crossed paths with tagged you back. Say hi!".into(),
                        data: serde_json::json!({ "match_id": match_id }),
                    };
                    let key = format!("{event_id}:{user}");
                    if let Err(e) = notifier.notify(&key, &request).await {
                        errors.push(format!("notify {user}: {e}"));
                    }
                }
            } else {
                errors.push("notification service not configured".into());
            }
            if let Some(social) = &state.social {
                for user in [user_a, user_b] {
                    if let Err(e) = social.event(user, "first_match").await {
                        errors.push(format!("social {user}: {e}"));
                    }
                }
            }
        }
        "tag.sent" => {
            let user_id = payload["user_id"]
                .as_str()
                .and_then(|s| s.parse::<Uuid>().ok());
            if let (Some(social), Some(user_id)) = (&state.social, user_id) {
                if let Err(e) = social.event(user_id, "first_tag").await {
                    errors.push(format!("social: {e}"));
                }
            }
        }
        "match.unmatched" => {
            let match_id = payload["match_id"].as_str().and_then(|s| s.parse().ok());
            if let (Some(chat), Some(match_id)) = (&state.chat, match_id) {
                if let Err(e) = chat.close_conversation(match_id).await {
                    errors.push(format!("chat close: {e}"));
                }
            }
        }
        other => {
            tracing::debug!(event = other, "ignoring unknown outbox event type");
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

/// Drain the outbox every 15 seconds while the service runs.
pub fn spawn_worker(state: AppState) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(15));
        loop {
            tick.tick().await;
            match dispatch_pending(&state).await {
                Ok(outcome) if outcome.processed > 0 || outcome.failed > 0 => {
                    tracing::info!(
                        processed = outcome.processed,
                        failed = outcome.failed,
                        "outbox drained"
                    );
                }
                Ok(_) => {}
                Err(err) => tracing::warn!(error = %err, "outbox dispatch failed"),
            }
        }
    });
}
