//! Client side of the sync protocol (see proto/src/lib.rs).
use lectern_proto::*;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::json;
use tauri::State;

use crate::{
    db::{meta_get, meta_set, now_ms},
    error::Result,
    library::book_path,
    state::AppState,
};

#[derive(Serialize)]
pub struct SyncConfig {
    server_url: String,
    token: String,
    last_sync: i64,
    last_error: Option<String>,
}

#[derive(Serialize)]
pub struct SyncResult {
    pushed: usize,
    pulled: usize,
    uploaded: usize,
}

fn config(db: &Connection) -> rusqlite::Result<Option<(String, String)>> {
    let url = meta_get(db, "sync_url")?.unwrap_or_default();
    let token = meta_get(db, "sync_token")?.unwrap_or_default();
    Ok(if url.is_empty() { None } else { Some((url.trim_end_matches('/').to_string(), token)) })
}

#[tauri::command]
pub fn get_sync_config(state: State<'_, AppState>) -> Result<SyncConfig> {
    let db = state.db();
    Ok(SyncConfig {
        server_url: meta_get(&db, "sync_url")?.unwrap_or_default(),
        token: meta_get(&db, "sync_token")?.unwrap_or_default(),
        last_sync: meta_get(&db, "last_sync")?.and_then(|s| s.parse().ok()).unwrap_or(0),
        last_error: meta_get(&db, "sync_error")?.filter(|s| !s.is_empty()),
    })
}

#[tauri::command]
pub fn set_sync_config(state: State<'_, AppState>, server_url: String, token: String) -> Result<()> {
    let db = state.db();
    let server_url = server_url.trim().trim_end_matches('/').to_string();
    let old = meta_get(&db, "sync_url")?.unwrap_or_default();
    if old != server_url {
        // New server: start from scratch and push everything we have.
        meta_set(&db, "sync_cursor", "0")?;
        db.execute_batch(
            "UPDATE feeds SET dirty=1;
             UPDATE article_state SET dirty=1;
             UPDATE books SET dirty=1, uploaded=0;
             UPDATE books SET p_dirty=1 WHERE p_updated_at>0;",
        )?;
    }
    meta_set(&db, "sync_url", &server_url)?;
    meta_set(&db, "sync_token", token.trim())?;
    meta_set(&db, "sync_error", "")?;
    Ok(())
}

