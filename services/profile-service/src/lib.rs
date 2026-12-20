//! Profile service: profiles, interests, preferences, media and the
//! social-reward (badges/quests/collectibles) domain.

pub mod catalog;
pub mod handlers;

use std::sync::Arc;

use axum::middleware;
use axum::routing::{delete, get, post, put};
use axum::Router;
use chummatag_authentication::{require_auth, require_internal, TokenService};
use chummatag_config::Settings;
use sqlx::postgres::PgPool;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub settings: Arc<Settings>,
    pub tokens: TokenService,
}

pub fn router(state: AppState) -> Router {
    let auth_state = (state.tokens.clone(), state.pool.clone());

    let public = Router::new().route("/v1/profile/interests", get(handlers::interest_catalog));

    let protected = Router::new()
        .route(
            "/v1/profile/me",
            get(handlers::get_me).put(handlers::update_me),
        )
        .route("/v1/profile/me/avatar", post(handlers::upload_avatar))
        .route(
            "/v1/profile/me/preferences",
            get(handlers::get_preferences).put(handlers::update_preferences),
        )
        .route("/v1/profile/me/social", get(handlers::social_summary))
        .route("/v1/profile/me", delete(handlers::delete_me))
        .route_layer(middleware::from_fn_with_state(auth_state, require_auth));

    let internal_state = state.settings.internal_service_token.clone();
    let internal = Router::new()
        .route("/internal/profiles/hints", get(handlers::internal_hints))
        .route(
            "/internal/profiles/{user_id}",
            get(handlers::internal_profile),
        )
        .route(
            "/internal/preferences/{user_id}",
            get(handlers::internal_preferences),
        )
        .route(
            "/internal/social/{user_id}/event",
            post(handlers::internal_social_event),
        )
        .route(
            "/internal/users/{user_id}/data",
            delete(handlers::internal_purge),
        )
        .route_layer(middleware::from_fn_with_state(
            internal_state,
            require_internal,
        ));

    public.merge(protected).merge(internal).with_state(state)
}
