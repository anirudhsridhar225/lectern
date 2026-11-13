//! Phase 1 gate: three real iroh nodes on loopback, each with its own database.
//! A pairs with B, B pairs with C; A and C never pair directly but learn each other via B.
use std::sync::{Arc, Mutex};

use lectern_proto::*;
use rusqlite::Connection;

use super::{Node, Store};
use crate::{db::testutil::TempDir, scope};

struct Device {
    node: Arc<Node>,
    db: Arc<Mutex<Connection>>,
    _dir: TempDir,
}

impl Device {
    async fn new(name: &str) -> Self {
        let dir = TempDir::new();
        let conn = crate::db::open(&dir.0.join("lectern.db")).unwrap();
        let device_id = crate::db::device_id(&conn).unwrap();
        let db = Arc::new(Mutex::new(conn));
        let secrets = Arc::new(crate::secrets::MemorySecrets::default());
        let store = Arc::new(Store::new(db.clone(), dir.0.join("books"), device_id, secrets));
        store.set_device_name(name).unwrap();
        let node = Node::spawn_local(store).await.unwrap();
        Self { node, db, _dir: dir }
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
        let ticket = other.node.create_invite().unwrap();
        self.node.pair(&ticket).await.unwrap()
    }

    async fn sync(&self) {
        let report = self.node.sync_all().await.unwrap();
        assert_eq!(report.peers_failed, 0, "{report:?}");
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
async fn three_devices_converge_and_respect_selective_sync() {
    let a = Device::new("A").await;
    let b = Device::new("B").await;
    let c = Device::new("C").await;

    assert_eq!(b.pair_with(&a).await, "A");
    assert_eq!(c.pair_with(&b).await, "B");
    settle(&[&a, &b, &c]).await;

    // Peer lists propagate: A learns about C through B, and C can now sync with A directly.
    let names = |d: &Device| -> Vec<String> {
        let mut v: Vec<_> = d.node.store().peers(&d.node.id()).unwrap().into_iter().map(|p| p.name).collect();
        v.sort();
        v
    };
    assert_eq!(names(&a), ["B", "C"]);
    assert_eq!(names(&c), ["A", "B"]);

    // Add / edit, relayed A → B → C.
    add_feed(&a, "f1", "Feed one", 10);
    settle(&[&a, &b, &c]).await;
    assert_eq!(c.feed_title("f1").as_deref(), Some("Feed one"));
    add_feed(&c, "f1", "Renamed on C", 20);
    settle(&[&a, &b, &c]).await;
    assert_eq!(a.feed_title("f1").as_deref(), Some("Renamed on C"));

    // Reading progress (books metadata + progress).
    a.sql(
        "INSERT INTO books(id, kind, title, added_at, updated_at, device_id) VALUES('b1','epub','Book',1,30,'a');
         UPDATE books SET progress=0.5, location='loc', p_updated_at=31, p_device_id='a' WHERE id='b1';",
    );
    settle(&[&a, &b, &c]).await;
    assert_eq!(c.one::<f64>("SELECT progress FROM books WHERE id='b1'"), Some(0.5));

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
    a.sql("UPDATE books SET progress=0.9, p_updated_at=80, p_device_id='a' WHERE id='b1'");
    c.sql(
        "INSERT INTO books(id, kind, title, added_at, updated_at, device_id) VALUES('b2','pdf','C book',1,81,'c');
           UPDATE books SET progress=0.2, p_updated_at=82, p_device_id='c' WHERE id='b2';",
    );
    settle(&[&a, &b, &c]).await;
    assert_eq!(c.one::<f64>("SELECT progress FROM books WHERE id='b1'"), Some(0.5), "C didn't accept progress");
    assert_eq!(a.one::<String>("SELECT title FROM books WHERE id='b2'").as_deref(), Some("C book"), "books still sync");
    assert_eq!(a.one::<f64>("SELECT progress FROM books WHERE id='b2'"), Some(0.0), "C didn't send progress");

    // Turning it back on catches up both ways.
    scope::set_kind_enabled(&c.db.lock().unwrap(), KIND_BOOK_PROGRESS, true).unwrap();
    settle(&[&a, &b, &c]).await;
    assert_eq!(c.one::<f64>("SELECT progress FROM books WHERE id='b1'"), Some(0.9));
    assert_eq!(a.one::<f64>("SELECT progress FROM books WHERE id='b2'"), Some(0.2));

    // --- Revocation ----------------------------------------------------------
    let c_id = c.node.id();
    a.node.store().revoke_peer(&c_id).unwrap();
    settle(&[&a, &b]).await;
    assert!(!b.node.store().is_peer(&c_id).unwrap(), "revocation propagates");
    assert!(c.node.sync_peer(&b.node.id()).await.is_err(), "B refuses C");

    for d in [&a, &b, &c] {
        d.node.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn tickets_are_single_use_and_strangers_are_refused() {
    let a = Device::new("A").await;
    let b = Device::new("B").await;
    let c = Device::new("C").await;
    let ticket = a.node.create_invite().unwrap();
    b.node.pair(&ticket).await.unwrap();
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
