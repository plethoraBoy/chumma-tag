//! Matching service: independent Tag/Skip decisions and atomic mutual-tag
//! matching.
//!
//! One person's Tag never reveals the other person's identity. A match (and
//! therefore any profile reveal) only exists after both sides tagged, enforced
//! by a PostgreSQL transaction that serializes decisions per encounter pair
//! with an advisory lock, plus a unique constraint on `matches.pair_id`.

pub mod handlers;
pub mod outbox;

use std::sync::Arc;

use axum::middleware;
use axum::routing::{get, post};
use axum::Router;
use chummatag_authentication::{require_auth, require_internal, TokenService};
use chummatag_config::Settings;
use chummatag_platform_adapters::{
    ChatOpener, DiscoveryLookup, Notifier, ProfileLookup, SocialEvents,
};
use sqlx::postgres::PgPool;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub settings: Arc<Settings>,
    pub tokens: TokenService,
    pub discovery: Option<Arc<dyn DiscoveryLookup>>,
    pub profiles: Option<Arc<dyn ProfileLookup>>,
    pub notifier: Option<Arc<dyn Notifier>>,
    pub chat: Option<Arc<dyn ChatOpener>>,
    pub social: Option<Arc<dyn SocialEvents>>,
}

pub fn router(state: AppState) -> Router {
    let auth_state = (state.tokens.clone(), state.pool.clone());
    let protected = Router::new()
        .route(
            "/v1/matching/pairs/{pair_id}/decision",
            post(handlers::decide_route),
        )
        .route(
            "/v1/matching/pairs/{pair_id}/status",
            get(handlers::pair_status),
        )
        .route("/v1/matching/matches", get(handlers::list_matches))
        .route("/v1/matching/matches/{id}", get(handlers::get_match))
        .route("/v1/matching/matches/{id}/unmatch", post(handlers::unmatch))
        .route_layer(middleware::from_fn_with_state(auth_state, require_auth));

    let internal_state = state.settings.internal_service_token.clone();
    let internal = Router::new()
        .route("/internal/matches/{id}", get(handlers::internal_match))
        .route("/internal/blocks", post(handlers::internal_block_pair))
        .route(
            "/internal/users/{id}/data",
            axum::routing::delete(handlers::internal_purge),
        )
        .route_layer(middleware::from_fn_with_state(
            internal_state,
            require_internal,
        ));

    protected.merge(internal).with_state(state)
}
