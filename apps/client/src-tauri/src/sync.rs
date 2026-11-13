//! Client side of the sync protocol (see proto/src/lib.rs).
use lectern_proto::*;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::json;
use tauri::{AppHandle, Emitter, State};

use crate::{
    auth,
    db::{meta_get, meta_set, now_ms},
    error::Result,
    library::book_path,
    state::AppState,
};

#[derive(Serialize)]
pub struct SyncResult {
    pushed: usize,
    pulled: usize,
    uploaded: usize,
}

/// Ask the frontend to run a sync now (it owns scheduling and UI refresh).
pub fn kick(app: &AppHandle) {
    let _ = app.emit("sync-requested", ());
}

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
             COALESCE((SELECT addr FROM peer_state WHERE node_id=p.node_id), '') FROM peers p"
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
            data: json!({"name": r.get::<_, String>(1)?, "added_at": r.get::<_, i64>(2)?,
                         "addr": r.get::<_, String>(6)?}),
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

/// Locally changed records to push to the server: dirty, in an enabled category, shareable.
fn collect_changes(db: &Connection) -> rusqlite::Result<Vec<Record>> {
    let off = crate::scope::disabled_kinds(db)?;
    let mut out = vec![];
    for (kind, dirty) in [
        (KIND_FEED, "f.dirty=1"),
        (KIND_ARTICLE_STATE, "s.dirty=1"),
        (KIND_BOOK, "b.dirty=1"),
        (KIND_BOOK_PROGRESS, "b.p_dirty=1"),
    ] {
        if !off.contains(kind) {
            out.extend(query_records(db, kind, &format!("{dirty} AND {}", shareable(kind)), [])?);
        }
    }
    Ok(out)
}

