//! Notification service: device tokens, preferences, inbox and push
//! delivery through a transactional outbox.
//!
//! Push providers are abstracted behind [`PushSender`]. Local development uses
//! the log sender; a real FCM sender plugs in without touching any handler.

pub mod fcm;
pub mod handlers;
pub mod outbox;

use std::sync::Arc;

use async_trait::async_trait;
use axum::middleware;
use axum::routing::{delete, get, post};
use axum::Router;
use chummatag_authentication::{require_auth, with_internal_scope, InternalAuth, TokenService};
use chummatag_config::Settings;
use chummatag_contracts::NotificationItem;
use sqlx::postgres::PgPool;

/// Scopes granted on this service's internal routes.
pub mod scopes {
    pub const SEND: &str = "notification:send";
    pub const PURGE: &str = "notification:purge";
}

/// Why a push delivery failed, and whether trying again can help.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushError {
    /// Network, quota or provider trouble: retry with backoff.
    Retryable(String),
    /// The provider says the token is no longer valid: revoke it and stop.
    Unregistered(String),
}

impl std::fmt::Display for PushError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Retryable(reason) | Self::Unregistered(reason) => f.write_str(reason),
        }
    }
}

/// Delivers one push message to one device token.
#[async_trait]
pub trait PushSender: Send + Sync {
    async fn send(
        &self,
        token: &str,
        platform: &str,
        notification: &NotificationItem,
    ) -> Result<(), PushError>;
}

/// Development sender: records what would be pushed. It never pretends a
/// real device received anything.
pub struct LogPushSender;

#[async_trait]
impl PushSender for LogPushSender {
    async fn send(
        &self,
        token: &str,
        platform: &str,
        notification: &NotificationItem,
    ) -> Result<(), PushError> {
        let tail: String = token
            .chars()
            .rev()
            .take(6)
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        tracing::info!(
            platform,
            token = %format!("…{tail}"),
            title = %notification.title,
            "push (log mode)"
        );
        Ok(())
    }
}

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub settings: Arc<Settings>,
    pub tokens: TokenService,
    pub push: Arc<dyn PushSender>,
}

pub fn router(state: AppState) -> Router {
    let auth_state = (state.tokens.clone(), state.pool.clone());
    let protected = Router::new()
        .route("/v1/notifications", get(handlers::list))
        .route("/v1/notifications/read-all", post(handlers::read_all))
        .route("/v1/notifications/{id}/read", post(handlers::mark_read))
        .route("/v1/notifications/devices", post(handlers::register_device))
        .route(
            "/v1/notifications/devices/{id}",
            delete(handlers::revoke_device),
        )
        .route(
            "/v1/notifications/preferences",
            get(handlers::get_preferences).patch(handlers::update_preferences),
        )
        .route_layer(middleware::from_fn_with_state(auth_state, require_auth));

    let internal_auth = InternalAuth::from_settings(
        &state.settings,
        &[
            ("matching-service", &[scopes::SEND]),
            ("identity-service", &[scopes::PURGE]),
        ],
    );
    let internal = with_internal_scope(
        Router::new().route("/internal/notify", post(handlers::internal_notify)),
        &internal_auth,
        scopes::SEND,
    )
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
