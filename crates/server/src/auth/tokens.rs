//! App sessions: short-lived JWT access tokens plus rotating refresh tokens.
use chrono::Utc;
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{app::AppState, db::User, util};

pub const ACCESS_TTL_SECS: i64 = 15 * 60;
/// A just-rotated refresh token is still accepted this long, so a client whose
/// refresh response was lost in transit isn't signed out.
const REUSE_GRACE_SECS: i64 = 30;

#[derive(Debug, Serialize, Deserialize)]
pub struct Claims {
    pub sub: Uuid,
    pub sid: Uuid,
    pub iat: i64,
    pub exp: i64,
    pub iss: String,
}

pub fn issue_access(state: &AppState, user_id: Uuid, session_id: Uuid) -> anyhow::Result<String> {
    let now = Utc::now().timestamp();
    let claims = Claims {
        sub: user_id,
        sid: session_id,
        iat: now,
        exp: now + ACCESS_TTL_SECS,
        iss: state.cfg.public_url.to_string(),
    };
    Ok(jsonwebtoken::encode(&Header::new(Algorithm::HS256), &claims, &EncodingKey::from_secret(&state.cfg.jwt_key))?)
}

pub fn verify_access(state: &AppState, token: &str) -> Option<Claims> {
    let mut v = Validation::new(Algorithm::HS256);
    v.set_issuer(&[state.cfg.public_url.as_str()]);
    v.leeway = 30;
    jsonwebtoken::decode::<Claims>(token, &DecodingKey::from_secret(&state.cfg.jwt_key), &v)
        .ok()
        .map(|d| d.claims)
}

/// Create a session for a newly signed-in device. Returns (session_id, refresh_token).
pub async fn create_session(db: &PgPool, user_id: Uuid, device_name: &str) -> sqlx::Result<(Uuid, String)> {
    let id = Uuid::new_v4();
    let refresh = util::random_token();
    let device_name: String = device_name.chars().take(80).collect();
    sqlx::query("INSERT INTO sessions(id, user_id, device_name, refresh_hash) VALUES($1, $2, $3, $4)")
        .bind(id)
        .bind(user_id)
        .bind(device_name)
        .bind(util::hash(&refresh))
        .execute(db)
        .await?;
    Ok((id, refresh))
}

pub enum Refresh {
    Ok { user: User, session_id: Uuid, refresh_token: String },
    Invalid,
}

/// Rotate a refresh token. Reusing an old token outside the grace window means
/// it was probably stolen: the whole session is revoked.
pub async fn refresh(db: &PgPool, token: &str) -> anyhow::Result<Refresh> {
    let h = util::hash(token);
    let mut tx = db.begin().await?;
    let row: Option<(Uuid, Uuid, bool, bool)> = sqlx::query_as(
        "SELECT id, user_id, refresh_hash = $1, rotated_at > now() - make_interval(secs => $2)
         FROM sessions
         WHERE (refresh_hash = $1 OR prev_refresh_hash = $1) AND revoked_at IS NULL
         FOR UPDATE",
    )
    .bind(&h)
    .bind(REUSE_GRACE_SECS as f64)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((session_id, user_id, is_current, in_grace)) = row else {
        return Ok(Refresh::Invalid);
    };
    if !is_current && !in_grace {
        tracing::warn!(%session_id, "refresh token reuse detected; revoking session");
        sqlx::query("UPDATE sessions SET revoked_at = now() WHERE id = $1").bind(session_id).execute(&mut *tx).await?;
        tx.commit().await?;
        return Ok(Refresh::Invalid);
    }
    let new = util::random_token();
    // On a grace-window retry keep prev_refresh_hash pointing at the token the
    // client already had, so a second retry still works.
    sqlx::query(
        "UPDATE sessions SET
            prev_refresh_hash = CASE WHEN refresh_hash = $2 THEN $2 ELSE prev_refresh_hash END,
            refresh_hash = $3,
            rotated_at = CASE WHEN refresh_hash = $2 THEN now() ELSE rotated_at END,
            last_used_at = now()
         WHERE id = $1",
    )
    .bind(session_id)
    .bind(&h)
    .bind(util::hash(&new))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let Some(user) = User::by_id(db, user_id).await? else {
        return Ok(Refresh::Invalid);
    };
    Ok(Refresh::Ok { user, session_id, refresh_token: new })
}

/// Revoke the session a refresh token belongs to. Unknown tokens are ignored.
pub async fn revoke_by_refresh(db: &PgPool, token: &str) -> sqlx::Result<()> {
    let h = util::hash(token);
    sqlx::query("UPDATE sessions SET revoked_at = now() WHERE (refresh_hash = $1 OR prev_refresh_hash = $1) AND revoked_at IS NULL")
        .bind(h)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn revoke_all(db: &PgPool, user_id: Uuid) -> sqlx::Result<()> {
    sqlx::query("UPDATE sessions SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL")
        .bind(user_id)
        .execute(db)
        .await?;
    Ok(())
}

/// Seconds until an expiry, for `expires_in`.
pub fn expires_in() -> i64 {
    ACCESS_TTL_SECS
}
