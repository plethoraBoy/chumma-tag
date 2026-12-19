//! Per-schema migration runners.
//!
//! `sqlx::migrate!` embeds each service's SQL at compile time. Because every
//! service runs its migrator on a connection with its own `search_path`, the
//! `_sqlx_migrations` bookkeeping table lives inside the service's schema and
//! version numbers never collide across services.
//!
//! Note: the macro embeds its file list and contents when the crate compiles.
//! After adding or changing a migration file, force a rebuild
//! (`cargo clean -p chummatag-database`) so it is embedded.

use sqlx::postgres::PgPool;
use sqlx::Executor;

pub const SERVICES: &[&str] = &[
    "identity",
    "profiles",
    "discovery",
    "matching",
    "messaging",
    "trust_safety",
    "notifications",
    "platform",
];

static IDENTITY: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations/identity");
static PROFILES: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations/profiles");
static DISCOVERY: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations/discovery");
static MATCHING: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations/matching");
static MESSAGING: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations/messaging");
static TRUST_SAFETY: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations/trust_safety");
static NOTIFICATIONS: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations/notifications");
static PLATFORM: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations/platform");

fn migrator(service: &str) -> anyhow::Result<&'static sqlx::migrate::Migrator> {
    Ok(match service {
        "identity" => &IDENTITY,
        "profiles" => &PROFILES,
        "discovery" => &DISCOVERY,
        "matching" => &MATCHING,
        "messaging" => &MESSAGING,
        "trust_safety" => &TRUST_SAFETY,
        "notifications" => &NOTIFICATIONS,
        "platform" => &PLATFORM,
        other => anyhow::bail!("unknown service schema {other}"),
    })
}

pub async fn run(pool: &PgPool, service: &str) -> anyhow::Result<()> {
    let migrator = migrator(service)?;
    let schema = service;
    let mut conn = pool.acquire().await?;
    // The schema must exist before the migrator creates its bookkeeping table.
    conn.execute(format!("CREATE SCHEMA IF NOT EXISTS {schema}").as_str())
        .await?;
    conn.execute(format!("SET search_path TO {schema}").as_str())
        .await?;
    let result = migrator.run(&mut *conn).await;
    // Never leak this connection's search_path back into the pool.
    let reset = conn.execute("SET search_path TO public").await;
    result?;
    reset?;
    Ok(())
}
