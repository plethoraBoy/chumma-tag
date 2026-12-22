use std::net::SocketAddr;
use std::sync::Arc;

use chummatag_admin::backend::{
    HttpIdentityAdmin, HttpModerationApi, IdentityAdmin, ModerationApi,
};
use chummatag_admin::{bootstrap, recovery, AppState};
use chummatag_config::Settings;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if let Some(parsed) = recovery::parse_reset_args(&args) {
        let (email, confirmed) = parsed.map_err(anyhow::Error::msg)?;
        if !confirmed {
            anyhow::bail!("resetting MFA revokes that admin's sessions; re-run with --yes");
        }
        let settings = Settings::load()?;
        let pool = chummatag_database::connect(&settings).await?;
        let reset = recovery::reset_admin_mfa(&pool, &email).await?;
        // Printed once on stdout: enroll this secret in the authenticator now.
        println!("MFA reset for {}", reset.email);
        println!("New secret (base32): {}", reset.secret);
        println!(
            "otpauth://totp/ChummaTag:{}?secret={}&issuer=ChummaTag",
            reset.email, reset.secret
        );
        println!("Sessions revoked: {}", reset.sessions_revoked);
        return Ok(());
    }
    let settings = Settings::load()?;
    chummatag_observability::init("admin-service", &settings.log_level);
    let port = settings.port("admin-service", 8088);
    let migration_pool = chummatag_database::connect(&settings).await?;
    chummatag_database::run_all_migrations(&migration_pool).await?;
    drop(migration_pool);
    // Serve from this service's own least-privilege role when configured.
    let pool = chummatag_database::connect_service(&settings, "admin").await?;
    bootstrap::ensure_bootstrap_admin(&pool, &settings).await?;

    let token = settings
        .internal_credential("admin-service")
        .ok_or_else(|| {
            anyhow::anyhow!("INTERNAL_CREDENTIAL_ADMIN_SERVICE is required in production")
        })?
        .to_string();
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
