use std::net::SocketAddr;
use std::sync::Arc;

use chummatag_authentication::TokenService;
use chummatag_config::Settings;
use chummatag_platform_adapters::{
    ConversationLookup, HttpConversationLookup, HttpMatchCloser, MatchCloser,
};
use chummatag_trust_safety::{router, AppState};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let settings = Settings::load()?;
    chummatag_observability::init("trust-safety-service", &settings.log_level);
    let port = settings.port("trust-safety-service", 8086);
    let migration_pool = chummatag_database::connect(&settings).await?;
    chummatag_database::run_all_migrations(&migration_pool).await?;
    drop(migration_pool);
    // Serve from this service's own least-privilege role when configured.
    let pool = chummatag_database::connect_service(&settings, "trust_safety").await?;
    let tokens = TokenService::from_settings(&settings)?;
    let internal = settings
        .internal_credential("trust-safety-service")
        .ok_or_else(|| {
            anyhow::anyhow!("INTERNAL_CREDENTIAL_TRUST_SAFETY_SERVICE is required in production")
        })?;
    let matches: Option<Arc<dyn MatchCloser>> =
        HttpMatchCloser::from_env(internal).map(|c| Arc::new(c) as Arc<dyn MatchCloser>);
    let conversations: Option<Arc<dyn ConversationLookup>> =
        HttpConversationLookup::from_env(internal)
            .map(|c| Arc::new(c) as Arc<dyn ConversationLookup>);
    let state = AppState {
        pool: pool.clone(),
        settings: Arc::new(settings),
        tokens,
        matches,
        conversations,
    };
    let app = router(state).merge(chummatag_observability::health_router(pool));
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    chummatag_observability::serve("trust-safety-service", addr, app).await
}
