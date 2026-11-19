//! Database side of P2P sync: serving the changelog, applying pulled records, the
//! peer list, and per-peer state. All of it goes through the app's one SQLite connection.
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
};

use lectern_proto::*;
use rusqlite::{params, Connection, OptionalExtension};

use crate::{
    db::{meta_get, meta_set, now_ms},
    scope,
    secrets::{Secret, SecretStore},
    sync::{apply, nonces, nonces_json, query_records, revocation_nonce, shareable},
};

/// Most records one pull returns, whatever the requester asks for.
const MAX_PAGE: u32 = 1000;

pub struct Store {
    db: Arc<Mutex<Connection>>,
    books_dir: PathBuf,
    device_id: String,
    secrets: Arc<dyn SecretStore>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct PeerInfo {
    pub node_id: String,
    pub name: String,
    pub added_at: i64,
    /// Last successful sync with this peer (ms), 0 if never.
    pub last_seen: i64,
    pub last_error: String,
}

pub struct Page {
    pub records: Vec<Record>,
    pub cursor: i64,
    pub more: bool,
}

fn id_column(kind: &str) -> &'static str {
    match kind {
        KIND_FEED => "f.id",
        KIND_ARTICLE_STATE => "s.id",
        KIND_PEER => "p.node_id",
        _ => "b.id",
    }
}

impl Store {
    pub fn new(
        db: Arc<Mutex<Connection>>,
        books_dir: PathBuf,
        device_id: String,
        secrets: Arc<dyn SecretStore>,
    ) -> Self {
        Self { db, books_dir, device_id, secrets }
    }

    pub fn db(&self) -> MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// This device's iroh secret key (its identity), created on first use and kept in the
    /// OS secret store (see `secrets`). Fails, rather than minting a new identity, if the
    /// store can't be reached.
    pub fn secret_key(&self) -> anyhow::Result<iroh::SecretKey> {
        let db = self.db();
        if let Some(hex_key) = self.secrets.get(&db, Secret::P2pKey)? {
            let bytes: [u8; 32] = hex::decode(hex_key)?.try_into().map_err(|_| anyhow::anyhow!("bad p2p key"))?;
            return Ok(iroh::SecretKey::from_bytes(&bytes));
        }
        let key = iroh::SecretKey::generate();
        self.secrets.set(&db, Secret::P2pKey, &hex::encode(key.to_bytes()))?;
        Ok(key)
    }

    pub fn device_name(&self) -> anyhow::Result<String> {
        let name = meta_get(&self.db(), "device_name")?;
        Ok(name.filter(|n| !n.trim().is_empty()).unwrap_or_else(default_device_name))
    }

    pub fn set_device_name(&self, name: &str) -> anyhow::Result<()> {
        meta_set(&self.db(), "device_name", name.trim())?;
        Ok(())
    }

    pub fn enabled_kinds(&self) -> anyhow::Result<Vec<String>> {
        Ok(scope::enabled_kinds(&self.db())?)
    }

