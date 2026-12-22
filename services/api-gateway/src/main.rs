use std::net::SocketAddr;

use chummatag_config::Settings;
use chummatag_gateway::{router, state_from_env};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let settings = Settings::load()?;
    chummatag_observability::init("api-gateway", &settings.log_level);
    let port = settings.port("api-gateway", 18080);
    let mut state = state_from_env();
    // A shared store makes the limits hold across instances; without one (or
    // if it is down at boot) each instance enforces them on its own.
    if let Some(url) = std::env::var("REDIS_URL")
        .ok()
        .filter(|url| !url.is_empty())
    {
        match chummatag_gateway::RedisLimiter::connect(&url).await {
            Ok(limiter) => state = state.with_shared_rate_store(&limiter),
            Err(err) => tracing::warn!(
                error = %err,
                "REDIS_URL is set but unreachable; rate limits stay per instance"
            ),
        }
    }
    let app = router(state);
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    chummatag_observability::serve("api-gateway", addr, app).await
}
