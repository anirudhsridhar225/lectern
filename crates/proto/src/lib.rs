//! Wire types Lectern devices exchange when they sync with each other.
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
