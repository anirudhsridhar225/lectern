pub mod browser;
pub mod oauth;
pub mod oidc;
pub mod passkey;
pub mod password;
pub mod tokens;

use axum::{extract::FromRequestParts, http::request::Parts};
use uuid::Uuid;

use crate::{app::AppState, error::ApiError};

/// An app request authenticated with `Authorization: Bearer <access token>`.
/// The session is checked on every request, so revoking a device takes effect
/// immediately rather than when its access token expires.
#[derive(Debug, Clone, Copy)]
pub struct AuthUser {
    pub user_id: Uuid,
    pub session_id: Uuid,
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let token = parts
            .headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or(ApiError::Unauthorized)?;
        let claims = tokens::verify_access(state, token).ok_or(ApiError::Unauthorized)?;
        let live: Option<(Uuid,)> = sqlx::query_as(
            "UPDATE sessions SET last_used_at = now()
             WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL
             RETURNING id",
        )
        .bind(claims.sid)
        .bind(claims.sub)
        .fetch_optional(&state.db)
        .await?;
        live.ok_or(ApiError::Unauthorized)?;
        Ok(AuthUser { user_id: claims.sub, session_id: claims.sid })
    }
}
