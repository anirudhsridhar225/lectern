//! Wire types shared by the Lectern app and the sync server.
//!
//! Sync model: every syncable entity is a `Record` identified by `(kind, id)`.
//! Conflicts are resolved last-writer-wins on `updated_at` (ms since epoch),
//! ties broken by `device_id` so every replica converges to the same value.
use serde::{Deserialize, Serialize};

pub const KIND_FEED: &str = "feed";
pub const KIND_ARTICLE_STATE: &str = "article_state";
pub const KIND_BOOK: &str = "book";
pub const KIND_BOOK_PROGRESS: &str = "book_progress";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Record {
    pub kind: String,
    pub id: String,
    pub updated_at: i64,
    pub device_id: String,
    pub deleted: bool,
    /// Kind-specific JSON payload (ignored when `deleted`).
    pub data: serde_json::Value,
}

impl Record {
    /// True if `self` should replace `other` under LWW.
    pub fn wins_over(&self, other_updated_at: i64, other_device: &str) -> bool {
        (self.updated_at, self.device_id.as_str()) > (other_updated_at, other_device)
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SyncRequest {
    /// Server cursor returned by the previous sync (0 on first sync).
    pub since: i64,
    pub changes: Vec<Record>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SyncResponse {
    pub cursor: i64,
    /// Every record changed on the server after `since` (may echo records the
    /// client just pushed; applying them again is a no-op under LWW).
    pub changes: Vec<Record>,
}
