//! Local-first P2P sync over iroh (see docs/plans/p2p-local-first.md).
//!
//! - `lectern/pair/1`: a device shows a one-time ticket; another device dials it with the
//!   token, and each adds the other as a trusted peer (a synced `peer` record, so
//!   pairing one device propagates to the rest).
//! - `lectern/sync/1`: pull-based. A device asks a peer for changelog entries after its
//!   cursor; the peer answers with records, filtered by selective sync on both sides.
//!   After pulling, a device "pokes" the peer if it has newer changes, and the peer pulls
//!   back once, so one tap of Sync brings both devices up to date.
//!
//! Local network only (mDNS, no relays), and nothing syncs on its own: a round runs when
//! the user taps Sync, right after pairing, or when a peer pokes after its own round.
//!
//! - `lectern/pair-code/1`: pairing on the LAN by comparing a 6-digit code on both
//!   screens instead of a ticket (see `code_pair`).
//! - `lectern/blob/1`: book files by sha256, verified and resumable (see `blob`).
//!
//! Remove unpairs two devices only (`Node::remove_peer`): both stop syncing with each
//! other, and every other pairing stays, so their changes may still reach each other
//! through a third device.
mod blob;
mod code_pair;
pub mod commands;
mod store;
#[cfg(test)]
mod tests;

use std::{
    collections::HashMap,
    fmt,
    sync::{
        atomic::{AtomicBool, Ordering::SeqCst},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use base64::Engine as _;
pub use blob::{BlobError, FetchStats};
use code_pair::{CodePairHandler, CodePairing};
pub use code_pair::{CodeSession, NearbyDevice, PairEvent};
use iroh::{
    endpoint::{presets, Connection, ConnectionError, VarInt},
    protocol::{AcceptError, ProtocolHandler, Router},
    Endpoint, EndpointAddr, EndpointId, RelayMode,
};
use iroh_mdns_address_lookup::MdnsAddressLookup;
use lectern_proto::p2p::*;
use serde::{de::DeserializeOwned, Serialize};
pub use store::{PeerInfo, Store};
use tokio::sync::{broadcast, mpsc};

/// How long a pairing ticket stays valid.
const INVITE_TTL: Duration = Duration::from_secs(10 * 60);
/// Largest pairing request accepted from a not-yet-paired device.
const MAX_PAIR_REQUEST: usize = 64 * 1024;
/// Records per pull request.
const PAGE: u32 = 500;
/// How long a sync waits to reach a listed device.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long Sync now waits to reach a device that said it removed this one, when asking it
/// again (`Dial::Recheck`). Short: it runs on every tap of Sync, one device after another,
/// and the answer is most likely still "removed" or nothing at all.
const RECHECK_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// QUIC close codes on the sync protocol: the caller isn't a paired device, or this device
/// removed it (or a synced revocation from an older version is in force, see
/// `Store::refuses_as_removed`). Only `REMOVED` makes the caller drop this device.
const CLOSE_NOT_PAIRED: u32 = 1;
const CLOSE_REMOVED: u32 = 2;

/// Which devices a sync may dial: the listed ones, or (Sync now asking again) one that
/// said it removed this device but that this device still trusts. Never one this device
/// removed: it isn't trusted either.
#[derive(Clone, Copy)]
enum Dial {
    Listed,
    Recheck,
}

impl Dial {
    fn allows(self, store: &Store, node_id: &str) -> anyhow::Result<bool> {
        match self {
            Dial::Listed => store.is_peer(node_id),
            Dial::Recheck => store.trusts(node_id),
        }
    }
}

/// A sync failed because the other device removed this one (see `CLOSE_REMOVED`).
#[derive(Debug)]
pub struct RemovedUs;

impl fmt::Display for RemovedUs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("that device removed this one")
    }
}

impl std::error::Error for RemovedUs {}

/// The other end closed `conn` saying it removed this device. A request that failed may
/// have seen the stream error before the close itself arrived, so wait briefly for it.
async fn removed_us(conn: &Connection) -> bool {
    let reason = match conn.close_reason() {
        Some(r) => r,
        None => match tokio::time::timeout(Duration::from_secs(1), conn.closed()).await {
            Ok(r) => r,
            Err(_) => return false,
        },
    };
    matches!(reason, ConnectionError::ApplicationClosed(c) if c.error_code == VarInt::from_u32(CLOSE_REMOVED))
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
    /// Devices that said they had removed this one, by name. They are no longer listed
    /// here (see `Store::mark_removed_me`).
    #[serde(default)]
    pub removed_by: Vec<String>,
}

