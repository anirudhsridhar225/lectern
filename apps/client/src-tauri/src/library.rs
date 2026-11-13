use std::path::PathBuf;

use rusqlite::{params, Connection, Row};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::{ipc::Response, AppHandle, State};
use tauri_plugin_fs::FsExt;

use crate::{db::now_ms, error::Result, state::AppState, sync};

#[derive(Serialize, Clone)]
pub struct Book {
    id: String,
    kind: String,
    title: String,
    author: String,
    file_name: String,
    size: i64,
    added_at: i64,
    cover: String,
    progress: f64,
    location: String,
    last_opened: i64,
    local: bool,
    /// "synced" or "local" (Keep on this device only).
    scope: String,
}

const BOOK_COLS: &str =
    "id, kind, title, author, file_name, size, added_at, cover, progress, location, last_opened, local, scope";

fn row_to_book(r: &Row) -> rusqlite::Result<Book> {
    Ok(Book {
        id: r.get(0)?,
        kind: r.get(1)?,
        title: r.get(2)?,
        author: r.get(3)?,
        file_name: r.get(4)?,
        size: r.get(5)?,
        added_at: r.get(6)?,
        cover: r.get(7)?,
        progress: r.get(8)?,
        location: r.get(9)?,
        last_opened: r.get(10)?,
        local: r.get(11)?,
        scope: r.get(12)?,
    })
}

pub fn book_path(dir: &std::path::Path, id: &str, kind: &str) -> PathBuf {
    dir.join(format!("{id}.{kind}"))
}

fn get_book(db: &Connection, id: &str) -> rusqlite::Result<Book> {
    db.query_row(&format!("SELECT {BOOK_COLS} FROM books WHERE id=?1"), [id], row_to_book)
}

#[tauri::command]
pub fn list_books(state: State<'_, AppState>) -> Result<Vec<Book>> {
    let db = state.db();
    let mut stmt =
        db.prepare(&format!("SELECT {BOOK_COLS} FROM books WHERE deleted=0 ORDER BY MAX(last_opened, added_at) DESC"))?;
    let rows = stmt.query_map([], row_to_book)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn detect_kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"%PDF") || bytes.windows(4).take(1024).any(|w| w == b"%PDF") {
        Some("pdf")
    } else if bytes.starts_with(b"PK\x03\x04") && bytes.windows(20).take(200).any(|w| w == b"application/epub+zip") {
        Some("epub")
    } else {
        None
    }
}

fn file_name_of(path: &str) -> String {
    let raw = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let decoded = percent_decode(raw);
    // content:// URIs often end in an opaque id like "document/msf:1234" — keep it
    // only if it looks like a file name.
    if decoded.contains('.') {
        decoded
    } else {
        String::new()
    }
}

#[tauri::command]
pub async fn import_book(app: AppHandle, state: State<'_, AppState>, path: String) -> Result<Book> {
    let fp = url::Url::parse(&path)
        .ok()
        .filter(|u| u.scheme() != "file" && u.scheme().len() > 1)
        .map(tauri_plugin_fs::FilePath::Url)
        .unwrap_or_else(|| tauri_plugin_fs::FilePath::Path(PathBuf::from(&path)));
    let bytes = app.fs().read(fp)?;
    let kind = detect_kind(&bytes).ok_or_else(|| anyhow::anyhow!("Not a PDF or EPUB file"))?;
    let id = hex::encode(Sha256::digest(&bytes));
    let dest = book_path(&state.books_dir, &id, kind);
    if !dest.exists() {
        let tmp = dest.with_extension("tmp");
        std::fs::write(&tmp, &bytes)?;
        std::fs::rename(&tmp, &dest)?;
    }
    let file_name = file_name_of(&path);
    let title =
        file_name.rsplit_once('.').map(|(stem, _)| stem.replace(['_', '-'], " ")).unwrap_or_else(|| "Untitled".into());
    let now = now_ms();
    let db = state.db();
    db.execute(
        "INSERT INTO books(id, kind, title, file_name, size, added_at, updated_at, device_id, deleted, dirty, local, uploaded, scope)
         VALUES(?1,?2,?3,?4,?5,?6,?6,?7,0,1,1,0,?8)
         ON CONFLICT(id) DO UPDATE SET local=1,
            deleted=0,
            dirty=CASE WHEN deleted=1 THEN 1 ELSE dirty END,
            updated_at=CASE WHEN deleted=1 THEN ?6 ELSE updated_at END,
            device_id=CASE WHEN deleted=1 THEN ?7 ELSE device_id END",
        params![id, kind, title, file_name, bytes.len() as i64, now, state.device_id, crate::scope::default_scope(&db)?],
    )?;
    Ok(get_book(&db, &id)?)
}

