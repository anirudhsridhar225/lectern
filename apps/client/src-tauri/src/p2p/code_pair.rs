//! Pairing on the local network by comparing codes (`lectern/pair-code/1`), the way
//! Bluetooth pairs: no ticket to copy or scan.
//!
//! 1. The host opens "Pair a device". While it's open, its mDNS record carries
//!    `lectern-pair:<name>`, so other devices on the network list it under "Nearby".
//! 2. The joiner picks it. The two run a commit/reveal exchange over the (already
//!    authenticated) iroh connection, and both derive the same 6-digit code from both
//!    device ids and both nonces.
//! 3. Each user checks that the codes on the two screens match and confirms. Only when
//!    both have confirmed does each side add the other as a peer.
//!
//! The host commits to its nonce before it sees the joiner's, so a device in the middle
//! (talking to each side under its own id) can't make both codes match except by a
//! one-in-a-million guess, and a mismatch is what the users are looking for.
use std::{
    collections::HashMap,
    fmt,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use futures::StreamExt as _;
use iroh::{
    endpoint::{Connection, RecvStream, SendStream},
    protocol::{AcceptError, ProtocolHandler},
    Endpoint, EndpointAddr, EndpointId,
};
use iroh_mdns_address_lookup::{DiscoveryEvent, MdnsAddressLookup};
use lectern_proto::p2p::{CodePairMsg, ALPN_PAIR_CODE, PAIRING_USER_DATA_PREFIX};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::sync::{broadcast, oneshot};

use super::{PullQueue, PullReason, Store};

/// How long each user has to compare the codes.
const CONFIRM_TTL: Duration = Duration::from_secs(2 * 60);
/// Each handshake step (dial, then every message before the codes are shown).
const STEP_TTL: Duration = Duration::from_secs(15);
const MAX_FRAME: u32 = 64 * 1024;
/// Longest device name put in the mDNS record (bytes).
const MAX_ADVERTISED_NAME: usize = 64;
/// mDNS user data once "Pair a device" has been closed.
const NOT_PAIRING: &str = "lectern";

/// What the UI is told about a pairing in progress.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PairEvent {
    /// Show `code` and ask the user whether it matches the other device.
    Code { session: u64, name: String, code: String, host: bool },
    /// Finished: paired with `name`, or `error` says why not.
    Done { session: u64, name: String, error: Option<String> },
    /// `name` paired with this device using its pairing key (QR code or pasted). The
    /// key's own pairing has no session or code; this is the host's only sign of it.
    Joined { name: String },
}

/// A device on this network that has "Pair a device" open.
#[derive(Debug, Clone, Serialize)]
pub struct NearbyDevice {
    pub node_id: String,
    pub name: String,
    #[serde(skip)]
    addr: EndpointAddr,
}

/// The joiner's view once the codes are known.
#[derive(Debug, Clone, Serialize)]
pub struct CodeSession {
    pub session: u64,
    pub name: String,
    pub code: String,
}

/// State shared by the node (joiner side) and the protocol handler (host side).
pub struct CodePairing {
    /// This device's endpoint id.
    me: EndpointId,
    store: Arc<Store>,
    /// The host pulls from a device once it has paired with it.
    pulls: PullQueue,
    /// The host has "Pair a device" open.
    open: AtomicBool,
    /// The host is in a session already: one at a time.
    busy: AtomicBool,
    next_session: AtomicU64,
    /// Waiting for the local user's verdict, by session.
    pending: Mutex<HashMap<u64, oneshot::Sender<bool>>>,
    events: broadcast::Sender<PairEvent>,
    nearby: Mutex<HashMap<EndpointId, NearbyDevice>>,
}

impl CodePairing {
    pub(super) fn new(me: EndpointId, store: Arc<Store>, pulls: PullQueue) -> Arc<Self> {
        Arc::new(Self {
            me,
            store,
            pulls,
            open: AtomicBool::new(false),
            busy: AtomicBool::new(false),
            next_session: AtomicU64::new(1),
            pending: Default::default(),
            events: broadcast::channel(16).0,
            nearby: Default::default(),
        })
    }

    pub fn subscribe(&self) -> broadcast::Receiver<PairEvent> {
        self.events.subscribe()
    }

    /// Start or stop accepting code pairing, and advertising that on the LAN. Stopping
    /// cancels a session that's waiting for this user.
    pub fn set_open(&self, endpoint: &Endpoint, open: bool) -> anyhow::Result<()> {
        self.open.store(open, Ordering::SeqCst);
        let data = if open {
            let name = self.store.device_name()?;
            let name = truncate(&name, MAX_ADVERTISED_NAME);
            format!("{PAIRING_USER_DATA_PREFIX}{name}")
        } else {
            self.pending.lock().unwrap_or_else(|e| e.into_inner()).clear();
            // Overwrite rather than clear: iroh's mDNS lookup never removes a TXT
            // attribute once set, so `None` would keep advertising the old value.
            NOT_PAIRING.to_owned()
        };
        endpoint.set_user_data_for_address_lookup(Some(data.parse()?));
        Ok(())
    }