/// Why a pull was queued (see `Node::queued_pull`).
#[derive(Clone, Copy, Debug)]
enum PullReason {
    /// The peer poked this device after its own round (or right after removing it).
    Poke,
    /// This device has just stored a pairing with the peer, as the host.
    Paired,
}

/// Background work outside a user-started round, for handlers that don't hold the node.
#[derive(Clone)]
struct PullQueue {
    /// Pull once from a peer: one that just paired with us, or poked us after its round.
    pulls: mpsc::UnboundedSender<(String, PullReason)>,
    /// Poke every peer (`Node::announce`). Its own queue, so it never waits behind a pull.
    announces: mpsc::UnboundedSender<()>,
}

impl PullQueue {
    fn push(&self, node_id: String, why: PullReason) {
        let _ = self.pulls.send((node_id, why));
    }

    fn announce(&self) {
        let _ = self.announces.send(());
    }
}

type Invites = Arc<Mutex<HashMap<String, Instant>>>;

pub struct Node {
    router: Router,
    store: Arc<Store>,
    invites: Invites,
    code: Arc<CodePairing>,
    /// A pull that a peer started (see `PullQueue`) changed local state.
    synced: broadcast::Sender<SyncReport>,
    /// Held for the duration of a sync round (and by cursor resets).
    pub sync_lock: tokio::sync::Mutex<()>,
    downloads: blob::DownloadLocks,
    /// A background download pass is running, and another was asked for meanwhile (see
    /// `fetch_in_background`).
    downloading: AtomicBool,
    download_again: AtomicBool,
    /// Tests: abort a download once this many bytes are on disk ("kill mid-transfer").
    #[cfg(test)]
    test_stop_after: std::sync::atomic::AtomicU64,
    /// Tests: background download passes started.
    #[cfg(test)]
    test_download_passes: std::sync::atomic::AtomicUsize,
}

impl Node {
    /// Local network only: no relays, no internet address lookup; peers are found with
    /// mDNS or at the address they had when they paired.
    pub async fn spawn(store: Arc<Store>) -> anyhow::Result<Arc<Self>> {
        let key = store.secret_key()?;
        let mdns = MdnsAddressLookup::builder().build(key.public())?;
        let builder = Endpoint::builder(presets::Minimal)
            .secret_key(key)
            .alpns(vec![ALPN_SYNC.to_vec(), ALPN_PAIR.to_vec(), ALPN_PAIR_CODE.to_vec(), ALPN_BLOB.to_vec()])
            .relay_mode(RelayMode::Disabled)
            .address_lookup(mdns.clone());
        Self::with_builder(store, builder, Some(mdns)).await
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
        let (pull_tx, pull_rx) = mpsc::unbounded_channel();
        let (announce_tx, announce_rx) = mpsc::unbounded_channel();
        let pulls = PullQueue { pulls: pull_tx, announces: announce_tx };
        let code = CodePairing::new(endpoint.id(), store.clone(), pulls.clone());
        if let Some(mdns) = mdns {
            code.watch(mdns);
        }
        let router = Router::builder(endpoint)
            .accept(ALPN_SYNC, SyncHandler { store: store.clone(), pulls: pulls.clone() })
            .accept(
                ALPN_PAIR,
                PairHandler { store: store.clone(), invites: invites.clone(), pulls, code: code.clone() },
            )
            .accept(ALPN_PAIR_CODE, CodePairHandler(code.clone()))
            .accept(ALPN_BLOB, blob::BlobHandler { store: store.clone() })
            .spawn();
        let node = Arc::new(Self {
            router,
            store,
            invites,
            code,
            synced: broadcast::channel(16).0,
            sync_lock: Default::default(),
            downloads: Default::default(),
            downloading: AtomicBool::new(false),
            download_again: AtomicBool::new(false),
            #[cfg(test)]
            test_stop_after: std::sync::atomic::AtomicU64::new(u64::MAX),
            #[cfg(test)]
            test_download_passes: Default::default(),
        });
        node.serve_pulls(pull_rx);
        node.serve_announces(announce_rx);
        Ok(node)
    }

