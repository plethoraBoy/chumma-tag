use std::net::SocketAddr;
use std::sync::Arc;

use chummatag_authentication::TokenService;
use chummatag_config::Settings;
use chummatag_identity::{router, AppState};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let settings = Settings::load()?;
    chummatag_observability::init("identity-service", &settings.log_level);
    let port = settings.port("identity-service", 8081);
    let migration_pool = chummatag_database::connect(&settings).await?;
    chummatag_database::run_all_migrations(&migration_pool).await?;
    drop(migration_pool);
    // Serve from this service's own least-privilege role when configured.
    let pool = chummatag_database::connect_service(&settings, "identity").await?;
    let tokens = TokenService::from_settings(&settings)?;
    let app = router(AppState {
        pool: pool.clone(),
        settings: Arc::new(settings),
        tokens,
    })
    .merge(chummatag_observability::health_router(pool));
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    chummatag_observability::serve("identity-service", addr, app).await
}
