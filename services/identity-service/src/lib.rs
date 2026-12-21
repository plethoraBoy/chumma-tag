//! Identity service: OTP signup/login, sessions, refresh-token rotation,
//! adult eligibility and account deletion.

pub mod handlers;

pub use handlers::spawn_deletion_worker;

use std::sync::Arc;

use axum::middleware;
use axum::routing::{delete, get, post};
use axum::Router;
use chummatag_authentication::{require_auth, TokenService};
use chummatag_config::{Settings, SmsProvider};
use chummatag_platform_adapters::{LogSms, SmsSender, TwilioSms};
use sqlx::postgres::PgPool;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub settings: Arc<Settings>,
    pub tokens: TokenService,
    pub sms: Arc<dyn SmsSender>,
}

/// Build the configured SMS provider. Production validation guarantees real
/// provider credentials before this is called.
pub fn sms_from_settings(settings: &Settings) -> anyhow::Result<Arc<dyn SmsSender>> {
    match settings.sms_provider {
        SmsProvider::Log => Ok(Arc::new(LogSms)),
        SmsProvider::Twilio => {
            let sid = settings
                .twilio_account_sid
                .clone()
                .ok_or_else(|| anyhow::anyhow!("TWILIO_ACCOUNT_SID is required"))?;
            let token = settings
                .twilio_auth_token
                .clone()
                .ok_or_else(|| anyhow::anyhow!("TWILIO_AUTH_TOKEN is required"))?;
            let from = settings
                .twilio_from_number
                .clone()
                .ok_or_else(|| anyhow::anyhow!("TWILIO_FROM_NUMBER is required"))?;
            Ok(Arc::new(TwilioSms::new(sid, token, from)))
        }
    }
}

pub fn router(state: AppState) -> Router {
    let auth_state = (state.tokens.clone(), state.pool.clone());

    let public = Router::new()
        .route("/v1/auth/otp/request", post(handlers::request_otp))
        .route("/v1/auth/otp/verify", post(handlers::verify_otp))
        .route("/v1/auth/refresh", post(handlers::refresh))
        // Deletion status is reachable after the session was revoked: the
        // one-time status token authorizes it.
        .route("/v1/auth/deletion/{job_id}", get(handlers::deletion_status));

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