#[tauri::command]
pub async fn book_file(app: AppHandle, state: State<'_, AppState>, id: String) -> Result<Response> {
    let (kind, local): (String, bool) =
        state.db().query_row("SELECT kind, local FROM books WHERE id=?1", [&id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let path = book_path(&state.books_dir, &id, &kind);
    if local && path.exists() {
        return Ok(Response::new(std::fs::read(&path)?));
    }
    if crate::scope::download_policy(&state.db())? == crate::scope::DOWNLOAD_NEVER {
        return Err(anyhow::anyhow!("Book downloads are turned off on this device").into());
    }
    // Paired devices first, then the sync server if signed in.
    let node = state.p2p.lock().await.clone();
    let mut p2p_err = None;
    if let Some(node) = node {
        match node.fetch_blob(&id).await {
            Ok(_) => return Ok(Response::new(std::fs::read(&path)?)),
            Err(e) => p2p_err = Some(e),
        }
    }
    let bytes = match sync::download_blob(&app, &state, &id).await {
        Ok(bytes) => bytes,
        Err(e) => return Err(p2p_err.map(anyhow::Error::from).unwrap_or(e).into()),
    };
    // Same rule as P2P: the id is the file's sha256, so check it before keeping anything.
    if hex::encode(Sha256::digest(&bytes)) != id {
        return Err(anyhow::anyhow!("Downloaded file doesn't match the book; discarded").into());
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, &bytes)?;
    std::fs::rename(&tmp, &path)?;
    state.db().execute("UPDATE books SET local=1, uploaded=1 WHERE id=?1", [&id])?;
    Ok(Response::new(bytes))
}

/// Free space: delete this device's copy of a book's file but keep the book (metadata,
/// progress); opening it fetches the file again. Refused when it could lose the last
/// copy: for "this device only" books, and when no other device or the server has it.
#[tauri::command]
pub async fn remove_download(app: AppHandle, state: State<'_, AppState>, id: String) -> Result<()> {
    Ok(remove_download_inner(&app, &state, &id).await?)
}

async fn remove_download_inner(app: &AppHandle, state: &AppState, id: &str) -> anyhow::Result<()> {
    anyhow::ensure!(lectern_proto::p2p::valid_blob_id(id), "invalid book id");
    let (kind, scope): (String, String) =
        state.db().query_row("SELECT kind, scope FROM books WHERE id=?1 AND deleted=0", [id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    anyhow::ensure!(
        scope != crate::scope::LOCAL,
        "This book is kept on this device only, so this is its only copy. Delete it instead."
    );
    let node = state.p2p.lock().await.clone();
    let elsewhere = match node {
        Some(n) if n.available_elsewhere(id).await => true,
        _ => sync::server_has_blob(app, state, id).await,
    };
    anyhow::ensure!(elsewhere, "No other device has this book right now, so removing it here would lose it.");
    let path = book_path(&state.books_dir, id, &kind);
    match std::fs::remove_file(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    state.db().execute("UPDATE books SET local=0 WHERE id=?1", [id])?;
    Ok(())
}

#[tauri::command]
pub fn update_book_meta(
    state: State<'_, AppState>,
    id: String,
    title: Option<String>,
    author: Option<String>,
    cover: Option<String>,
) -> Result<()> {
    state.db().execute(
        "UPDATE books SET title=COALESCE(?2,title), author=COALESCE(?3,author), cover=COALESCE(?4,cover),
            updated_at=?5, device_id=?6, dirty=1 WHERE id=?1",
        params![id, title, author, cover, now_ms(), state.device_id],
    )?;
    Ok(())
}

#[tauri::command]
pub fn update_book_progress(state: State<'_, AppState>, id: String, progress: f64, location: String) -> Result<()> {
    let now = now_ms();
    state.db().execute(
        "UPDATE books SET progress=?2, location=?3, last_opened=?4, p_updated_at=?4, p_device_id=?5, p_dirty=1
         WHERE id=?1",
        params![id, progress.clamp(0.0, 1.0), location, now, state.device_id],
    )?;
    Ok(())
}

#[tauri::command]
pub fn delete_book(state: State<'_, AppState>, id: String) -> Result<()> {
    let db = state.db();
    let kind: String = db.query_row("SELECT kind FROM books WHERE id=?1", [&id], |r| r.get(0))?;
    db.execute(
        "UPDATE books SET deleted=1, dirty=1, local=0, updated_at=?2, device_id=?3 WHERE id=?1",
        params![id, now_ms(), state.device_id],
    )?;
    let _ = std::fs::remove_file(book_path(&state.books_dir, &id, &kind));
    Ok(())
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
