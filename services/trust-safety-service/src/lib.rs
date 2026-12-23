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
use chummatag_authentication::{require_auth, with_internal_scope, InternalAuth, TokenService};
use chummatag_config::Settings;
use chummatag_platform_adapters::{ConversationLookup, MatchCloser};
use sqlx::postgres::PgPool;

/// Scopes granted on this service's internal routes.
pub mod scopes {
    pub const BLOCK_READ: &str = "trust:block:read";
    pub const MODERATION: &str = "trust:moderation";
    pub const EVIDENCE_READ: &str = "trust:evidence:read";
    pub const PURGE: &str = "trust:purge";
}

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
            post(handlers::submit_evidence)
                // 10 MB of evidence is ~13.4 MB once base64-encoded in JSON.
                .layer(axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024)),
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

    let internal_auth = InternalAuth::from_settings(
        &state.settings,
        &[
            (
                "admin-service",
                &[scopes::MODERATION, scopes::EVIDENCE_READ],
            ),
            ("identity-service", &[scopes::PURGE]),
            // No caller consumes block checks over HTTP yet; matching and
            // chat enforce blocks through their own data paths.
        ],
    );
    let internal = with_internal_scope(
        Router::new().route(
            "/internal/blocks/{a}/{b}",
            get(handlers::internal_block_check),
        ),
        &internal_auth,
        scopes::BLOCK_READ,
    )
    .merge(with_internal_scope(
        Router::new()
            .route("/internal/reports", get(handlers::internal_list_reports))
            .route("/internal/reports/{id}", get(handlers::internal_get_report))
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
            ),
        &internal_auth,
        scopes::MODERATION,
    ))
    .merge(with_internal_scope(
        Router::new()
            .route(
                "/internal/reports/{id}/evidence",
                get(handlers::internal_report_evidence),
            )
            .route(
                "/internal/evidence/{id}",
                get(handlers::internal_evidence_content),
            ),
        &internal_auth,
        scopes::EVIDENCE_READ,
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
