use std::net::SocketAddr;
use std::sync::Arc;

use chummatag_authentication::TokenService;
use chummatag_config::Settings;
use chummatag_matching::{outbox, router, AppState};
use chummatag_platform_adapters::{
    ChatOpener, DiscoveryLookup, HttpChatOpener, HttpDiscoveryLookup, HttpNotifier,
    HttpProfileLookup, HttpSocialEvents, Notifier, ProfileLookup, SocialEvents,
};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let settings = Settings::load()?;
    chummatag_observability::init("matching-service", &settings.log_level);
    let port = settings.port("matching-service", 8084);
    let migration_pool = chummatag_database::connect(&settings).await?;
    chummatag_database::run_all_migrations(&migration_pool).await?;
    drop(migration_pool);
    // Serve from this service's own least-privilege role when configured.
    let pool = chummatag_database::connect_service(&settings, "matching").await?;
    let tokens = TokenService::from_settings(&settings)?;

    let token = settings
        .internal_credential("matching-service")
        .ok_or_else(|| {
            anyhow::anyhow!("INTERNAL_CREDENTIAL_MATCHING_SERVICE is required in production")
        })?
        .to_string();
    let discovery: Option<Arc<dyn DiscoveryLookup>> =
        HttpDiscoveryLookup::from_env(&token).map(|c| Arc::new(c) as Arc<dyn DiscoveryLookup>);
    let profiles: Option<Arc<dyn ProfileLookup>> =
        HttpProfileLookup::from_env(&token).map(|c| Arc::new(c) as Arc<dyn ProfileLookup>);
    let notifier: Option<Arc<dyn Notifier>> =
        HttpNotifier::from_env(&token).map(|c| Arc::new(c) as Arc<dyn Notifier>);
    let chat: Option<Arc<dyn ChatOpener>> =
        HttpChatOpener::from_env(&token).map(|c| Arc::new(c) as Arc<dyn ChatOpener>);
    let social: Option<Arc<dyn SocialEvents>> =
        HttpSocialEvents::from_env(&token).map(|c| Arc::new(c) as Arc<dyn SocialEvents>);

    let state = AppState {
        pool: pool.clone(),
        settings: Arc::new(settings),
        tokens,
        discovery,
        profiles,
        notifier,
        chat,
        social,
    };
    let app = router(state.clone()).merge(chummatag_observability::health_router(pool));
    outbox::spawn_worker(state);
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    chummatag_observability::serve("matching-service", addr, app).await
}
