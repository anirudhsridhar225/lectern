//! Local-first P2P sync over iroh (see docs/plans/p2p-local-first.md).
//!
//! - `lectern/pair/1`: a device shows a one-time ticket; another device dials it with the
//!   token, and each adds the other as a trusted peer (a synced `peer` record, so
//!   pairing one device propagates to the rest).
//! - `lectern/sync/1`: pull-based. A device asks a peer for changelog entries after its
//!   cursor; the peer answers with records, filtered by selective sync on both sides.
//!   After pulling, a device "pokes" the peer if it has newer changes, so the peer pulls back.
//!
//! - `lectern/pair-code/1`: pairing on the LAN by comparing a 6-digit code on both
//!   screens instead of a ticket (see `code_pair`).
//! - `lectern/blob/1`: book files by sha256, verified and resumable (see `blob`).
mod blob;
mod code_pair;
pub mod commands;
mod store;
#[cfg(test)]
mod tests;

use std::{
    collections::HashMap,
    fmt,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use base64::Engine as _;
pub use blob::{BlobError, FetchStats};
use code_pair::{CodePairHandler, CodePairing};
pub use code_pair::{CodeSession, NearbyDevice, PairEvent};
use iroh::{
    address_lookup::{DnsAddressLookup, PkarrPublisher, PkarrResolver},
    endpoint::{presets, Connection},
    protocol::{AcceptError, ProtocolHandler, Router},
    Endpoint, EndpointAddr, EndpointId, RelayMode,
};
use iroh_mdns_address_lookup::MdnsAddressLookup;
use lectern_proto::p2p::*;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
pub use store::{PeerInfo, Store};
use tokio::sync::Notify;

/// How long a pairing ticket stays valid.
const INVITE_TTL: Duration = Duration::from_secs(10 * 60);
/// Records per pull request.
const PAGE: u32 = 500;

/// Network settings. Both paths are on by default; turning Internet off gives LAN-only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NetConfig {
    /// Find peers on the local network with mDNS.
    pub lan: bool,
    pub internet: Internet,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "url", rename_all = "snake_case")]
pub enum Internet {
    /// n0's public relays and address lookup (end-to-end encrypted, no account).
    Public,
    /// A self-hosted `iroh-relay`.
    Custom(String),
    /// No internet paths: LAN only.
    Off,
}

impl Default for NetConfig {
    fn default() -> Self {
        Self { lan: true, internet: Internet::Public }
    }
}

impl NetConfig {
    pub fn load(db: &rusqlite::Connection) -> anyhow::Result<Self> {
        Ok(crate::db::meta_get(db, "p2p_net")?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default())
    }

    pub fn save(&self, db: &rusqlite::Connection) -> anyhow::Result<()> {
        if let Internet::Custom(url) = &self.internet {
            url.parse::<iroh::RelayUrl>().map_err(|e| anyhow::anyhow!("invalid relay URL: {e}"))?;
        }
        crate::db::meta_set(db, "p2p_net", &serde_json::to_string(self)?)?;
        Ok(())
    }
}

#[derive(Debug, Default, Clone, Serialize)]
pub struct SyncReport {
    /// Records pulled that changed local state.
    pub pulled: usize,
    pub peers_ok: usize,
    pub peers_failed: usize,
    /// Book files downloaded after the round (automatic download policy only).
    #[serde(default)]
    pub downloaded: usize,
}

type Invites = Arc<Mutex<HashMap<String, Instant>>>;

pub struct Node {
    router: Router,
    store: Arc<Store>,
    invites: Invites,
    code: Arc<CodePairing>,
    /// Fired when a peer pokes us; the auto-sync loop pulls soon after.
    wake: Arc<Notify>,
    /// Held for the duration of a sync round (and by cursor resets).
    pub sync_lock: tokio::sync::Mutex<()>,
    downloads: blob::DownloadLocks,
    /// Tests: abort a download once this many bytes are on disk ("kill mid-transfer").
    #[cfg(test)]
    test_stop_after: std::sync::atomic::AtomicU64,
}

