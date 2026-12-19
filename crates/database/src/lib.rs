//! PostgreSQL access for ChummaTag.
//!
//! One database, logically separated schemas: each service owns a schema and
//! its own migration history table, so services stay independently deployable
//! without crossing into each other's tables.

use chummatag_config::Settings;
use sqlx::postgres::{PgPool, PgPoolOptions};

pub mod migration;
pub mod safety;
pub mod seed;

pub async fn connect(settings: &Settings) -> anyhow::Result<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(settings.database_max_connections)
        .acquire_timeout(std::time::Duration::from_secs(10))
        .connect(&settings.database_url)
        .await?;
    Ok(pool)
}

/// The pool a service should serve requests from: its own least-privilege
/// role when `{SERVICE}_DATABASE_URL` is configured, else the shared URL.
///
/// Migrations must still run on [`connect`]'s owner pool; this pool only needs
/// the privileges granted to the service's role (see
/// `infrastructure/docker/postgres/init/01-roles.sql`).
pub async fn connect_service(settings: &Settings, service: &str) -> anyhow::Result<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(settings.database_max_connections)
        .acquire_timeout(std::time::Duration::from_secs(10))
        .connect(&settings.database_url_for(service))
        .await?;
    Ok(pool)
}

/// Run every service's migrations in dependency order. Services call this on
/// startup in development; production deploys run `run-migrations` explicitly.
pub async fn run_all_migrations(pool: &PgPool) -> anyhow::Result<()> {
    for service in migration::SERVICES {
        migration::run(pool, service).await?;
    }
    Ok(())
}
