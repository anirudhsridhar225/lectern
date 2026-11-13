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
    /// More changes are waiting: sync again from `cursor` (with no new changes).
    #[serde(default)]
    pub more: bool,
}

// ---- Auth ----------------------------------------------------------------
//
// The app is an OAuth 2.0 public client (authorization code + PKCE, RFC 8252).
// It opens `{server}/oauth/authorize` in the system browser, receives a code on
// its redirect URI, and exchanges it at `POST /oauth/token` (form-encoded).

/// The only OAuth client the server accepts.
pub const CLIENT_ID: &str = "lectern";
/// Redirect URI used by the mobile apps (custom URL scheme).
pub const MOBILE_REDIRECT_URI: &str = "lectern://auth/callback";
/// Path of the desktop loopback redirect: `http://127.0.0.1:{port}/callback`.
pub const LOOPBACK_REDIRECT_PATH: &str = "/callback";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    pub token_type: String,
    /// Seconds until `access_token` expires.
    pub expires_in: i64,
    pub refresh_token: String,
    pub user: Me,
}

/// OAuth error body (`{"error": "invalid_grant", ...}`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OAuthError {
    pub error: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Me {
    pub id: String,
    pub email: Option<String>,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionInfo {
    pub id: String,
    pub device_name: String,
    /// ms since epoch
    pub created_at: i64,
    pub last_used_at: i64,
    /// True for the session making the request.
    pub current: bool,
}
