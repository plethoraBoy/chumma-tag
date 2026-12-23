//! Profile service: profiles, interests, preferences, media and the
//! social-reward (badges/quests/collectibles) domain.

pub mod catalog;
pub mod handlers;

use std::sync::Arc;

use axum::middleware;
use axum::routing::{delete, get, post};
use axum::Router;
use chummatag_authentication::{require_auth, with_internal_scope, InternalAuth, TokenService};
use chummatag_config::Settings;
use sqlx::postgres::PgPool;

/// Scopes granted on this service's internal routes.
pub mod scopes {
    pub const PROFILE_READ: &str = "profile:read";
    pub const PREFERENCES_READ: &str = "profile:preferences:read";
    pub const SOCIAL_WRITE: &str = "profile:social:write";
    pub const PURGE: &str = "profile:purge";
}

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
        .route(
            "/v1/profile/me/avatar",
            post(handlers::upload_avatar)
                // 2 MB of image is ~2.7 MB once base64-encoded in JSON.
                .layer(axum::extract::DefaultBodyLimit::max(4 * 1024 * 1024)),
        )
        .route(
            "/v1/profile/me/preferences",
            get(handlers::get_preferences).put(handlers::update_preferences),
        )
        .route("/v1/profile/me/social", get(handlers::social_summary))
        .route("/v1/profile/me", delete(handlers::delete_me))
        .route_layer(middleware::from_fn_with_state(auth_state, require_auth));

    let internal_auth = InternalAuth::from_settings(
        &state.settings,
        &[
            (
                "matching-service",
                &[scopes::PROFILE_READ, scopes::SOCIAL_WRITE],
            ),
            ("chat-service", &[scopes::PROFILE_READ]),
            (
                "discovery-service",
                &[scopes::PROFILE_READ, scopes::PREFERENCES_READ],
            ),
            ("identity-service", &[scopes::PURGE]),
        ],
    );
    let internal = with_internal_scope(
        Router::new()
            .route("/internal/profiles/hints", get(handlers::internal_hints))
            .route(
                "/internal/profiles/{user_id}",
                get(handlers::internal_profile),
            ),
        &internal_auth,
        scopes::PROFILE_READ,
    )
    .merge(with_internal_scope(
        Router::new().route(
            "/internal/preferences/{user_id}",
            get(handlers::internal_preferences),
        ),
        &internal_auth,
        scopes::PREFERENCES_READ,
    ))
    .merge(with_internal_scope(
        Router::new().route(
            "/internal/social/{user_id}/event",
            post(handlers::internal_social_event),
        ),
        &internal_auth,
        scopes::SOCIAL_WRITE,
    ))
    .merge(with_internal_scope(
        Router::new().route(
            "/internal/users/{user_id}/data",
            delete(handlers::internal_purge),
        ),
        &internal_auth,
        scopes::PURGE,
    ));

    public.merge(protected).merge(internal).with_state(state)
}
