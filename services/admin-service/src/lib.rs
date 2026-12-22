//! Admin service: a server-rendered moderation console with TOTP login,
//! role-based access control and a full audit trail.

pub mod backend;
pub mod bootstrap;
pub mod handlers;
pub mod html;
pub mod recovery;
pub mod session;

use std::sync::Arc;

use axum::middleware;
use axum::routing::{get, post};
use axum::Router;
use chummatag_config::Settings;
use sqlx::postgres::PgPool;

use backend::{IdentityAdmin, ModerationApi};

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub settings: Arc<Settings>,
    pub moderation: Option<Arc<dyn ModerationApi>>,
    pub identity: Option<Arc<dyn IdentityAdmin>>,
}

pub fn router(state: AppState) -> Router {
    let public = Router::new().route(
        "/admin/login",
        get(handlers::login_page).post(handlers::login),
    );

    let protected = Router::new()
        .route("/admin", get(handlers::dashboard))
        .route("/admin/logout", post(handlers::logout))
        .route("/admin/reports", get(handlers::reports))
        .route("/admin/reports/{id}", get(handlers::report_detail))
        .route(
            "/admin/reports/{id}/resolve",
            post(handlers::resolve_report),
        )
        .route("/admin/evidence/{id}", get(handlers::evidence))
        .route("/admin/appeals", get(handlers::appeals))
        .route(
            "/admin/appeals/{id}/resolve",
            post(handlers::resolve_appeal),
        )
        .route("/admin/users/{id}", get(handlers::user_detail))
        .route(
            "/admin/users/{id}/restrictions",
            post(handlers::create_restriction),
        )
        .route(
            "/admin/users/{id}/status",
            post(handlers::set_account_status),
        )
        .route("/admin/audit", get(handlers::audit_log))
        .route("/admin/accounts", get(handlers::accounts))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            session::require_admin,
        ));

    public.merge(protected).with_state(state)
}
