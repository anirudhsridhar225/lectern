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
    Ok(conn)
}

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
