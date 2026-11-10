//! Lectern server: multi-user accounts (email + password, passkeys, Google,
//! Apple), an OAuth 2.0 authorization server for the app, record sync and
//! book-file storage. Configuration: see `config.rs` and docs/building.md.
pub mod api;
pub mod app;
pub mod auth;
pub mod config;
pub mod db;
pub mod error;
pub mod mail;
pub mod util;
pub mod web;

use std::time::Duration;

pub async fn run() -> anyhow::Result<()> {
    let cfg = config::Config::from_env()?;
    std::fs::create_dir_all(&cfg.blob_dir)?;
    let pool = db::connect(&cfg.database_url).await?;
    let mailer = mail::Mailer::from_config(cfg.smtp.as_ref())?;
    let state = app::AppState::new(cfg, pool.clone(), mailer)?;

    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(3600));
        loop {
            tick.tick().await;
            if let Err(e) = db::cleanup(&pool).await {
                tracing::warn!("cleanup failed: {e}");
            }
        }
    });

    app::serve(state).await
}