/// Clear dirty flags for pushed records, unless they were modified again mid-sync.
fn clear_dirty(db: &Connection, pushed: &[Record]) -> rusqlite::Result<()> {
    for r in pushed {
        let sql = match r.kind.as_str() {
            KIND_FEED => "UPDATE feeds SET dirty=0 WHERE id=?1 AND updated_at=?2",
            KIND_ARTICLE_STATE => "UPDATE article_state SET dirty=0 WHERE id=?1 AND updated_at=?2",
            KIND_BOOK => "UPDATE books SET dirty=0 WHERE id=?1 AND updated_at=?2",
            KIND_BOOK_PROGRESS => "UPDATE books SET p_dirty=0 WHERE id=?1 AND p_updated_at=?2",
            _ => continue,
        };
        db.execute(sql, params![r.id, r.updated_at])?;
    }
    Ok(())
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
            let local = local_version(db, "SELECT updated_at, device_id FROM peers WHERE node_id=?1", &r.id)?;
            if local.as_ref().is_some_and(|(u, dev)| !r.wins_over(*u, dev)) {
                return Ok(false);
            }
            db.execute(
                "INSERT INTO peers(node_id, name, added_at, updated_at, device_id, deleted)
                 VALUES(?1,?2,?3,?4,?5,?6)
                 ON CONFLICT(node_id) DO UPDATE SET name=?2, added_at=?3, updated_at=?4, device_id=?5, deleted=?6",
                params![
                    r.id,
                    s(d, "name"),
                    d.get("added_at").and_then(|x| x.as_i64()).unwrap_or(0),
                    r.updated_at,
                    r.device_id,
                    r.deleted
                ],
            )?;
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

#[cfg(test)]
pub(crate) fn apply_for_test(db: &Connection, books_dir: &std::path::Path, r: &Record) -> bool {
    apply(db, books_dir, r).unwrap()
}

#[cfg(test)]
pub(crate) fn collect_for_test(db: &Connection) -> Vec<Record> {
    collect_changes(db).unwrap()
}

pub async fn download_blob(app: &AppHandle, state: &AppState, sha: &str) -> anyhow::Result<Vec<u8>> {
    if auth::server_url(&state.db())?.is_none() {
        anyhow::bail!("This book isn't on this device and sync is not set up");
    }
    let resp = auth::send(app, state, |c, s, t| c.get(format!("{s}/v1/blobs/{sha}")).bearer_auth(t)).await?;
    anyhow::ensure!(resp.status().is_success(), "download failed: HTTP {}", resp.status());
    Ok(resp.bytes().await?.to_vec())
}

/// True if signed in and the sync server holds this book's file.
pub async fn server_has_blob(app: &AppHandle, state: &AppState, sha: &str) -> bool {
    if !matches!(auth::server_url(&state.db()), Ok(Some(_))) {
        return false;
    }
    let head = auth::send(app, state, |c, s, t| c.head(format!("{s}/v1/blobs/{sha}")).bearer_auth(t)).await;
    head.is_ok_and(|r| r.status().is_success())
}

async fn upload_pending(app: &AppHandle, state: &AppState) -> anyhow::Result<usize> {
    let pending: Vec<(String, String)> = {
        let db = state.db();
        let mut stmt =
            db.prepare("SELECT id, kind FROM books WHERE local=1 AND uploaded=0 AND deleted=0 AND scope='synced'")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut n = 0;
    for (id, kind) in pending {
        let head = auth::send(app, state, |c, s, t| c.head(format!("{s}/v1/blobs/{id}")).bearer_auth(t)).await?;
        if !head.status().is_success() {
            let path = book_path(&state.books_dir, &id, &kind);
            let Ok(bytes) = std::fs::read(&path) else { continue };
            let resp = auth::send(app, state, |c, s, t| {
                c.put(format!("{s}/v1/blobs/{id}")).bearer_auth(t).body(bytes.clone())
            })
            .await?;
            anyhow::ensure!(resp.status().is_success(), "upload failed: HTTP {}", resp.status());
            n += 1;
        }
        state.db().execute("UPDATE books SET uploaded=1 WHERE id=?1", [&id])?;
    }
    Ok(n)
}

async fn sync_inner(app: &AppHandle, state: &AppState) -> anyhow::Result<SyncResult> {
    // Upload files first so other devices can fetch them as soon as they see the record.
    let uploaded = upload_pending(app, state).await?;
    let changes = collect_changes(&state.db())?;
    let mut push = changes.clone();
    let mut pulled = 0;
    loop {
        let since: i64 = meta_get(&state.db(), "sync_cursor")?.and_then(|s| s.parse().ok()).unwrap_or(0);
        let req = SyncRequest { since, changes: std::mem::take(&mut push) };
        let resp = auth::send(app, state, |c, s, t| c.post(format!("{s}/v1/sync")).bearer_auth(t).json(&req)).await?;
        anyhow::ensure!(resp.status().is_success(), "sync failed: HTTP {}", resp.status());
        let body: SyncResponse = resp.json().await?;

        let mut db = state.db();
        let tx = db.transaction()?;
        if !req.changes.is_empty() {
            clear_dirty(&tx, &req.changes)?;
        }
        for r in &body.changes {
            if apply(&tx, &state.books_dir, r)? {
                pulled += 1;
            }
        }
        meta_set(&tx, "sync_cursor", &body.cursor.to_string())?;
        tx.commit()?;
        if !body.more {
            break;
        }
    }
    let db = state.db();
    meta_set(&db, "last_sync", &now_ms().to_string())?;
    meta_set(&db, "sync_error", "")?;
    Ok(SyncResult { pushed: changes.len(), pulled, uploaded })
}

#[tauri::command]
pub async fn sync_now(app: AppHandle, state: State<'_, AppState>) -> Result<SyncResult> {
    let _guard = state.sync_lock.lock().await;
    match sync_inner(&app, &state).await {
        Ok(res) => {
            if res.pulled > 0 {
                // Fetch articles for feeds that arrived from other devices.
                let _ = crate::feeds::refresh(&state, None, true).await;
            }
            Ok(res)
        }
        Err(e) => {
            let _ = meta_set(&state.db(), "sync_error", &format!("{e:#}"));
            Err(e.into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::testutil::{temp_db, TempDir};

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
        assert!(collect_changes(&db).unwrap().is_empty(), "remote records are not dirty");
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

    #[test]
    fn progress_before_book_survives_the_book_record() {
        let (db, dir) = temp_db();
        let progress =
            rec(KIND_BOOK_PROGRESS, "b1", 5, "d", json!({"progress": 0.5, "location": "loc", "last_opened": 7}));
        assert!(apply(&db, &dir.0, &progress).unwrap());
        let hidden: bool = db.query_row("SELECT deleted FROM books WHERE id='b1'", [], |r| r.get(0)).unwrap();
        assert!(hidden, "stub stays hidden until the book arrives");
        let book = rec(KIND_BOOK, "b1", 3, "d", json!({"kind": "epub", "title": "T", "size": 42, "added_at": 1}));
        assert!(apply(&db, &dir.0, &book).unwrap());
        let row: (String, String, i64, bool, f64, String) = db
            .query_row("SELECT kind, title, size, deleted, progress, location FROM books WHERE id='b1'", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
            })
            .unwrap();
        assert_eq!(row, ("epub".into(), "T".into(), 42, false, 0.5, "loc".into()));
    }

    #[test]
    fn collect_then_clear_dirty_skips_records_changed_mid_sync() {
        let (db, _dir) = temp_db();
        db.execute_batch(
            "INSERT INTO feeds(id, url, title, updated_at, device_id) VALUES('f1','u1','F1',1,'me'),('f2','u2','F2',1,'me');
             INSERT INTO article_state(id, feed_id, read, starred, updated_at, device_id) VALUES('a1','f1',1,0,1,'me');
             INSERT INTO books(id, kind, added_at, updated_at, device_id, progress, p_updated_at, p_device_id, p_dirty)
                 VALUES('b1','pdf',1,1,'me',0.25,2,'me',1);",
        )
        .unwrap();
        let pushed = collect_changes(&db).unwrap();
        let mut kinds: Vec<_> = pushed.iter().map(|r| r.kind.as_str()).collect();
        kinds.sort();
        assert_eq!(kinds, [KIND_ARTICLE_STATE, KIND_BOOK, KIND_BOOK_PROGRESS, KIND_FEED, KIND_FEED]);
        let state = pushed.iter().find(|r| r.kind == KIND_ARTICLE_STATE).unwrap();
        assert_eq!(state.data, json!({"feed_id": "f1", "read": true, "starred": false}));

        // f2 is edited locally while the push is in flight.
        db.execute("UPDATE feeds SET title='F2 edited', updated_at=5 WHERE id='f2'", []).unwrap();
        clear_dirty(&db, &pushed).unwrap();
        let left: Vec<String> = collect_changes(&db).unwrap().into_iter().map(|r| r.id).collect();
        assert_eq!(left, ["f2"]);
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

        let mut changes = collect_changes(&db).unwrap();
        changes.sort_by(|a, b| a.kind.cmp(&b.kind));
        let kinds: Vec<_> = changes.iter().map(|r| r.kind.as_str()).collect();
        assert_eq!(kinds, [KIND_ARTICLE_STATE, KIND_BOOK_PROGRESS, KIND_FEED]);
        assert_eq!(changes[0].data, json!({"feed_id": "f1", "read": true, "starred": true}));
        assert_eq!(changes[1].data, json!({"progress": 0.75, "location": "epubcfi(/6/4)", "last_opened": 130}));
        assert_eq!(changes[2].data["folder"], "Tech");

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
        clear_dirty(&db, &changes).unwrap();
        assert!(collect_changes(&db).unwrap().is_empty());
    }
}
