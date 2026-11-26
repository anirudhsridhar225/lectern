use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

pub fn short_hash(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0u8]);
    }
    hex::encode(&h.finalize()[..12])
}

pub fn open(path: &std::path::Path) -> anyhow::Result<Connection> {
    let conn = Connection::open(path)?;
    conn.execute_batch(
        r#"
        PRAGMA journal_mode=WAL;
        PRAGMA foreign_keys=OFF;
        CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);

        CREATE TABLE IF NOT EXISTS feeds(
            id TEXT PRIMARY KEY,
            url TEXT NOT NULL,
            title TEXT NOT NULL DEFAULT '',
            site_url TEXT NOT NULL DEFAULT '',
            folder TEXT NOT NULL DEFAULT '',
            updated_at INTEGER NOT NULL,
            device_id TEXT NOT NULL,
            deleted INTEGER NOT NULL DEFAULT 0,
            dirty INTEGER NOT NULL DEFAULT 1,
            last_fetched INTEGER NOT NULL DEFAULT 0,
            last_error TEXT
        );

        CREATE TABLE IF NOT EXISTS articles(
            id TEXT PRIMARY KEY,
            feed_id TEXT NOT NULL,
            guid TEXT NOT NULL,
            title TEXT NOT NULL DEFAULT '',
            link TEXT NOT NULL DEFAULT '',
            author TEXT NOT NULL DEFAULT '',
            summary TEXT NOT NULL DEFAULT '',
            content TEXT NOT NULL DEFAULT '',
            image TEXT NOT NULL DEFAULT '',
            published INTEGER NOT NULL,
            fetched INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS articles_feed ON articles(feed_id, published DESC);
        CREATE INDEX IF NOT EXISTS articles_pub ON articles(published DESC);

        CREATE TABLE IF NOT EXISTS article_state(
            id TEXT PRIMARY KEY,
            feed_id TEXT NOT NULL DEFAULT '',
            read INTEGER NOT NULL DEFAULT 0,
            starred INTEGER NOT NULL DEFAULT 0,
            updated_at INTEGER NOT NULL,
            device_id TEXT NOT NULL,
            dirty INTEGER NOT NULL DEFAULT 1
        );

        CREATE TABLE IF NOT EXISTS books(
            id TEXT PRIMARY KEY,
            kind TEXT NOT NULL,
            title TEXT NOT NULL DEFAULT '',
            author TEXT NOT NULL DEFAULT '',
            file_name TEXT NOT NULL DEFAULT '',
            size INTEGER NOT NULL DEFAULT 0,
            added_at INTEGER NOT NULL,
            cover TEXT NOT NULL DEFAULT '',
            updated_at INTEGER NOT NULL,
            device_id TEXT NOT NULL,
            deleted INTEGER NOT NULL DEFAULT 0,
            dirty INTEGER NOT NULL DEFAULT 1,
            -- reading progress is synced as a separate record kind
            progress REAL NOT NULL DEFAULT 0,
            location TEXT NOT NULL DEFAULT '',
            last_opened INTEGER NOT NULL DEFAULT 0,
            p_updated_at INTEGER NOT NULL DEFAULT 0,
            p_device_id TEXT NOT NULL DEFAULT '',
            p_dirty INTEGER NOT NULL DEFAULT 0,
            -- local-only
            local INTEGER NOT NULL DEFAULT 0,
            uploaded INTEGER NOT NULL DEFAULT 0
        );
        "#,
    )?;
    migrate_p2p(&conn)?;
    Ok(conn)
}

fn has_column(conn: &Connection, table: &str, column: &str) -> rusqlite::Result<bool> {
    conn.query_row("SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name=?2", [table, column], |r| r.get::<_, i64>(0))
        .map(|n| n > 0)
}