impl Node {
    pub async fn spawn(store: Arc<Store>, net: &NetConfig) -> anyhow::Result<Arc<Self>> {
        let mut builder = Endpoint::builder(presets::Minimal).secret_key(store.secret_key()?).alpns(vec![
            ALPN_SYNC.to_vec(),
            ALPN_PAIR.to_vec(),
            ALPN_PAIR_CODE.to_vec(),
            ALPN_BLOB.to_vec(),
        ]);
        builder = match &net.internet {
            Internet::Off => builder.relay_mode(RelayMode::Disabled),
            other => {
                let relay = match other {
                    Internet::Custom(url) => RelayMode::custom([url.parse()?]),
                    _ => RelayMode::Default,
                };
                builder
                    .relay_mode(relay)
                    .address_lookup(PkarrPublisher::n0_dns())
                    .address_lookup(PkarrResolver::n0_dns())
                    .address_lookup(DnsAddressLookup::n0_dns())
            }
        };
        let mdns = if net.lan { Some(MdnsAddressLookup::builder().build(store.secret_key()?.public())?) } else { None };
        if let Some(mdns) = &mdns {
            builder = builder.address_lookup(mdns.clone());
        }
        Self::with_builder(store, builder, mdns).await
    }

    /// `mdns`, if set, must already be one of `builder`'s address lookups; it also feeds
    /// the "Nearby" list for code pairing.
    async fn with_builder(
        store: Arc<Store>,
        builder: iroh::endpoint::Builder,
        mdns: Option<MdnsAddressLookup>,
    ) -> anyhow::Result<Arc<Self>> {
        let endpoint = builder.bind().await?;
        let invites: Invites = Default::default();
        let wake = Arc::new(Notify::new());
        let code = CodePairing::new(endpoint.id(), store.clone(), wake.clone());
        if let Some(mdns) = mdns {
            code.watch(mdns);
        }
        let router = Router::builder(endpoint)
            .accept(ALPN_SYNC, SyncHandler { store: store.clone(), wake: wake.clone() })
            .accept(ALPN_PAIR, PairHandler { store: store.clone(), invites: invites.clone(), wake: wake.clone() })
            .accept(ALPN_PAIR_CODE, CodePairHandler(code.clone()))
            .accept(ALPN_BLOB, blob::BlobHandler { store: store.clone() })
            .spawn();
        Ok(Arc::new(Self {
            router,
            store,
            invites,
            code,
            wake,
            sync_lock: Default::default(),
            downloads: Default::default(),
            #[cfg(test)]
            test_stop_after: std::sync::atomic::AtomicU64::new(u64::MAX),
        }))
    }

    pub fn endpoint(&self) -> &Endpoint {
        self.router.endpoint()
    }

    pub fn id(&self) -> String {
        self.endpoint().id().to_string()
    }

    pub fn store(&self) -> &Arc<Store> {
        &self.store
    }

    pub async fn shutdown(&self) {
        let _ = self.router.shutdown().await;
    }

