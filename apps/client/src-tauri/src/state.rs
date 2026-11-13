use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use rusqlite::Connection;

pub struct AppState {
    pub db: Arc<Mutex<Connection>>,
    pub device_id: String,
    pub books_dir: PathBuf,
    pub http: reqwest::Client,
    pub sync_lock: tokio::sync::Mutex<()>,
    pub auth: tokio::sync::Mutex<crate::auth::AuthState>,
    /// The P2P node once started (see p2p::commands::ensure_node).
    pub p2p: tokio::sync::Mutex<Option<Arc<crate::p2p::Node>>>,
}

impl AppState {
    pub fn db(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }
}