/// Selective sync + P2P tables. Additive, so older databases keep working.
///
/// - `scope` ('synced' | 'local') on feeds and books: "Keep on this device only".
///   Children follow their parent: article_state follows its feed, progress and the file
///   follow their book. Never sent to other devices.
/// - `changelog`: a local, monotonically increasing seq per record, bumped by triggers
///   whenever a record changes here (a local edit, or a remote record that won LWW).
///   Peers pull "everything after seq N" from it. That is also how changes relay
///   transitively (A→B→C).
/// - `peers` (synced, kind `peer`) and `peer_state` (local: address, pull cursor, last seen,
///   whether the peer removed this device, and whether this device removed the peer).
///   `peers.revoked` / `peers.cleared` make revocation one-way under sync (see
///   `sync::peer_merge`).
fn migrate_p2p(conn: &Connection) -> rusqlite::Result<()> {
    for table in ["feeds", "books"] {
        if !has_column(conn, table, "scope")? {
            conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN scope TEXT NOT NULL DEFAULT 'synced'"))?;
        }
    }
    let fresh: bool =
        conn.query_row("SELECT COUNT(*) = 0 FROM sqlite_master WHERE type='table' AND name='changelog'", [], |r| {
            r.get(0)
        })?;
    // Revocation nonces (see `sync::peer_merge`). One savepoint, so a crash can't leave the
    // columns without the recreated trigger (P2P_SCHEMA, below) that watches them.
    let has_peers: bool =
        conn.query_row("SELECT COUNT(*) > 0 FROM sqlite_master WHERE type='table' AND name='peers'", [], |r| r.get(0))?;
    if has_peers && !has_column(conn, "peers", "revoked")? {
        conn.execute_batch(&format!(
            "SAVEPOINT peer_nonces;
             ALTER TABLE peers ADD COLUMN revoked TEXT NOT NULL DEFAULT '[]';
             ALTER TABLE peers ADD COLUMN cleared TEXT NOT NULL DEFAULT '[]';
             UPDATE peers SET revoked = json_array({LEGACY_NONCE_SQL}) WHERE deleted=1;
             DROP TRIGGER IF EXISTS cl_peers_upd;
             {P2P_SCHEMA}
             RELEASE peer_nonces;"
        ))?;
    }
    conn.execute_batch(P2P_SCHEMA)?;
    // "Remove download": this device dropped the file on purpose, so automatic sync
    // downloads skip it until it is opened again. Local only, never synced.
    if !has_column(conn, "books", "evicted")? {
        conn.execute_batch("ALTER TABLE books ADD COLUMN evicted INTEGER NOT NULL DEFAULT 0")?;
    }
    // Phase 3: how the last sync reached each peer ('lan' | 'direct' | 'relay').
    if !has_column(conn, "peer_state", "path")? {
        conn.execute_batch("ALTER TABLE peer_state ADD COLUMN path TEXT NOT NULL DEFAULT ''")?;
    }
    if !has_column(conn, "peer_state", "removed_me")? {
        conn.execute_batch("ALTER TABLE peer_state ADD COLUMN removed_me INTEGER NOT NULL DEFAULT 0")?;
    }
    if !has_column(conn, "peer_state", "removed_by_me")? {
        conn.execute_batch("ALTER TABLE peer_state ADD COLUMN removed_by_me INTEGER NOT NULL DEFAULT 0")?;
    }
    if fresh {
        // Existing records predate the changelog: give each one a seq so peers get them.
        conn.execute_batch(
            "INSERT INTO changelog(kind, id) SELECT 'feed', id FROM feeds;
             INSERT INTO changelog(kind, id) SELECT 'article_state', id FROM article_state;
             INSERT INTO changelog(kind, id) SELECT 'book', id FROM books WHERE updated_at > 0;
             INSERT INTO changelog(kind, id) SELECT 'book_progress', id FROM books WHERE p_updated_at > 0;",
        )?;
    }
    Ok(())
}

/// Re-log a record with a fresh seq. DELETE + INSERT (not INSERT OR REPLACE) so an outer
/// statement's conflict policy can't turn it into a no-op.
macro_rules! touch {
    ($kind:literal, $id:literal) => {
        concat!(
            "DELETE FROM changelog WHERE kind='",
            $kind,
            "' AND id=",
            $id,
            ";",
            "INSERT INTO changelog(kind, id) VALUES('",
            $kind,
            "', ",
            $id,
            ");"
        )
    };
}

