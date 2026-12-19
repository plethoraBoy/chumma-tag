use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use chummatag_authentication::TokenService;
use chummatag_config::Settings;
use chummatag_profile::{router, AppState};
use tower_http::services::ServeDir;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let settings = Settings::load()?;
    chummatag_observability::init("profile-service", &settings.log_level);
    let port = settings.port("profile-service", 8082);
    let uploads = settings.uploads_dir.clone();
    let migration_pool = chummatag_database::connect(&settings).await?;
    chummatag_database::run_all_migrations(&migration_pool).await?;
    drop(migration_pool);
    // Serve from this service's own least-privilege role when configured.
    let pool = chummatag_database::connect_service(&settings, "profile").await?;
    let tokens = TokenService::from_settings(&settings)?;
    let app = router(AppState {
        pool: pool.clone(),
        settings: Arc::new(settings),
        tokens,
    })
    .merge(chummatag_observability::health_router(pool))
    .nest_service("/media", ServeDir::new(uploads));
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    chummatag_observability::serve("profile-service", addr, app).await
}
