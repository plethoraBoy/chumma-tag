use std::net::SocketAddr;

use chummatag_config::Settings;
use chummatag_gateway::{router, state_from_env};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let settings = Settings::load()?;
    chummatag_observability::init("api-gateway", &settings.log_level);
    let port = settings.port("api-gateway", 18080);
    let state = state_from_env();
    let app = router(state);
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    chummatag_observability::serve("api-gateway", addr, app).await
}