/// The nonce given to a tombstone that has none: one revoked before nonces existed, or
/// relayed by an older app version. Every device derives the same one from the same
/// tombstone. Must match `sync::legacy_nonce`.
const LEGACY_NONCE_SQL: &str = "'legacy:' || updated_at || ':' || device_id";

const P2P_SCHEMA: &str = concat!(
    r#"
    CREATE TABLE IF NOT EXISTS changelog(
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        kind TEXT NOT NULL,
        id TEXT NOT NULL,
        UNIQUE(kind, id)
    );
    CREATE TABLE IF NOT EXISTS peers(
        node_id TEXT PRIMARY KEY,
        name TEXT NOT NULL DEFAULT '',
        added_at INTEGER NOT NULL DEFAULT 0,
        updated_at INTEGER NOT NULL,
        device_id TEXT NOT NULL,
        deleted INTEGER NOT NULL DEFAULT 0,
        -- JSON arrays of revocation nonces: every revocation of this device, and the ones
        -- pairing again cleared. deleted = some revocation isn't cleared.
        revoked TEXT NOT NULL DEFAULT '[]',
        cleared TEXT NOT NULL DEFAULT '[]'
    );
    CREATE TABLE IF NOT EXISTS peer_state(
        node_id TEXT PRIMARY KEY,
        addr TEXT NOT NULL DEFAULT '',
        cursor INTEGER NOT NULL DEFAULT 0,
        poked_seq INTEGER NOT NULL DEFAULT 0,
        last_seen INTEGER NOT NULL DEFAULT 0,
        last_error TEXT NOT NULL DEFAULT '',
        -- When this device learned the peer had removed it (ms; 0 = it hasn't). Local only:
        -- the peer is no longer listed or dialed here until this device pairs again.
        removed_me INTEGER NOT NULL DEFAULT 0,
        -- When this device removed the peer (ms; 0 = it hasn't). Local only: Remove unpairs
        -- just the two devices, so the others keep trusting the peer. Pairing again undoes it.
        removed_by_me INTEGER NOT NULL DEFAULT 0
    );

    CREATE TRIGGER IF NOT EXISTS cl_feeds_ins AFTER INSERT ON feeds BEGIN "#,
    touch!("feed", "NEW.id"),
    r#" END;
    CREATE TRIGGER IF NOT EXISTS cl_feeds_upd AFTER UPDATE ON feeds
    WHEN NEW.updated_at IS NOT OLD.updated_at OR NEW.deleted IS NOT OLD.deleted OR NEW.scope IS NOT OLD.scope
    BEGIN "#,
    touch!("feed", "NEW.id"),
    r#"
        DELETE FROM changelog WHERE kind='article_state' AND NEW.scope IS NOT OLD.scope
            AND id IN (SELECT id FROM article_state WHERE feed_id=NEW.id);
        INSERT INTO changelog(kind, id) SELECT 'article_state', id FROM article_state
            WHERE feed_id=NEW.id AND NEW.scope IS NOT OLD.scope;
    END;

    CREATE TRIGGER IF NOT EXISTS cl_state_ins AFTER INSERT ON article_state BEGIN "#,
    touch!("article_state", "NEW.id"),
    r#" END;
    CREATE TRIGGER IF NOT EXISTS cl_state_upd AFTER UPDATE ON article_state
    WHEN NEW.updated_at IS NOT OLD.updated_at BEGIN "#,
    touch!("article_state", "NEW.id"),
    r#" END;

    CREATE TRIGGER IF NOT EXISTS cl_books_ins AFTER INSERT ON books BEGIN
        DELETE FROM changelog WHERE kind IN ('book', 'book_progress') AND id=NEW.id;
        INSERT INTO changelog(kind, id) SELECT 'book', NEW.id WHERE NEW.updated_at > 0;
        INSERT INTO changelog(kind, id) SELECT 'book_progress', NEW.id WHERE NEW.p_updated_at > 0;
    END;
    CREATE TRIGGER IF NOT EXISTS cl_books_upd AFTER UPDATE ON books
    WHEN NEW.updated_at > 0 AND (NEW.updated_at IS NOT OLD.updated_at OR NEW.deleted IS NOT OLD.deleted
                                 OR NEW.scope IS NOT OLD.scope)
    BEGIN "#,
    touch!("book", "NEW.id"),
    r#" END;
    CREATE TRIGGER IF NOT EXISTS cl_progress_upd AFTER UPDATE ON books
    WHEN NEW.p_updated_at > 0 AND (NEW.p_updated_at IS NOT OLD.p_updated_at OR NEW.scope IS NOT OLD.scope)
    BEGIN "#,
    touch!("book_progress", "NEW.id"),
    r#" END;

    CREATE TRIGGER IF NOT EXISTS cl_peers_ins AFTER INSERT ON peers BEGIN "#,
    touch!("peer", "NEW.node_id"),
    r#" END;
    CREATE TRIGGER IF NOT EXISTS cl_peers_upd AFTER UPDATE ON peers
    WHEN NEW.updated_at IS NOT OLD.updated_at OR NEW.deleted IS NOT OLD.deleted
         OR NEW.revoked IS NOT OLD.revoked OR NEW.cleared IS NOT OLD.cleared BEGIN "#,
    touch!("peer", "NEW.node_id"),
    r#" END;
    "#
);

pub fn meta_get(conn: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row("SELECT value FROM meta WHERE key=?1", [key], |r| r.get(0)).optional()
}

pub fn meta_set(conn: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO meta(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=?2",
        params![key, value],
    )?;
    Ok(())
}

pub fn device_id(conn: &Connection) -> rusqlite::Result<String> {
    if let Some(id) = meta_get(conn, "device_id")? {
        return Ok(id);
    }
    let id = uuid::Uuid::new_v4().to_string();
    meta_set(conn, "device_id", &id)?;
    Ok(id)
}

#[cfg(test)]
pub(crate) mod testutil {
    use std::path::PathBuf;

    /// A unique temp directory, removed on drop.
    pub struct TempDir(pub PathBuf);

    impl TempDir {
        pub fn new() -> Self {
            let p = std::env::temp_dir().join(format!("lectern-test-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A fresh database with the full schema, in its own temp dir.
    pub fn temp_db() -> (rusqlite::Connection, TempDir) {
        let dir = TempDir::new();
        let conn = super::open(&dir.0.join("lectern.db")).unwrap();
        (conn, dir)
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::TempDir;
    use super::*;

    #[test]
    fn open_is_idempotent_and_keeps_data() {
        let dir = TempDir::new();
        let path = dir.0.join("lectern.db");
        {
            let conn = open(&path).unwrap();
            meta_set(&conn, "k", "v1").unwrap();
            meta_set(&conn, "k", "v2").unwrap();
        }
        let conn = open(&path).unwrap();
        assert_eq!(meta_get(&conn, "k").unwrap().as_deref(), Some("v2"));
        assert_eq!(meta_get(&conn, "missing").unwrap(), None);
        let mode: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
        assert_eq!(mode, "wal");
    }

    #[test]
    fn migration_adds_the_local_peer_flags() {
        let dir = TempDir::new();
        let path = dir.0.join("lectern.db");
        {
            let conn = open(&path).unwrap();
            // Back to the schema before either flag.
            conn.execute_batch(
                "ALTER TABLE peer_state DROP COLUMN removed_me;
                 ALTER TABLE peer_state DROP COLUMN removed_by_me;
                 INSERT INTO peer_state(node_id, cursor) VALUES('p', 7);",
            )
            .unwrap();
        }
        let conn = open(&path).unwrap();
        let row: (i64, i64, i64) = conn
            .query_row("SELECT cursor, removed_me, removed_by_me FROM peer_state WHERE node_id='p'", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        assert_eq!(row, (7, 0, 0));
    }

    #[test]
    fn device_id_is_generated_once() {
        let (conn, _dir) = testutil::temp_db();
        let a = device_id(&conn).unwrap();
        assert_eq!(a, device_id(&conn).unwrap());
        assert!(uuid::Uuid::parse_str(&a).is_ok());
    }

    #[test]
    fn short_hash_is_stable_and_separates_parts() {
        assert_eq!(short_hash(&["a", "b"]), short_hash(&["a", "b"]));
        assert_ne!(short_hash(&["ab", ""]), short_hash(&["a", "b"]));
        assert_eq!(short_hash(&["x"]).len(), 24);
    }
}