    /// Unpaired devices with "Pair a device" open. Best effort: iroh's mDNS lookup only
    /// tells subscribers about devices nobody is dialing right now, so an entry can
    /// outlive the other device's pairing mode; joining it then fails and removes it.
    pub fn nearby(&self) -> Vec<NearbyDevice> {
        let mut list: Vec<_> = self
            .nearby
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .filter(|d| !self.store.is_peer(&d.node_id).unwrap_or(false))
            .cloned()
            .collect();
        list.sort_by(|a, b| a.name.cmp(&b.name).then(a.node_id.cmp(&b.node_id)));
        list
    }

    /// Keep `nearby` up to date from mDNS until the lookup service goes away.
    pub fn watch(self: &Arc<Self>, mdns: MdnsAddressLookup) {
        let this = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut events = mdns.subscribe().await;
            while let Some(event) = events.next().await {
                let Some(this) = this.upgrade() else { break };
                let mut nearby = this.nearby.lock().unwrap_or_else(|e| e.into_inner());
                match event {
                    DiscoveryEvent::Discovered { endpoint_info, .. } => {
                        let id = endpoint_info.endpoint_id;
                        let name = endpoint_info
                            .user_data()
                            .and_then(|d| d.to_string().strip_prefix(PAIRING_USER_DATA_PREFIX).map(str::to_owned));
                        match name {
                            Some(name) => {
                                let addr = endpoint_info.into_endpoint_addr();
                                nearby.insert(id, NearbyDevice { node_id: id.to_string(), name, addr });
                            }
                            None => {
                                nearby.remove(&id);
                            }
                        }
                    }
                    DiscoveryEvent::Expired { endpoint_id } => {
                        nearby.remove(&endpoint_id);
                    }
                    _ => {}
                }
            }
        });
    }

    /// The local user's verdict on `session`. False if it's no longer waiting.
    pub fn decide(&self, session: u64, accept: bool) -> bool {
        let tx = self.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&session);
        tx.is_some_and(|tx| tx.send(accept).is_ok())
    }

    fn register(&self) -> (u64, oneshot::Receiver<bool>) {
        let session = self.next_session.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).insert(session, tx);
        (session, rx)
    }

    pub(super) fn emit(&self, event: PairEvent) {
        let _ = self.events.send(event);
    }

    /// Joiner: start pairing with a nearby device. Returns once both sides know the code;
    /// the rest (both users confirming) finishes in the background and ends with
    /// `PairEvent::Done`. `then` runs after a successful pairing (the first sync).
    pub async fn join<F, Fut>(
        self: &Arc<Self>,
        endpoint: &Endpoint,
        node_id: &str,
        then: F,
    ) -> anyhow::Result<CodeSession>
    where
        F: FnOnce(String) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = ()> + Send,
    {
        let id: EndpointId = node_id.parse()?;
        anyhow::ensure!(id != endpoint.id(), "That's this device");
        let addr = self
            .nearby
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&id)
            .map(|d| d.addr.clone())
            .unwrap_or_else(|| EndpointAddr::new(id));

        let conn = step(endpoint.connect(addr.clone(), ALPN_PAIR_CODE)).await??;
        let (mut send, mut recv) = conn.open_bi().await?;
        let me = Join { name: self.store.device_name()?, addr: serde_json::to_value(endpoint.addr())? };
        write(&mut send, &CodePairMsg::Join { name: me.name, addr: me.addr }).await?;
        let (name, commit) = match step(read(&mut recv)).await?? {
            CodePairMsg::Hello { name, commit } => (name, commit),
            CodePairMsg::Refused { reason } => {
                self.nearby.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                anyhow::bail!("{reason}")
            }
            other => anyhow::bail!("unexpected message: {other:?}"),
        };
        let nonce_b = rand::random::<[u8; 32]>();
        write(&mut send, &CodePairMsg::Nonce { nonce: hex::encode(nonce_b) }).await?;
        let nonce_a = match step(read(&mut recv)).await?? {
            CodePairMsg::Reveal { nonce } => decode_nonce(&nonce)?,
            other => anyhow::bail!("unexpected message: {other:?}"),
        };
        anyhow::ensure!(commitment(&nonce_a) == commit, "The other device broke the pairing protocol");
        let code = sas(&id, &endpoint.id(), &nonce_a, &nonce_b);

        let (session, decision) = self.register();
        let this = self.clone();
        let peer_name = name.clone();
        tokio::spawn(async move {
            let result = this.confirm(send, recv, decision).await;
            let result = match result {
                Ok(()) => this.add(&id, &peer_name, Some(&addr)).map(|_| ()),
                Err(e) => Err(e),
            };
            conn.close(0u32.into(), b"done");
            this.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&session);
            let ok = result.is_ok();
            this.emit(PairEvent::Done {
                session,
                name: peer_name.clone(),
                error: result.err().map(|e| format!("{e:#}")),
            });
            if ok {
                then(id.to_string()).await;
            }
        });
        Ok(CodeSession { session, name, code })
    }

    /// Host side of one connection.
    async fn host(&self, conn: &Connection) -> anyhow::Result<()> {
        let (mut send, mut recv) = step(conn.accept_bi()).await??;
        let (name, addr) = match step(read(&mut recv)).await?? {
            CodePairMsg::Join { name, addr } => (name.trim().to_owned(), addr),
            other => anyhow::bail!("unexpected message: {other:?}"),
        };
        let refuse = if !self.open.load(Ordering::SeqCst) {
            Some("That device isn't pairing any more.")
        } else if self.busy.swap(true, Ordering::SeqCst) {
            Some("That device is pairing with another device. Try again in a moment.")
        } else {
            None
        };
        if let Some(reason) = refuse {
            write(&mut send, &CodePairMsg::Refused { reason: reason.into() }).await?;
            send.finish()?;
            // Let the refusal arrive before the connection closes.
            let _ = tokio::time::timeout(Duration::from_secs(3), send.stopped()).await;
            return Ok(());
        }
        let result = self.host_session(conn, send, recv, name, addr).await;
        self.busy.store(false, Ordering::SeqCst);
        result
    }

    async fn host_session(
        &self,
        conn: &Connection,
        mut send: SendStream,
        mut recv: RecvStream,
        name: String,
        addr: serde_json::Value,
    ) -> anyhow::Result<()> {
        let remote = conn.remote_id();
        let nonce_a = rand::random::<[u8; 32]>();
        let hello = CodePairMsg::Hello { name: self.store.device_name()?, commit: commitment(&nonce_a) };
        write(&mut send, &hello).await?;
        let nonce_b = match step(read(&mut recv)).await?? {
            CodePairMsg::Nonce { nonce } => decode_nonce(&nonce)?,
            other => anyhow::bail!("unexpected message: {other:?}"),
        };
        write(&mut send, &CodePairMsg::Reveal { nonce: hex::encode(nonce_a) }).await?;
        let code = sas(&self.me, &remote, &nonce_a, &nonce_b);

        let (session, decision) = self.register();
        self.emit(PairEvent::Code { session, name: name.clone(), code, host: true });
        let result = self.confirm(send, recv, decision).await;
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&session);
        let result = match result {
            // Only trust addresses that belong to the authenticated remote.
            Ok(()) => {
                let addr = serde_json::from_value::<EndpointAddr>(addr).ok().filter(|a| a.id == remote);
                self.add(&remote, &name, addr.as_ref())
            }
            Err(e) => Err(e),
        };
        self.emit(PairEvent::Done { session, name, error: result.as_ref().err().map(|e| format!("{e:#}")) });
        if result.is_ok() {
            self.pulls.push(remote.to_string(), PullReason::Paired);
            self.pulls.announce();
        }
        result
    }

    /// Exchange verdicts. Succeeds only if both users confirmed. A "no" from the other
    /// side ends it at once, without waiting for this user.
    async fn confirm(
        &self,
        mut send: SendStream,
        mut recv: RecvStream,
        decision: oneshot::Receiver<bool>,
    ) -> anyhow::Result<()> {
        let deadline = tokio::time::sleep(CONFIRM_TTL);
        tokio::pin!(deadline);
        let remote = read(&mut recv);
        tokio::pin!(remote);
        let mut decision = decision;
        let mut remote_accepted = None;
        let local = loop {
            tokio::select! {
                d = &mut decision => break d.unwrap_or(false),
                m = &mut remote, if remote_accepted.is_none() => match m {
                    Ok(CodePairMsg::Decision { accept: true }) => remote_accepted = Some(true),
                    Ok(CodePairMsg::Decision { accept: false }) => anyhow::bail!("Cancelled on the other device"),
                    Ok(other) => anyhow::bail!("unexpected message: {other:?}"),
                    Err(_) => anyhow::bail!("The other device disconnected"),
                },
                _ = &mut deadline => break false,
            }
        };
        let _ = write(&mut send, &CodePairMsg::Decision { accept: local }).await;
        let _ = send.finish();
        // Our verdict must reach the other side before either closes the connection.
        let delivered = async {
            let _ = tokio::time::timeout(Duration::from_secs(3), send.stopped()).await;
        };
        if !local {
            delivered.await;
            anyhow::bail!("Pairing cancelled");
        }
        if remote_accepted.is_none() {
            match tokio::time::timeout_at(deadline.deadline(), remote).await {
                Ok(Ok(CodePairMsg::Decision { accept: true })) => {}
                Ok(Ok(CodePairMsg::Decision { accept: false })) => anyhow::bail!("Cancelled on the other device"),
                Ok(Ok(other)) => anyhow::bail!("unexpected message: {other:?}"),
                Ok(Err(_)) => anyhow::bail!("The other device disconnected"),
                Err(_) => anyhow::bail!("The other device didn't confirm in time"),
            }
        }
        delivered.await;
        Ok(())
    }

    fn add(&self, id: &EndpointId, name: &str, addr: Option<&EndpointAddr>) -> anyhow::Result<()> {
        let id_s = id.to_string();
        let addr = addr.map(serde_json::to_string).transpose()?;
        self.store.add_peer_at(&id_s, name, addr.as_deref())?;
        Ok(())
    }
}

