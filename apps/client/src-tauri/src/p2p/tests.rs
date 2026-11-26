//! Multi-node e2e (issue #5): real iroh nodes, each with its own database, in one process.
//! A pairs with B, B pairs with C; A and C never pair directly but learn each other via B.
//!
//! Test names start with the network path they exercise, so CI can run each path as its
//! own check (`.github/workflows/e2e.yml`):
//! - `lan_`: direct loopback addresses (what pairing tickets carry).
//! - `mdns_`: peers found with mDNS (code pairing, and a peer whose address changed).
//!
//! There are no relays: Lectern syncs on the local network only.
use std::sync::{Arc, Mutex};

use iroh::{endpoint::presets, Endpoint, RelayMode};
use lectern_proto::{
    p2p::{SyncRequest, SyncResponse},
    *,
};
use rusqlite::Connection;

use super::{Node, Store};
use crate::{db::testutil::TempDir, scope};

#[derive(Clone)]
enum Mode {
    Lan,
    Mdns,
}

async fn spawn(store: Arc<Store>, mode: &Mode) -> Arc<Node> {
    let builder = Endpoint::builder(presets::Minimal).secret_key(store.secret_key().unwrap());
    let builder = match mode {
        Mode::Lan => builder.relay_mode(RelayMode::Disabled).clear_ip_transports().bind_addr("127.0.0.1:0").unwrap(),
        Mode::Mdns => builder.relay_mode(RelayMode::Disabled),
    };
    let mdns = match mode {
        Mode::Mdns => Some(
            iroh_mdns_address_lookup::MdnsAddressLookup::builder().build(store.secret_key().unwrap().public()).unwrap(),
        ),
        _ => None,
    };
    let builder = match &mdns {
        Some(m) => builder.address_lookup(m.clone()),
        None => builder,
    };
    let node = Node::with_builder(store, builder, mdns).await.unwrap();
    node
}

struct Device {
    node: Arc<Node>,
    store: Arc<Store>,
    db: Arc<Mutex<Connection>>,
    _dir: TempDir,
}

impl Device {
    async fn new(name: &str, mode: &Mode) -> Self {
        let dir = TempDir::new();
        let conn = crate::db::open(&dir.0.join("lectern.db")).unwrap();
        let device_id = crate::db::device_id(&conn).unwrap();
        let db = Arc::new(Mutex::new(conn));
        let secrets = Arc::new(crate::secrets::MemorySecrets::default());
        let store = Arc::new(Store::new(db.clone(), dir.0.join("books"), device_id, secrets));
        store.set_device_name(name).unwrap();
        let node = spawn(store.clone(), mode).await;
        Self { node, store, db, _dir: dir }
    }

    /// Restart the node with the same identity (new port, so its old address goes stale).
    async fn restart(&mut self, mode: &Mode) {
        self.node.shutdown().await;
        self.node = spawn(self.store.clone(), mode).await;
    }

    fn sql(&self, sql: &str) {
        self.db.lock().unwrap().execute_batch(sql).unwrap();
    }

    fn one<T: rusqlite::types::FromSql>(&self, sql: &str) -> Option<T> {
        use rusqlite::OptionalExtension;
        self.db.lock().unwrap().query_row(sql, [], |r| r.get(0)).optional().unwrap()
    }

    fn feed_title(&self, id: &str) -> Option<String> {
        self.one(&format!("SELECT title FROM feeds WHERE id='{id}' AND deleted=0"))
    }

    async fn pair_with(&self, other: &Device) -> String {
        let ticket = other.node.create_invite().unwrap().ticket;
        self.node.pair(&ticket).await.unwrap()
    }

    /// Names of the devices this one lists, sorted.
    fn listed(&self) -> Vec<String> {
        let mut v: Vec<_> = self.store.peers(&self.node.id()).unwrap().into_iter().map(|p| p.name).collect();
        v.sort();
        v
    }

    /// What the Remove button does (`p2p_revoke`).
    fn remove(&self, other: &Device) {
        self.node.remove_peer(&other.node.id()).unwrap();
    }

    /// When this device heard that `other` removed it (0: it hasn't).
    fn removed_me(&self, other: &Device) -> i64 {
        self.one(&format!("SELECT removed_me FROM peer_state WHERE node_id='{}'", other.node.id())).unwrap_or(0)
    }

    /// When this device removed `other` (0: it hasn't).
    fn removed_by_me(&self, other: &Device) -> i64 {
        self.one(&format!("SELECT removed_by_me FROM peer_state WHERE node_id='{}'", other.node.id())).unwrap_or(0)
    }

    async fn sync(&self) {
        let report = self.node.sync_all().await.unwrap();
        let errors: Vec<_> = self
            .store
            .peers(&self.node.id())
            .unwrap()
            .into_iter()
            .map(|p| p.last_error)
            .filter(|e| !e.is_empty())
            .collect();
        assert_eq!(report.peers_failed, 0, "{report:?} {errors:?}");
    }
}

/// Sync rounds until quiet: each device pulls from each of its peers.
async fn settle(devices: &[&Device]) {
    for _ in 0..3 {
        for d in devices {
            d.sync().await;
        }
    }
}

