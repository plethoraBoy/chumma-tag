//! Helpers shared by integration tests.
//!
//! Tests use a real PostgreSQL database (never mocks for core database
//! behaviour). Each test database is created from scratch and dropped on
//! teardown, so tests can run in parallel.

use chummatag_database::migration;
use sqlx::postgres::{PgPool, PgPoolOptions};
use sqlx::Connection;

fn admin_url() -> String {
    std::env::var("TEST_DATABASE_URL").unwrap_or_else(|_| {
        "postgres://chummatag:chummatag_dev_password@localhost:5432/chummatag".to_string()
    })
}

/// A disposable database for one test.
pub struct TestDb {
    pub pool: PgPool,
    pub name: String,
}

impl TestDb {
    /// Create a fresh database and run every migration.
    pub async fn create() -> anyhow::Result<Self> {
        let name = format!("chummatag_test_{}", uuid::Uuid::new_v4().simple());
        let base = admin_url();
        let mut admin = sqlx::PgConnection::connect(&base).await?;
        sqlx::query(&format!("CREATE DATABASE {name}"))
            .execute(&mut admin)
            .await?;
        drop(admin);

        let url = url_with_database(&base, &name);
        let pool = PgPoolOptions::new()
            .max_connections(8)
            .connect(&url)
            .await?;
        for service in migration::SERVICES {
            migration::run(&pool, service).await?;
        }
        Ok(Self { pool, name })
    }

    pub async fn drop(self) -> anyhow::Result<()> {
        self.pool.close().await;
        let base = admin_url();
        let mut admin = sqlx::PgConnection::connect(&base).await?;
        sqlx::query(&format!(
            "DROP DATABASE IF EXISTS {} WITH (FORCE)",
            self.name
        ))
        .execute(&mut admin)
        .await?;
        Ok(())
    }
}

fn url_with_database(base: &str, db: &str) -> String {
    // postgres://user:pass@host:port/original -> replace final path segment
    match base.rfind('/') {
        Some(idx) => format!("{}/{}", &base[..idx], db),
        None => base.to_string(),
    }
}

/// Skip a test when no local PostgreSQL is reachable, printing why. CI always
/// provides one; a developer's machine may not.
pub async fn db_available() -> bool {
    match sqlx::PgConnection::connect(&admin_url()).await {
        Ok(mut conn) => {
            let _ = sqlx::query("SELECT 1").execute(&mut conn).await;
            true
        }
        Err(err) => {
            eprintln!("skipping database test: PostgreSQL unavailable ({err})");
            false
        }
    }
}
