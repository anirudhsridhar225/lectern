use std::path::PathBuf;

use rusqlite::{params, Connection, Row};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::{ipc::Response, AppHandle, State};
use tauri_plugin_fs::FsExt;

use crate::{db::now_ms, error::Result, state::AppState};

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

/// What the file picker (or a drop) handed us, as something the fs plugin can read:
/// - desktop: a plain path (a one-letter "scheme" is a Windows drive, `C:\…`)
/// - iOS: a `file://` URL, percent-encoded, to a copy in the app's inbox
/// - Android: a `content://` URI, which only the fs plugin can open
fn picked_file(path: &str) -> tauri_plugin_fs::FilePath {
    use tauri_plugin_fs::FilePath;
    match url::Url::parse(path) {
        Ok(u) if u.scheme() == "file" => {
            u.to_file_path().map(FilePath::Path).unwrap_or_else(|_| FilePath::Path(PathBuf::from(path)))
        }
        Ok(u) if u.scheme().len() > 1 => FilePath::Url(u),
        _ => FilePath::Path(PathBuf::from(path)),
    }
}

#[tauri::command]
pub async fn import_book(app: AppHandle, state: State<'_, AppState>, path: String) -> Result<Book> {
    let bytes = app.fs().read(picked_file(&path)).map_err(|e| anyhow::anyhow!("Couldn't read the file ({e})"))?;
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
         ON CONFLICT(id) DO UPDATE SET local=1, evicted=0,
            deleted=0,
            dirty=CASE WHEN deleted=1 THEN 1 ELSE dirty END,
            updated_at=CASE WHEN deleted=1 THEN ?6 ELSE updated_at END,
            device_id=CASE WHEN deleted=1 THEN ?7 ELSE device_id END",
        params![id, kind, title, file_name, bytes.len() as i64, now, state.device_id, crate::scope::default_scope(&db)?],
    )?;
    Ok(get_book(&db, &id)?)
}

#[tauri::command]
pub async fn book_file(state: State<'_, AppState>, id: String) -> Result<Response> {
    let (kind, local): (String, bool) =
        state.db().query_row("SELECT kind, local FROM books WHERE id=?1", [&id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let path = book_path(&state.books_dir, &id, &kind);
    if local && path.exists() {
        return Ok(Response::new(std::fs::read(&path)?));
    }
    if crate::scope::download_policy(&state.db())? == crate::scope::DOWNLOAD_NEVER {
        return Err(anyhow::anyhow!("Book downloads are turned off on this device").into());
    }
    // Fetched from a paired device on this network, verified against its sha256 id.
    let node = state.p2p.lock().await.clone();
    let Some(node) = node else {
        return Err(anyhow::anyhow!(
            "This book's file is on another device. Sync with it on the same Wi-Fi to get it."
        )
        .into());
    };
    node.fetch_blob(&id).await.map_err(anyhow::Error::from)?;
    Ok(Response::new(std::fs::read(&path)?))
}

/// Free space: delete this device's copy of a book's file but keep the book (metadata,
/// progress); opening it fetches the file again. Refused when it could lose the last
/// copy: for "this device only" books, and when no paired device has it.
#[tauri::command]
pub async fn remove_download(state: State<'_, AppState>, id: String) -> Result<()> {
    Ok(remove_download_inner(&state, &id).await?)
}

async fn remove_download_inner(state: &AppState, id: &str) -> anyhow::Result<()> {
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
        Some(n) => n.available_elsewhere(id).await,
        None => false,
    };
    anyhow::ensure!(elsewhere, "No other device has this book right now, so removing it here would lose it.");
    let path = book_path(&state.books_dir, id, &kind);
    match std::fs::remove_file(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    // `evicted` keeps sync's automatic downloads from fetching it straight back.
    state.db().execute("UPDATE books SET local=0, evicted=1 WHERE id=?1", [id])?;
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
    if !lectern_proto::p2p::valid_blob_id(&id) {
        return Err(anyhow::anyhow!("invalid book id").into());
    }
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
            if let Some(v) = b
                .get(i + 1..i + 3)
                .and_then(|h| std::str::from_utf8(h).ok())
                .and_then(|h| u8::from_str_radix(h, 16).ok())
            {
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

#[cfg(test)]
mod tests {
    use super::*;
    use tauri_plugin_fs::FilePath;

    #[test]
    fn picked_file_understands_what_each_platform_returns() {
        // iOS: a percent-encoded file:// URL. It used to be read as a literal path, so
        // every import on iPhone failed with "No such file or directory".
        let ios =
            "file:///private/var/mobile/Containers/Data/Application/X/tmp/app.lectern.reader-Inbox/My%20Book.epub";
        match picked_file(ios) {
            FilePath::Path(p) => assert_eq!(
                p,
                PathBuf::from(
                    "/private/var/mobile/Containers/Data/Application/X/tmp/app.lectern.reader-Inbox/My Book.epub"
                )
            ),
            FilePath::Url(u) => panic!("file URL not turned into a path: {u}"),
        }
        // Desktop: a plain path, spaces and all.
        assert!(
            matches!(picked_file("/Users/sam/My Book.epub"), FilePath::Path(p) if p == std::path::Path::new("/Users/sam/My Book.epub"))
        );
        // Android: only the fs plugin can open a content:// URI.
        assert!(matches!(picked_file("content://com.android.providers/document/msf%3A12"), FilePath::Url(_)));
        assert_eq!(file_name_of(ios), "My Book.epub");
    }
}