    /// Work through `PullQueue` until the node is dropped. Book downloads run off the
    /// queue (`fetch_in_background`), with a report of their own: they can take minutes,
    /// and the list (or a "removed" message) shouldn't wait for them.
    fn serve_pulls(self: &Arc<Self>, mut rx: mpsc::UnboundedReceiver<(String, PullReason)>) {
        let node = Arc::downgrade(self);
        tokio::spawn(async move {
            while let Some((peer, why)) = rx.recv().await {
                let Some(node) = node.upgrade() else { break };
                if node.endpoint().is_closed() {
                    break;
                }
                let Some(report) = node.queued_pull(&peer, why).await else { continue };
                let _ = node.synced.send(report);
                node.fetch_in_background();
            }
        });
    }

    /// One pull from `PullQueue`. Never pokes back: the peer has just synced with us, or
    /// has just paired and syncs on its own. None if there is nothing to say: the peer
    /// isn't one this device dials: removed here since it was queued, or one that said it
    /// removed this device (its poke is the one it sends right after removing; the mark
    /// clears only when it pulls, see `SyncHandler`). A pairing is stored before its pull
    /// is queued, so that pull goes ahead.
    async fn queued_pull(&self, peer: &str, why: PullReason) -> Option<SyncReport> {
        let _guard = self.sync_lock.lock().await;
        match self.store.is_peer(peer) {
            Ok(true) => {}
            Ok(false) => return None,
            Err(e) => {
                eprintln!("p2p: dropping a queued pull from {peer}: {e:#}");
                return None;
            }
        }
        let result = match why {
            PullReason::Poke => self.sync_peer_with(peer, false).await,
            // The peer has just paired with us: a "removed" answer is stale.
            PullReason::Paired => self.sync_after_pairing(peer, false).await,
        };
        let mut report = SyncReport::default();
        match result {
            Ok(n) => {
                report.pulled = n;
                report.peers_ok = 1;
            }
            // Said here too, or the peer would just vanish from the list. (No name on
            // record: the UI says "A device".) `sync_after_pairing` never marks, so a
            // pairing pull is a plain failure.
            Err(e) if e.is::<RemovedUs>() && matches!(why, PullReason::Poke) => {
                report.removed_by.push(self.store.peer_name(peer).ok().flatten().unwrap_or_default())
            }
            Err(_) => report.peers_failed = 1,
        }
        Some(report)
    }

    /// Work through `PullQueue` announces until the node is dropped.
    fn serve_announces(self: &Arc<Self>, mut rx: mpsc::UnboundedReceiver<()>) {
        let node = Arc::downgrade(self);
        tokio::spawn(async move {
            while rx.recv().await.is_some() {
                let Some(node) = node.upgrade() else { break };
                if node.endpoint().is_closed() {
                    break;
                }
                node.announce();
            }
        });
    }

