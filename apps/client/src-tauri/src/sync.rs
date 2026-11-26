//! Records: reading local rows as `Record`s and applying incoming ones last-writer-wins
//! (see proto/src/lib.rs). P2P sync (`crate::p2p`) is built on these.
use lectern_proto::*;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::json;

use crate::library::book_path;

/// SELECT for one record kind. Table aliases: feeds `f`, article_state `s`, books `b`,
/// peers `p`; `filter` is a WHERE clause over that alias.
fn select_sql(kind: &str, filter: &str) -> Option<String> {
    let cols = match kind {
        KIND_FEED => "f.id, f.url, f.title, f.site_url, f.folder, f.updated_at, f.device_id, f.deleted FROM feeds f",
        KIND_ARTICLE_STATE => "s.id, s.feed_id, s.read, s.starred, s.updated_at, s.device_id FROM article_state s",
        KIND_BOOK => {
            "b.id, b.kind, b.title, b.author, b.file_name, b.size, b.added_at, b.cover, b.updated_at, b.device_id,
             b.deleted FROM books b"
        }
        KIND_BOOK_PROGRESS => "b.id, b.progress, b.location, b.last_opened, b.p_updated_at, b.p_device_id FROM books b",
        KIND_PEER => {
            "p.node_id, p.name, p.added_at, p.updated_at, p.device_id, p.deleted,
             COALESCE((SELECT addr FROM peer_state WHERE node_id=p.node_id), ''), p.revoked, p.cleared FROM peers p"
        }
        _ => return None,
    };
    Some(format!("SELECT {cols} WHERE {filter}"))
}

/// Selective sync: records that may leave this device (the item, or its parent, is not
/// "Keep on this device only"). Same aliases as `select_sql`.
pub(crate) fn shareable(kind: &str) -> &'static str {
    match kind {
        KIND_FEED => "f.scope='synced'",
        KIND_ARTICLE_STATE => "NOT EXISTS(SELECT 1 FROM feeds pf WHERE pf.id=s.feed_id AND pf.scope='local')",
        KIND_BOOK => "b.scope='synced' AND b.updated_at > 0",
        KIND_BOOK_PROGRESS => "b.scope='synced' AND b.p_updated_at > 0",
        _ => "1",
    }
}

fn row_to_record(kind: &str, r: &rusqlite::Row) -> rusqlite::Result<Record> {
    Ok(match kind {
        KIND_FEED => Record {
            kind: KIND_FEED.into(),
            id: r.get(0)?,
            data: json!({"url": r.get::<_, String>(1)?, "title": r.get::<_, String>(2)?,
                         "site_url": r.get::<_, String>(3)?, "folder": r.get::<_, String>(4)?}),
            updated_at: r.get(5)?,
            device_id: r.get(6)?,
            deleted: r.get(7)?,
        },
        KIND_ARTICLE_STATE => Record {
            kind: KIND_ARTICLE_STATE.into(),
            id: r.get(0)?,
            data: json!({"feed_id": r.get::<_, String>(1)?, "read": r.get::<_, bool>(2)?,
                         "starred": r.get::<_, bool>(3)?}),
            updated_at: r.get(4)?,
            device_id: r.get(5)?,
            deleted: false,
        },
        KIND_BOOK => Record {
            kind: KIND_BOOK.into(),
            id: r.get(0)?,
            data: json!({"kind": r.get::<_, String>(1)?, "title": r.get::<_, String>(2)?,
                         "author": r.get::<_, String>(3)?, "file_name": r.get::<_, String>(4)?,
                         "size": r.get::<_, i64>(5)?, "added_at": r.get::<_, i64>(6)?,
                         "cover": r.get::<_, String>(7)?}),
            updated_at: r.get(8)?,
            device_id: r.get(9)?,
            deleted: r.get(10)?,
        },
        KIND_BOOK_PROGRESS => Record {
            kind: KIND_BOOK_PROGRESS.into(),
            id: r.get(0)?,
            data: json!({"progress": r.get::<_, f64>(1)?, "location": r.get::<_, String>(2)?,
                         "last_opened": r.get::<_, i64>(3)?}),
            updated_at: r.get(4)?,
            device_id: r.get(5)?,
            deleted: false,
        },
        _ => Record {
            kind: KIND_PEER.into(),
            id: r.get(0)?,
            // `addr`: last known EndpointAddr (JSON), a dialing hint for devices that learn
            // about this peer second-hand and can't look it up (LAN-only, no mDNS).
            // `revoked` / `cleared`: revocation nonces, see `peer_merge`.
            data: json!({"name": r.get::<_, String>(1)?, "added_at": r.get::<_, i64>(2)?,
                         "addr": r.get::<_, String>(6)?,
                         "revoked": nonces(&r.get::<_, String>(7)?), "cleared": nonces(&r.get::<_, String>(8)?)}),
            updated_at: r.get(3)?,
            device_id: r.get(4)?,
            deleted: r.get(5)?,
        },
    })
}

