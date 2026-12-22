use std::net::SocketAddr;
use std::sync::Arc;

use chummatag_authentication::TokenService;
use chummatag_chat::{router, spawn_pg_listener, AppState, ChatEnvelope};
use chummatag_config::Settings;
use chummatag_platform_adapters::{HttpProfileLookup, ProfileLookup};
use tokio::sync::broadcast;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let settings = Settings::load()?;
    chummatag_observability::init("chat-service", &settings.log_level);
    let port = settings.port("chat-service", 8085);
    let migration_pool = chummatag_database::connect(&settings).await?;
    chummatag_database::run_all_migrations(&migration_pool).await?;
    drop(migration_pool);
    // Serve from this service's own least-privilege role when configured.
    let pool = chummatag_database::connect_service(&settings, "chat").await?;
    let tokens = TokenService::from_settings(&settings)?;
    let internal = settings
        .internal_credential("chat-service")
        .ok_or_else(|| {
            anyhow::anyhow!("INTERNAL_CREDENTIAL_CHAT_SERVICE is required in production")
        })?;
    let profiles: Option<Arc<dyn ProfileLookup>> =
        HttpProfileLookup::from_env(internal).map(|c| Arc::new(c) as Arc<dyn ProfileLookup>);
    let (events, _rx) = broadcast::channel::<ChatEnvelope>(1024);
    let state = AppState {
        pool: pool.clone(),
        settings: Arc::new(settings),
        tokens,
        profiles,
        events: events.clone(),
    };
    spawn_pg_listener(pool.clone(), events).await?;
    let app = router(state).merge(chummatag_observability::health_router(pool));
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    chummatag_observability::serve("chat-service", addr, app).await
}
