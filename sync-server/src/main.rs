//! Lectern sync server: a tiny single-user, self-hostable store for synced
//! records (feeds, read/star state, library metadata + reading progress) and
//! content-addressed book files.
//!
//! Env:
//!   LECTERN_TOKEN  (required) shared secret the apps send as a Bearer token
//!   LECTERN_DATA   data directory (default ./sync-data)
//!   LECTERN_ADDR   listen address (default 0.0.0.0:8787)
use std::{path::PathBuf, sync::{Arc, Mutex}};

use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use lectern_proto::{Record, SyncRequest, SyncResponse};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

struct AppState {
    db: Mutex<Connection>,
    blob_dir: PathBuf,
    token: String,
}
type Shared = Arc<AppState>;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(std::env::var("RUST_LOG").unwrap_or_else(|_| "info,tower_http=info".into()))
        .init();

    let token = std::env::var("LECTERN_TOKEN")
        .map_err(|_| anyhow::anyhow!("LECTERN_TOKEN must be set"))?;
    anyhow::ensure!(token.len() >= 16, "LECTERN_TOKEN must be at least 16 characters");
    let data = PathBuf::from(std::env::var("LECTERN_DATA").unwrap_or_else(|_| "sync-data".into()));
    let addr = std::env::var("LECTERN_ADDR").unwrap_or_else(|_| "0.0.0.0:8787".into());

    let blob_dir = data.join("blobs");
    std::fs::create_dir_all(&blob_dir)?;
    let db = Connection::open(data.join("lectern.db"))?;
    db.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE IF NOT EXISTS records(
            kind TEXT NOT NULL, id TEXT NOT NULL,
            updated_at INTEGER NOT NULL, device_id TEXT NOT NULL,
            deleted INTEGER NOT NULL, data TEXT NOT NULL,
            seq INTEGER NOT NULL,
            PRIMARY KEY(kind, id));
         CREATE INDEX IF NOT EXISTS records_seq ON records(seq);",
    )?;

    let state = Arc::new(AppState { db: Mutex::new(db), blob_dir, token });
    let app = Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/sync", post(sync))
        .route("/blobs/{sha}", get(get_blob).put(put_blob).head(head_blob))
        .layer(DefaultBodyLimit::max(1024 * 1024 * 1024))
        .layer(tower_http::cors::CorsLayer::permissive())
        .layer(tower_http::trace::TraceLayer::new_for_http())
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!("lectern sync server listening on {addr}");
    axum::serve(listener, app).await?;
    Ok(())
}

fn err(code: StatusCode, msg: impl Into<String>) -> Response {
    (code, msg.into()).into_response()
}

fn authorize(state: &AppState, headers: &HeaderMap) -> Result<(), Response> {
    let provided = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    if provided.as_bytes().ct_eq(state.token.as_bytes()).into() {
        Ok(())
    } else {
        Err(err(StatusCode::UNAUTHORIZED, "bad token"))
    }
}

async fn sync(State(st): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    if let Err(r) = authorize(&st, &headers) {
        return r;
    }
    let req: SyncRequest = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(e) => return err(StatusCode::BAD_REQUEST, format!("bad sync request: {e}")),
    };
    let st2 = st.clone();
    let res = tokio::task::spawn_blocking(move || apply_sync(&st2, req)).await;
    match res {
        Ok(Ok(resp)) => Json(resp).into_response(),
        Ok(Err(e)) => err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

fn apply_sync(st: &AppState, req: SyncRequest) -> anyhow::Result<SyncResponse> {
    let mut db = st.db.lock().unwrap();
    let tx = db.transaction()?;
    let mut seq: i64 = tx.query_row("SELECT COALESCE(MAX(seq),0) FROM records", [], |r| r.get(0))?;
    for rec in &req.changes {
        let existing: Option<(i64, String)> = tx
            .query_row(
                "SELECT updated_at, device_id FROM records WHERE kind=?1 AND id=?2",
                params![rec.kind, rec.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let wins = existing.map_or(true, |(u, d)| rec.wins_over(u, &d));
        if wins {
            seq += 1;
            tx.execute(
                "INSERT INTO records(kind,id,updated_at,device_id,deleted,data,seq)
                 VALUES(?1,?2,?3,?4,?5,?6,?7)
                 ON CONFLICT(kind,id) DO UPDATE SET updated_at=?3, device_id=?4,
                    deleted=?5, data=?6, seq=?7",
                params![rec.kind, rec.id, rec.updated_at, rec.device_id, rec.deleted,
                        rec.data.to_string(), seq],
            )?;
        }
    }
    let mut changes = Vec::new();
    {
        let mut stmt = tx.prepare(
            "SELECT kind,id,updated_at,device_id,deleted,data FROM records WHERE seq > ?1 ORDER BY seq",
        )?;
        let rows = stmt.query_map([req.since], |r| {
            let data: String = r.get(5)?;
            Ok(Record {
                kind: r.get(0)?,
                id: r.get(1)?,
                updated_at: r.get(2)?,
                device_id: r.get(3)?,
                deleted: r.get(4)?,
                data: serde_json::from_str(&data).unwrap_or(serde_json::Value::Null),
            })
        })?;
        for row in rows {
            changes.push(row?);
        }
    }
    tx.commit()?;
    Ok(SyncResponse { cursor: seq, changes })
}

fn blob_path(st: &AppState, sha: &str) -> Result<PathBuf, Response> {
    if sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) {
        Ok(st.blob_dir.join(sha))
    } else {
        Err(err(StatusCode::BAD_REQUEST, "invalid blob id"))
    }
}

async fn head_blob(State(st): State<Shared>, headers: HeaderMap, Path(sha): Path<String>) -> Response {
    if let Err(r) = authorize(&st, &headers) { return r; }
    match blob_path(&st, &sha) {
        Ok(p) if tokio::fs::try_exists(&p).await.unwrap_or(false) => StatusCode::OK.into_response(),
        Ok(_) => StatusCode::NOT_FOUND.into_response(),
        Err(r) => r,
    }
}

async fn get_blob(State(st): State<Shared>, headers: HeaderMap, Path(sha): Path<String>) -> Response {
    if let Err(r) = authorize(&st, &headers) { return r; }
    let p = match blob_path(&st, &sha) { Ok(p) => p, Err(r) => return r };
    match tokio::fs::read(&p).await {
        Ok(bytes) => ([("content-type", "application/octet-stream")], bytes).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn put_blob(State(st): State<Shared>, headers: HeaderMap, Path(sha): Path<String>, body: Bytes) -> Response {
    if let Err(r) = authorize(&st, &headers) { return r; }
    let p = match blob_path(&st, &sha) { Ok(p) => p, Err(r) => return r };
    let actual = hex::encode(Sha256::digest(&body));
    if actual != sha {
        return err(StatusCode::BAD_REQUEST, "sha256 mismatch");
    }
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let tmp = p.with_extension(format!("{nonce}.tmp"));
    if let Err(e) = tokio::fs::write(&tmp, &body).await {
        return err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    if let Err(e) = tokio::fs::rename(&tmp, &p).await {
        return err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    StatusCode::CREATED.into_response()
}
