use std::net::SocketAddr;
use std::sync::Arc;

use chummatag_authentication::TokenService;
use chummatag_config::Settings;
use chummatag_notification::{outbox, router, AppState, LogPushSender, PushSender};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let settings = Settings::load()?;
    chummatag_observability::init("notification-service", &settings.log_level);
    if settings.fcm_mode != "log" {
        // No real push provider is wired in this build. Failing fast beats
        // silently dropping notifications in production.
        anyhow::bail!(
            "FCM_MODE={} is not supported by this build; only 'log' is implemented (see docs/KNOWN_LIMITATIONS.md)",
            settings.fcm_mode
        );
    }
    let port = settings.port("notification-service", 8087);
    let migration_pool = chummatag_database::connect(&settings).await?;
    chummatag_database::run_all_migrations(&migration_pool).await?;
    drop(migration_pool);
    // Serve from this service's own least-privilege role when configured.
    let pool = chummatag_database::connect_service(&settings, "notification").await?;
    let tokens = TokenService::from_settings(&settings)?;
    let push: Arc<dyn PushSender> = Arc::new(LogPushSender);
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
