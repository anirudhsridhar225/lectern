use std::{path::PathBuf, sync::Mutex};

use rusqlite::Connection;

pub struct AppState {
    pub db: Mutex<Connection>,
    pub device_id: String,
    pub books_dir: PathBuf,
    pub http: reqwest::Client,
    pub sync_lock: tokio::sync::Mutex<()>,
    pub auth: tokio::sync::Mutex<crate::auth::AuthState>,
}

impl AppState {
    pub fn db(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }
}