struct Join {
    name: String,
    addr: serde_json::Value,
}

/// Host side of `lectern/pair-code/1`.
pub struct CodePairHandler(pub Arc<CodePairing>);

impl fmt::Debug for CodePairHandler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CodePairHandler")
    }
}

impl ProtocolHandler for CodePairHandler {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        let result = self.0.host(&conn).await;
        conn.close(0u32.into(), b"done");
        result.map_err(|e| AcceptError::from(std::io::Error::other(format!("{e:#}"))))
    }
}

async fn step<T>(f: impl std::future::Future<Output = T>) -> anyhow::Result<T> {
    tokio::time::timeout(STEP_TTL, f).await.map_err(|_| anyhow::anyhow!("The other device stopped responding"))
}

async fn write(send: &mut SendStream, msg: &CodePairMsg) -> anyhow::Result<()> {
    let body = serde_json::to_vec(msg)?;
    send.write_all(&(body.len() as u32).to_be_bytes()).await?;
    send.write_all(&body).await?;
    Ok(())
}

async fn read(recv: &mut RecvStream) -> anyhow::Result<CodePairMsg> {
    let mut len = [0u8; 4];
    recv.read_exact(&mut len).await?;
    let len = u32::from_be_bytes(len);
    anyhow::ensure!(len <= MAX_FRAME, "message too large");
    let mut body = vec![0u8; len as usize];
    recv.read_exact(&mut body).await?;
    Ok(serde_json::from_slice(&body)?)
}

