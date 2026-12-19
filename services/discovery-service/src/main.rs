use std::net::SocketAddr;
use std::sync::Arc;

use chummatag_authentication::TokenService;
use chummatag_config::Settings;
use chummatag_discovery::{handlers, router, AppState};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let settings = Settings::load()?;
    chummatag_observability::init("discovery-service", &settings.log_level);
    let port = settings.port("discovery-service", 8083);
    let migration_pool = chummatag_database::connect(&settings).await?;
    chummatag_database::run_all_migrations(&migration_pool).await?;
    drop(migration_pool);
    // Serve from this service's own least-privilege role when configured.
    let pool = chummatag_database::connect_service(&settings, "discovery").await?;
    let tokens = TokenService::from_settings(&settings)?;
    let app = router(AppState {
        pool: pool.clone(),
        settings: Arc::new(settings),
        tokens,
    })
    .merge(chummatag_observability::health_router(pool.clone()));
    handlers::spawn_expiry_worker(pool);
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    chummatag_observability::serve("discovery-service", addr, app).await
}
