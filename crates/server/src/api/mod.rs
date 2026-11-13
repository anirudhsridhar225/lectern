//! JSON API used by the app (`/v1/*`), authenticated with access tokens.
pub mod account;
pub mod blobs;
pub mod sync;

use axum::{
    routing::{delete, get, post},
    Router,
};

use crate::app::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/sync", post(sync::sync))
        .route("/blobs/{sha}", get(blobs::get).head(blobs::head).put(blobs::put))
        .route("/me", get(account::me))
        .route("/sessions", get(account::sessions))
        .route("/sessions/{id}", delete(account::revoke_session))
}