pub(crate) fn query_records(
    db: &Connection,
    kind: &str,
    filter: &str,
    params: impl rusqlite::Params,
) -> rusqlite::Result<Vec<Record>> {
    let Some(sql) = select_sql(kind, filter) else { return Ok(vec![]) };
    let mut stmt = db.prepare_cached(&sql)?;
    let rows = stmt.query_map(params, |r| row_to_record(kind, r))?;
    rows.collect()
}

fn local_version(db: &Connection, sql: &str, id: &str) -> rusqlite::Result<Option<(i64, String)>> {
    db.query_row(sql, [id], |r| Ok((r.get(0)?, r.get(1)?))).optional()
}

fn s(v: &serde_json::Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string()
}

fn is_local(db: &Connection, sql: &str, id: &str) -> rusqlite::Result<bool> {
    Ok(db.query_row(sql, [id], |r| r.get::<_, String>(0)).optional()?.as_deref() == Some(crate::scope::LOCAL))
}

/// True if this device keeps the record's item (or its parent) to itself. Incoming
/// versions are then ignored: the local copy is detached from the other devices.
fn kept_local(db: &Connection, r: &Record) -> rusqlite::Result<bool> {
    match r.kind.as_str() {
        KIND_FEED => is_local(db, "SELECT scope FROM feeds WHERE id=?1", &r.id),
        KIND_ARTICLE_STATE => {
            let feed = r.data.get("feed_id").and_then(|x| x.as_str()).unwrap_or_default();
            is_local(db, "SELECT scope FROM feeds WHERE id=?1", feed)
        }
        KIND_BOOK | KIND_BOOK_PROGRESS => is_local(db, "SELECT scope FROM books WHERE id=?1", &r.id),
        _ => Ok(false),
    }
}