fn collect_changes(db: &Connection) -> rusqlite::Result<Vec<Record>> {
    let mut out = vec![];
    let mut stmt = db.prepare(
        "SELECT id, url, title, site_url, folder, updated_at, device_id, deleted FROM feeds WHERE dirty=1",
    )?;
    for r in stmt.query_map([], |r| {
        Ok(Record {
            kind: KIND_FEED.into(),
            id: r.get(0)?,
            data: json!({"url": r.get::<_, String>(1)?, "title": r.get::<_, String>(2)?,
                         "site_url": r.get::<_, String>(3)?, "folder": r.get::<_, String>(4)?}),
            updated_at: r.get(5)?,
            device_id: r.get(6)?,
            deleted: r.get(7)?,
        })
    })? {
        out.push(r?);
    }
    let mut stmt = db.prepare(
        "SELECT id, feed_id, read, starred, updated_at, device_id FROM article_state WHERE dirty=1",
    )?;
    for r in stmt.query_map([], |r| {
        Ok(Record {
            kind: KIND_ARTICLE_STATE.into(),
            id: r.get(0)?,
            data: json!({"feed_id": r.get::<_, String>(1)?, "read": r.get::<_, bool>(2)?,
                         "starred": r.get::<_, bool>(3)?}),
            updated_at: r.get(4)?,
            device_id: r.get(5)?,
            deleted: false,
        })
    })? {
        out.push(r?);
    }
    let mut stmt = db.prepare(
        "SELECT id, kind, title, author, file_name, size, added_at, cover, updated_at, device_id, deleted
         FROM books WHERE dirty=1",
    )?;
    for r in stmt.query_map([], |r| {
        Ok(Record {
            kind: KIND_BOOK.into(),
            id: r.get(0)?,
            data: json!({"kind": r.get::<_, String>(1)?, "title": r.get::<_, String>(2)?,
                         "author": r.get::<_, String>(3)?, "file_name": r.get::<_, String>(4)?,
                         "size": r.get::<_, i64>(5)?, "added_at": r.get::<_, i64>(6)?,
                         "cover": r.get::<_, String>(7)?}),
            updated_at: r.get(8)?,
            device_id: r.get(9)?,
            deleted: r.get(10)?,
        })
    })? {
        out.push(r?);
    }
    let mut stmt = db.prepare(
        "SELECT id, progress, location, last_opened, p_updated_at, p_device_id FROM books WHERE p_dirty=1",
    )?;
    for r in stmt.query_map([], |r| {
        Ok(Record {
            kind: KIND_BOOK_PROGRESS.into(),
            id: r.get(0)?,
            data: json!({"progress": r.get::<_, f64>(1)?, "location": r.get::<_, String>(2)?,
                         "last_opened": r.get::<_, i64>(3)?}),
            updated_at: r.get(4)?,
            device_id: r.get(5)?,
            deleted: false,
        })
    })? {
        out.push(r?);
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

/// Apply one remote record under LWW. Returns true if local state changed.
fn apply(db: &Connection, books_dir: &std::path::Path, r: &Record) -> rusqlite::Result<bool> {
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
                params![r.id, s(d, "url"), s(d, "title"), s(d, "site_url"), s(d, "folder"),
                        r.updated_at, r.device_id, r.deleted],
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
            let kind = match s(d, "kind").as_str() { "epub" => "epub", _ => "pdf" };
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
                params![r.id, d.get("progress").and_then(|x| x.as_f64()).unwrap_or(0.0), s(d, "location"),
                        d.get("last_opened").and_then(|x| x.as_i64()).unwrap_or(0), r.updated_at, r.device_id],
            )?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}

pub async fn download_blob(state: &AppState, sha: &str) -> anyhow::Result<Vec<u8>> {
    let (url, token) = config(&state.db())?
        .ok_or_else(|| anyhow::anyhow!("This book isn't on this device and sync is not configured"))?;
    let resp = state
        .http
        .get(format!("{url}/blobs/{sha}"))
        .bearer_auth(&token)
        .send()
        .await?;
    anyhow::ensure!(resp.status().is_success(), "download failed: HTTP {}", resp.status());
    Ok(resp.bytes().await?.to_vec())
}

async fn upload_pending(state: &AppState, url: &str, token: &str) -> anyhow::Result<usize> {
    let pending: Vec<(String, String)> = {
        let db = state.db();
        let mut stmt = db.prepare("SELECT id, kind FROM books WHERE local=1 AND uploaded=0 AND deleted=0")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut n = 0;
    for (id, kind) in pending {
        let endpoint = format!("{url}/blobs/{id}");
        let head = state.http.head(&endpoint).bearer_auth(token).send().await?;
        if head.status() == reqwest::StatusCode::UNAUTHORIZED {
            anyhow::bail!("sync server rejected the token");
        }
        if !head.status().is_success() {
            let path = book_path(&state.books_dir, &id, &kind);
            let Ok(bytes) = std::fs::read(&path) else { continue };
            let resp = state.http.put(&endpoint).bearer_auth(token).body(bytes).send().await?;
            anyhow::ensure!(resp.status().is_success(), "upload failed: HTTP {}", resp.status());
            n += 1;
        }
        state.db().execute("UPDATE books SET uploaded=1 WHERE id=?1", [&id])?;
    }
    Ok(n)
}

async fn sync_inner(state: &AppState) -> anyhow::Result<SyncResult> {
    let (url, token, since, changes) = {
        let db = state.db();
        let (url, token) = config(&db)?.ok_or_else(|| anyhow::anyhow!("Sync is not configured"))?;
        let since: i64 = meta_get(&db, "sync_cursor")?.and_then(|s| s.parse().ok()).unwrap_or(0);
        (url, token, since, collect_changes(&db)?)
    };
    // Upload files first so other devices can fetch them as soon as they see the record.
    let uploaded = upload_pending(state, &url, &token).await?;

    let resp = state
        .http
        .post(format!("{url}/sync"))
        .bearer_auth(&token)
        .json(&SyncRequest { since, changes: changes.clone() })
        .send()
        .await?;
    if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
        anyhow::bail!("sync server rejected the token");
    }
    anyhow::ensure!(resp.status().is_success(), "sync failed: HTTP {}", resp.status());
    let body: SyncResponse = resp.json().await?;

    let mut db = state.db();
    let tx = db.transaction()?;
    clear_dirty(&tx, &changes)?;
    let mut pulled = 0;
    for r in &body.changes {
        if apply(&tx, &state.books_dir, r)? {
            pulled += 1;
        }
    }
    meta_set(&tx, "sync_cursor", &body.cursor.to_string())?;
    meta_set(&tx, "last_sync", &now_ms().to_string())?;
    meta_set(&tx, "sync_error", "")?;
    tx.commit()?;
    Ok(SyncResult { pushed: changes.len(), pulled, uploaded })
}

#[tauri::command]
pub async fn sync_now(state: State<'_, AppState>) -> Result<SyncResult> {
    let _guard = state.sync_lock.lock().await;
    match sync_inner(&state).await {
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
