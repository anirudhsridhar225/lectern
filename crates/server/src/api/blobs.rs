//! Book files, content-addressed by sha256. Stored once on disk; a user can
//! only read a file they uploaded themselves (`user_blobs`).
use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
};
use sha2::{Digest, Sha256};

use crate::{
    app::AppState,
    auth::AuthUser,
    error::{ApiError, ApiResult},
};

fn check_sha(sha: &str) -> ApiResult<()> {
    if sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        Ok(())
    } else {
        Err(ApiError::BadRequest("invalid blob id".into()))
    }
}

async fn owns(state: &AppState, user: &AuthUser, sha: &str) -> ApiResult<bool> {
    let row: Option<(i32,)> = sqlx::query_as("SELECT 1 FROM user_blobs WHERE user_id = $1 AND sha = $2")
        .bind(user.user_id)
        .bind(sha)
        .fetch_optional(&state.db)
        .await?;
    Ok(row.is_some())
}

pub async fn head(State(state): State<AppState>, user: AuthUser, Path(sha): Path<String>) -> ApiResult<StatusCode> {
    check_sha(&sha)?;
    Ok(if owns(&state, &user, &sha).await? { StatusCode::OK } else { StatusCode::NOT_FOUND })
}

pub async fn get(State(state): State<AppState>, user: AuthUser, Path(sha): Path<String>) -> ApiResult<Response> {
    check_sha(&sha)?;
    if !owns(&state, &user, &sha).await? {
        return Err(ApiError::NotFound);
    }
    let bytes = tokio::fs::read(state.cfg.blob_dir.join(&sha)).await.map_err(|_| ApiError::NotFound)?;
    Ok(([(header::CONTENT_TYPE, "application/octet-stream")], bytes).into_response())
}

/// Upload a file. The bytes are always required (and hashed), even when the
/// server already has them, so nobody can claim a file just by knowing its hash.
pub async fn put(
    State(state): State<AppState>,
    user: AuthUser,
    Path(sha): Path<String>,
    body: Bytes,
) -> ApiResult<StatusCode> {
    check_sha(&sha)?;
    if hex::encode(Sha256::digest(&body)) != sha {
        return Err(ApiError::BadRequest("sha256 mismatch".into()));
    }
    let path = state.cfg.blob_dir.join(&sha);
    if !tokio::fs::try_exists(&path).await.unwrap_or(false) {
        let tmp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
        tokio::fs::write(&tmp, &body).await.map_err(anyhow::Error::from)?;
        tokio::fs::rename(&tmp, &path).await.map_err(anyhow::Error::from)?;
    }
    let mut tx = state.db.begin().await?;
    sqlx::query("INSERT INTO blobs(sha, size) VALUES($1, $2) ON CONFLICT DO NOTHING")
        .bind(&sha)
        .bind(body.len() as i64)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO user_blobs(user_id, sha) VALUES($1, $2) ON CONFLICT DO NOTHING")
        .bind(user.user_id)
        .bind(&sha)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::CREATED)
}
