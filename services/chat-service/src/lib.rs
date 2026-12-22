//! Chat service: conversations, private messaging with WebSocket delivery,
//! attachments and read receipts.
//!
//! Real-time fan-out uses PostgreSQL LISTEN/NOTIFY, so several chat instances
//! stay consistent without extra infrastructure. Every message is authorized
//! server side: only conversation participants can read or write, and a block
//! between the two users closes the conversation immediately.

pub mod e2ee;
pub mod handlers;
pub mod ws;

use std::sync::Arc;

use axum::middleware;
use axum::routing::{delete, get, post, put};
use axum::Router;
use chummatag_authentication::{require_auth, with_internal_scope, InternalAuth, TokenService};
use chummatag_config::Settings;
use chummatag_contracts::ChatServerEvent;
use chummatag_platform_adapters::ProfileLookup;
use serde::{Deserialize, Serialize};
use sqlx::postgres::{PgListener, PgPool};
use tokio::sync::broadcast;
use uuid::Uuid;

pub const NOTIFY_CHANNEL: &str = "chummatag_chat";

/// Scopes granted on this service's internal routes.
pub mod scopes {
    pub const CONVERSATION_WRITE: &str = "chat:conversation:write";
    pub const MEMBERS_READ: &str = "chat:members:read";
    pub const PURGE: &str = "chat:purge";
}

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub settings: Arc<Settings>,
    pub tokens: TokenService,
    pub profiles: Option<Arc<dyn ProfileLookup>>,
    pub events: broadcast::Sender<ChatEnvelope>,
}

/// One real-time event addressed to a set of users.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatEnvelope {
    pub recipients: Vec<Uuid>,
    pub event: ChatServerEvent,
}

/// Compact payload sent through `pg_notify` (the 8 kB payload limit makes
/// shipping whole messages unsafe).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChatNotify {
    Message {
        message_id: Uuid,
    },
    Read {
        conversation_id: Uuid,
        reader_id: Uuid,
        message_id: Uuid,
    },
    ConversationClosed {
        conversation_id: Uuid,
    },
}

pub fn router(state: AppState) -> Router {
    let auth_state = (state.tokens.clone(), state.pool.clone());
    let protected = Router::new()
        .route("/v1/chat/ws", get(ws::upgrade))
        .route("/v1/chat/conversations", get(handlers::list_conversations))
        .route("/v1/chat/devices", post(e2ee::register_device))
        .route("/v1/chat/devices/{id}", delete(e2ee::revoke_device))
        .route("/v1/chat/devices/{id}/approve", post(e2ee::approve_device))
        .route(
            "/v1/chat/transparency/checkpoint",
            get(e2ee::transparency_checkpoint),
        )
        .route(
            "/v1/chat/transparency/users/{id}",
            get(e2ee::transparency_user),
        )
        .route(
            "/v1/chat/devices/{id}/approve-with-pin",
            post(e2ee::approve_device_with_pin),
        )
        .route("/v1/chat/approval-pin", put(e2ee::set_approval_pin))
        .route("/v1/chat/users/{id}/bundle", get(e2ee::claim_bundle))
        .route("/v1/chat/users/{id}/devices", get(e2ee::list_devices))
        .route(
            "/v1/chat/conversations/{id}",
            get(handlers::get_conversation),
        )
        .route(
            "/v1/chat/conversations/{id}/messages",
            get(handlers::list_messages).post(handlers::send_message),
        )
        .route(
            "/v1/chat/conversations/{id}/read",
            post(handlers::mark_read),
        )
        .route(
            "/v1/chat/conversations/{id}/attachments",
            post(handlers::upload_attachment)
                .layer(axum::extract::DefaultBodyLimit::max(8 * 1024 * 1024)),
        )
        .route(
            "/v1/chat/conversations/{id}",
            delete(handlers::delete_conversation),
        )
        .route("/v1/chat/starters", get(handlers::starters))
        // Chat media is private: authenticated, conversation-authorized and
        // scoped to this service's own directory.
        .route("/media/chat/{file}", get(handlers::download_attachment))
        .route_layer(middleware::from_fn_with_state(auth_state, require_auth));

    let internal_auth = InternalAuth::from_settings(
        &state.settings,
        &[
            ("matching-service", &[scopes::CONVERSATION_WRITE]),
            ("trust-safety-service", &[scopes::MEMBERS_READ]),
            ("identity-service", &[scopes::PURGE]),
        ],
    );
    let internal = with_internal_scope(
        Router::new()
            .route(
                "/internal/conversations",
                post(handlers::internal_create_conversation),
            )
            .route(
                "/internal/conversations/{match_id}/close",
                post(handlers::internal_close_conversation),
            ),
        &internal_auth,
        scopes::CONVERSATION_WRITE,
    )
    .merge(with_internal_scope(
        Router::new().route(
            "/internal/conversations/{id}/members",
            get(handlers::internal_conversation_members),
        ),
        &internal_auth,
        scopes::MEMBERS_READ,
    ))
    .merge(with_internal_scope(
        Router::new().route(
            "/internal/users/{id}/data",
            delete(handlers::internal_purge),
        ),
        &internal_auth,
        scopes::PURGE,
    ));

    protected.merge(internal).with_state(state)
}

