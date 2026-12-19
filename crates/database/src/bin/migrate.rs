//! `cargo run -p chummatag-database --bin migrate`
//!
//! Applies every service's migrations (and optional development seeds).
//! Used by `scripts/windows/run-migrations.ps1` and container entrypoints.

use chummatag_config::Settings;
use chummatag_database as db;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    chummatag_observability::init("migrate", "info");
    let settings = Settings::load()?;
    let pool = db::connect(&settings).await?;
    db::run_all_migrations(&pool).await?;
    tracing::info!("all migrations applied");
    if settings.seed_dev_data && !settings.app_env.is_production() {
        db::seed::seed_dev(&pool).await?;
    }
    pool.close().await;
    Ok(())
}
