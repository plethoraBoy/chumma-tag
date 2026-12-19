//! Identity service: OTP signup/login, sessions, refresh-token rotation,
//! adult eligibility and account deletion.

pub mod handlers;

use std::sync::Arc;

use axum::middleware;
use axum::routing::{delete, get, post};
use axum::Router;
use chummatag_authentication::{require_auth, TokenService};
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

    let public = Router::new()
        .route("/v1/auth/otp/request", post(handlers::request_otp))
        .route("/v1/auth/otp/verify", post(handlers::verify_otp))
        .route("/v1/auth/refresh", post(handlers::refresh));

    let protected = Router::new()
        .route("/v1/auth/me", get(handlers::me))
        .route("/v1/auth/logout", post(handlers::logout))
        .route("/v1/auth/birthdate", post(handlers::set_birthdate))
        .route("/v1/auth/sessions", get(handlers::list_sessions))
        .route("/v1/auth/sessions/{id}", delete(handlers::revoke_session))
        .route("/v1/auth/account", delete(handlers::delete_account))
        .route_layer(middleware::from_fn_with_state(auth_state, require_auth));

    // Internal API: only reachable with the shared service token.
    let internal_state = state.settings.internal_service_token.clone();
    let internal = Router::new()
        .route(
            "/internal/users/{id}/status",
            get(handlers::internal_user_status).post(handlers::internal_set_status),
        )
        .route_layer(middleware::from_fn_with_state(
            internal_state,
            chummatag_authentication::require_internal,
        ));

    public.merge(protected).merge(internal).with_state(state)
}