    /// Records changed here after `since`, limited to kinds both sides sync and to items
    /// that may leave this device. Skipped entries still advance the cursor.
    ///
    /// `requester` never gets the `peer` record about itself: if it was just revoked, that
    /// record carries the revocation nonce, which would let it forge a re-pair.
    pub fn serve_pull(&self, requester: &str, since: i64, kinds: &[String], limit: u32) -> anyhow::Result<Page> {
        let db = self.db();
        let mine = scope::enabled_kinds(&db)?;
        let wanted = |k: &str| mine.iter().any(|m| m == k) && kinds.iter().any(|w| w == k);
        let limit = limit.clamp(1, MAX_PAGE);
        let entries: Vec<(i64, String, String)> = {
            let mut stmt =
                db.prepare_cached("SELECT seq, kind, id FROM changelog WHERE seq > ?1 ORDER BY seq LIMIT ?2")?;
            let rows = stmt.query_map(params![since, limit], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut records = vec![];
        for (_, kind, id) in &entries {
            if wanted(kind) && !(kind == KIND_PEER && id == requester) {
                let filter = format!("{}=?1 AND {}", id_column(kind), shareable(kind));
                records.extend(query_records(&db, kind, &filter, [id])?);
            }
        }
        Ok(Page { cursor: entries.last().map_or(since, |e| e.0), more: entries.len() == limit as usize, records })
    }

    /// Apply one pulled page and store the new cursor, atomically. Returns how many
    /// records changed local state. Fails if `peer` was revoked while the page was on its
    /// way. A peer's records about itself are dropped: a device doesn't vouch for itself.
    pub fn apply_page(&self, peer: &str, page: &Page) -> anyhow::Result<usize> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let trusted = tx
            .query_row("SELECT 1 FROM peers WHERE node_id=?1 AND deleted=0", [peer], |_| Ok(()))
            .optional()?
            .is_some();
        anyhow::ensure!(trusted, "not a paired device");
        let mut changed = 0;
        for r in page.records.iter().filter(|r| !(r.kind == KIND_PEER && r.id == peer)) {
            if apply(&tx, &self.books_dir, r)? {
                changed += 1;
            }
        }
        tx.execute(
            "INSERT INTO peer_state(node_id, cursor) VALUES(?1, ?2)
             ON CONFLICT(node_id) DO UPDATE SET cursor=?2",
            params![peer, page.cursor],
        )?;
        tx.commit()?;
        Ok(changed)
    }

    pub fn cursor(&self, peer: &str) -> anyhow::Result<i64> {
        let c =
            self.db().query_row("SELECT cursor FROM peer_state WHERE node_id=?1", [peer], |r| r.get(0)).optional()?;
        Ok(c.unwrap_or(0))
    }

    pub fn max_seq(&self) -> anyhow::Result<i64> {
        Ok(self.db().query_row("SELECT COALESCE(MAX(seq), 0) FROM changelog", [], |r| r.get(0))?)
    }

    pub fn poked_seq(&self, peer: &str) -> anyhow::Result<i64> {
        let c = self
            .db()
            .query_row("SELECT poked_seq FROM peer_state WHERE node_id=?1", [peer], |r| r.get(0))
            .optional()?;
        Ok(c.unwrap_or(0))
    }

    pub fn set_poked_seq(&self, peer: &str, seq: i64) -> anyhow::Result<()> {
        self.db().execute(
            "INSERT INTO peer_state(node_id, poked_seq) VALUES(?1, ?2)
             ON CONFLICT(node_id) DO UPDATE SET poked_seq=?2",
            params![peer, seq],
        )?;
        Ok(())
    }

    /// Trust `node_id` as one of my devices. Written as a synced `peer` record, so every
    /// device in the group learns about it.
    pub fn add_peer(&self, node_id: &str, name: &str) -> anyhow::Result<()> {
        self.add_peer_at(node_id, name, None)
    }

    /// Trust `node_id`, with the address it was reached at (`EndpointAddr` JSON). The
    /// address goes in first, under the same lock: the peer record ships it as a dialing
    /// hint, and a pull that saw the record without it would never get it later.
    ///
    /// Pairing again with a revoked device clears its revocations on every device: every
    /// revocation nonce this device knows goes into `cleared` (see `sync::peer_merge`). A
    /// revocation this device hasn't heard of yet still wins when it arrives.
    pub fn add_peer_at(&self, node_id: &str, name: &str, addr: Option<&str>) -> anyhow::Result<()> {
        let now = now_ms();
        let db = self.db();
        if let Some(addr) = addr {
            db.execute(
                "INSERT INTO peer_state(node_id, addr) VALUES(?1, ?2) ON CONFLICT(node_id) DO UPDATE SET addr=?2",
                params![node_id, addr],
            )?;
        }
        // Pull from the start again. The device may be a reinstall that kept its key (the
        // keychain outlives the app) but not its database, so its changelog restarted at 1
        // and an old cursor would skip everything it has. Re-pulling is harmless: records
        // that don't win last-writer-wins are ignored.
        db.execute(
            "INSERT INTO peer_state(node_id, cursor, poked_seq) VALUES(?1, 0, 0)
             ON CONFLICT(node_id) DO UPDATE SET cursor=0, poked_seq=0",
            [node_id],
        )?;
        db.execute(
            "INSERT INTO peers(node_id, name, added_at, updated_at, device_id, deleted) VALUES(?1,?2,?3,?3,?4,0)
             ON CONFLICT(node_id) DO UPDATE SET name=?2, updated_at=?3, device_id=?4, deleted=0,
                 cleared=(SELECT json_group_array(value) FROM
                          (SELECT value FROM json_each(revoked) UNION SELECT value FROM json_each(cleared)
                           ORDER BY value))",
            params![node_id, name, now, self.device_id],
        )?;
        Ok(())
    }

    /// Revoke a device everywhere: a synced tombstone. Its connections are refused from now
    /// on, and no synced record can undo it, only pairing again (see `sync::peer_merge`).
    /// Already revoked: a no-op.
    pub fn revoke_peer(&self, node_id: &str) -> anyhow::Result<()> {
        let db = self.db();
        let row: Option<(bool, String)> = db
            .query_row("SELECT deleted, revoked FROM peers WHERE node_id=?1", [node_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let Some((deleted, revoked)) = row else { anyhow::bail!("unknown device {node_id}") };
        if !deleted {
            let now = now_ms();
            let mut revoked = nonces(&revoked);
            revoked.insert(revocation_nonce(now, &self.device_id));
            db.execute(
                "UPDATE peers SET deleted=1, updated_at=?2, device_id=?3, revoked=?4 WHERE node_id=?1",
                params![node_id, now, self.device_id, nonces_json(&revoked)],
            )?;
        }
        Ok(())
    }

    pub fn is_peer(&self, node_id: &str) -> anyhow::Result<bool> {
        let found = self
            .db()
            .query_row("SELECT 1 FROM peers WHERE node_id=?1 AND deleted=0", [node_id], |_| Ok(()))
            .optional()?;
        Ok(found.is_some())
    }

    /// Paired devices other than `me`.
    pub fn peers(&self, me: &str) -> anyhow::Result<Vec<PeerInfo>> {
        let db = self.db();
        let mut stmt = db.prepare(
            "SELECT p.node_id, p.name, p.added_at, COALESCE(s.last_seen, 0), COALESCE(s.last_error, '')
             FROM peers p LEFT JOIN peer_state s ON s.node_id=p.node_id
             WHERE p.deleted=0 AND p.node_id<>?1 ORDER BY p.name COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([me], |r| {
            Ok(PeerInfo {
                node_id: r.get(0)?,
                name: r.get(1)?,
                added_at: r.get(2)?,
                last_seen: r.get(3)?,
                last_error: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Last known `EndpointAddr` (JSON) for a peer, from pairing.
    pub fn peer_addr(&self, node_id: &str) -> anyhow::Result<Option<String>> {
        let addr: Option<String> =
            self.db().query_row("SELECT addr FROM peer_state WHERE node_id=?1", [node_id], |r| r.get(0)).optional()?;
        Ok(addr.filter(|a| !a.is_empty()))
    }

    pub fn set_peer_addr(&self, node_id: &str, addr: &str) -> anyhow::Result<()> {
        self.db().execute(
            "INSERT INTO peer_state(node_id, addr) VALUES(?1, ?2) ON CONFLICT(node_id) DO UPDATE SET addr=?2",
            params![node_id, addr],
        )?;
        Ok(())
    }

    pub fn record_attempt(&self, node_id: &str, error: Option<&str>) -> anyhow::Result<()> {
        let db = self.db();
        match error {
            None => db.execute(
                "INSERT INTO peer_state(node_id, last_seen) VALUES(?1, ?2)
                 ON CONFLICT(node_id) DO UPDATE SET last_seen=?2, last_error=''",
                params![node_id, now_ms()],
            )?,
            Some(e) => db.execute(
                "INSERT INTO peer_state(node_id, last_error) VALUES(?1, ?2)
                 ON CONFLICT(node_id) DO UPDATE SET last_error=?2",
                params![node_id, e],
            )?,
        };
        Ok(())
    }
}

/// A book this device wants the file for.
pub struct WantedFile {
    pub kind: String,
    /// From the synced metadata; 0 if unknown.
    pub size: i64,
    pub local: bool,
}

impl Store {
    pub fn books_dir(&self) -> &std::path::Path {
        &self.books_dir
    }

    /// The file to serve for `id`, if this device shares it: a synced (not "this device
    /// only") book whose file is here, while the Library category is on.
    pub fn shared_file(&self, id: &str) -> anyhow::Result<Option<PathBuf>> {
        let db = self.db();
        if scope::disabled_kinds(&db)?.contains(KIND_BOOK) {
            return Ok(None);
        }
        let kind: Option<String> = db
            .query_row("SELECT kind FROM books WHERE id=?1 AND deleted=0 AND local=1 AND scope='synced'", [id], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(kind.map(|k| crate::library::book_path(&self.books_dir, id, &k)).filter(|p| p.exists()))
    }

    pub fn wanted_file(&self, id: &str) -> anyhow::Result<Option<WantedFile>> {
        Ok(self
            .db()
            .query_row("SELECT kind, size, local FROM books WHERE id=?1 AND deleted=0", [id], |r| {
                Ok(WantedFile { kind: r.get(0)?, size: r.get(1)?, local: r.get(2)? })
            })
            .optional()?)
    }

    pub fn mark_downloaded(&self, id: &str) -> anyhow::Result<()> {
        self.db().execute("UPDATE books SET local=1, evicted=0 WHERE id=?1", [id])?;
        Ok(())
    }

    /// Synced books whose file isn't on this device yet.
    pub fn missing_files(&self) -> anyhow::Result<Vec<String>> {
        let db = self.db();
        let mut stmt = db.prepare(
            "SELECT id FROM books WHERE deleted=0 AND local=0 AND evicted=0 AND scope='synced' AND updated_at > 0
             ORDER BY MAX(last_opened, added_at) DESC",
        )?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

fn default_device_name() -> String {
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty())
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .or_else(apple_device_name)
        .unwrap_or_else(|| "Lectern device".into())
}

/// The name from System Settings → General → About, e.g. "Sam's MacBook Air".
#[cfg(target_os = "macos")]
fn apple_device_name() -> Option<String> {
    let out = std::process::Command::new("/usr/sbin/scutil").args(["--get", "ComputerName"]).output().ok()?;
    let name = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !name.is_empty()).then_some(name)
}

/// iOS hides the user's device name from apps (it needs an entitlement), so this is the
/// hostname when it says something ("Sams-iPhone") and plain "iPhone" otherwise.
#[cfg(target_os = "ios")]
fn apple_device_name() -> Option<String> {
    let mut buf = [0u8; 256];
    // SAFETY: gethostname writes at most `len` bytes into `buf`.
    let ok = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len() - 1) } == 0;
    let host = std::ffi::CStr::from_bytes_until_nul(&buf).ok().and_then(|c| c.to_str().ok()).unwrap_or("");
    let host = host.trim().trim_end_matches(".local");
    Some(if ok && !host.is_empty() && host != "localhost" { host.to_string() } else { "iPhone".into() })
}

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
fn apple_device_name() -> Option<String> {
    None
}