    /// Reports of pulls that peers started (a poke, or pairing with us).
    pub fn sync_events(&self) -> broadcast::Receiver<SyncReport> {
        self.synced.subscribe()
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

    /// Join the device that created `ticket`. Returns its name. Syncs once right away;
    /// book files follow in the background (`fetch_in_background`).
    pub async fn pair(self: &Arc<Self>, ticket: &str) -> anyhow::Result<String> {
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
        self.store.add_peer_at(&id, &name, Some(&serde_json::to_string(&addr)?))?;
        self.sync_after_pairing(&id, true).await?;
        self.announce();
        self.fetch_in_background();
        Ok(name)
    }

    /// Fetch the book files a sync brought (download policy permitting), in the
    /// background, so the books are really on this device. Reported through `sync_events`
    /// if any arrived, so the library refreshes. One pass at a time: a pass walks every
    /// missing book, so asking again while one runs gets exactly one more pass after it,
    /// not another task retrying the same books alongside.
    fn fetch_in_background(self: &Arc<Self>) {
        self.download_again.store(true, SeqCst);
        if self.downloading.swap(true, SeqCst) {
            return;
        }
        let node = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                let Some(node) = node.upgrade() else { return };
                if !node.download_again.swap(false, SeqCst) {
                    node.downloading.store(false, SeqCst);
                    // Asked again between those two lines: take it, unless a new task has.
                    if node.download_again.load(SeqCst) && !node.downloading.swap(true, SeqCst) {
                        continue;
                    }
                    return;
                }
                #[cfg(test)]
                node.test_download_passes.fetch_add(1, SeqCst);
                let downloaded = node.download_missing().await;
                if downloaded > 0 {
                    let _ = node.synced.send(SyncReport { downloaded, ..Default::default() });
                }
            }
        });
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
                    let _ = node.sync_after_pairing(&id, true).await;
                    node.announce();
                    node.fetch_in_background();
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
        self.sync_peer_with(node_id, true).await
    }

    async fn sync_peer_with(&self, node_id: &str, poke: bool) -> anyhow::Result<usize> {
        let result = self.sync_peer_inner(node_id, poke, Dial::Listed).await;
        // First: the mark matters more than the error text.
        if result.as_ref().is_err_and(|e| e.is::<RemovedUs>()) {
            self.store.mark_removed_me(node_id)?;
        }
        self.store.record_attempt(node_id, result.as_ref().err().map(|e| format!("{e:#}")).as_deref())?;
        result
    }

    /// The first sync with a device this one has just paired with. That device has just
    /// accepted this one, so a "removed" answer is stale (it may not have stored the
    /// pairing yet: the host of a ticket or code pairing stores it before the joiner
    /// does): never drop it for that, try once more shortly. If it still says so, it
    /// stays listed with that error until the next Sync now.
    async fn sync_after_pairing(&self, node_id: &str, poke: bool) -> anyhow::Result<usize> {
        let mut result = self.sync_peer_inner(node_id, poke, Dial::Listed).await;
        if result.as_ref().is_err_and(|e| e.is::<RemovedUs>()) {
            tokio::time::sleep(Duration::from_secs(1)).await;
            result = self.sync_peer_inner(node_id, poke, Dial::Listed).await;
        }
        self.store.record_attempt(node_id, result.as_ref().err().map(|e| format!("{e:#}")).as_deref())?;
        result
    }

    async fn sync_peer_inner(&self, node_id: &str, poke: bool, dial: Dial) -> anyhow::Result<usize> {
        // Checked here, not by callers: a round lists its peers up front, and a pull queued
        // by a poke may run after that peer was removed.
        anyhow::ensure!(dial.allows(&self.store, node_id)?, "not a paired device");
        let wait = match dial {
            Dial::Listed => CONNECT_TIMEOUT,
            Dial::Recheck => RECHECK_CONNECT_TIMEOUT,
        };
        let conn = tokio::time::timeout(wait, self.connect_peer(node_id))
            .await
            .map_err(|_| anyhow::anyhow!("timed out connecting"))??;
        match self.pull_and_poke(&conn, node_id, poke, dial).await {
            Ok(changed) => {
                conn.close(0u32.into(), b"done");
                Ok(changed)
            }
            Err(_) if removed_us(&conn).await => Err(RemovedUs.into()),
            Err(e) => Err(e),
        }
    }

    async fn pull_and_poke(&self, conn: &Connection, node_id: &str, poke: bool, dial: Dial) -> anyhow::Result<usize> {
        let mut changed = 0;
        loop {
            anyhow::ensure!(dial.allows(&self.store, node_id)?, "not a paired device");
            let req = SyncRequest::Pull {
                since: self.store.cursor(node_id)?,
                kinds: self.store.enabled_kinds()?,
                limit: PAGE,
            };
            let SyncResponse::Records { records, cursor, more } = request(conn, &req).await? else {
                anyhow::bail!("unexpected response to pull");
            };
            changed += self.store.apply_page(node_id, &store::Page { records, cursor, more })?;
            if !more {
                break;
            }
        }
        let seq = self.store.max_seq()?;
        if poke && seq > self.store.poked_seq(node_id)? {
            let _: SyncResponse = request(conn, &SyncRequest::Poke).await?;
            self.store.set_poked_seq(node_id, seq)?;
        }
        Ok(changed)
    }

    /// One round with every paired device (the Sync button). Unreachable peers are
    /// recorded, not fatal. Book files are fetched afterwards under the download policy.
    pub async fn sync_now(&self) -> anyhow::Result<SyncReport> {
        let mut report = self.sync_all().await?;
        report.downloaded = self.download_missing().await;
        Ok(report)
    }

    /// One round with every paired device. Unreachable peers are recorded, not fatal.
    pub async fn sync_all(&self) -> anyhow::Result<SyncReport> {
        let _guard = self.sync_lock.lock().await;
        let mut report = SyncReport::default();
        // Taken first: a device that says "removed" in this round isn't asked twice.
        let recheck = self.store.removed_me_peers()?;
        for peer in self.store.peers(&self.id())? {
            // Revoked by a record pulled earlier in this round, or removed meanwhile.
            if !self.store.is_peer(&peer.node_id)? {
                continue;
            }
            match self.sync_peer(&peer.node_id).await {
                Ok(n) => {
                    report.pulled += n;
                    report.peers_ok += 1;
                }
                Err(e) if e.is::<RemovedUs>() => report.removed_by.push(peer.name),
                Err(_) => report.peers_failed += 1,
            }
        }
        // Ask the devices that said they removed this one again, quietly: the answer may
        // have been stale (that device hadn't heard of a re-pair, or a code pairing raced
        // its first sync). One that answers is back on the list; one that still says
        // "removed", or can't be reached, stays off it without another message.
        // It stays off the list while being asked, and comes back only once it has answered.
        for node_id in recheck {
            if let Ok(n) = self.sync_peer_inner(&node_id, true, Dial::Recheck).await {
                self.store.clear_removed_me(&node_id)?;
                self.store.record_attempt(&node_id, None)?;
                report.pulled += n;
                report.peers_ok += 1;
            }
        }
        Ok(report)
    }
}