/// Forward PostgreSQL notifications into the in-process broadcast channel.
///
/// The initial `LISTEN` is established before this returns, so a notification
/// sent after the call cannot be missed by the bridge. The task reconnects on
/// its own if the listener connection drops later.
pub async fn spawn_pg_listener(
    pool: PgPool,
    events: broadcast::Sender<ChatEnvelope>,
) -> anyhow::Result<()> {
    let mut listener = PgListener::connect_with(&pool).await?;
    listener.listen(NOTIFY_CHANNEL).await?;
    tracing::info!("chat LISTEN/NOTIFY bridge connected");
    tokio::spawn(async move {
        loop {
            if let Err(err) = forward_notifications(&pool, &events, &mut listener).await {
                tracing::warn!(error = %err, "chat listener dropped; reconnecting");
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                match PgListener::connect_with(&pool).await {
                    Ok(mut fresh) => match fresh.listen(NOTIFY_CHANNEL).await {
                        Ok(()) => {
                            listener = fresh;
                            tracing::info!("chat LISTEN/NOTIFY bridge reconnected");
                        }
                        Err(err) => tracing::warn!(error = %err, "chat listener reconnect failed"),
                    },
                    Err(err) => tracing::warn!(error = %err, "chat listener reconnect failed"),
                }
            }
        }
    });
    Ok(())
}

async fn forward_notifications(
    pool: &PgPool,
    events: &broadcast::Sender<ChatEnvelope>,
    listener: &mut PgListener,
) -> anyhow::Result<()> {
    loop {
        let notification = listener.recv().await?;
        let Ok(notify) = serde_json::from_str::<ChatNotify>(notification.payload()) else {
            tracing::warn!("unparseable chat notification");
            continue;
        };
        match build_envelopes(pool, notify).await {
            Ok(envelopes) => {
                for envelope in envelopes {
                    let _ = events.send(envelope);
                }
            }
            Err(err) => tracing::warn!(error = %err, "failed to build chat envelope"),
        }
    }
}

/// One real-time event per recipient user: a message's envelopes are filtered
/// to the devices of the user it is addressed to.
async fn build_envelopes(pool: &PgPool, notify: ChatNotify) -> anyhow::Result<Vec<ChatEnvelope>> {
    Ok(match notify {
        ChatNotify::Message { message_id } => {
            let Some((message, recipients)) =
                handlers::load_message_for_push(pool, message_id).await?
            else {
                return Ok(Vec::new());
            };
            let mut envelopes = Vec::with_capacity(recipients.len());
            for recipient in recipients {
                let mut event_message = message.clone();
                event_message.envelopes =
                    handlers::envelopes_for_user(pool, message_id, recipient).await?;
                envelopes.push(ChatEnvelope {
                    recipients: vec![recipient],
                    event: ChatServerEvent::Message {
                        message: Box::new(event_message),
                    },
                });
            }
            envelopes
        }
        ChatNotify::Read {
            conversation_id,
            reader_id,
            message_id,
        } => {
            let recipients = handlers::participants(pool, conversation_id).await?;
            vec![ChatEnvelope {
                recipients,
                event: ChatServerEvent::Read {
                    conversation_id,
                    message_id,
                    reader_id,
                },
            }]
        }
        ChatNotify::ConversationClosed { conversation_id } => {
            let recipients = handlers::participants(pool, conversation_id).await?;
            vec![ChatEnvelope {
                recipients,
                event: ChatServerEvent::ConversationClosed { conversation_id },
            }]
        }
    })
}
