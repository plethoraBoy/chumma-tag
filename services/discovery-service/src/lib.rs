//! Discovery service: Chumma Mode sessions, rotating anonymous encounter
//! tokens and mutually-observed encounter pairs.
//!
//! Privacy invariants enforced here:
//! - no table stores a location, and no response contains one;
//! - tokens rotate per epoch and are stored only as SHA-256 hashes;
//! - a pair is only surfaced as an anonymous card after *both* devices saw
//!   each other;
//! - RSSI is never converted to distance and is never shown to users.

pub mod handlers;

use std::sync::Arc;

use axum::middleware;
use axum::routing::{get, post};
use axum::Router;
use chummatag_authentication::{require_auth, with_internal_scope, InternalAuth, TokenService};
use chummatag_config::Settings;
use sqlx::postgres::PgPool;

/// Scopes granted on this service's internal routes.
pub mod scopes {
    pub const PAIR_READ: &str = "discovery:pair:read";
    pub const PURGE: &str = "discovery:purge";
}

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub settings: Arc<Settings>,
    pub tokens: TokenService,
}

pub fn router(state: AppState) -> Router {
    let auth_state = (state.tokens.clone(), state.pool.clone());
    let protected = Router::new()
        .route("/v1/discovery/sessions", post(handlers::start_session))
        .route(
            "/v1/discovery/sessions/current",
            get(handlers::current_session),
        )
        .route(
            "/v1/discovery/sessions/pause",
            post(handlers::pause_session),
        )
        .route(
            "/v1/discovery/sessions/resume",
            post(handlers::resume_session),
        )
        .route("/v1/discovery/sessions/stop", post(handlers::stop_session))
        .route("/v1/discovery/token", post(handlers::rotate_token))
        .route("/v1/discovery/encounters", post(handlers::report_encounter))
        .route("/v1/discovery/cards", get(handlers::crossed_paths))
        .route_layer(middleware::from_fn_with_state(auth_state, require_auth));

    let internal_auth = InternalAuth::from_settings(
        &state.settings,
        &[
            ("matching-service", &[scopes::PAIR_READ]),
            ("identity-service", &[scopes::PURGE]),
        ],
    );
    let internal = with_internal_scope(
        Router::new().route("/internal/pairs/{id}", get(handlers::internal_pair)),
        &internal_auth,
        scopes::PAIR_READ,
    )
    .merge(with_internal_scope(
        Router::new().route(
            "/internal/users/{id}/data",
            axum::routing::delete(handlers::internal_purge),
        ),
        &internal_auth,
        scopes::PURGE,
    ));

    protected.merge(internal).with_state(state)
}