impl Node {
    /// Poke every listed device so it pulls from us now instead of at its next sync: after
    /// pairing, so the new device is known everywhere and a re-pair clears an older
    /// version's revocation everywhere. Best effort and in the background: devices that
    /// are offline hear at their next sync.
    pub fn announce(self: &Arc<Self>) {
        let Ok(peers) = self.store.peers(&self.id()) else { return };
        for peer in peers {
            let node = Arc::downgrade(self);
            tokio::spawn(async move {
                let Some(node) = node.upgrade() else { return };
                let _ = node.poke(&peer.node_id).await;
            });
        }
    }

    /// Remove `node_id` (the Remove button): it is no longer listed, dialed or trusted
    /// here (`Store::remove_peer`), and no other device is told, so they keep it.
    ///
    /// Then, in the background, poke it so it hears now: it pulls back (`serve_pulls`), is
    /// refused with `CLOSE_REMOVED`, drops this device and says so in a `SyncReport`. One
    /// that is offline hears at its own next sync. One that had already removed this
    /// device refuses the poke with `CLOSE_REMOVED` too; that is no news, so the failed
    /// poke is ignored and nothing is marked here.
    pub fn remove_peer(self: &Arc<Self>, node_id: &str) -> anyhow::Result<()> {
        self.store.remove_peer(node_id)?;
        let node = Arc::downgrade(self);
        let node_id = node_id.to_string();
        tokio::spawn(async move {
            let Some(node) = node.upgrade() else { return };
            let _ = node.poke(&node_id).await;
        });
        Ok(())
    }

