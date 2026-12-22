//! Trust & safety service: blocks, reports, restrictions, appeals and safety
//! settings.
//!
//! Blocks are the platform's hard safety boundary: blocking is symmetric for
//! enforcement, closes any active match/conversation between the pair, and is
//! honored by discovery, matching and chat before they act.

pub mod handlers;

use std::sync::Arc;

use axum::middleware;
use axum::routing::{delete, get, post};
use axum::Router;
use chummatag_authentication::{require_auth, require_internal, TokenService};
use chummatag_config::Settings;
use chummatag_platform_adapters::{ConversationLookup, MatchCloser};
use sqlx::postgres::PgPool;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub settings: Arc<Settings>,
    pub tokens: TokenService,
    pub matches: Option<Arc<dyn MatchCloser>>,
    /// Validates conversation ids attached to reports.
    pub conversations: Option<Arc<dyn ConversationLookup>>,
}

pub fn router(state: AppState) -> Router {
    let auth_state = (state.tokens.clone(), state.pool.clone());
    let protected = Router::new()
        .route(
            "/v1/safety/blocks",
            get(handlers::list_blocks).post(handlers::block),
        )
        .route("/v1/safety/blocks/{user_id}", delete(handlers::unblock))
        .route(
            "/v1/safety/reports",
            get(handlers::my_reports).post(handlers::report),
        )
        .route(
            "/v1/safety/reports/{id}/evidence",
            post(handlers::submit_evidence),
        )
        .route(
            "/v1/safety/settings",
            get(handlers::get_settings).patch(handlers::update_settings),
        )
        .route(
            "/v1/safety/trusted-contacts",
            get(handlers::list_trusted_contacts).post(handlers::add_trusted_contact),
        )
        .route(
            "/v1/safety/trusted-contacts/{id}",
            delete(handlers::remove_trusted_contact),
        )
        .route(
            "/v1/safety/checkins",
            get(handlers::list_checkins).post(handlers::start_checkin),
        )
        .route(
            "/v1/safety/checkins/{id}/resolve",
            post(handlers::resolve_checkin),
        )
        .route("/v1/safety/restrictions", get(handlers::my_restrictions))
        .route(
            "/v1/safety/appeals",
            get(handlers::my_appeals).post(handlers::appeal),
        )
        .route_layer(middleware::from_fn_with_state(auth_state, require_auth));

    let internal_state = state.settings.internal_service_token.clone();
    let internal = Router::new()
        .route(
            "/internal/blocks/{a}/{b}",
            get(handlers::internal_block_check),
        )
        .route("/internal/reports", get(handlers::internal_list_reports))
        .route(
            "/internal/reports/{id}/resolve",
            post(handlers::internal_resolve_report),
        )
        .route(
            "/internal/restrictions",
            post(handlers::internal_create_restriction),
        )
        .route(
            "/internal/users/{id}/restrictions",
            get(handlers::internal_user_restrictions),
        )
        .route("/internal/appeals", get(handlers::internal_list_appeals))
        .route(
            "/internal/appeals/{id}/resolve",
            post(handlers::internal_resolve_appeal),
        )
        .route(
            "/internal/users/{id}/data",
            delete(handlers::internal_purge),
        )
        .route_layer(middleware::from_fn_with_state(
            internal_state,
            require_internal,
        ));

    protected.merge(internal).with_state(state)
}