    /// A one-time pairing ticket (show as QR or text). Valid for 10 minutes.
    pub fn create_invite(&self) -> anyhow::Result<Invite> {
        let token = hex::encode(rand::random::<[u8; 16]>());
        {
            let mut invites = self.invites.lock().unwrap_or_else(|e| e.into_inner());
            invites.retain(|_, at| at.elapsed() < INVITE_TTL);
            invites.insert(token.clone(), Instant::now());
        }
        let addr = compact_addr(self.endpoint().addr());
        let ticket = Ticket { addr: serde_json::to_value(addr)?, token, name: self.store.device_name()? };
        let json = serde_json::to_vec(&ticket)?;
        Ok(Invite {
            ticket: format!("{TICKET_PREFIX}{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(json)),
            expires_at: crate::db::now_ms() + INVITE_TTL.as_millis() as i64,
        })
    }

    /// Join the device that created `ticket`. Returns its name. Syncs once right away.
    pub async fn pair(&self, ticket: &str) -> anyhow::Result<String> {
        let ticket = parse_ticket(ticket)?;
        let addr: EndpointAddr = serde_json::from_value(ticket.addr)?;
        anyhow::ensure!(addr.id != self.endpoint().id(), "That ticket is from this device");
        let conn = self.endpoint().connect(addr.clone(), ALPN_PAIR).await?;
        let req = PairRequest {
            token: ticket.token,
            name: self.store.device_name()?,
            addr: serde_json::to_value(self.endpoint().addr())?,
        };
        let resp: PairResponse = request(&conn, &req).await?;
        conn.close(0u32.into(), b"paired");
        let name = match resp {
            PairResponse::Ok { name } => name,
            PairResponse::Rejected { reason } => anyhow::bail!("Pairing refused: {reason}"),
        };
        let id = addr.id.to_string();
        self.store.add_peer(&id, &name)?;
        self.store.set_peer_addr(&id, &serde_json::to_string(&addr)?)?;
        self.sync_peer(&id).await?;
        Ok(name)
    }

    /// Accept code pairing and advertise it on the LAN (while "Pair a device" is open).
    pub fn set_pairing_open(&self, open: bool) -> anyhow::Result<()> {
        self.code.set_open(self.endpoint(), open)
    }

    /// Devices on this network that have "Pair a device" open.
    pub fn nearby(&self) -> Vec<NearbyDevice> {
        self.code.nearby()
    }

    /// Code-pairing events for both roles (host prompts and results).
    pub fn pair_events(&self) -> tokio::sync::broadcast::Receiver<PairEvent> {
        self.code.subscribe()
    }

    /// Start code pairing with a nearby device. Returns the code to compare; the result
    /// arrives as `PairEvent::Done`, after which this device syncs with the new peer.
    pub async fn pair_nearby(self: &Arc<Self>, node_id: &str) -> anyhow::Result<CodeSession> {
        let node = Arc::downgrade(self);
        self.code
            .join(self.endpoint(), node_id, move |id| async move {
                if let Some(node) = node.upgrade() {
                    let _ = node.sync_peer(&id).await;
                }
            })
            .await
    }

    /// The local user's verdict on a code-pairing session. False if it's no longer waiting.
    pub fn decide_pairing(&self, session: u64, accept: bool) -> bool {
        self.code.decide(session, accept)
    }

    async fn connect_peer(&self, node_id: &str) -> anyhow::Result<Connection> {
        let id: EndpointId = node_id.parse()?;
        let addr = match self.store.peer_addr(node_id)? {
            Some(json) => serde_json::from_str::<EndpointAddr>(&json).unwrap_or_else(|_| EndpointAddr::new(id)),
            None => EndpointAddr::new(id),
        };
        Ok(self.endpoint().connect(addr, ALPN_SYNC).await?)
    }

    /// Pull everything new from one peer, then poke it if we have changes it hasn't heard about.
    pub async fn sync_peer(&self, node_id: &str) -> anyhow::Result<usize> {
        let result = self.sync_peer_inner(node_id).await;
        self.store.record_attempt(node_id, result.as_ref().err().map(|e| format!("{e:#}")).as_deref())?;
        result
    }

    async fn sync_peer_inner(&self, node_id: &str) -> anyhow::Result<usize> {
        let conn = tokio::time::timeout(Duration::from_secs(20), self.connect_peer(node_id))
            .await
            .map_err(|_| anyhow::anyhow!("timed out connecting"))??;
        let mut changed = 0;
        loop {
            let req = SyncRequest::Pull {
                since: self.store.cursor(node_id)?,
                kinds: self.store.enabled_kinds()?,
                limit: PAGE,
            };
            let SyncResponse::Records { records, cursor, more } = request(&conn, &req).await? else {
                anyhow::bail!("unexpected response to pull");
            };
            changed += self.store.apply_page(node_id, &store::Page { records, cursor, more })?;
            if !more {
                break;
            }
        }
        let seq = self.store.max_seq()?;
        if seq > self.store.poked_seq(node_id)? {
            let _: SyncResponse = request(&conn, &SyncRequest::Poke).await?;
            self.store.set_poked_seq(node_id, seq)?;
        }
        if let Some(path) = path_to(self.endpoint(), conn.remote_id()).await {
            self.store.set_peer_path(node_id, path)?;
        }
        conn.close(0u32.into(), b"done");
        Ok(changed)
    }

    /// One round with every paired device. Unreachable peers are recorded, not fatal.
    pub async fn sync_all(&self) -> anyhow::Result<SyncReport> {
        let _guard = self.sync_lock.lock().await;
        let mut report = SyncReport::default();
        for peer in self.store.peers(&self.id())? {
            match self.sync_peer(&peer.node_id).await {
                Ok(n) => {
                    report.pulled += n;
                    report.peers_ok += 1;
                }
                Err(_) => report.peers_failed += 1,
            }
        }
        Ok(report)
    }

    /// Ask for a sync round soon (debounced by the auto-sync loop).
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    /// Sync when poked or woken (debounced), and every `every` regardless. Calls
    /// `on_change` after a round that changed local state.
    pub fn spawn_auto_sync(
        self: &Arc<Self>,
        every: Duration,
        on_change: impl Fn(&SyncReport) + Send + Sync + 'static,
    ) -> tokio::task::JoinHandle<()> {
        let node = Arc::downgrade(self);
        let wake = self.wake.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = wake.notified() => tokio::time::sleep(Duration::from_secs(1)).await,
                    _ = tokio::time::sleep(every) => {}
                }
                let Some(node) = node.upgrade() else { break };
                if node.endpoint().is_closed() {
                    break;
                }
                if let Ok(mut report) = node.sync_all().await {
                    report.downloaded = node.download_missing().await;
                    if report.pulled > 0 || report.downloaded > 0 {
                        on_change(&report);
                    }
                }
            }
        })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Invite {
    pub ticket: String,
    /// ms since epoch.
    pub expires_at: i64,
}