/// Apply one remote record under LWW, honouring selective sync: records in a category
/// this device switched off, or for items it keeps local, are dropped.
/// Returns true if local state changed.
pub(crate) fn apply(db: &Connection, books_dir: &std::path::Path, r: &Record) -> rusqlite::Result<bool> {
    if r.kind != KIND_PEER && crate::scope::disabled_kinds(db)?.contains(&r.kind) {
        return Ok(false);
    }
    // Book ids name files in books/ (and are deleted on a tombstone). Only accept the
    // sha256 ids this app creates, so a peer can't point a path outside that directory.
    if matches!(r.kind.as_str(), KIND_BOOK | KIND_BOOK_PROGRESS) && !lectern_proto::p2p::valid_blob_id(&r.id) {
        return Ok(false);
    }
    if kept_local(db, r)? {
        return Ok(false);
    }
    let d = &r.data;
    match r.kind.as_str() {
        KIND_FEED => {
            let local = local_version(db, "SELECT updated_at, device_id FROM feeds WHERE id=?1", &r.id)?;
            if local.as_ref().is_some_and(|(u, dev)| !r.wins_over(*u, dev)) {
                return Ok(false);
            }
            db.execute(
                "INSERT INTO feeds(id, url, title, site_url, folder, updated_at, device_id, deleted, dirty)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,0)
                 ON CONFLICT(id) DO UPDATE SET url=?2, title=?3, site_url=?4, folder=?5,
                    updated_at=?6, device_id=?7, deleted=?8, dirty=0",
                params![
                    r.id,
                    s(d, "url"),
                    s(d, "title"),
                    s(d, "site_url"),
                    s(d, "folder"),
                    r.updated_at,
                    r.device_id,
                    r.deleted
                ],
            )?;
            if r.deleted {
                db.execute("DELETE FROM articles WHERE feed_id=?1", [&r.id])?;
            }
        }
        KIND_ARTICLE_STATE => {
            let local = local_version(db, "SELECT updated_at, device_id FROM article_state WHERE id=?1", &r.id)?;
            if local.as_ref().is_some_and(|(u, dev)| !r.wins_over(*u, dev)) {
                return Ok(false);
            }
            let b = |k: &str| d.get(k).and_then(|x| x.as_bool()).unwrap_or(false);
            db.execute(
                "INSERT INTO article_state(id, feed_id, read, starred, updated_at, device_id, dirty)
                 VALUES(?1,?2,?3,?4,?5,?6,0)
                 ON CONFLICT(id) DO UPDATE SET feed_id=?2, read=?3, starred=?4, updated_at=?5, device_id=?6, dirty=0",
                params![r.id, s(d, "feed_id"), b("read"), b("starred"), r.updated_at, r.device_id],
            )?;
        }
        KIND_BOOK => {
            let local = local_version(db, "SELECT updated_at, device_id FROM books WHERE id=?1", &r.id)?;
            if local.as_ref().is_some_and(|(u, dev)| !r.wins_over(*u, dev)) {
                return Ok(false);
            }
            let kind = match s(d, "kind").as_str() {
                "epub" => "epub",
                _ => "pdf",
            };
            let i = |k: &str| d.get(k).and_then(|x| x.as_i64()).unwrap_or(0);
            db.execute(
                "INSERT INTO books(id, kind, title, author, file_name, size, added_at, cover, updated_at, device_id, deleted, dirty, local, uploaded)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,0,0,1)
                 ON CONFLICT(id) DO UPDATE SET kind=?2, title=?3, author=?4, file_name=?5, size=?6, added_at=?7,
                    cover=?8, updated_at=?9, device_id=?10, deleted=?11, dirty=0",
                params![r.id, kind, s(d, "title"), s(d, "author"), s(d, "file_name"), i("size"),
                        i("added_at"), s(d, "cover"), r.updated_at, r.device_id, r.deleted],
            )?;
            if r.deleted {
                db.execute("UPDATE books SET local=0 WHERE id=?1", [&r.id])?;
                let _ = std::fs::remove_file(book_path(books_dir, &r.id, kind));
            }
        }
        KIND_BOOK_PROGRESS => {
            let local = local_version(db, "SELECT p_updated_at, p_device_id FROM books WHERE id=?1", &r.id)?;
            if local.as_ref().is_some_and(|(u, dev)| !r.wins_over(*u, dev)) {
                return Ok(false);
            }
            if local.is_none() {
                // Progress arrived before the book record: hidden stub that the real record will overwrite.
                db.execute(
                    "INSERT INTO books(id, kind, added_at, updated_at, device_id, deleted, dirty)
                     VALUES(?1,'pdf',0,0,'',1,0)",
                    [&r.id],
                )?;
            }
            db.execute(
                "UPDATE books SET progress=?2, location=?3, last_opened=?4, p_updated_at=?5, p_device_id=?6, p_dirty=0
                 WHERE id=?1",
                params![
                    r.id,
                    d.get("progress").and_then(|x| x.as_f64()).unwrap_or(0.0),
                    s(d, "location"),
                    d.get("last_opened").and_then(|x| x.as_i64()).unwrap_or(0),
                    r.updated_at,
                    r.device_id
                ],
            )?;
        }
        KIND_PEER => {
            let Some(m) = peer_merge(db, r)? else { return Ok(false) };
            if m.wins {
                db.execute(
                    "INSERT INTO peers(node_id, name, added_at, updated_at, device_id, deleted, revoked, cleared)
                     VALUES(?1,?2,?3,?4,?5,?6,?7,?8)
                     ON CONFLICT(node_id) DO UPDATE SET name=?2, added_at=?3, updated_at=?4, device_id=?5,
                         deleted=?6, revoked=?7, cleared=?8",
                    params![
                        r.id,
                        s(d, "name"),
                        d.get("added_at").and_then(|x| x.as_i64()).unwrap_or(0),
                        r.updated_at,
                        r.device_id,
                        m.deleted,
                        nonces_json(&m.revoked),
                        nonces_json(&m.cleared)
                    ],
                )?;
            } else {
                db.execute(
                    "UPDATE peers SET deleted=?2, revoked=?3, cleared=?4 WHERE node_id=?1",
                    params![r.id, m.deleted, nonces_json(&m.revoked), nonces_json(&m.cleared)],
                )?;
                return Ok(true);
            }
            let addr = s(d, "addr");
            if !addr.is_empty() {
                db.execute(
                    "INSERT INTO peer_state(node_id, addr) VALUES(?1, ?2)
                     ON CONFLICT(node_id) DO UPDATE SET addr=?2 WHERE addr=''",
                    params![r.id, addr],
                )?;
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}

pub(crate) type Nonces = std::collections::BTreeSet<String>;

pub(crate) fn nonces(json: &str) -> Nonces {
    serde_json::from_str(json).unwrap_or_default()
}

pub(crate) fn nonces_json(n: &Nonces) -> String {
    serde_json::to_string(n).unwrap_or_else(|_| "[]".into())
}

fn nonces_of(v: Option<&serde_json::Value>) -> Nonces {
    v.and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str()).filter(|x| !x.is_empty()).map(String::from).collect())
        .unwrap_or_default()
}

/// See `db::LEGACY_NONCE_SQL`.
fn legacy_nonce(updated_at: i64, device_id: &str) -> String {
    format!("legacy:{updated_at}:{device_id}")
}

/// A new revocation's nonce (tests only: this version's Remove no longer revokes, see
/// `Store::revoke_peer`): the tombstone's origin, so an older app version's relay of it
/// (which drops the nonce) can be recognised, then the random part that makes it unguessable.
#[cfg(test)]
pub(crate) fn revocation_nonce(updated_at: i64, device_id: &str) -> String {
    format!("{updated_at}:{device_id}:{}", hex::encode(rand::random::<[u8; 16]>()))
}

/// Cleared, directly or, for a legacy nonce, through the real nonce of the same tombstone
/// (an older version relayed it without its nonce).
fn is_cleared(nonce: &str, cleared: &Nonces) -> bool {
    cleared.contains(nonce)
        || nonce.strip_prefix("legacy:").is_some_and(|origin| {
            let origin = format!("{origin}:");
            cleared.iter().any(|c| c.starts_with(&origin))
        })
}

fn is_revoked(revoked: &Nonces, cleared: &Nonces) -> bool {
    revoked.iter().any(|n| !is_cleared(n, cleared))
}

struct PeerMerge {
    /// The incoming record wins last-writer-wins: take its name and timestamp too.
    wins: bool,
    deleted: bool,
    revoked: Nonces,
    cleared: Nonces,
}

/// Merge an incoming `peer` record into the local one. None: nothing changes.
///
/// Revocation is one-way under sync and doesn't depend on timestamps or arrival order:
/// each revocation adds a random nonce to `revoked`, pairing again copies every nonce this
/// device knows into `cleared`, both merge by union, and a device is revoked while some
/// revocation isn't cleared. So a far-future record or a fast clock can't undo a
/// revocation, and clearing one needs its nonce, which only trusted devices hold
/// (`Store::serve_pull` never sends a device the record about itself). A revocation that
/// the re-pairing device hadn't heard of still wins when it arrives.
///
/// Name, `added_at` and the timestamp stay last-writer-wins.
fn peer_merge(db: &Connection, r: &Record) -> rusqlite::Result<Option<PeerMerge>> {
    let local: Option<(i64, String, String, String)> = db
        .query_row("SELECT updated_at, device_id, revoked, cleared FROM peers WHERE node_id=?1", [&r.id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .optional()?;
    let (mut revoked, mut cleared) = local.as_ref().map(|(_, _, rv, cl)| (nonces(rv), nonces(cl))).unwrap_or_default();
    let before = (revoked.len(), cleared.len());
    if r.data.get("revoked").is_some() {
        revoked.extend(nonces_of(r.data.get("revoked")));
        cleared.extend(nonces_of(r.data.get("cleared")));
    }
    let wins = local.as_ref().is_none_or(|(u, dev, _, _)| r.wins_over(*u, dev));
    if r.data.get("revoked").is_none() && r.deleted && wins {
        // A bare tombstone from an older app version. One that loses last-writer-wins is
        // stale (a re-pair already replaced it), as that version would treat it. A relay of
        // a revocation known here by its real nonce adds nothing.
        let origin = format!("{}:{}:", r.updated_at, r.device_id);
        if !revoked.iter().any(|n| n.starts_with(&origin)) {
            revoked.insert(legacy_nonce(r.updated_at, &r.device_id));
        }
    }
    if !wins && (revoked.len(), cleared.len()) == before {
        return Ok(None);
    }
    Ok(Some(PeerMerge { wins, deleted: is_revoked(&revoked, &cleared), revoked, cleared }))
}

#[cfg(test)]
pub(crate) fn apply_for_test(db: &Connection, books_dir: &std::path::Path, r: &Record) -> bool {
    apply(db, books_dir, r).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::testutil::{temp_db, TempDir};
    use crate::db::{meta_get, meta_set};

    fn rec(kind: &str, id: &str, updated_at: i64, device: &str, data: serde_json::Value) -> Record {
        Record { kind: kind.into(), id: id.into(), updated_at, device_id: device.into(), deleted: false, data }
    }

    fn feed_title(db: &Connection, id: &str) -> String {
        db.query_row("SELECT title FROM feeds WHERE id=?1", [id], |r| r.get(0)).unwrap()
    }

    #[test]
    fn apply_is_last_writer_wins() {
        let (db, dir) = temp_db();
        let f = |t: i64, dev: &str, title: &str| rec(KIND_FEED, "f1", t, dev, json!({"url": "u", "title": title}));
        assert!(apply(&db, &dir.0, &f(10, "b", "v10")).unwrap());
        assert!(!apply(&db, &dir.0, &f(9, "z", "older")).unwrap());
        assert!(!apply(&db, &dir.0, &f(10, "a", "same time, lower device")).unwrap());
        assert_eq!(feed_title(&db, "f1"), "v10");
        assert!(apply(&db, &dir.0, &f(10, "c", "same time, higher device")).unwrap());
        assert_eq!(feed_title(&db, "f1"), "same time, higher device");
    }

    #[test]
    fn deleted_feed_drops_its_articles() {
        let (db, dir) = temp_db();
        apply(&db, &dir.0, &rec(KIND_FEED, "f1", 1, "d", json!({"url": "u"}))).unwrap();
        db.execute("INSERT INTO articles(id, feed_id, guid, published, fetched) VALUES('a1','f1','g',0,0)", [])
            .unwrap();
        let mut del = rec(KIND_FEED, "f1", 2, "d", json!({}));
        del.deleted = true;
        apply(&db, &dir.0, &del).unwrap();
        let n: i64 = db.query_row("SELECT COUNT(*) FROM articles", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
    }

    fn peer(t: i64, dev: &str, revoked: &[&str], cleared: &[&str]) -> Record {
        let mut r = rec(KIND_PEER, "c", t, dev, json!({"name": "C", "revoked": revoked, "cleared": cleared}));
        r.deleted = !revoked.iter().all(|n| cleared.contains(n));
        r
    }

    fn trusted(db: &Connection) -> bool {
        !db.query_row("SELECT deleted FROM peers WHERE node_id='c'", [], |r| r.get::<_, bool>(0)).unwrap()
    }

    #[test]
    fn a_synced_record_cannot_undo_a_revocation() {
        let (db, dir) = temp_db();
        apply(&db, &dir.0, &peer(10, "a", &[], &[])).unwrap();
        assert!(apply(&db, &dir.0, &peer(20, "a", &["r1"], &[])).unwrap());
        // Far-future trust record, as a revoked device or a fast clock would write.
        apply(&db, &dir.0, &peer(i64::MAX, "z", &[], &[])).unwrap();
        // Clearing some other revocation doesn't help either.
        apply(&db, &dir.0, &peer(i64::MAX, "z", &["x"], &["x"])).unwrap();
        assert!(!trusted(&db));
        // An older revocation still wins over a newer trust record (clock skew).
        let (db, dir) = temp_db();
        apply(&db, &dir.0, &peer(100, "z", &[], &[])).unwrap();
        apply(&db, &dir.0, &peer(5, "a", &["r1"], &[])).unwrap();
        assert!(!trusted(&db));
    }

    #[test]
    fn a_re_pair_clears_the_revocations_it_knew_and_no_others() {
        let (db, dir) = temp_db();
        apply(&db, &dir.0, &peer(20, "a", &["r1"], &[])).unwrap();
        // The re-pair, with an older timestamp: the nonce decides, not the clock.
        assert!(apply(&db, &dir.0, &peer(15, "a", &["r1"], &["r1"])).unwrap());
        assert!(trusted(&db));
        // The tombstone relayed late is already cleared.
        assert!(!apply(&db, &dir.0, &peer(20, "a", &["r1"], &[])).unwrap());
        assert!(trusted(&db));
        // A newer trust record that knows no revocations changes nothing.
        apply(&db, &dir.0, &peer(30, "b", &[], &[])).unwrap();
        assert!(trusted(&db));
        // A revocation the re-pair didn't know about wins.
        apply(&db, &dir.0, &peer(10, "b", &["r2"], &[])).unwrap();
        assert!(!trusted(&db));
    }

    /// Fable's review: revoke, re-pair, revoke, re-pair while D is offline holding the
    /// first tombstone. D must end up trusting C, and its old tombstone must not re-revoke.
    #[test]
    fn two_revoke_and_re_pair_cycles_converge() {
        let (d, dir) = temp_db();
        apply(&d, &dir.0, &peer(20, "a", &["r1"], &[])).unwrap();
        assert!(apply(&d, &dir.0, &peer(40, "a", &["r1", "r2"], &["r1", "r2"])).unwrap());
        assert!(trusted(&d));
        let (a, dir_a) = temp_db();
        apply(&a, &dir_a.0, &peer(40, "a", &["r1", "r2"], &["r1", "r2"])).unwrap();
        apply(&a, &dir_a.0, &peer(20, "a", &["r1"], &[])).unwrap();
        assert!(trusted(&a));
    }

    /// Fable's review: before the revocation, C plants a tombstone about itself with a
    /// nonce it chose, and a trust record clearing that nonce. Neither touches A's r1.
    #[test]
    fn a_chosen_nonce_does_not_clear_a_real_revocation() {
        let (db, dir) = temp_db();
        apply(&db, &dir.0, &peer(i64::MAX, "c", &["n"], &[])).unwrap();
        apply(&db, &dir.0, &peer(i64::MAX, "c", &["n"], &["n"])).unwrap();
        apply(&db, &dir.0, &peer(20, "a", &["r1"], &[])).unwrap();
        assert!(!trusted(&db));
    }

    #[test]
    fn tombstones_from_older_versions_get_a_shared_nonce_that_a_re_pair_can_clear() {
        let (db, dir) = temp_db();
        // An older version's tombstone: no nonce fields.
        let mut old = rec(KIND_PEER, "c", 20, "a", json!({"name": "C"}));
        old.deleted = true;
        assert!(apply(&db, &dir.0, &old).unwrap());
        assert!(!trusted(&db));
        // A re-pair on a device that migrated the same tombstone clears it.
        assert!(apply(&db, &dir.0, &peer(30, "a", &["legacy:20:a"], &["legacy:20:a"])).unwrap());
        assert!(trusted(&db));
        // The same old tombstone arriving again changes nothing.
        assert!(!apply(&db, &dir.0, &old).unwrap());
        assert!(trusted(&db));
    }

    /// Fable's review: new A revokes C (real nonce), an older-version B relays the
    /// tombstone without it, A re-pairs C. B's stale copy must not re-revoke C on D,
    /// whichever order D hears things in.
    #[test]
    fn an_older_versions_relay_of_a_cleared_revocation_does_not_re_revoke() {
        let r1 = "20:a:f00d";
        let mut relayed = rec(KIND_PEER, "c", 20, "a", json!({"name": "C"}));
        relayed.deleted = true;
        let re_pair = peer(30, "a", &[r1], &[r1]);

        // The re-pair first: the relayed tombstone is stale.
        let (db, dir) = temp_db();
        apply(&db, &dir.0, &re_pair).unwrap();
        assert!(!apply(&db, &dir.0, &relayed).unwrap());
        assert!(trusted(&db));

        // The relayed tombstone first: its legacy nonce is cleared through r1.
        let (db, dir) = temp_db();
        apply(&db, &dir.0, &relayed).unwrap();
        assert!(!trusted(&db));
        apply(&db, &dir.0, &peer(20, "a", &[r1], &[])).unwrap();
        apply(&db, &dir.0, &re_pair).unwrap();
        assert!(trusted(&db));

        // A relay of a tombstone known by its real nonce adds no legacy one.
        let (db, dir) = temp_db();
        apply(&db, &dir.0, &peer(10, "a", &[], &[])).unwrap();
        apply(&db, &dir.0, &peer(20, "a", &[r1], &[])).unwrap();
        let mut newer = relayed.clone();
        newer.device_id = "b".into();
        apply(&db, &dir.0, &newer).unwrap();
        let revoked: String = db.query_row("SELECT revoked FROM peers WHERE node_id='c'", [], |r| r.get(0)).unwrap();
        assert!(revoked.contains("legacy:20:b"), "a different tombstone does get one: {revoked}");
        assert!(!revoked.contains("legacy:20:a"));
    }

    #[test]
    fn migration_gives_existing_tombstones_the_legacy_nonce() {
        let dir = TempDir::new();
        let path = dir.0.join("lectern.db");
        {
            let db = crate::db::open(&path).unwrap();
            // Back to the schema before nonces.
            db.execute_batch(
                "DROP TRIGGER cl_peers_upd;
                 ALTER TABLE peers DROP COLUMN revoked;
                 ALTER TABLE peers DROP COLUMN cleared;
                 CREATE TRIGGER cl_peers_upd AFTER UPDATE ON peers WHEN NEW.deleted IS NOT OLD.deleted
                 BEGIN SELECT 1; END;
                 INSERT INTO peers(node_id, updated_at, device_id, deleted) VALUES('c', 20, 'a', 1);",
            )
            .unwrap();
        }
        let db = crate::db::open(&path).unwrap();
        let row: (String, bool) = db
            .query_row("SELECT revoked, deleted FROM peers WHERE node_id='c'", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(row, (r#"["legacy:20:a"]"#.into(), true));
        // The recreated trigger relays a change to the nonces alone.
        db.execute("DELETE FROM changelog", []).unwrap();
        db.execute(r#"UPDATE peers SET cleared='["legacy:20:a"]' WHERE node_id='c'"#, []).unwrap();
        let n: i64 = db.query_row("SELECT COUNT(*) FROM changelog WHERE kind='peer'", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
    }

    /// Book ids are sha256 hex: they name files in books/.
    const B1: &str = "b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1";

    #[test]
    fn book_ids_that_are_not_content_hashes_are_refused() {
        let (db, dir) = temp_db();
        // A file the "peer" wants gone, outside books/.
        let victim = dir.0.join("thesis.pdf");
        std::fs::write(&victim, b"keep me").unwrap();
        for id in [victim.with_extension("").to_string_lossy().into_owned(), "../thesis".into(), "b1".into()] {
            let mut del = rec(KIND_BOOK, &id, i64::MAX, "evil", json!({"kind": "pdf"}));
            del.deleted = true;
            assert!(!apply(&db, &dir.0.join("books"), &del).unwrap(), "{id} accepted");
            let prog = rec(KIND_BOOK_PROGRESS, &id, i64::MAX, "evil", json!({"progress": 1.0}));
            assert!(!apply(&db, &dir.0, &prog).unwrap(), "{id} progress accepted");
        }
        assert!(victim.exists(), "a peer deleted a file outside books/");
        let n: i64 = db.query_row("SELECT COUNT(*) FROM books", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn progress_before_book_survives_the_book_record() {
        let (db, dir) = temp_db();
        let progress =
            rec(KIND_BOOK_PROGRESS, B1, 5, "d", json!({"progress": 0.5, "location": "loc", "last_opened": 7}));
        assert!(apply(&db, &dir.0, &progress).unwrap());
        let hidden: bool = db
            .query_row(
                "SELECT deleted FROM books WHERE id='b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(hidden, "stub stays hidden until the book arrives");
        let book = rec(KIND_BOOK, B1, 3, "d", json!({"kind": "epub", "title": "T", "size": 42, "added_at": 1}));
        assert!(apply(&db, &dir.0, &book).unwrap());
        let row: (String, String, i64, bool, f64, String) = db
            .query_row("SELECT kind, title, size, deleted, progress, location FROM books WHERE id='b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1'", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
            })
            .unwrap();
        assert_eq!(row, ("epub".into(), "T".into(), 42, false, 0.5, "loc".into()));
    }

    const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/client-db-rusqlite-0.32.db");

    /// Regenerate with: cargo test -p lectern --lib write_fixture -- --ignored
    /// Only ever regenerate on the *old* dependency versions; the point is to read a
    /// file written by an older bundled SQLite.
    #[test]
    #[ignore]
    fn write_fixture() {
        let _ = std::fs::remove_file(FIXTURE);
        let db = crate::db::open(std::path::Path::new(FIXTURE)).unwrap();
        let version: String = db.query_row("SELECT sqlite_version()", [], |r| r.get(0)).unwrap();
        meta_set(&db, "fixture_sqlite_version", &version).unwrap();
        meta_set(&db, "device_id", "fixture-device").unwrap();
        db.execute_batch(
            "INSERT INTO feeds(id, url, title, folder, updated_at, device_id, dirty)
                 VALUES('f1','https://example.com/feed','Example ✓','Tech',100,'fixture-device',1);
             INSERT INTO articles(id, feed_id, guid, title, published, fetched) VALUES('a1','f1','g1','Hello',50,60);
             INSERT INTO article_state(id, feed_id, read, starred, updated_at, device_id) VALUES('a1','f1',1,1,110,'fixture-device');
             INSERT INTO books(id, kind, title, author, size, added_at, updated_at, device_id, dirty,
                               progress, location, last_opened, p_updated_at, p_device_id, p_dirty)
                 VALUES('b1','epub','Book','Author',1234,10,120,'fixture-device',0,0.75,'epubcfi(/6/4)',130,130,'fixture-device',1);",
        )
        .unwrap();
        db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode=DELETE;").unwrap();
    }

    #[test]
    fn reads_a_database_written_by_older_rusqlite() {
        let dir = TempDir::new();
        let path = dir.0.join("lectern.db");
        std::fs::copy(FIXTURE, &path).unwrap();
        let db = crate::db::open(&path).unwrap();
        let ok: String = db.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
        assert_eq!(ok, "ok");
        assert!(meta_get(&db, "fixture_sqlite_version").unwrap().is_some());
        assert_eq!(crate::db::device_id(&db).unwrap(), "fixture-device");
        assert_eq!(feed_title(&db, "f1"), "Example ✓");

        // Its rows read back as the records peers would receive.
        let one = |kind: &str| query_records(&db, kind, "1=1", []).unwrap().remove(0);
        assert_eq!(one(KIND_ARTICLE_STATE).data, json!({"feed_id": "f1", "read": true, "starred": true}));
        assert_eq!(
            one(KIND_BOOK_PROGRESS).data,
            json!({"progress": 0.75, "location": "epubcfi(/6/4)", "last_opened": 130})
        );
        assert_eq!(one(KIND_FEED).data["folder"], "Tech");

        // The P2P migration backfilled the changelog for records that predate it.
        let logged: Vec<String> = db
            .prepare("SELECT kind || ':' || id FROM changelog ORDER BY kind")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(logged, ["article_state:a1", "book:b1", "book_progress:b1", "feed:f1"]);
        let scope: String = db.query_row("SELECT scope FROM feeds WHERE id='f1'", [], |r| r.get(0)).unwrap();
        assert_eq!(scope, "synced");

        // And it stays writable.
        db.execute("UPDATE feeds SET title='edited', updated_at=200 WHERE id='f1'", []).unwrap();
        assert_eq!(feed_title(&db, "f1"), "edited");
    }
}
