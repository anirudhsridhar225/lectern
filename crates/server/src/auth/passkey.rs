//! Passkeys (WebAuthn). The browser side is static/passkey.js; ceremony state
//! lives in `webauthn_challenges` and the browser only holds its id.
use axum::{
    extract::{Path, State},
    response::{IntoResponse, Redirect, Response},
    Json,
};
use axum_extra::extract::PrivateCookieJar;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;
use webauthn_rs::prelude::{
    DiscoverableAuthentication, DiscoverableKey, Passkey, PasskeyRegistration, PublicKeyCredential,
    RegisterPublicKeyCredential,
};

use crate::{
    app::AppState,
    auth::browser,
    db::User,
    error::{ApiError, ApiResult, WebResult},
};

const CHALLENGE_TTL_SECS: f64 = 300.0;

async fn save_challenge<T: Serialize>(
    state: &AppState,
    user_id: Option<Uuid>,
    kind: &str,
    s: &T,
) -> anyhow::Result<Uuid> {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO webauthn_challenges(id, user_id, kind, state, expires_at)
         VALUES($1, $2, $3, $4, now() + make_interval(secs => $5))",
    )
    .bind(id)
    .bind(user_id)
    .bind(kind)
    .bind(serde_json::to_value(s)?)
    .bind(CHALLENGE_TTL_SECS)
    .execute(&state.db)
    .await?;
    Ok(id)
}

async fn take_challenge(state: &AppState, id: Uuid, kind: &str) -> anyhow::Result<Option<(Option<Uuid>, Value)>> {
    Ok(sqlx::query_as(
        "DELETE FROM webauthn_challenges WHERE id = $1 AND kind = $2 AND expires_at > now() RETURNING user_id, state",
    )
    .bind(id)
    .bind(kind)
    .fetch_optional(&state.db)
    .await?)
}

async fn user_passkeys(state: &AppState, user_id: Uuid) -> anyhow::Result<Vec<(Uuid, Passkey)>> {
    let rows: Vec<(Uuid, Value)> = sqlx::query_as("SELECT id, credential FROM passkeys WHERE user_id = $1")
        .bind(user_id)
        .fetch_all(&state.db)
        .await?;
    Ok(rows.into_iter().filter_map(|(id, v)| Some((id, serde_json::from_value(v).ok()?))).collect())
}

fn bad(msg: &str) -> ApiError {
    ApiError::BadRequest(msg.into())
}

// ---- Sign in --------------------------------------------------------------

pub async fn login_start(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let (options, st) = state.webauthn.start_discoverable_authentication().map_err(anyhow::Error::from)?;
    let id = save_challenge(&state, None, "login", &st).await?;
    Ok(Json(json!({ "challenge_id": id, "options": options })))
}

#[derive(Deserialize)]
pub struct LoginFinish {
    challenge_id: Uuid,
    credential: PublicKeyCredential,
}

pub async fn login_finish(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    Json(f): Json<LoginFinish>,
) -> ApiResult<Response> {
    let (_, st) = take_challenge(&state, f.challenge_id, "login")
        .await?
        .ok_or_else(|| bad("Passkey request expired. Try again."))?;
    let st: DiscoverableAuthentication = serde_json::from_value(st).map_err(anyhow::Error::from)?;
    let (user_id, _) = state
        .webauthn
        .identify_discoverable_authentication(&f.credential)
        .map_err(|_| bad("That passkey isn't recognized."))?;
    let keys = user_passkeys(&state, user_id).await?;
    let discoverable: Vec<DiscoverableKey> = keys.iter().map(|(_, k)| k.into()).collect();
    let result = state
        .webauthn
        .finish_discoverable_authentication(&f.credential, st, &discoverable)
        .map_err(|_| bad("That passkey isn't recognized."))?;
    // Persist the updated signature counter / backup state.
    for (id, mut k) in keys {
        if k.cred_id() == result.cred_id() {
            k.update_credential(&result);
            sqlx::query("UPDATE passkeys SET credential = $2, last_used_at = now() WHERE id = $1")
                .bind(id)
                .bind(serde_json::to_value(&k).map_err(anyhow::Error::from)?)
                .execute(&state.db)
                .await?;
        }
    }
    let user = User::by_id(&state.db, user_id).await?.ok_or_else(|| bad("That passkey isn't recognized."))?;
    let (jar, to) = browser::finish_login_target(&state, jar, &user).await?;
    Ok((jar, Json(json!({ "redirect": to }))).into_response())
}

// ---- Manage (signed-in browser) -------------------------------------------

async fn me(state: &AppState, jar: &PrivateCookieJar) -> ApiResult<User> {
    browser::current_user(state, jar).await?.ok_or(ApiError::Unauthorized)
}

pub async fn register_start(State(state): State<AppState>, jar: PrivateCookieJar) -> ApiResult<Json<Value>> {
    let user = me(&state, &jar).await?;
    let existing =
        user_passkeys(&state, user.id).await?.into_iter().map(|(_, k)| k.cred_id().clone()).collect::<Vec<_>>();
    let name = user.email.clone().unwrap_or_else(|| user.label());
    let (options, st) = state
        .webauthn
        .start_passkey_registration(user.id, &name, &user.label(), Some(existing))
        .map_err(anyhow::Error::from)?;
    // Usernameless sign-in needs a discoverable (resident) credential; webauthn-rs
    // asks for a non-resident one by default.
    let mut options = serde_json::to_value(options).map_err(anyhow::Error::from)?;
    if let Some(sel) = options.pointer_mut("/publicKey/authenticatorSelection").and_then(Value::as_object_mut) {
        sel.insert("residentKey".into(), json!("required"));
        sel.insert("requireResidentKey".into(), json!(true));
    }
    let id = save_challenge(&state, Some(user.id), "register", &st).await?;
    Ok(Json(json!({ "challenge_id": id, "options": options })))
}

#[derive(Deserialize)]
pub struct RegisterFinish {
    challenge_id: Uuid,
    credential: RegisterPublicKeyCredential,
    #[serde(default)]
    name: String,
}

pub async fn register_finish(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    Json(f): Json<RegisterFinish>,
) -> ApiResult<Json<Value>> {
    let user = me(&state, &jar).await?;
    let (owner, st) =
        take_challenge(&state, f.challenge_id, "register").await?.ok_or_else(|| bad("Request expired. Try again."))?;
    if owner != Some(user.id) {
        return Err(ApiError::Unauthorized);
    }
    let st: PasskeyRegistration = serde_json::from_value(st).map_err(anyhow::Error::from)?;
    let key = state
        .webauthn
        .finish_passkey_registration(&f.credential, &st)
        .map_err(|e| bad(&format!("Couldn't add the passkey: {e}")))?;
    let name: String = f.name.trim().chars().take(60).collect();
    sqlx::query("INSERT INTO passkeys(id, user_id, credential, name) VALUES($1, $2, $3, $4)")
        .bind(Uuid::new_v4())
        .bind(user.id)
        .bind(serde_json::to_value(&key).map_err(anyhow::Error::from)?)
        .bind(if name.is_empty() { "Passkey".to_string() } else { name })
        .execute(&state.db)
        .await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete(State(state): State<AppState>, jar: PrivateCookieJar, Path(id): Path<Uuid>) -> WebResult<Response> {
    let Some(user) = browser::current_user(&state, &jar).await? else {
        return Ok(Redirect::to("/login").into_response());
    };
    sqlx::query("DELETE FROM passkeys WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(user.id)
        .execute(&state.db)
        .await?;
    Ok(Redirect::to("/account").into_response())
}
