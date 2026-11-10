use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use chrono::{DateTime, Utc};
use lectern_proto::{Me, SessionInfo};
use uuid::Uuid;

use crate::{
    app::AppState,
    auth::AuthUser,
    db::User,
    error::{ApiError, ApiResult},
    util::ms,
};

pub async fn me(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<Me>> {
    let u = User::by_id(&state.db, user.user_id).await?.ok_or(ApiError::Unauthorized)?;
    Ok(Json(u.me()))
}

pub async fn sessions(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<Vec<SessionInfo>>> {
    let rows: Vec<(Uuid, String, DateTime<Utc>, DateTime<Utc>)> = sqlx::query_as(
        "SELECT id, device_name, created_at, last_used_at FROM sessions
         WHERE user_id = $1 AND revoked_at IS NULL ORDER BY last_used_at DESC",
    )
    .bind(user.user_id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|(id, device_name, created, used)| SessionInfo {
                id: id.to_string(),
                device_name,
                created_at: ms(created),
                last_used_at: ms(used),
                current: id == user.session_id,
            })
            .collect(),
    ))
}

pub async fn revoke_session(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<StatusCode> {
    let r = sqlx::query("UPDATE sessions SET revoked_at = now() WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL")
        .bind(id)
        .bind(user.user_id)
        .execute(&state.db)
        .await?;
    Ok(if r.rows_affected() > 0 { StatusCode::NO_CONTENT } else { StatusCode::NOT_FOUND })
}
