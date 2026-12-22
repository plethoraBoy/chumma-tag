use std::net::SocketAddr;
use std::sync::Arc;

use chummatag_authentication::TokenService;
use chummatag_config::Settings;
use chummatag_notification::{
    fcm::FcmPushSender, outbox, router, AppState, LogPushSender, PushSender,
};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let settings = Settings::load()?;
    chummatag_observability::init("notification-service", &settings.log_level);
    let port = settings.port("notification-service", 8087);
    let migration_pool = chummatag_database::connect(&settings).await?;
    chummatag_database::run_all_migrations(&migration_pool).await?;
    drop(migration_pool);
    // Serve from this service's own least-privilege role when configured.
    let pool = chummatag_database::connect_service(&settings, "notification").await?;
    let tokens = TokenService::from_settings(&settings)?;
    let push: Arc<dyn PushSender> = match settings.fcm_mode.as_str() {
        "log" => Arc::new(LogPushSender),
        "fcm" | "http" => {
            let path = settings.fcm_credentials_path.as_deref().ok_or_else(|| {
                anyhow::anyhow!(
                    "FCM_MODE={} requires FCM_CREDENTIALS_PATH",
                    settings.fcm_mode
                )
            })?;
            Arc::new(FcmPushSender::from_credentials_path(path)?)
        }
        other => anyhow::bail!("unknown FCM_MODE={other} (expected 'log' or 'fcm')"),
    };
    let state = AppState {
        pool: pool.clone(),
        settings: Arc::new(settings),
        tokens,
        push,
    };
    let app = router(state.clone()).merge(chummatag_observability::health_router(pool));
    outbox::spawn_worker(state);
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    chummatag_observability::serve("notification-service", addr, app).await
}
