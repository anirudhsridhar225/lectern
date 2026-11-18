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
/// A paired device (P2P only). Synced so that pairing one device propagates to all of them.
pub const KIND_PEER: &str = "peer";

/// Record kinds the user can switch on or off per device ("sync categories").
/// `peer` is not among them: the device list always syncs.
pub const USER_KINDS: [&str; 4] = [KIND_FEED, KIND_ARTICLE_STATE, KIND_BOOK, KIND_BOOK_PROGRESS];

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

// ---- P2P (iroh) -----------------------------------------------------------
//
// Each request is one QUIC bi-stream: the client writes a JSON message and finishes
// the stream; the server answers with one JSON message and finishes.
pub mod p2p {
    use super::Record;
    use serde::{Deserialize, Serialize};

    /// Record sync between paired devices. Only peers in the `peers` table may connect.
    pub const ALPN_SYNC: &[u8] = b"lectern/sync/1";
    /// Pairing with a one-time invite. Open to anyone who holds a valid invite token.
    pub const ALPN_PAIR: &[u8] = b"lectern/pair/1";
    /// Book files by sha256. Only paired peers; only books the server side shares.
    pub const ALPN_BLOB: &[u8] = b"lectern/blob/1";
    /// Largest book file either side transfers.
    pub const MAX_BLOB: u64 = 2 * 1024 * 1024 * 1024;
    /// Prefix of a pairing ticket string (`lectern1:<base64url JSON Ticket>`).
    pub const TICKET_PREFIX: &str = "lectern1:";
    /// Largest message either side accepts.
    pub const MAX_MESSAGE: usize = 32 * 1024 * 1024;

    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct Ticket {
        /// The inviting device's `EndpointAddr`, as JSON (id plus any known addresses).
        pub addr: serde_json::Value,
        /// One-time token. Expires after a few minutes.
        pub token: String,
        /// The inviting device's name, shown while pairing.
        pub name: String,
    }

    #[derive(Debug, Serialize, Deserialize)]
    pub struct PairRequest {
        pub token: String,
        pub name: String,
        /// The joining device's `EndpointAddr`, as JSON.
        pub addr: serde_json::Value,
    }

    #[derive(Debug, Serialize, Deserialize)]
    pub enum PairResponse {
        Ok { name: String },
        Rejected { reason: String },
    }

    /// Pairing on the local network by comparing a 6-digit code shown on both screens
    /// (no ticket). Open only while the host device has "Pair a device" open.
    pub const ALPN_PAIR_CODE: &[u8] = b"lectern/pair-code/1";
    /// mDNS user data a device publishes while it accepts code pairing, followed by its name.
    pub const PAIRING_USER_DATA_PREFIX: &str = "lectern-pair:";

    /// `lectern/pair-code/1` messages, length-prefixed JSON on one bi-stream opened by the
    /// joiner. Order: `Join` → `Hello` (or `Refused`) → `Nonce` → `Reveal`, then each side
    /// sends one `Decision` once its user has compared the codes.
    ///
    /// The host commits to its nonce before it sees the joiner's, so a device in the
    /// middle can't steer both codes to match: it gets a one-in-a-million guess.
    #[derive(Debug, Serialize, Deserialize)]
    pub enum CodePairMsg {
        /// Joiner → host: its name and `EndpointAddr` (as JSON).
        Join { name: String, addr: serde_json::Value },
        /// Host → joiner: its name and sha256 of its nonce (hex).
        Hello { name: String, commit: String },
        /// Host → joiner: not accepting pairing right now.
        Refused { reason: String },
        /// Joiner → host: its nonce (hex).
        Nonce { nonce: String },
        /// Host → joiner: the nonce it committed to (hex).
        Reveal { nonce: String },
        /// Either way: whether this side's user confirmed that the codes match.
        Decision { accept: bool },
    }

    #[derive(Debug, Serialize, Deserialize)]
    pub enum SyncRequest {
        /// Send me records you changed after `since` (your changelog seq), limited to `kinds`.
        Pull { since: i64, kinds: Vec<String>, limit: u32 },
        /// I have new changes: pull from me soon. No response body beyond `Ack`.
        Poke,
    }

    /// `lectern/blob/1` request: the client writes this as JSON and finishes its side.
    /// The server answers with a u32 big-endian length, a JSON `BlobHeader`, and then
    /// (for `Ok`, unless `head`) the raw file bytes from `offset` to the end.
    #[derive(Debug, Serialize, Deserialize)]
    pub struct BlobRequest {
        /// sha256 of the file, lowercase hex (the book id).
        pub id: String,
        /// Resume from this byte.
        pub offset: u64,
        /// Only report whether the file is here, and its size.
        #[serde(default)]
        pub head: bool,
    }

    #[derive(Debug, Serialize, Deserialize)]
    pub enum BlobHeader {
        Ok { size: u64 },
        NotFound,
    }

    /// True for a well-formed book id (64 lowercase hex chars). Ids become file names,
    /// so anything else is refused before it gets near the filesystem.
    pub fn valid_blob_id(id: &str) -> bool {
        id.len() == 64 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }

    #[derive(Debug, Serialize, Deserialize)]
    pub enum SyncResponse {
        Records {
            records: Vec<Record>,
            /// Resume from here next time.
            cursor: i64,
            more: bool,
        },
        Ack,
    }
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