/// Keep tickets short enough for a comfortable QR code: the relay URL plus a handful
/// of addresses another device could plausibly reach (no link-local IPv6).
fn compact_addr(addr: EndpointAddr) -> EndpointAddr {
    use iroh::TransportAddr;
    let mut ips = 0;
    let addrs = addr.addrs.into_iter().filter(|a| match a {
        TransportAddr::Relay(_) => true,
        TransportAddr::Ip(sa) => {
            let keep = match sa.ip() {
                std::net::IpAddr::V6(v6) => (v6.segments()[0] & 0xffc0) != 0xfe80,
                std::net::IpAddr::V4(_) => true,
            };
            ips += keep as usize;
            keep && ips <= 4
        }
        _ => false,
    });
    EndpointAddr::from_parts(addr.id, addrs)
}

/// How a connection to `id` is currently carried: "relay", "lan" (private/loopback
/// address) or "direct" (public address, e.g. hole-punched).
async fn path_to(endpoint: &Endpoint, id: EndpointId) -> Option<&'static str> {
    use iroh::{endpoint::TransportAddrUsage, TransportAddr};
    let info = endpoint.remote_info(id).await?;
    let active: Vec<_> =
        info.addrs().filter(|a| matches!(a.usage(), TransportAddrUsage::Active)).map(|a| a.addr().clone()).collect();
    let ip = active.iter().find_map(|a| match a {
        TransportAddr::Ip(sa) => Some(sa.ip()),
        _ => None,
    });
    Some(match ip {
        Some(std::net::IpAddr::V4(v4)) if v4.is_private() || v4.is_loopback() || v4.is_link_local() => "lan",
        Some(std::net::IpAddr::V6(v6)) if v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00 => "lan",
        Some(std::net::IpAddr::V6(v6)) if (v6.segments()[0] & 0xffc0) == 0xfe80 => "lan",
        Some(_) => "direct",
        None if active.iter().any(|a| a.is_relay()) => "relay",
        None => return None,
    })
}