fn add_feed(d: &Device, id: &str, title: &str, t: i64) {
    d.sql(&format!(
        "INSERT INTO feeds(id, url, title, updated_at, device_id) VALUES('{id}','https://{id}.example/rss','{title}',{t},'dev')
         ON CONFLICT(id) DO UPDATE SET title='{title}', updated_at={t}, dirty=1"
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn lan_three_devices_converge_and_respect_selective_sync() {
    three_devices(&Mode::Lan).await;
}

async fn three_devices(mode: &Mode) {
    let a = Device::new("A", mode).await;
    let b = Device::new("B", mode).await;
    let c = Device::new("C", mode).await;

    assert_eq!(b.pair_with(&a).await, "A");
    assert_eq!(c.pair_with(&b).await, "B");
    settle(&[&a, &b, &c]).await;

    // Peer lists propagate: A learns about C through B, and C can now sync with A directly.
    assert_eq!(a.listed(), ["B", "C"]);
    assert_eq!(c.listed(), ["A", "B"]);

    // Add / edit, relayed A → B → C.
    add_feed(&a, "f1", "Feed one", 10);
    settle(&[&a, &b, &c]).await;
    assert_eq!(c.feed_title("f1").as_deref(), Some("Feed one"));
    add_feed(&c, "f1", "Renamed on C", 20);
    settle(&[&a, &b, &c]).await;
    assert_eq!(a.feed_title("f1").as_deref(), Some("Renamed on C"));

    // Reading progress (books metadata + progress).
    a.sql(
        "INSERT INTO books(id, kind, title, added_at, updated_at, device_id) VALUES('b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1','epub','Book',1,30,'a');
         UPDATE books SET progress=0.5, location='loc', p_updated_at=31, p_device_id='a' WHERE id='b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1';",
    );
    settle(&[&a, &b, &c]).await;
    assert_eq!(
        c.one::<f64>(
            "SELECT progress FROM books WHERE id='b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1'"
        ),
        Some(0.5)
    );

    // Delete.
    a.sql("UPDATE feeds SET deleted=1, updated_at=40 WHERE id='f1'");
    settle(&[&a, &b, &c]).await;
    assert_eq!(c.feed_title("f1"), None);
    assert_eq!(b.feed_title("f1"), None);

    // --- Selective sync: items ---------------------------------------------
    // A local feed never leaves A.
    add_feed(&a, "secret", "Private feed", 50);
    scope::set_item_scope(&a.db.lock().unwrap(), KIND_FEED, "secret", scope::LOCAL).unwrap();
    a.sql("INSERT INTO article_state(id, feed_id, read, updated_at, device_id) VALUES('s1','secret',1,51,'a')");
    settle(&[&a, &b, &c]).await;
    assert_eq!(b.feed_title("secret"), None);
    assert_eq!(c.feed_title("secret"), None);
    assert_eq!(c.one::<i64>("SELECT COUNT(*) FROM article_state WHERE id='s1'"), Some(0), "children follow the feed");

    // Flipping it to synced shares it (and its read state).
    scope::set_item_scope(&a.db.lock().unwrap(), KIND_FEED, "secret", scope::SYNCED).unwrap();
    settle(&[&a, &b, &c]).await;
    assert_eq!(c.feed_title("secret").as_deref(), Some("Private feed"));
    assert_eq!(c.one::<bool>("SELECT read FROM article_state WHERE id='s1'"), Some(true));

    // synced → local freezes: others keep their copy, but A's later edits stay on A,
    // and A ignores edits from the others.
    scope::set_item_scope(&a.db.lock().unwrap(), KIND_FEED, "secret", scope::LOCAL).unwrap();
    add_feed(&a, "secret", "Edited on A only", 60);
    add_feed(&b, "secret", "Edited on B", 70);
    settle(&[&a, &b, &c]).await;
    assert_eq!(a.feed_title("secret").as_deref(), Some("Edited on A only"));
    assert_eq!(c.feed_title("secret").as_deref(), Some("Edited on B"));

    // --- Selective sync: categories ----------------------------------------
    // C turns off reading progress: it neither receives nor sends it.
    scope::set_kind_enabled(&c.db.lock().unwrap(), KIND_BOOK_PROGRESS, false).unwrap();
    a.sql("UPDATE books SET progress=0.9, p_updated_at=80, p_device_id='a' WHERE id='b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1'");
    c.sql(
        "INSERT INTO books(id, kind, title, added_at, updated_at, device_id) VALUES('b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2','pdf','C book',1,81,'c');
           UPDATE books SET progress=0.2, p_updated_at=82, p_device_id='c' WHERE id='b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2';",
    );
    settle(&[&a, &b, &c]).await;
    assert_eq!(
        c.one::<f64>(
            "SELECT progress FROM books WHERE id='b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1'"
        ),
        Some(0.5),
        "C didn't accept progress"
    );
    assert_eq!(
        a.one::<String>(
            "SELECT title FROM books WHERE id='b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2'"
        )
        .as_deref(),
        Some("C book"),
        "books still sync"
    );
    assert_eq!(
        a.one::<f64>(
            "SELECT progress FROM books WHERE id='b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2'"
        ),
        Some(0.0),
        "C didn't send progress"
    );

    // Turning it back on catches up both ways.
    scope::set_kind_enabled(&c.db.lock().unwrap(), KIND_BOOK_PROGRESS, true).unwrap();
    settle(&[&a, &b, &c]).await;
    assert_eq!(
        c.one::<f64>(
            "SELECT progress FROM books WHERE id='b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1'"
        ),
        Some(0.9)
    );
    assert_eq!(
        a.one::<f64>(
            "SELECT progress FROM books WHERE id='b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2'"
        ),
        Some(0.2)
    );

    // --- Revocation ----------------------------------------------------------
    // A synced tombstone, as an older version's Remove wrote it: still honoured.
    let c_id = c.node.id();
    a.node.store().revoke_peer(&c_id).unwrap();
    settle(&[&a, &b]).await;
    assert!(!b.node.store().is_peer(&c_id).unwrap(), "revocation propagates");
    assert!(c.node.sync_peer(&b.node.id()).await.is_err(), "B refuses C");

    for d in [&a, &b, &c] {
        d.node.shutdown().await;
    }
}

/// Wait for `cond` without syncing from this side (an announce is a poke, so the other
/// device pulls on its own).
async fn eventually(what: &str, cond: impl Fn() -> bool) {
    for _ in 0..100 {
        if cond() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("timed out waiting: {what}");
}

/// Issue #44: A, B and C are paired; A revokes C. A far-future trust record for C on B
/// doesn't undo it, the revocation reaches B without B syncing, and pairing C again
/// brings it back everywhere. Remove no longer revokes (it unpairs two devices only), but
/// devices on older versions still write these tombstones, so they must still hold.
#[tokio::test(flavor = "multi_thread")]
async fn lan_revocation_sticks_and_a_re_pair_clears_it() {
    let mode = Mode::Lan;
    let (a, b, c) = (Device::new("A", &mode).await, Device::new("B", &mode).await, Device::new("C", &mode).await);
    a.pair_with(&b).await;
    b.pair_with(&c).await;
    settle(&[&a, &b, &c]).await;
    let c_id = c.node.id();
    assert!(a.store.is_peer(&c_id).unwrap());

    // C never receives the record about itself.
    assert_eq!(c.one::<i64>(&format!("SELECT COUNT(*) FROM peers WHERE node_id='{c_id}'")), Some(0));

    // C (a modified client) tries to plant a far-future trust record about itself on B.
    // B drops it: a device doesn't vouch for itself.
    c.sql(&format!(
        "INSERT INTO peers(node_id, name, updated_at, device_id) VALUES('{c_id}', 'C', 9000000000000000, 'zzz')"
    ));
    b.node.sync_peer(&c_id).await.unwrap();
    assert_ne!(b.one::<i64>(&format!("SELECT updated_at FROM peers WHERE node_id='{c_id}'")), Some(9000000000000000));
    // The same record relayed by a trusted device (C's collaborator, or a fast clock)
    // still can't undo the revocation below.
    b.sql(&format!("UPDATE peers SET updated_at=9000000000000000, device_id='zzz' WHERE node_id='{c_id}'"));

    // A revokes C and announces it: B pulls on its own.
    a.store.revoke_peer(&c_id).unwrap();
    a.node.announce();
    eventually("B hears of the revocation", || !b.store.is_peer(&c_id).unwrap()).await;
    settle(&[&a, &b]).await;
    assert!(!a.store.is_peer(&c_id).unwrap(), "the planted record did not undo the revocation");
    assert!(!b.store.is_peer(&c_id).unwrap());
    assert!(c.node.sync_peer(&b.node.id()).await.is_err(), "B refuses C");
    assert!(c.node.sync_peer(&a.node.id()).await.is_err(), "A refuses C");

    // A pull from C that was already on its way when C was revoked is refused.
    let page = super::store::Page { records: vec![], cursor: 0, more: false };
    assert!(a.store.apply_page(&c_id, &page).is_err());

    // Pairing C again on A (A hosting the invite) clears the revocation on B too, without
    // B syncing.
    c.pair_with(&a).await;
    eventually("B trusts C again", || b.store.is_peer(&c_id).unwrap()).await;
    c.sync().await;
    settle(&[&a, &b, &c]).await;
    assert!(a.store.is_peer(&c_id).unwrap() && b.store.is_peer(&c_id).unwrap());

    // A second cycle, re-paired from the joining side this time.
    b.store.revoke_peer(&c_id).unwrap();
    b.node.announce();
    eventually("A hears of the second revocation", || !a.store.is_peer(&c_id).unwrap()).await;
    a.pair_with(&c).await;
    eventually("B trusts C again", || b.store.is_peer(&c_id).unwrap()).await;
    settle(&[&a, &b, &c]).await;
    assert!(a.store.is_peer(&c_id).unwrap() && b.store.is_peer(&c_id).unwrap());

    // Nobody serves C the record about itself.
    for d in [&a, &b] {
        let page = d.store.serve_pull(&c_id, 0, &[KIND_PEER.to_string()], 1000).unwrap();
        assert!(page.records.iter().all(|r| r.id != c_id));
        assert!(!page.records.is_empty());
    }

    for d in [&a, &b, &c] {
        d.node.shutdown().await;
    }
}

/// An older version's Remove: A revokes B with a synced tombstone, so C drops B too. When
/// B next syncs, A and C both say so, and B drops them from its own list, only there: A
/// and C still trust each other. Pairing B with A again lists A at once, and C at B's
/// next Sync now, once C has heard of the re-pair.
#[tokio::test(flavor = "multi_thread")]
async fn lan_a_removed_device_drops_the_devices_that_removed_it() {
    let mode = Mode::Lan;
    let (a, b, c) = (Device::new("A", &mode).await, Device::new("B", &mode).await, Device::new("C", &mode).await);
    a.pair_with(&b).await;
    b.pair_with(&c).await;
    settle(&[&a, &b, &c]).await;
    let (a_id, b_id, c_id) = (a.node.id(), b.node.id(), c.node.id());

    a.store.revoke_peer(&b_id).unwrap();
    a.node.announce();
    eventually("C hears B was removed", || !c.store.is_peer(&b_id).unwrap()).await;

    let report = b.node.sync_all().await.unwrap();
    let mut removed_by = report.removed_by.clone();
    removed_by.sort();
    assert_eq!(removed_by, ["A", "C"], "{report:?}");
    assert_eq!(report.peers_failed, 0, "{report:?}");
    assert!(b.store.peers(&b_id).unwrap().is_empty(), "B no longer lists them");
    assert!(!b.store.is_peer(&a_id).unwrap() && !b.store.is_peer(&c_id).unwrap());
    // B's next round asks them again, quietly: still removed, so still off the list, and
    // nothing new to report.
    let again = b.node.sync_all().await.unwrap();
    assert!(again.removed_by.is_empty() && again.peers_failed == 0 && again.peers_ok == 0, "{again:?}");
    assert!(b.store.peers(&b_id).unwrap().is_empty());

    // B dropped them here only: A and C still trust each other and sync.
    assert!(c.store.is_peer(&a_id).unwrap() && a.store.is_peer(&c_id).unwrap());
    settle(&[&a, &c]).await;

    // Pairing B with A again lists A at once. C, not yet: pairing with A says nothing
    // about C.
    b.pair_with(&a).await;
    assert!(b.store.is_peer(&a_id).unwrap() && !b.store.is_peer(&c_id).unwrap());
    eventually("C trusts B again", || c.store.is_peer(&b_id).unwrap()).await;
    // C has heard of the re-pair, so Sync now asking it again lists it, quietly.
    let report = b.node.sync_all().await.unwrap();
    assert!(report.removed_by.is_empty() && report.peers_failed == 0, "{report:?}");
    assert!(b.store.is_peer(&c_id).unwrap(), "Sync now asks C again");
    settle(&[&a, &b, &c]).await;
    assert_eq!(b.store.peers(&b_id).unwrap().len(), 2);

    // A stale "removed": B marked C (say C hadn't heard of the re-pair yet) but C trusts B.
    // B still accepts C, and C syncing with B puts C back on B's list.
    b.store.mark_removed_me(&c_id).unwrap();
    assert!(!b.store.is_peer(&c_id).unwrap());
    c.node.sync_peer(&b_id).await.unwrap();
    assert!(b.store.is_peer(&c_id).unwrap(), "C pulling clears the stale mark");
    assert_eq!(b.store.peers(&b_id).unwrap().len(), 2);
    // Or B's own Sync now does, by asking again; nothing is reported as removed.
    b.store.mark_removed_me(&a_id).unwrap();
    assert!(!b.store.is_peer(&a_id).unwrap());
    let report = b.node.sync_all().await.unwrap();
    assert!(report.removed_by.is_empty() && report.peers_failed == 0, "{report:?}");
    assert!(b.store.is_peer(&a_id).unwrap(), "Sync now asks a stale remover again");
    assert_eq!(b.store.peers(&b_id).unwrap().len(), 2);

    for dev in [&a, &b, &c] {
        dev.node.shutdown().await;
    }
}

/// B pairs with A again, but A hasn't stored that yet (a code pairing's host can lag its
/// joiner): A's "removed" is stale, so B's first sync doesn't drop A for it.
#[tokio::test(flavor = "multi_thread")]
async fn lan_a_stale_removed_right_after_pairing_is_not_acted_on() {
    let mode = Mode::Lan;
    let (a, b) = (Device::new("A", &mode).await, Device::new("B", &mode).await);
    a.pair_with(&b).await;
    settle(&[&a, &b]).await;
    let (a_id, b_id) = (a.node.id(), b.node.id());
    a.store.remove_peer(&b_id).unwrap();

    b.store.add_peer_at(&a_id, "A", None).unwrap();
    let err = b.node.sync_after_pairing(&a_id, true).await.unwrap_err();
    assert!(err.is::<super::RemovedUs>(), "{err:#}");
    assert!(b.store.is_peer(&a_id).unwrap(), "A stays listed after a fresh pairing");
    assert_eq!(b.store.peers(&b_id).unwrap().len(), 1);

    for dev in [&a, &b] {
        dev.node.shutdown().await;
    }
}

// ---- Remove: unpairs two devices only ----------------------------------------

/// A, B and C, each listing the other two.
async fn three_paired() -> (Device, Device, Device) {
    let mode = Mode::Lan;
    let (a, b, c) = (Device::new("A", &mode).await, Device::new("B", &mode).await, Device::new("C", &mode).await);
    a.pair_with(&b).await;
    b.pair_with(&c).await;
    settle(&[&a, &b, &c]).await;
    assert_eq!(a.listed(), ["B", "C"]);
    assert_eq!(b.listed(), ["A", "C"]);
    assert_eq!(c.listed(), ["A", "B"]);
    (a, b, c)
}

type Reports = tokio::sync::broadcast::Receiver<super::SyncReport>;

/// The next report of a pull a peer started that `want` accepts; earlier ones are skipped.
async fn next_report(rx: &mut Reports, what: &str, want: impl Fn(&super::SyncReport) -> bool) -> super::SyncReport {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let report = tokio::time::timeout_at(deadline, rx.recv())
            .await
            .unwrap_or_else(|_| panic!("timed out waiting: {what}"))
            .unwrap();
        if want(&report) {
            return report;
        }
    }
}

/// Watch `rx` for `secs`: no report says some device removed this one. A lagged receiver
/// missed reports, so that fails too.
async fn assert_not_told_removed(rx: &mut Reports, secs: u64) {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(secs);
    loop {
        match tokio::time::timeout_at(deadline, rx.recv()).await {
            Err(_) => return,
            Ok(Ok(report)) => assert!(report.removed_by.is_empty(), "{report:?}"),
            Ok(Err(e)) => panic!("{e}"),
        }
    }
}

/// Where the `peer` record about `id` sits in `d`'s changelog.
fn peer_seq(d: &Device, id: &str) -> Option<i64> {
    d.one(&format!("SELECT seq FROM changelog WHERE kind='peer' AND id='{id}'"))
}

/// The lasting check after pairing again (a quiet window alone would pass if a bogus
/// report came late): a round on each side says nobody removed anyone, and both list each
/// other with no removal flag left.
async fn assert_paired_again(x: &Device, y: &Device) {
    for (d, other) in [(x, y), (y, x)] {
        let report = d.node.sync_all().await.unwrap();
        assert!(report.removed_by.is_empty() && report.peers_failed == 0, "{report:?}");
        assert!(d.store.is_peer(&other.node.id()).unwrap());
        assert_eq!((d.removed_me(other), d.removed_by_me(other)), (0, 0));
    }
}

fn empty_page() -> super::store::Page {
    super::store::Page { records: vec![], cursor: 0, more: false }
}

/// A, B and C are paired; A removes B. B hears at once (A pokes it) and drops A. C keeps
/// both, nothing about it is synced, and C still syncs with each of them.
#[tokio::test(flavor = "multi_thread")]
async fn lan_remove_unpairs_only_the_two_devices() {
    let (a, b, c) = three_paired().await;
    let (a_id, b_id, c_id) = (a.node.id(), b.node.id(), c.node.id());
    let (seq, b_seq) = (a.store.max_seq().unwrap(), peer_seq(&a, &b_id));
    let mut b_events = b.node.sync_events();

    a.remove(&b);
    // Nothing for the other devices to pull: removing is local to A.
    assert_eq!(a.store.max_seq().unwrap(), seq);
    assert_eq!(peer_seq(&a, &b_id), b_seq);
    assert_eq!(a.listed(), ["C"]);
    assert!(!a.store.is_peer(&b_id).unwrap() && !a.store.trusts(&b_id).unwrap());

    // B hears from A's poke, without syncing, and says so.
    eventually("B drops A", || !b.store.is_peer(&a_id).unwrap()).await;
    let told = next_report(&mut b_events, "B is told", |r| !r.removed_by.is_empty()).await;
    assert_eq!(told.removed_by, ["A"]);
    assert_eq!(b.listed(), ["C"]);

    // C keeps both, and no device holds a tombstone for anyone.
    assert_eq!(c.listed(), ["A", "B"]);
    assert!(c.store.trusts(&a_id).unwrap() && c.store.trusts(&b_id).unwrap());
    for (d, others) in [(&a, [&b_id, &c_id]), (&b, [&a_id, &c_id]), (&c, [&a_id, &b_id])] {
        for id in others {
            assert_eq!(d.one::<i64>(&format!("SELECT deleted FROM peers WHERE node_id='{id}'")), Some(0));
        }
    }

    // C still syncs with each of them, both ways.
    add_feed(&a, "fa", "From A", 10);
    c.sync().await;
    assert_eq!(c.feed_title("fa").as_deref(), Some("From A"));
    add_feed(&b, "fb", "From B", 11);
    c.sync().await;
    assert_eq!(c.feed_title("fb").as_deref(), Some("From B"));
    add_feed(&c, "fc", "From C", 12);
    a.sync().await;
    b.sync().await;
    assert_eq!(a.feed_title("fc").as_deref(), Some("From C"));
    assert_eq!(b.feed_title("fc").as_deref(), Some("From C"));
    // Accepted: A and B still get each other's changes, relayed through C.
    settle(&[&a, &b, &c]).await;
    assert_eq!(b.feed_title("fa").as_deref(), Some("From A"));
    assert_eq!(a.feed_title("fb").as_deref(), Some("From B"));

    // A refuses B. B's Sync now asks A again, and that stays quiet: no second message.
    let report = b.node.sync_all().await.unwrap();
    assert!(report.removed_by.is_empty() && report.peers_failed == 0 && report.peers_ok == 1, "{report:?}");
    assert_eq!(b.listed(), ["C"]);
    assert!(a.store.apply_page(&b_id, &empty_page()).is_err(), "A takes no pull from B");
    // A never asks B again.
    assert!(a.store.removed_me_peers().unwrap().is_empty());

    // A device A has never paired with (it thinks it has) is refused, but not told it was
    // removed, so it keeps A.
    let d = Device::new("D", &Mode::Lan).await;
    d.sql(&format!("INSERT INTO peers(node_id, name, updated_at, device_id) VALUES('{a_id}', 'A', 1, 'x')"));
    d.store.set_peer_addr(&a_id, &serde_json::to_string(&a.node.endpoint().addr()).unwrap()).unwrap();
    let err = d.node.sync_peer(&a_id).await.unwrap_err();
    assert!(!err.is::<super::RemovedUs>(), "{err:#}");
    assert!(d.store.is_peer(&a_id).unwrap());

    for dev in [&a, &b, &c, &d] {
        dev.node.shutdown().await;
    }
}

/// A removes B while B can't hear it (offline; here, A doesn't poke). A refuses B from then
/// on, on a connection that was already open too, and B finds out at its own next sync.
#[tokio::test(flavor = "multi_thread")]
async fn lan_a_removed_device_hears_at_its_next_sync() {
    let (mut a, b) = (Device::new("A", &Mode::Lan).await, Device::new("B", &Mode::Lan).await);
    // Fetch by hand only: a sync would otherwise bring the files along.
    crate::db::meta_set(&b.db.lock().unwrap(), "download_policy", scope::DOWNLOAD_NEVER).unwrap();
    b.pair_with(&a).await;
    let (before, book) = (a.add_book(&random_bytes(64 * 1024)), a.add_book(&random_bytes(64 * 1024)));
    settle(&[&a, &b]).await;
    let (a_id, b_id) = (a.node.id(), b.node.id());
    b.node.fetch_blob(&before).await.unwrap();

    // A sync connection from B to A, open when A removes B.
    let conn = b.node.connect_peer(&a_id).await.unwrap();
    let pull = SyncRequest::Pull { since: 0, kinds: b.store.enabled_kinds().unwrap(), limit: 10 };
    let _: SyncResponse = super::request(&conn, &pull).await.unwrap();

    a.store.remove_peer(&b_id).unwrap();
    assert!(super::request::<_, SyncResponse>(&conn, &pull).await.is_err());
    assert!(super::removed_us(&conn).await, "the open connection is told B was removed");
    assert!(b.node.fetch_blob(&book).await.is_err(), "A serves B no files");
    assert!(!b.book_path(&book).exists());
    assert!(a.store.apply_page(&b_id, &empty_page()).is_err(), "A takes no pull from B");
    assert!(b.store.is_peer(&a_id).unwrap(), "B hasn't heard yet");
    assert!(!a.store.has_peers().unwrap(), "A has no one left to sync with");
    assert!(a.store.has_any_pairing().unwrap(), "but still starts its node, to tell B when B dials");

    // A restarts before B dials it again (at A's new address): still removed.
    a.restart(&Mode::Lan).await;
    b.store.set_peer_addr(&a_id, &serde_json::to_string(&a.node.endpoint().addr()).unwrap()).unwrap();
    let report = b.node.sync_all().await.unwrap();
    assert_eq!(report.removed_by, ["A"], "{report:?}");
    assert_eq!(report.peers_failed, 0, "{report:?}");
    assert!(b.listed().is_empty());
    let again = b.node.sync_all().await.unwrap();
    assert!(again.removed_by.is_empty() && again.peers_failed == 0 && again.peers_ok == 0, "{again:?}");
    assert!(a.one::<i64>(&format!("SELECT removed_by_me FROM peer_state WHERE node_id='{b_id}'")).unwrap() > 0);
    assert!(b.removed_me(&a) > 0);

    for dev in [&a, &b] {
        dev.node.shutdown().await;
    }
}

/// A removes B while B is away, so B doesn't hear; then B removes A too. B's poke to tell
/// A is refused (A removed B), which is no news: B, the poker, marks nothing. Neither asks
/// the other again, and C keeps syncing with both.
#[tokio::test(flavor = "multi_thread")]
async fn lan_mutual_removal_is_quiet() {
    let (a, b, c) = three_paired().await;
    let (a_id, b_id) = (a.node.id(), b.node.id());
    a.store.remove_peer(&b_id).unwrap();
    b.store.remove_peer(&a_id).unwrap();
    // What `remove` does in the background, awaited.
    assert!(b.node.poke(&a_id).await.is_err(), "A refuses B");
    assert_eq!(b.removed_me(&a), 0, "the refused poker marks nothing");
    assert!(a.node.poke(&b_id).await.is_err(), "B refuses A");
    assert_eq!(a.removed_me(&b), 0, "the refused poker marks nothing");

    // Had A heard from B first, it would hold both marks for B: still never asked again.
    a.store.mark_removed_me(&b_id).unwrap();
    assert!(!a.store.trusts(&b_id).unwrap() && !b.store.trusts(&a_id).unwrap());
    assert!(a.store.removed_me_peers().unwrap().is_empty(), "A never asks a device it removed");
    for d in [&a, &b] {
        let report = d.node.sync_all().await.unwrap();
        assert!(report.removed_by.is_empty() && report.peers_failed == 0 && report.peers_ok == 1, "{report:?}");
        assert_eq!(d.listed(), ["C"]);
    }

    assert_eq!(c.listed(), ["A", "B"]);
    add_feed(&c, "fc", "From C", 10);
    a.sync().await;
    b.sync().await;
    assert_eq!(a.feed_title("fc").as_deref(), Some("From C"));
    assert_eq!(b.feed_title("fc").as_deref(), Some("From C"));

    for dev in [&a, &b, &c] {
        dev.node.shutdown().await;
    }
}

/// A and B removed each other. Pairing again by ticket (A, a remover, joining B's) clears
/// every flag on both sides, and they sync directly.
#[tokio::test(flavor = "multi_thread")]
async fn lan_mutual_removal_then_pairing_again_restores_both() {
    let (a, b) = (Device::new("A", &Mode::Lan).await, Device::new("B", &Mode::Lan).await);
    b.pair_with(&a).await;
    settle(&[&a, &b]).await;
    let a_id = a.node.id();
    a.remove(&b);
    eventually("B drops A", || !b.store.is_peer(&a_id).unwrap()).await;
    b.remove(&a);
    assert!(a.removed_by_me(&b) > 0 && b.removed_me(&a) > 0 && b.removed_by_me(&a) > 0);

    let (mut a_events, mut b_events) = (a.node.sync_events(), b.node.sync_events());
    a.pair_with(&b).await;
    eventually("B lists A", || b.store.is_peer(&a_id).unwrap()).await;
    tokio::join!(assert_not_told_removed(&mut a_events, 2), assert_not_told_removed(&mut b_events, 2));
    assert_paired_again(&a, &b).await;
    add_feed(&a, "fa", "From A", 10);
    b.node.sync_peer(&a_id).await.unwrap();
    assert_eq!(b.feed_title("fa").as_deref(), Some("From A"));

    for dev in [&a, &b] {
        dev.node.shutdown().await;
    }
}

/// A removes B while B is in the middle of a round: B is told once. B's round hears it;
/// A's poke arrives during the round (held open here by holding B's sync lock around its
/// pull from A), doesn't list A again, and the pull it queues is dropped.
#[tokio::test(flavor = "multi_thread")]
async fn lan_a_remove_during_a_round_is_told_once() {
    let (a, b) = (Device::new("A", &Mode::Lan).await, Device::new("B", &Mode::Lan).await);
    b.pair_with(&a).await;
    settle(&[&a, &b]).await;
    let (a_id, b_id) = (a.node.id(), b.node.id());
    let mut b_events = b.node.sync_events();
    a.store.remove_peer(&b_id).unwrap();
    let seq = {
        let _round = b.node.sync_lock.lock().await;
        let err = b.node.sync_peer(&a_id).await.unwrap_err();
        assert!(err.is::<super::RemovedUs>(), "{err:#}");
        let seq = peer_seq(&b, &a_id);
        a.node.poke(&b_id).await.unwrap();
        assert!(b.removed_me(&a) > 0, "A's poke doesn't clear the mark");
        seq
    };
    assert_not_told_removed(&mut b_events, 2).await;
    assert!(b.removed_me(&a) > 0 && !b.store.is_peer(&a_id).unwrap());
    assert_eq!(peer_seq(&b, &a_id), seq, "A's record isn't logged again");

    for dev in [&a, &b] {
        dev.node.shutdown().await;
    }
}

/// B's only peer was A, and A removed it while B was away. B still has someone to ask (it
/// trusts A), is told once, then its rounds are quiet. A late poke from A neither lists A
/// again nor says it twice.
#[tokio::test(flavor = "multi_thread")]
async fn lan_a_device_whose_only_peer_removed_it() {
    let (a, b) = (Device::new("A", &Mode::Lan).await, Device::new("B", &Mode::Lan).await);
    b.pair_with(&a).await;
    settle(&[&a, &b]).await;
    let (a_id, b_id) = (a.node.id(), b.node.id());
    a.store.remove_peer(&b_id).unwrap();

    let report = b.node.sync_all().await.unwrap();
    assert_eq!(report.removed_by, ["A"], "{report:?}");
    assert!(b.store.has_peers().unwrap());
    let again = b.node.sync_all().await.unwrap();
    assert!(again.removed_by.is_empty() && again.peers_ok == 0 && again.peers_failed == 0, "{again:?}");
    assert!(b.listed().is_empty());

    let (mark, seq) = (b.removed_me(&a), peer_seq(&b, &a_id));
    assert!(b.node.queued_pull(&a_id, super::PullReason::Poke).await.is_none(), "a pull from A is dropped");
    let mut b_events = b.node.sync_events();
    a.node.poke(&b_id).await.unwrap();
    assert_not_told_removed(&mut b_events, 2).await;
    assert_eq!(b.removed_me(&a), mark);
    assert_eq!(peer_seq(&b, &a_id), seq, "A's record isn't logged again");
    assert!(b.listed().is_empty());

    for dev in [&a, &b] {
        dev.node.shutdown().await;
    }
}

/// A removed B; then C, on an older version, revokes B for everyone and goes away. E, paired
/// with A, hears of that revocation through A: A passes the tombstone on, though it no
/// longer passes on B's live record.
#[tokio::test(flavor = "multi_thread")]
async fn lan_an_older_versions_revocation_passes_through_a_remover() {
    let (a, b, c) = three_paired().await;
    let (a_id, b_id, c_id) = (a.node.id(), b.node.id(), c.node.id());
    let e = Device::new("E", &Mode::Lan).await;
    e.pair_with(&a).await;
    assert!(e.store.trusts(&b_id).unwrap());
    a.remove(&b);
    eventually("B drops A", || !b.store.is_peer(&a_id).unwrap()).await;

    c.store.revoke_peer(&b_id).unwrap();
    a.node.sync_peer(&c_id).await.unwrap();
    assert_eq!(a.one::<i64>(&format!("SELECT deleted FROM peers WHERE node_id='{b_id}'")), Some(1));
    c.node.shutdown().await;
    e.node.sync_peer(&a_id).await.unwrap();
    assert!(!e.store.trusts(&b_id).unwrap(), "E hears of the revocation through A");

    for dev in [&a, &b, &e] {
        dev.node.shutdown().await;
    }
}

/// Sync now asks a device that removed this one again, but gives one that doesn't answer
/// only `RECHECK_CONNECT_TIMEOUT`, not the full connect timeout.
#[tokio::test(flavor = "multi_thread")]
async fn lan_sync_now_waits_briefly_for_a_silent_remover() {
    let (a, b) = (Device::new("A", &Mode::Lan).await, Device::new("B", &Mode::Lan).await);
    b.pair_with(&a).await;
    settle(&[&a, &b]).await;
    let a_id = a.node.id();
    a.store.remove_peer(&b.node.id()).unwrap();
    assert_eq!(b.node.sync_all().await.unwrap().removed_by, ["A"]);

    // A goes quiet: B's address for it now leads to a socket that never answers.
    let silent = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let addr =
        iroh::EndpointAddr::from_parts(a.node.endpoint().id(), [iroh::TransportAddr::Ip(silent.local_addr().unwrap())]);
    a.node.shutdown().await;
    b.store.set_peer_addr(&a_id, &serde_json::to_string(&addr).unwrap()).unwrap();
    let started = std::time::Instant::now();
    let report = b.node.sync_all().await.unwrap();
    let took = started.elapsed();
    assert!(took >= std::time::Duration::from_secs(4) && took < std::time::Duration::from_secs(10), "{took:?}");
    assert!(report.removed_by.is_empty() && report.peers_failed == 0, "{report:?}");
    assert!(b.removed_me(&a) > 0);

    b.node.shutdown().await;
}

/// After A removed B: pairing B with another device leaves A off B's list (that pairing
/// says nothing about A), and pairing A and B again restores both, directly. A device that
/// pulled from B meanwhile gets A's record then.
#[tokio::test(flavor = "multi_thread")]
async fn lan_pairing_again_undoes_a_remove() {
    let (a, b, c) = three_paired().await;
    let (a_id, b_id) = (a.node.id(), b.node.id());
    a.remove(&b);
    eventually("B drops A", || !b.store.is_peer(&a_id).unwrap()).await;

    let e = Device::new("E", &Mode::Lan).await;
    e.pair_with(&b).await;
    assert!(!b.store.is_peer(&a_id).unwrap() && b.removed_me(&a) > 0, "A stays off B's list");
    let has_a = |d: &Device| d.one::<i64>(&format!("SELECT COUNT(*) FROM peers WHERE node_id='{a_id}'")) == Some(1);
    e.node.sync_peer(&b_id).await.unwrap();
    assert!(!has_a(&e), "B doesn't vouch for A meanwhile");

    let (mut a_events, mut b_events) = (a.node.sync_events(), b.node.sync_events());
    b.pair_with(&a).await;
    assert!(a.store.is_peer(&b_id).unwrap() && a.store.trusts(&b_id).unwrap());
    assert!(b.store.is_peer(&a_id).unwrap() && b.store.trusts(&a_id).unwrap());
    add_feed(&a, "fa", "From A", 10);
    b.node.sync_peer(&a_id).await.unwrap();
    assert_eq!(b.feed_title("fa").as_deref(), Some("From A"));
    add_feed(&b, "fb", "From B", 11);
    a.node.sync_peer(&b_id).await.unwrap();
    assert_eq!(a.feed_title("fb").as_deref(), Some("From B"));
    let report = b.node.sync_all().await.unwrap();
    assert!(report.removed_by.is_empty() && report.peers_failed == 0, "{report:?}");
    tokio::join!(assert_not_told_removed(&mut a_events, 2), assert_not_told_removed(&mut b_events, 2));
    e.node.sync_peer(&b_id).await.unwrap();
    assert!(has_a(&e), "pairing again re-logs A's record on B");
    assert_paired_again(&a, &b).await;

    for dev in [&a, &b, &c, &e] {
        dev.node.shutdown().await;
    }
}

/// Whether `d` has any record of the device `of`.
fn knows(d: &Device, of: &Device) -> bool {
    d.one::<i64>(&format!("SELECT COUNT(*) FROM peers WHERE node_id='{}'", of.node.id())) == Some(1)
}

/// A removed B. A device that pairs with A afterwards doesn't inherit B, which would never
/// hear of it and refuse it; nor does one that pairs with B inherit A. Once A and B pair
/// again, each passes the other on.
#[tokio::test(flavor = "multi_thread")]
async fn lan_a_new_device_does_not_inherit_a_removed_one() {
    let mode = Mode::Lan;
    let (a, b) = (Device::new("A", &mode).await, Device::new("B", &mode).await);
    b.pair_with(&a).await;
    settle(&[&a, &b]).await;
    let (a_id, b_id) = (a.node.id(), b.node.id());
    a.remove(&b);
    eventually("B drops A", || !b.store.is_peer(&a_id).unwrap()).await;

    let (d, e) = (Device::new("D", &mode).await, Device::new("E", &mode).await);
    d.pair_with(&a).await;
    e.pair_with(&b).await;
    d.sync().await;
    e.sync().await;
    assert_eq!(d.listed(), ["A"]);
    assert_eq!(e.listed(), ["B"]);
    assert!(!knows(&d, &b) && !knows(&e, &a));

    // Pairing A and B again: D and E, which pulled past those records, get them now (and
    // each other, which A and B now pass on).
    b.pair_with(&a).await;
    a.node.sync_peer(&b_id).await.unwrap();
    // Only from A and B: D may already list E before E has heard of D.
    d.node.sync_peer(&a_id).await.unwrap();
    e.node.sync_peer(&b_id).await.unwrap();
    assert_eq!(d.listed(), ["A", "B", "E"]);
    assert_eq!(e.listed(), ["A", "B", "D"]);
    d.node.sync_peer(&b_id).await.unwrap();
    e.node.sync_peer(&a_id).await.unwrap();

    for dev in [&a, &b, &d, &e] {
        dev.node.shutdown().await;
    }
}

/// A removed B, then D pairs with A. D doesn't get B from A, but C (paired with both) passes
/// each of B and D on to the other, and they sync directly.
#[tokio::test(flavor = "multi_thread")]
async fn lan_a_device_paired_after_a_remove_meets_it_through_others() {
    let (a, b, c) = three_paired().await;
    let (a_id, b_id) = (a.node.id(), b.node.id());
    a.remove(&b);
    eventually("B drops A", || !b.store.is_peer(&a_id).unwrap()).await;

    let d = Device::new("D", &Mode::Lan).await;
    d.pair_with(&a).await;
    assert_eq!(d.listed(), ["A", "C"]);
    assert!(!knows(&d, &b));

    // C hears of D from A, B from C; D hears of B from C, and dials it the round after.
    c.sync().await;
    b.sync().await;
    d.sync().await;
    d.sync().await;
    assert_eq!(d.listed(), ["A", "B", "C"]);
    assert_eq!(b.listed(), ["C", "D"]);
    let d_id = d.node.id();
    d.node.sync_peer(&b_id).await.unwrap();
    b.node.sync_peer(&d_id).await.unwrap();
    assert!(!a.store.is_peer(&b_id).unwrap() && !b.store.is_peer(&a_id).unwrap());

    for dev in [&a, &b, &c, &d] {
        dev.node.shutdown().await;
    }
}

/// B holds a stale "A removed me" mark, so it doesn't pass A on, and E pairs with B
/// meanwhile. A pulling from B clears the mark and logs A's record again, so E gets it.
#[tokio::test(flavor = "multi_thread")]
async fn lan_a_healed_mark_passes_the_peer_on_again() {
    let mode = Mode::Lan;
    let (a, b) = (Device::new("A", &mode).await, Device::new("B", &mode).await);
    b.pair_with(&a).await;
    settle(&[&a, &b]).await;
    let b_id = b.node.id();
    b.store.mark_removed_me(&a.node.id()).unwrap();

    let e = Device::new("E", &mode).await;
    e.pair_with(&b).await;
    assert!(!knows(&e, &a));
    a.node.sync_peer(&b_id).await.unwrap();
    assert!(b.store.is_peer(&a.node.id()).unwrap(), "A pulling cleared the mark");
    e.node.sync_peer(&b_id).await.unwrap();
    assert!(knows(&e, &a));

    // The same when B's own Sync now asks A again and A answers.
    b.store.mark_removed_me(&a.node.id()).unwrap();
    let f = Device::new("F", &mode).await;
    f.pair_with(&b).await;
    assert!(!knows(&f, &a));
    let report = b.node.sync_all().await.unwrap();
    assert!(report.removed_by.is_empty() && report.peers_failed == 0, "{report:?}");
    assert!(b.store.is_peer(&a.node.id()).unwrap(), "Sync now cleared the mark");
    f.node.sync_peer(&b_id).await.unwrap();
    assert!(knows(&f, &a));

    for dev in [&a, &b, &e, &f] {
        dev.node.shutdown().await;
    }
}

/// A pull a peer queued, for a device removed here since: dropped without a word.
#[tokio::test(flavor = "multi_thread")]
async fn lan_a_pull_queued_for_a_removed_device_is_dropped() {
    let (a, b) = (Device::new("A", &Mode::Lan).await, Device::new("B", &Mode::Lan).await);
    b.pair_with(&a).await;
    settle(&[&a, &b]).await;
    let b_id = b.node.id();
    a.store.remove_peer(&b_id).unwrap();
    assert!(a.node.queued_pull(&b_id, super::PullReason::Poke).await.is_none());
    let last_error = || a.one::<String>(&format!("SELECT last_error FROM peer_state WHERE node_id='{b_id}'"));
    assert_eq!(last_error().as_deref(), Some(""));
    assert!(a.store.remove_peer("no-such-device").is_err());
    assert!(a.node.remove_peer("no-such-device").is_err());

    // Pairing again clears an old error along with the flag.
    a.sql(&format!("UPDATE peer_state SET last_error='timed out connecting' WHERE node_id='{b_id}'"));
    a.store.add_peer_at(&b_id, "B", None).unwrap();
    assert_eq!(last_error().as_deref(), Some(""));
    assert_eq!(a.removed_by_me(&b), 0);

    for dev in [&a, &b] {
        dev.node.shutdown().await;
    }
}

/// The host of a pairing queues a pull from the joiner, which may not have stored the
/// pairing yet. If the joiner had removed the host, it still says so: that answer is stale,
/// so the pull tries once more and never says "removed". Called directly, so the joiner
/// is deterministically behind.
#[tokio::test(flavor = "multi_thread")]
async fn lan_a_pairing_pull_never_says_removed() {
    let (a, b) = (Device::new("A", &Mode::Lan).await, Device::new("B", &Mode::Lan).await);
    b.pair_with(&a).await;
    settle(&[&a, &b]).await;
    let (a_id, b_id) = (a.node.id(), b.node.id());
    a.store.remove_peer(&b_id).unwrap();

    // B hosts a re-pair that A (the joiner) hasn't stored at all.
    b.store.add_peer_at(&a_id, "A", None).unwrap();
    let report = b.node.queued_pull(&a_id, super::PullReason::Paired).await.unwrap();
    assert!(report.removed_by.is_empty() && report.peers_failed == 1, "{report:?}");
    assert_eq!(b.removed_me(&a), 0);
    assert!(b.store.is_peer(&a_id).unwrap());

    // A stores it while B's pull waits to try again.
    let a_store = a.store.clone();
    let b_id2 = b_id.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        a_store.add_peer_at(&b_id2, "B", None).unwrap();
    });
    let report = b.node.queued_pull(&a_id, super::PullReason::Paired).await.unwrap();
    assert!(report.removed_by.is_empty() && report.peers_ok == 1, "{report:?}");

    for dev in [&a, &b] {
        dev.node.shutdown().await;
    }
}

/// A removed B, then joins B's ticket. B (the host) may pull from A before A has stored the
/// pairing; nobody is told "removed", and both list each other.
#[tokio::test(flavor = "multi_thread")]
async fn lan_the_remover_can_pair_again_by_ticket() {
    let (a, b) = (Device::new("A", &Mode::Lan).await, Device::new("B", &Mode::Lan).await);
    b.pair_with(&a).await;
    settle(&[&a, &b]).await;
    let (a_id, b_id) = (a.node.id(), b.node.id());
    a.remove(&b);
    eventually("B drops A", || !b.store.is_peer(&a_id).unwrap()).await;

    let (mut a_events, mut b_events) = (a.node.sync_events(), b.node.sync_events());
    a.pair_with(&b).await;
    assert!(a.store.is_peer(&b_id).unwrap());
    eventually("B lists A", || b.store.is_peer(&a_id).unwrap()).await;
    tokio::join!(assert_not_told_removed(&mut a_events, 3), assert_not_told_removed(&mut b_events, 3));
    assert_paired_again(&a, &b).await;

    for dev in [&a, &b] {
        dev.node.shutdown().await;
    }
}

/// A pull a peer started reports right away, though the book it brought is still
/// downloading, and the queue moves on to the next pull meanwhile. The download reports
/// on its own. Downloads run one pass at a time: asking again while one runs gets exactly
/// one more pass. (The download is held up by holding its lock.)
#[tokio::test(flavor = "multi_thread")]
async fn lan_pull_reports_do_not_wait_for_downloads() {
    let (a, b) = (Device::new("A", &Mode::Lan).await, Device::new("B", &Mode::Lan).await);
    crate::db::meta_set(&b.db.lock().unwrap(), "download_policy", scope::DOWNLOAD_NEVER).unwrap();
    b.pair_with(&a).await;
    settle(&[&a, &b]).await;
    crate::db::meta_set(&b.db.lock().unwrap(), "download_policy", scope::DOWNLOAD_AUTO).unwrap();

    use std::sync::atomic::Ordering::SeqCst;
    let passes = || b.node.test_download_passes.load(SeqCst);
    eventually("no download pass running", || !b.node.downloading.load(SeqCst)).await;
    let base = passes();
    let bytes = random_bytes(64 * 1024);
    let lock = b.node.downloads.lock().unwrap().entry(sha(&bytes)).or_default().clone();
    let held = lock.lock().await;
    let mut b_events = b.node.sync_events();
    let book = a.add_book(&bytes);
    a.sync().await;
    let first = next_report(&mut b_events, "B pulls the book", |r| r.pulled > 0).await;
    assert_eq!(first.downloaded, 0, "{first:?}");
    eventually("a download pass starts", || passes() == base + 1).await;
    add_feed(&a, "fa", "From A", crate::db::now_ms());
    a.sync().await;
    next_report(&mut b_events, "B pulls again, its download still waiting", |r| r.pulled > 0).await;
    assert!(!b.is_local(&book));
    b.node.fetch_in_background();

    drop(held);
    let fetched = next_report(&mut b_events, "B downloads", |r| r.downloaded > 0).await;
    assert_eq!((fetched.pulled, fetched.downloaded), (0, 1), "{fetched:?}");
    assert!(b.is_local(&book));
    assert_eq!(b.feed_title("fa").as_deref(), Some("From A"));
    eventually("downloads done", || !b.node.downloading.load(SeqCst)).await;
    assert_eq!(passes(), base + 2, "three asks while one pass ran: one more pass, not two");

    for dev in [&a, &b] {
        dev.node.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn lan_tickets_are_single_use_and_strangers_are_refused() {
    let a = Device::new("A", &Mode::Lan).await;
    let b = Device::new("B", &Mode::Lan).await;
    let c = Device::new("C", &Mode::Lan).await;
    let mut a_events = a.node.pair_events();
    let ticket = a.node.create_invite().unwrap().ticket;
    b.node.pair(&ticket).await.unwrap();
    // The host hears about it: "Pair a device" closes on a key as it does on a code.
    assert_eq!(next_event(&mut a_events).await, PairEvent::Joined { name: "B".into() });
    // Pairing again (a reinstall that kept its key) adds no peer but still says so.
    let peers = a.node.store().peers(&a.node.id()).unwrap().len();
    b.node.pair(&a.node.create_invite().unwrap().ticket).await.unwrap();
    assert_eq!(next_event(&mut a_events).await, PairEvent::Joined { name: "B".into() });
    assert_eq!(a.node.store().peers(&a.node.id()).unwrap().len(), peers);
    let err = c.node.pair(&ticket).await.unwrap_err();
    assert!(format!("{err:#}").contains("already used"), "{err:#}");
    assert!(c.node.pair("garbage").await.is_err());

    // C isn't paired: dialing A's sync protocol fails, even with A's address.
    c.node.store().set_peer_addr(&a.node.id(), &serde_json::to_string(&a.node.endpoint().addr()).unwrap()).unwrap();
    assert!(c.node.sync_peer(&a.node.id()).await.is_err());
    for d in [&a, &b, &c] {
        d.node.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn mdns_finds_a_peer_whose_address_changed() {
    let a = Device::new("A", &Mode::Mdns).await;
    let mut b = Device::new("B", &Mode::Mdns).await;
    b.pair_with(&a).await;
    let old = b.node.endpoint().addr();

    // B comes back on a new port. A still has B's old address from pairing; only mDNS
    // can tell it where B is now.
    b.restart(&Mode::Mdns).await;
    assert_ne!(old, b.node.endpoint().addr(), "restart should move B");
    add_feed(&b, "f1", "From B", 10);

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let r = a.node.sync_peer(&b.node.id()).await;
        if r.is_ok() && a.feed_title("f1").is_some() {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "mDNS never found B: {r:?}");
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    assert_eq!(a.feed_title("f1").as_deref(), Some("From B"));
    for d in [&a, &b] {
        d.node.shutdown().await;
    }
}

// ---- The whole flow, as a user does it ----------------------------------------

/// Reading progress on this device, `None` until any has arrived.
fn progress(d: &Device, id: &str) -> Option<f64> {
    d.one(&format!("SELECT progress FROM books WHERE id='{id}' AND p_updated_at > 0"))
}

fn read_to(d: &Device, id: &str, p: f64) {
    d.sql(&format!(
        "UPDATE books SET progress={p}, location='loc', p_updated_at={}, p_device_id='{}' WHERE id='{id}'",
        crate::db::now_ms(),
        d.node.id()
    ));
}

/// Import a book on A and read it; pair B; keep reading on A. Nothing moves until
/// someone taps Sync, and one tap brings the book, its file and the progress across,
/// and A gets B's changes back in the same round.
#[tokio::test(flavor = "multi_thread")]
async fn lan_book_and_progress_arrive_when_the_user_syncs_and_not_before() {
    let a = Device::new("Laptop", &Mode::Lan).await;
    let b = Device::new("Phone", &Mode::Lan).await;
    let bytes = random_bytes(3 * MB);
    let id = a.add_book(&bytes);
    read_to(&a, &id, 0.25);

    // Pairing syncs once, and the book's file follows on its own.
    let mut b_synced = b.node.sync_events();
    b.pair_with(&a).await;
    assert_eq!(progress(&b, &id), Some(0.25), "metadata and progress arrive with pairing");
    let fetched = next_report(&mut b_synced, "the file", |r| r.downloaded > 0).await;
    assert_eq!(fetched.downloaded, 1, "{fetched:?}");
    assert_eq!(std::fs::read(b.book_path(&id)).unwrap(), bytes, "the file came after pairing");
    assert!(b.is_local(&id));

    // Keep reading on A, and add a feed on B. Nothing syncs on its own.
    read_to(&a, &id, 0.6);
    add_feed(&b, "f-phone", "Added on the phone", crate::db::now_ms());
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    assert_eq!(progress(&b, &id), Some(0.25));
    assert_eq!(a.feed_title("f-phone"), None);

    // One tap of Sync on B: B gets A's progress, and A pulls B's feed back.
    let mut a_synced = a.node.sync_events();
    let report = b.node.sync_now().await.unwrap();
    assert_eq!(report.peers_failed, 0, "{report:?}");
    assert_eq!(progress(&b, &id), Some(0.6));
    let back = tokio::time::timeout(std::time::Duration::from_secs(10), a_synced.recv()).await.unwrap().unwrap();
    assert!(back.pulled > 0, "{back:?}");
    assert_eq!(a.feed_title("f-phone").as_deref(), Some("Added on the phone"));

    // The pull-back doesn't bounce: B isn't asked to sync again.
    let mut b_synced = b.node.sync_events();
    assert!(tokio::time::timeout(std::time::Duration::from_secs(2), b_synced.recv()).await.is_err());
    for d in [&a, &b] {
        d.node.shutdown().await;
    }
}

// ---- Code pairing (lectern/pair-code/1) ---------------------------------------

use super::PairEvent;

/// Wait until `host` shows up in `d`'s "Nearby" list (mDNS), or until it's gone.
async fn wait_nearby(d: &Device, host: &Device, present: bool) {
    let id = host.node.id();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let found = d.node.nearby().iter().any(|n| n.node_id == id);
        if found == present {
            return;
        }
        assert!(std::time::Instant::now() < deadline, "nearby never became {present} for {id}");
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
}

async fn next_event(rx: &mut tokio::sync::broadcast::Receiver<PairEvent>) -> PairEvent {
    tokio::time::timeout(std::time::Duration::from_secs(20), rx.recv()).await.expect("no pairing event").unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn mdns_code_pairing_shows_the_same_code_and_syncs_once_both_confirm() {
    let a = Device::new("Desk", &Mode::Mdns).await;
    let b = Device::new("Phone", &Mode::Mdns).await;
    // Watches from the side and never dials A.
    let c = Device::new("Tablet", &Mode::Mdns).await;
    add_feed(&a, "f1", "From A", 10);
    let mut a_events = a.node.pair_events();
    let mut b_events = b.node.pair_events();

    // Not advertised until "Pair a device" is open.
    a.node.set_pairing_open(true).unwrap();
    wait_nearby(&b, &a, true).await;
    let shown = b.node.nearby().into_iter().find(|n| n.node_id == a.node.id()).unwrap();
    assert_eq!(shown.name, "Desk");

    let joiner = b.node.pair_nearby(&a.node.id()).await.unwrap();
    assert_eq!(joiner.name, "Desk");
    let PairEvent::Code { session, name, code, host } = next_event(&mut a_events).await else { panic!() };
    assert!(host);
    assert_eq!(name, "Phone");
    assert_eq!(code, joiner.code, "both screens must show the same code");

    // Nothing is trusted until both users confirm.
    assert!(!a.node.store().is_peer(&b.node.id()).unwrap());
    assert!(b.node.decide_pairing(joiner.session, true));
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(!a.node.store().is_peer(&b.node.id()).unwrap());
    assert!(!b.node.store().is_peer(&a.node.id()).unwrap());
    assert!(a.node.decide_pairing(session, true));

    let a_done = next_event(&mut a_events).await;
    assert_eq!(a_done, PairEvent::Done { session, name: "Phone".into(), error: None });
    let b_done = next_event(&mut b_events).await;
    assert_eq!(b_done, PairEvent::Done { session: joiner.session, name: "Desk".into(), error: None });
    assert!(a.node.store().is_peer(&b.node.id()).unwrap());
    assert!(b.node.store().is_peer(&a.node.id()).unwrap());

    // The joiner syncs right after pairing.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while b.feed_title("f1").is_none() {
        assert!(std::time::Instant::now() < deadline, "B never pulled A's feed");
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }

    // Paired devices drop out of "Nearby", and closing "Pair a device" withdraws it.
    assert!(!b.node.nearby().iter().any(|n| n.node_id == a.node.id()));
    wait_nearby(&c, &a, true).await;
    a.node.set_pairing_open(false).unwrap();
    wait_nearby(&c, &a, false).await;
    for d in [&a, &b, &c] {
        d.node.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn mdns_code_pairing_cancelled_on_either_side_or_closed_adds_no_peer() {
    let a = Device::new("Desk", &Mode::Mdns).await;
    let b = Device::new("Phone", &Mode::Mdns).await;
    let mut a_events = a.node.pair_events();
    let mut b_events = b.node.pair_events();

    // A device that isn't pairing refuses.
    a.node.set_pairing_open(true).unwrap();
    wait_nearby(&b, &a, true).await;
    a.node.set_pairing_open(false).unwrap();
    let err = b.node.pair_nearby(&a.node.id()).await.unwrap_err();
    assert!(format!("{err:#}").contains("isn't pairing"), "{err:#}");
    assert!(!b.node.nearby().iter().any(|n| n.node_id == a.node.id()), "a refusal drops the entry");

    // The host says the codes don't match: the joiner hears at once, without confirming.
    a.node.set_pairing_open(true).unwrap();
    let joiner = b.node.pair_nearby(&a.node.id()).await.unwrap();
    let PairEvent::Code { session, .. } = next_event(&mut a_events).await else { panic!() };
    assert!(a.node.decide_pairing(session, false));
    let PairEvent::Done { error, .. } = next_event(&mut b_events).await else { panic!() };
    assert!(error.as_deref().unwrap_or_default().contains("other device"), "{error:?}");
    let PairEvent::Done { error, .. } = next_event(&mut a_events).await else { panic!() };
    assert!(error.is_some());
    assert!(!b.node.decide_pairing(joiner.session, true), "session should be over");

    // The joiner cancels after the host confirmed.
    let joiner = b.node.pair_nearby(&a.node.id()).await.unwrap();
    let PairEvent::Code { session, .. } = next_event(&mut a_events).await else { panic!() };
    assert!(a.node.decide_pairing(session, true));
    assert!(b.node.decide_pairing(joiner.session, false));
    let PairEvent::Done { error, .. } = next_event(&mut a_events).await else { panic!() };
    assert!(error.as_deref().unwrap_or_default().contains("other device"), "{error:?}");
    let PairEvent::Done { error, .. } = next_event(&mut b_events).await else { panic!() };
    assert!(error.is_some());

    // The host closes "Pair a device" while the code is on screen.
    b.node.pair_nearby(&a.node.id()).await.unwrap();
    let PairEvent::Code { .. } = next_event(&mut a_events).await else { panic!() };
    a.node.set_pairing_open(false).unwrap();
    let PairEvent::Done { error, .. } = next_event(&mut b_events).await else { panic!() };
    assert!(error.is_some());

    assert!(!a.node.store().is_peer(&b.node.id()).unwrap());
    assert!(!b.node.store().is_peer(&a.node.id()).unwrap());
    for d in [&a, &b] {
        d.node.shutdown().await;
    }
}

/// A removed B; later they pair again by code, B hosting. Each is offered in the other's
/// "Nearby" again, pairing restores both sides, and nobody is told "removed".
#[tokio::test(flavor = "multi_thread")]
async fn mdns_code_pairing_again_after_a_remove() {
    let a = Device::new("Desk", &Mode::Mdns).await;
    let b = Device::new("Phone", &Mode::Mdns).await;
    b.pair_with(&a).await;
    settle(&[&a, &b]).await;
    let (a_id, b_id) = (a.node.id(), b.node.id());
    a.remove(&b);
    eventually("B drops A", || !b.store.is_peer(&a_id).unwrap()).await;

    // A dialed B to tell it. For 10 s after a dial, iroh's mDNS lookup hands B's changed
    // advertisement to that lookup instead of to "Nearby", and repeats of it after that are
    // quiet, so B opening "Pair a device" within that window wouldn't show on A until it
    // reopens. Wait it out.
    tokio::time::sleep(std::time::Duration::from_secs(11)).await;
    let (mut a_synced, mut b_synced) = (a.node.sync_events(), b.node.sync_events());
    let mut b_pairing = b.node.pair_events();
    b.node.set_pairing_open(true).unwrap();
    wait_nearby(&a, &b, true).await;
    let joiner = a.node.pair_nearby(&b_id).await.unwrap();
    let PairEvent::Code { session, .. } = next_event(&mut b_pairing).await else { panic!() };
    assert!(b.node.decide_pairing(session, true));
    assert!(a.node.decide_pairing(joiner.session, true));
    let PairEvent::Done { error, .. } = next_event(&mut b_pairing).await else { panic!() };
    assert_eq!(error, None);

    eventually("A lists B", || a.store.is_peer(&b_id).unwrap()).await;
    eventually("B lists A", || b.store.is_peer(&a_id).unwrap()).await;
    tokio::join!(assert_not_told_removed(&mut a_synced, 3), assert_not_told_removed(&mut b_synced, 3));
    b.node.set_pairing_open(false).unwrap();
    assert_paired_again(&a, &b).await;

    for dev in [&a, &b] {
        dev.node.shutdown().await;
    }
}

// ---- Phase 2: book files (lectern/blob/1) ------------------------------------

const MB: usize = 1024 * 1024;

fn random_bytes(n: usize) -> Vec<u8> {
    let mut v = vec![0u8; n];
    rand::fill(&mut v[..]);
    v
}

fn sha(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(bytes))
}

impl Device {
    /// Import a book: file on disk + record, as `import_book` does.
    fn add_book(&self, bytes: &[u8]) -> String {
        let id = sha(bytes);
        self.write_book_file(&id, bytes);
        self.sql(&format!(
            "INSERT INTO books(id, kind, title, size, added_at, updated_at, device_id, local)
             VALUES('{id}','pdf','Book',{},1,{},'x',1)",
            bytes.len(),
            crate::db::now_ms()
        ));
        id
    }

    fn write_book_file(&self, id: &str, bytes: &[u8]) {
        std::fs::create_dir_all(self.store.books_dir()).unwrap();
        std::fs::write(self.book_path(id), bytes).unwrap();
    }

    fn book_path(&self, id: &str) -> std::path::PathBuf {
        crate::library::book_path(self.store.books_dir(), id, "pdf")
    }

    fn partial_len(&self, id: &str) -> Option<u64> {
        std::fs::metadata(super::blob::partial_path(self.store.books_dir(), id)).ok().map(|m| m.len())
    }

    fn is_local(&self, id: &str) -> bool {
        self.one::<bool>(&format!("SELECT local FROM books WHERE id='{id}'")).unwrap_or(false)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn lan_blob_50mb_transfers_verifies_and_resumes() {
    blob_transfer(&Mode::Lan).await;
}

async fn blob_transfer(mode: &Mode) {
    use std::sync::atomic::Ordering::Relaxed;
    let a = Device::new("A", mode).await;
    let b = Device::new("B", mode).await;
    b.pair_with(&a).await;
    let bytes = random_bytes(50 * MB);
    let id = a.add_book(&bytes);
    settle(&[&a, &b]).await;
    assert!(!b.is_local(&id), "record arrives without the file");

    // Interrupted after ~20 MB: the partial file stays, the book isn't marked local.
    b.node.test_stop_after.store(20 * MB as u64, Relaxed);
    assert!(b.node.fetch_blob(&id).await.is_err());
    let partial = b.partial_len(&id).expect("partial kept");
    assert!(partial >= 20 * MB as u64 && partial < bytes.len() as u64, "{partial}");
    assert!(!b.is_local(&id) && !b.book_path(&id).exists());

    // The next attempt resumes where it stopped and verifies the whole file.
    b.node.test_stop_after.store(u64::MAX, Relaxed);
    let stats = b.node.fetch_blob(&id).await.unwrap();
    assert_eq!(stats.resumed_from, partial);
    assert_eq!(stats.resumed_from + stats.received, bytes.len() as u64);
    assert_eq!(std::fs::read(b.book_path(&id)).unwrap(), bytes);
    assert!(b.is_local(&id));
    assert_eq!(b.partial_len(&id), None, "partial renamed into place");
    assert_eq!(b.node.fetch_blob(&id).await.unwrap(), super::FetchStats::default(), "already here");

    for d in [&a, &b] {
        d.node.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn lan_blob_tampered_bytes_are_rejected_and_a_good_copy_is_used() {
    let a = Device::new("A", &Mode::Lan).await;
    let b = Device::new("B", &Mode::Lan).await;
    let c = Device::new("C", &Mode::Lan).await;
    b.pair_with(&a).await;
    c.pair_with(&a).await;

    let good = random_bytes(MB);
    let id = a.add_book(&good);
    // A's copy gets corrupted on disk (or A is lying): same length, one byte off.
    let mut bad = good.clone();
    bad[MB / 2] ^= 0xff;
    a.write_book_file(&id, &bad);
    settle(&[&a, &b, &c]).await;

    let err = b.node.fetch_blob(&id).await.unwrap_err();
    assert!(matches!(err, super::BlobError::Tampered { .. }), "{err}");
    assert!(!b.book_path(&id).exists() && !b.is_local(&id), "bad bytes never land");
    assert_eq!(b.partial_len(&id), None, "bad partial discarded");

    // C has a good copy: B gets it from C even though A keeps serving garbage.
    c.write_book_file(&id, &good);
    c.sql(&format!("UPDATE books SET local=1 WHERE id='{id}'"));
    b.node.fetch_blob(&id).await.unwrap();
    assert_eq!(std::fs::read(b.book_path(&id)).unwrap(), good);

    // A corrupt partial left by an earlier interrupted transfer: whichever peer B
    // resumes from, the bad prefix fails the hash, and B starts over cleanly.
    std::fs::remove_file(b.book_path(&id)).unwrap();
    b.sql(&format!("UPDATE books SET local=0 WHERE id='{id}'"));
    let part = super::blob::partial_path(b.store.books_dir(), &id);
    std::fs::create_dir_all(part.parent().unwrap()).unwrap();
    let mut bad_prefix = good[..300 * 1024].to_vec();
    bad_prefix[1000] ^= 0xff;
    std::fs::write(&part, &bad_prefix).unwrap();
    let stats = b.node.fetch_blob(&id).await.unwrap();
    assert_eq!(stats.resumed_from, 0, "restarted from scratch");
    assert_eq!(std::fs::read(b.book_path(&id)).unwrap(), good);

    for d in [&a, &b, &c] {
        d.node.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn lan_blob_only_shared_books_are_served() {
    let a = Device::new("A", &Mode::Lan).await;
    let b = Device::new("B", &Mode::Lan).await;
    // Fetch by hand only: a sync would otherwise bring the files along.
    crate::db::meta_set(&b.db.lock().unwrap(), "download_policy", scope::DOWNLOAD_NEVER).unwrap();
    b.pair_with(&a).await;
    let shared = a.add_book(&random_bytes(64 * 1024));
    let private = a.add_book(&random_bytes(64 * 1024));
    settle(&[&a, &b]).await;
    scope::set_item_scope(&a.db.lock().unwrap(), KIND_BOOK, &private, scope::LOCAL).unwrap();
    // B has the record from before it went local; A must still refuse the file.
    assert!(b.one::<String>(&format!("SELECT id FROM books WHERE id='{private}'")).is_some());
    assert!(matches!(b.node.fetch_blob(&private).await, Err(super::BlobError::Unavailable)));
    assert!(!b.node.available_elsewhere(&private).await);
    assert!(b.node.available_elsewhere(&shared).await);

    // Library category off on A: nothing served.
    scope::set_kind_enabled(&a.db.lock().unwrap(), KIND_BOOK, false).unwrap();
    assert!(matches!(b.node.fetch_blob(&shared).await, Err(super::BlobError::Unavailable)));
    scope::set_kind_enabled(&a.db.lock().unwrap(), KIND_BOOK, true).unwrap();
    b.node.fetch_blob(&shared).await.unwrap();

    // Ids become file names: anything but 64 hex chars is refused up front.
    for bad in ["../../etc/passwd", "ABC", &shared.to_uppercase()] {
        assert!(b.node.fetch_blob(bad).await.is_err(), "{bad}");
    }

    // A device A doesn't trust gets nothing, even if it trusts A.
    let c = Device::new("C", &Mode::Lan).await;
    c.store.add_peer(&a.node.id(), "A").unwrap();
    c.store.set_peer_addr(&a.node.id(), &serde_json::to_string(&a.node.endpoint().addr()).unwrap()).unwrap();
    c.sql(&format!("INSERT INTO books(id, kind, added_at, updated_at, device_id) VALUES('{shared}','pdf',1,1,'x')"));
    assert!(c.node.fetch_blob(&shared).await.is_err());
    assert!(!c.book_path(&shared).exists());

    for d in [&a, &b, &c] {
        d.node.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn lan_blob_download_policy() {
    let a = Device::new("A", &Mode::Lan).await;
    let b = Device::new("B", &Mode::Lan).await;
    assert_eq!(scope::download_policy(&b.db.lock().unwrap()).unwrap(), scope::DOWNLOAD_AUTO, "default everywhere");
    crate::db::meta_set(&b.db.lock().unwrap(), "download_policy", scope::DOWNLOAD_ON_OPEN).unwrap();
    b.pair_with(&a).await;
    let id = a.add_book(&random_bytes(256 * 1024));
    settle(&[&a, &b]).await;

    assert_eq!(b.node.download_missing().await, 0, "on_open waits for the book to be opened");
    assert!(!b.is_local(&id));
    crate::db::meta_set(&b.db.lock().unwrap(), "download_policy", scope::DOWNLOAD_AUTO).unwrap();
    // Two at once (a pull's downloads overlapping another's): the book is fetched and
    // counted once.
    let (x, y) = tokio::join!(b.node.download_missing(), b.node.download_missing());
    assert_eq!(x + y, 1);
    assert!(b.is_local(&id));
    assert_eq!(b.node.download_missing().await, 0, "nothing left");

    for d in [&a, &b] {
        d.node.shutdown().await;
    }
}

#[test]
fn tickets_keep_a_few_reachable_addresses_and_no_relay() {
    use iroh::{EndpointAddr, SecretKey, TransportAddr};
    let id = SecretKey::generate().public();
    let relay: iroh::RelayUrl = "https://relay.example.com".parse().unwrap();
    let mut addrs = vec![TransportAddr::Relay(relay), TransportAddr::Ip("[fe80::1]:5000".parse().unwrap())];
    for i in 1..=8 {
        addrs.push(TransportAddr::Ip(format!("192.168.1.{i}:5000").parse().unwrap()));
    }
    let compact = super::compact_addr(EndpointAddr::from_parts(id, addrs));
    assert_eq!(compact.relay_urls().count(), 0);
    assert_eq!(compact.ip_addrs().count(), 4);
    assert!(compact.ip_addrs().all(|a| !a.ip().to_string().starts_with("fe80")));
}

#[tokio::test(flavor = "multi_thread")]
async fn lan_invite_has_an_expiry_and_renders_as_qr() {
    let a = Device::new("A", &Mode::Lan).await;
    let invite = a.node.create_invite().unwrap();
    let now = crate::db::now_ms();
    assert!(invite.expires_at > now + 9 * 60_000 && invite.expires_at <= now + 10 * 60_000);
    assert!(invite.ticket.len() < 600, "ticket too long for a comfortable QR: {}", invite.ticket.len());
    let svg = super::commands::qr_svg(&invite.ticket).unwrap();
    assert!(svg.starts_with("<?xml") || svg.starts_with("<svg"), "{}", &svg[..40]);
    assert!(svg.contains("currentColor"));
    a.node.shutdown().await;
}

/// A desktop-side peer for trying the app on a phone or emulator by hand. Not run in CI.
///
/// `LECTERN_PEER_DIR=/tmp/peer cargo test -p lectern --lib p2p::tests::manual_peer -- --ignored --nocapture`
///
/// Starts a LAN node ("Test desk") holding one book with some reading progress, writes a
/// pairing key to `$LECTERN_PEER_DIR/ticket` and keeps answering for 10 minutes, printing
/// the book's progress whenever another device syncs with it.
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn manual_peer() {
    let Some(out) = std::env::var_os("LECTERN_PEER_DIR").map(std::path::PathBuf::from) else { return };
    std::fs::create_dir_all(&out).unwrap();
    let dir = TempDir::new();
    let conn = crate::db::open(&dir.0.join("lectern.db")).unwrap();
    let device_id = crate::db::device_id(&conn).unwrap();
    let db = Arc::new(Mutex::new(conn));
    let store = Arc::new(Store::new(
        db.clone(),
        dir.0.join("books"),
        device_id,
        Arc::new(crate::secrets::MemorySecrets::default()),
    ));
    store.set_device_name("Test desk").unwrap();
    let node = Node::spawn(store.clone()).await.unwrap();
    let d = Device { node: node.clone(), store, db: db.clone(), _dir: dir };
    let bytes = random_bytes(2 * MB);
    let id = d.add_book(&bytes);
    d.sql(&format!("UPDATE books SET title='Sync Test Book' WHERE id='{id}'"));
    read_to(&d, &id, 0.42);
    std::fs::write(out.join("ticket"), node.create_invite().unwrap().ticket).unwrap();
    std::fs::write(out.join("book"), &id).unwrap();
    println!("peer up: id={} book={id} progress=0.42", node.id());
    let mut events = node.sync_events();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(600);
    while std::time::Instant::now() < end {
        if let Ok(Ok(r)) = tokio::time::timeout(std::time::Duration::from_secs(5), events.recv()).await {
            let peers: Vec<_> = d.store.peers(&node.id()).unwrap().into_iter().map(|p| p.name).collect();
            println!("synced by a peer: {r:?} peers={peers:?} progress={:?}", progress(&d, &id));
            std::fs::write(out.join("progress"), format!("{:?}", progress(&d, &id))).unwrap();
        }
    }
    node.shutdown().await;
}