fn decode_nonce(hex_nonce: &str) -> anyhow::Result<[u8; 32]> {
    hex::decode(hex_nonce)?.try_into().map_err(|_| anyhow::anyhow!("bad nonce"))
}

fn commitment(nonce: &[u8; 32]) -> String {
    let mut h = Sha256::new();
    h.update(b"lectern pair-code/1 commit\0");
    h.update(nonce);
    hex::encode(h.finalize())
}

/// The 6-digit code both screens show, as "123 456".
fn sas(host: &EndpointId, joiner: &EndpointId, nonce_a: &[u8; 32], nonce_b: &[u8; 32]) -> String {
    let mut h = Sha256::new();
    h.update(b"lectern pair-code/1 code\0");
    h.update(host.as_bytes());
    h.update(joiner.as_bytes());
    h.update(nonce_a);
    h.update(nonce_b);
    let digest = h.finalize();
    let n = u64::from_be_bytes(digest[..8].try_into().expect("8 bytes")) % 1_000_000;
    format!("{:03} {:03}", n / 1000, n % 1000)
}

fn truncate(s: &str, max: usize) -> &str {
    let s = s.trim();
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_depends_on_both_ids_and_nonces() {
        let a = iroh::SecretKey::generate().public();
        let b = iroh::SecretKey::generate().public();
        let (na, nb) = ([1u8; 32], [2u8; 32]);
        let code = sas(&a, &b, &na, &nb);
        assert_eq!(code.len(), 7);
        assert_eq!(&code[3..4], " ");
        assert_eq!(code, sas(&a, &b, &na, &nb));
        assert_ne!(code, sas(&b, &a, &na, &nb));
        assert_ne!(code, sas(&a, &b, &nb, &na));
        assert_ne!(commitment(&na), commitment(&nb));
    }

    #[test]
    fn advertised_names_are_cut_on_a_char_boundary() {
        assert_eq!(truncate("  Pixel  ", 64), "Pixel");
        assert_eq!(truncate("ééé", 3), "é");
    }
}