    /// Ask `node_id` to pull from this device (see `SyncRequest::Poke`). Dials directly:
    /// a device this one has just removed isn't listed any more. Gives up after
    /// `CONNECT_TIMEOUT`.
    async fn poke(&self, node_id: &str) -> anyhow::Result<()> {
        let poke = async {
            let conn = self.connect_peer(node_id).await?;
            let _: SyncResponse = request(&conn, &SyncRequest::Poke).await?;
            conn.close(0u32.into(), b"done");
            anyhow::Ok(())
        };
        tokio::time::timeout(CONNECT_TIMEOUT, poke).await.map_err(|_| anyhow::anyhow!("timed out"))?
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Invite {
    pub ticket: String,
    /// ms since epoch.
    pub expires_at: i64,
}

/// Keep tickets short enough for a comfortable QR code: a handful of addresses another
/// device on the network could plausibly reach (no link-local IPv6).
fn compact_addr(addr: EndpointAddr) -> EndpointAddr {
    use iroh::TransportAddr;
    let mut ips = 0;
    let addrs = addr.addrs.into_iter().filter(|a| match a {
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
/// Request/response loop for one connection. `max` bounds a request's size and
/// `read_timeout` how long reading it may take.
async fn serve<Req, Resp, F>(
    conn: &Connection,
    max: usize,
    read_timeout: Option<Duration>,
    mut handle: F,
) -> Result<(), AcceptError>
where
    Req: DeserializeOwned,
    Resp: Serialize,
    F: FnMut(Req) -> anyhow::Result<Resp>,
{
    while let Ok((mut send, mut recv)) = conn.accept_bi().await {
        let read = recv.read_to_end(max);
        let bytes = match read_timeout {
            Some(t) => tokio::time::timeout(t, read)
                .await
                .map_err(|_| AcceptError::from(std::io::Error::other("request timed out")))?,
            None => read.await,
        }
        .map_err(AcceptError::from_err)?;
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
    pulls: PullQueue,
}

impl fmt::Debug for SyncHandler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SyncHandler")
    }
}

impl ProtocolHandler for SyncHandler {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        let remote = conn.remote_id().to_string();
        if !self.store.trusts(&remote).unwrap_or(false) {
            // Say which: a device this one removed drops it on hearing so; one it has merely
            // not paired with yet (say, mid-pairing) must not.
            if self.store.refuses_as_removed(&remote).unwrap_or(false) {
                conn.close(CLOSE_REMOVED.into(), b"removed");
            } else {
                conn.close(CLOSE_NOT_PAIRED.into(), b"not paired");
            }
            return Err(AcceptError::from(std::io::Error::other("not a paired device")));
        }
        let remote_id = remote.clone();
        serve(&conn, MAX_MESSAGE, None, |req: SyncRequest| {
            // Per request: the remote may be removed while this connection is open. Say so,
            // as on connecting.
            if !self.store.trusts(&remote_id)? {
                if self.store.refuses_as_removed(&remote_id)? {
                    conn.close(CLOSE_REMOVED.into(), b"removed");
                }
                anyhow::bail!("not a paired device");
            }
            match req {
                SyncRequest::Pull { since, kinds, limit } => {
                    // A device pulls only from devices it lists: if it had said it removed
                    // this one, it has since heard of a re-pair, so list and dial it again.
                    // (A device that has just removed this one only pokes it.)
                    if let Err(e) = self.store.clear_removed_me(&remote_id) {
                        eprintln!("p2p: clearing the removed mark of {remote_id}: {e:#}");
                    }
                    let page = self.store.serve_pull(&remote_id, since, &kinds, limit)?;
                    Ok(SyncResponse::Records { records: page.records, cursor: page.cursor, more: page.more })
                }
                SyncRequest::Poke => {
                    self.pulls.push(remote_id.clone(), PullReason::Poke);
                    Ok(SyncResponse::Ack)
                }
            }
        })
        .await
    }
}

struct PairHandler {
    store: Arc<Store>,
    invites: Invites,
    pulls: PullQueue,
    /// Tells the UI a key was used (see `PairEvent::Joined`).
    code: Arc<CodePairing>,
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
        // Only trust addresses that belong to the authenticated remote.
        let addr = serde_json::from_value::<EndpointAddr>(req.addr).ok().filter(|a| a.id == remote);
        let addr = addr.as_ref().map(serde_json::to_string).transpose()?;
        let name = req.name.trim();
        self.store.add_peer_at(&id, name, addr.as_deref())?;
        self.pulls.push(id, PullReason::Paired);
        self.pulls.announce();
        let response = PairResponse::Ok { name: self.store.device_name()? };
        // Its own event, not a change in the peer count: a device that kept its key through
        // a reinstall pairs again without adding a peer.
        self.code.emit(PairEvent::Joined { name: name.to_string() });
        Ok(response)
    }
}

impl ProtocolHandler for PairHandler {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        let remote = conn.remote_id();
        // Anyone on the network can reach this before pairing: a pair request is a token,
        // a name and an address, so a few KB is plenty, and it must arrive promptly.
        serve(&conn, MAX_PAIR_REQUEST, Some(Duration::from_secs(20)), |req: PairRequest| self.handle(remote, req)).await
    }
}