fn parse_ticket(s: &str) -> anyhow::Result<Ticket> {
    let body = s.trim().strip_prefix(TICKET_PREFIX).ok_or_else(|| anyhow::anyhow!("Not a Lectern pairing ticket"))?;
    let json = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(body)?;
    Ok(serde_json::from_slice(&json)?)
}

/// One request/response on a fresh bi-stream.
async fn request<Req: Serialize, Resp: DeserializeOwned>(conn: &Connection, req: &Req) -> anyhow::Result<Resp> {
    let (mut send, mut recv) = conn.open_bi().await?;
    send.write_all(&serde_json::to_vec(req)?).await?;
    send.finish()?;
    let bytes = recv.read_to_end(MAX_MESSAGE).await?;
    Ok(serde_json::from_slice(&bytes)?)
}

/// Serve requests on `conn` until the client closes it.
async fn serve<Req, Resp, F>(conn: &Connection, mut handle: F) -> Result<(), AcceptError>
where
    Req: DeserializeOwned,
    Resp: Serialize,
    F: FnMut(Req) -> anyhow::Result<Resp>,
{
    while let Ok((mut send, mut recv)) = conn.accept_bi().await {
        let bytes = recv.read_to_end(MAX_MESSAGE).await.map_err(AcceptError::from_err)?;
        let resp = serde_json::from_slice(&bytes)
            .map_err(anyhow::Error::from)
            .and_then(&mut handle)
            .map_err(|e| AcceptError::from(std::io::Error::other(format!("{e:#}"))))?;
        let body = serde_json::to_vec(&resp).map_err(AcceptError::from_err)?;
        send.write_all(&body).await.map_err(AcceptError::from_err)?;
        send.finish()?;
    }
    Ok(())
}

struct SyncHandler {
    store: Arc<Store>,
    wake: Arc<Notify>,
}

impl fmt::Debug for SyncHandler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SyncHandler")
    }
}

impl ProtocolHandler for SyncHandler {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        let remote = conn.remote_id().to_string();
        if !self.store.is_peer(&remote).unwrap_or(false) {
            conn.close(1u32.into(), b"not paired");
            return Err(AcceptError::from(std::io::Error::other("not a paired device")));
        }
        serve(&conn, |req: SyncRequest| match req {
            SyncRequest::Pull { since, kinds, limit } => {
                let page = self.store.serve_pull(since, &kinds, limit)?;
                Ok(SyncResponse::Records { records: page.records, cursor: page.cursor, more: page.more })
            }
            SyncRequest::Poke => {
                self.wake.notify_one();
                Ok(SyncResponse::Ack)
            }
        })
        .await
    }
}

struct PairHandler {
    store: Arc<Store>,
    invites: Invites,
    wake: Arc<Notify>,
}

impl fmt::Debug for PairHandler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PairHandler")
    }
}

impl PairHandler {
    fn handle(&self, remote: EndpointId, req: PairRequest) -> anyhow::Result<PairResponse> {
        let valid = {
            let mut invites = self.invites.lock().unwrap_or_else(|e| e.into_inner());
            // Single use: removed whether or not it has expired.
            invites.remove(&req.token).is_some_and(|at| at.elapsed() < INVITE_TTL)
        };
        if !valid {
            return Ok(PairResponse::Rejected { reason: "the ticket expired or was already used".into() });
        }
        let id = remote.to_string();
        self.store.add_peer(&id, req.name.trim())?;
        // Only trust addresses that belong to the authenticated remote.
        if let Ok(addr) = serde_json::from_value::<EndpointAddr>(req.addr) {
            if addr.id == remote {
                self.store.set_peer_addr(&id, &serde_json::to_string(&addr)?)?;
            }
        }
        self.wake.notify_one();
        Ok(PairResponse::Ok { name: self.store.device_name()? })
    }
}

impl ProtocolHandler for PairHandler {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        let remote = conn.remote_id();
        serve(&conn, |req: PairRequest| self.handle(remote, req)).await
    }
}
