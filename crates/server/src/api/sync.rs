//! Record sync: last-writer-wins per (user, kind, id), with a per-user cursor.
use axum::{extract::State, Json};
use lectern_proto::{Record, SyncRequest, SyncResponse, KIND_ARTICLE_STATE, KIND_BOOK, KIND_BOOK_PROGRESS, KIND_FEED};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::{
    app::AppState,
    auth::AuthUser,
    error::{ApiError, ApiResult},
};

const MAX_PUSH: usize = 10_000;
/// Records returned per response; the client keeps syncing while `more` is set.
pub const PAGE: i64 = 2_000;

fn validate(r: &Record) -> Result<(), ApiError> {
    if ![KIND_FEED, KIND_ARTICLE_STATE, KIND_BOOK, KIND_BOOK_PROGRESS].contains(&r.kind.as_str()) {
        return Err(ApiError::BadRequest(format!("unknown record kind {:?}", r.kind)));
    }
    if r.id.is_empty() || r.id.len() > 200 || r.device_id.len() > 100 {
        return Err(ApiError::BadRequest("record id or device id too long".into()));
    }
    Ok(())
}

pub async fn sync(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<SyncRequest>,
) -> ApiResult<Json<SyncResponse>> {
    if req.changes.len() > MAX_PUSH {
        return Err(ApiError::BadRequest(format!("at most {MAX_PUSH} changes per sync")));
    }
    for r in &req.changes {
        validate(r)?;
    }
    let mut tx = state.db.begin().await?;
    let resp = apply(&mut tx, user.user_id, &req).await?;
    tx.commit().await?;
    Ok(Json(resp))
}

/// Applies pushed changes and returns everything after `since`.
///
/// The `users` row lock serializes syncs for one user, so `seq` values commit
/// in order and a client can never skip past a record still being written.
pub async fn apply(
    tx: &mut Transaction<'_, Postgres>,
    user_id: Uuid,
    req: &SyncRequest,
) -> anyhow::Result<SyncResponse> {
    let (mut seq,): (i64,) = sqlx::query_as("SELECT sync_seq FROM users WHERE id = $1 FOR UPDATE")
        .bind(user_id)
        .fetch_one(&mut **tx)
        .await?;
    for rec in &req.changes {
        let existing: Option<(i64, String)> =
            sqlx::query_as("SELECT updated_at, device_id FROM records WHERE user_id = $1 AND kind = $2 AND id = $3")
                .bind(user_id)
                .bind(&rec.kind)
                .bind(&rec.id)
                .fetch_optional(&mut **tx)
                .await?;
        if existing.as_ref().is_none_or(|(u, d)| rec.wins_over(*u, d)) {
            seq += 1;
            sqlx::query(
                "INSERT INTO records(user_id, kind, id, updated_at, device_id, deleted, data, seq)
                 VALUES($1, $2, $3, $4, $5, $6, $7, $8)
                 ON CONFLICT (user_id, kind, id) DO UPDATE SET
                    updated_at = $4, device_id = $5, deleted = $6, data = $7, seq = $8",
            )
            .bind(user_id)
            .bind(&rec.kind)
            .bind(&rec.id)
            .bind(rec.updated_at)
            .bind(&rec.device_id)
            .bind(rec.deleted)
            .bind(&rec.data)
            .bind(seq)
            .execute(&mut **tx)
            .await?;
        }
    }
    sqlx::query("UPDATE users SET sync_seq = $2 WHERE id = $1").bind(user_id).bind(seq).execute(&mut **tx).await?;

    let rows: Vec<(String, String, i64, String, bool, serde_json::Value, i64)> = sqlx::query_as(
        "SELECT kind, id, updated_at, device_id, deleted, data, seq FROM records
         WHERE user_id = $1 AND seq > $2 ORDER BY seq LIMIT $3",
    )
    .bind(user_id)
    .bind(req.since)
    .bind(PAGE + 1)
    .fetch_all(&mut **tx)
    .await?;
    let more = rows.len() as i64 > PAGE;
    let rows = &rows[..rows.len().min(PAGE as usize)];
    let cursor = if more { rows.last().map(|r| r.6).unwrap_or(req.since) } else { seq };
    let changes = rows
        .iter()
        .map(|(kind, id, updated_at, device_id, deleted, data, _)| Record {
            kind: kind.clone(),
            id: id.clone(),
            updated_at: *updated_at,
            device_id: device_id.clone(),
            deleted: *deleted,
            data: data.clone(),
        })
        .collect();
    Ok(SyncResponse { cursor, changes, more })
}
