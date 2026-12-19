use std::net::SocketAddr;
use std::sync::Arc;

use chummatag_admin::backend::{
    HttpIdentityAdmin, HttpModerationApi, IdentityAdmin, ModerationApi,
};
use chummatag_admin::{bootstrap, AppState};
use chummatag_config::Settings;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let settings = Settings::load()?;
    chummatag_observability::init("admin-service", &settings.log_level);
    let port = settings.port("admin-service", 8088);
    let migration_pool = chummatag_database::connect(&settings).await?;
    chummatag_database::run_all_migrations(&migration_pool).await?;
    drop(migration_pool);
    // Serve from this service's own least-privilege role when configured.
    let pool = chummatag_database::connect_service(&settings, "admin").await?;
    bootstrap::ensure_bootstrap_admin(&pool, &settings).await?;

    let token = settings.internal_service_token.clone();
    let moderation: Option<Arc<dyn ModerationApi>> =
        HttpModerationApi::from_env(&token).map(|api| Arc::new(api) as Arc<dyn ModerationApi>);
    let identity: Option<Arc<dyn IdentityAdmin>> =
        HttpIdentityAdmin::from_env(&token).map(|api| Arc::new(api) as Arc<dyn IdentityAdmin>);

    let state = AppState {
        pool: pool.clone(),
        settings: Arc::new(settings),
        moderation,
        identity,
    };
    let app = chummatag_admin::router(state).merge(chummatag_observability::health_router(pool));
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    chummatag_observability::serve("admin-service", addr, app).await
}
