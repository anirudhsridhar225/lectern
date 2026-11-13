//! Signing in to a Lectern server: OAuth 2.0 authorization code + PKCE in the
//! system browser (RFC 8252), then short-lived access tokens refreshed with a
//! rotating refresh token.
//!
//! Desktop receives the redirect on a loopback port; Android/iOS on the
//! `lectern://auth/callback` deep link.
use std::collections::HashMap;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use lectern_proto::{Me, OAuthError, SessionInfo, TokenResponse, CLIENT_ID};
use rand::{rngs::SysRng, TryRng};
use rusqlite::Connection;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;

use crate::{
    db::{meta_get, meta_set, now_ms},
    error::Result,
    state::AppState,
};

pub const EVENT: &str = "auth-changed";

/// In-memory auth state (the refresh token lives in the keychain / DB).
#[derive(Default)]
pub struct AuthState {
    access: Option<(String, i64)>,
    pending: Option<Pending>,
    /// Tokens for a different account than this device last synced, waiting for
    /// the user to confirm wiping local data.
    switch: Option<TokenResponse>,
}

struct Pending {
    verifier: String,
    state: String,
    redirect_uri: String,
    server: String,
}

#[derive(Serialize, Clone)]
#[serde(tag = "status", rename_all = "kebab-case")]
pub enum AuthEvent {
    SignedIn { email: Option<String> },
    SignedOut,
    ConfirmSwitch { email: Option<String> },
    Error { message: String },
}

#[derive(Serialize)]
pub struct AccountInfo {
    server_url: String,
    signed_in: bool,
    user: Option<Me>,
    last_sync: i64,
    last_error: Option<String>,
}

fn random() -> String {
    let mut b = [0u8; 32];
    SysRng.try_fill_bytes(&mut b).expect("OS random number generator failed");
    URL_SAFE_NO_PAD.encode(b)
}

pub fn server_url(db: &Connection) -> rusqlite::Result<Option<String>> {
    Ok(meta_get(db, "sync_url")?.filter(|s| !s.is_empty()))
}

// ---- Refresh-token storage -------------------------------------------------
// Desktop: the OS keychain when available. Mobile (sandboxed app storage) and
// desktops without a keychain service: the app database.

mod secret {
    use super::*;

    #[cfg(desktop)]
    fn entry() -> Option<keyring::Entry> {
        keyring::Entry::new("app.lectern.reader", "refresh-token").ok()
    }

    pub fn get(db: &Connection) -> Option<String> {
        #[cfg(desktop)]
        if let Some(t) = entry().and_then(|e| e.get_password().ok()) {
            return Some(t);
        }
        meta_get(db, "refresh_token").ok().flatten().filter(|s| !s.is_empty())
    }

    pub fn set(db: &Connection, token: &str) -> rusqlite::Result<()> {
        #[cfg(desktop)]
        if entry().is_some_and(|e| e.set_password(token).is_ok()) {
            return meta_set(db, "refresh_token", "");
        }
        meta_set(db, "refresh_token", token)
    }

    pub fn clear(db: &Connection) -> rusqlite::Result<()> {
        #[cfg(desktop)]
        if let Some(e) = entry() {
            let _ = e.delete_credential();
        }
        meta_set(db, "refresh_token", "")
    }
}

fn device_name() -> String {
    #[cfg(target_os = "android")]
    return "Android".into();
    #[cfg(target_os = "ios")]
    return "iPhone or iPad".into();
    #[cfg(desktop)]
    {
        let host = std::fs::read_to_string("/etc/hostname")
            .ok()
            .or_else(|| std::env::var("COMPUTERNAME").ok())
            .or_else(|| std::env::var("HOSTNAME").ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let os = match std::env::consts::OS {
            "macos" => "Mac",
            "windows" => "Windows",
            _ => "Linux",
        };
        match host {
            Some(h) => format!("{h} ({os})"),
            None => format!("{os} computer"),
        }
    }
}

fn emit(app: &AppHandle, ev: AuthEvent) {
    let _ = app.emit(EVENT, ev);
}

// ---- Commands ---------------------------------------------------------------

#[tauri::command]
pub fn get_account(state: State<'_, AppState>) -> Result<AccountInfo> {
    let db = state.db();
    let signed_in = secret::get(&db).is_some();
    let user = meta_get(&db, "account_user_id")?.filter(|s| !s.is_empty()).map(|id| Me {
        id,
        email: meta_get(&db, "account_email").ok().flatten().filter(|s| !s.is_empty()),
        display_name: meta_get(&db, "account_name").ok().flatten().unwrap_or_default(),
    });
    Ok(AccountInfo {
        server_url: server_url(&db)?.unwrap_or_default(),
        signed_in,
        user,
        last_sync: meta_get(&db, "last_sync")?.and_then(|s| s.parse().ok()).unwrap_or(0),
        last_error: meta_get(&db, "sync_error")?.filter(|s| !s.is_empty()),
    })
}

/// Change the server. Only allowed while signed out; a new server starts with
/// a fresh cursor and no remembered account.
#[tauri::command]
pub fn set_server_url(state: State<'_, AppState>, server_url: String) -> Result<()> {
    let db = state.db();
    if secret::get(&db).is_some() {
        return Err(anyhow::anyhow!("Sign out before changing the server").into());
    }
    let url = server_url.trim().trim_end_matches('/').to_string();
    if !url.is_empty() {
        let parsed = url::Url::parse(&url).map_err(|_| anyhow::anyhow!("That doesn't look like a URL"))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(anyhow::anyhow!("The server URL must start with https://").into());
        }
    }
    if server_url_changed(&db, &url)? {
        meta_set(&db, "sync_cursor", "0")?;
        meta_set(&db, "account_user_id", "")?;
        meta_set(&db, "account_email", "")?;
        meta_set(&db, "account_name", "")?;
    }
    meta_set(&db, "sync_url", &url)?;
    meta_set(&db, "sync_error", "")?;
    Ok(())
}

fn server_url_changed(db: &Connection, url: &str) -> rusqlite::Result<bool> {
    Ok(meta_get(db, "sync_url")?.unwrap_or_default() != url)
}

/// Open the server's sign-in page in the browser. The result arrives later as
/// an `auth-changed` event.
#[tauri::command]
pub async fn sign_in(app: AppHandle, state: State<'_, AppState>) -> Result<()> {
    let server = server_url(&state.db())?.ok_or_else(|| anyhow::anyhow!("Enter your server URL first"))?;
    let verifier = random();
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let st = random();
    let redirect_uri = redirect::listen(&app, st.clone()).await?;

    let mut url = url::Url::parse(&format!("{server}/oauth/authorize"))?;
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", CLIENT_ID)
        .append_pair("redirect_uri", &redirect_uri)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", &st)
        .append_pair("device_name", &device_name());

    state.auth.lock().await.pending = Some(Pending { verifier, state: st, redirect_uri, server });
    app.opener().open_url(url.as_str(), None::<&str>)?;
    Ok(())
}

/// Handle the redirect back from the browser (`?code=…&state=…` or `?error=…`).
pub async fn complete(app: &AppHandle, params: HashMap<String, String>) {
    let state = app.state::<AppState>();
    let res = complete_inner(&state, params).await;
    match res {
        Ok(Some(ev)) => {
            let signed_in = matches!(ev, AuthEvent::SignedIn { .. });
            emit(app, ev);
            if signed_in {
                crate::sync::kick(app);
            }
        }
        Ok(None) => {}
        Err(e) => emit(app, AuthEvent::Error { message: format!("{e:#}") }),
    }
}

async fn complete_inner(state: &AppState, params: HashMap<String, String>) -> anyhow::Result<Option<AuthEvent>> {
    let mut auth = state.auth.lock().await;
    let Some(p) = auth.pending.as_ref() else { return Ok(None) };
    if params.get("state") != Some(&p.state) {
        return Ok(None); // stale or forged redirect; ignore it
    }
    let p = auth.pending.take().unwrap();
    if let Some(err) = params.get("error") {
        return Ok(Some(if err == "access_denied" {
            AuthEvent::SignedOut
        } else {
            AuthEvent::Error { message: format!("Sign-in failed ({err})") }
        }));
    }
    let code = params.get("code").ok_or_else(|| anyhow::anyhow!("The server didn't return a sign-in code"))?;
    let resp = state
        .http
        .post(format!("{}/oauth/token", p.server))
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("code_verifier", &p.verifier),
            ("redirect_uri", &p.redirect_uri),
            ("client_id", CLIENT_ID),
        ])
        .send()
        .await?;
    let tokens = token_response(resp).await?;

    let previous = meta_get(&state.db(), "account_user_id")?.unwrap_or_default();
    if !previous.is_empty() && previous != tokens.user.id {
        let email = tokens.user.email.clone();
        auth.switch = Some(tokens);
        return Ok(Some(AuthEvent::ConfirmSwitch { email }));
    }
    let email = tokens.user.email.clone();
    accept(state, &mut auth, tokens, previous.is_empty())?;
    Ok(Some(AuthEvent::SignedIn { email }))
}

async fn token_response(resp: reqwest::Response) -> anyhow::Result<TokenResponse> {
    if resp.status().is_success() {
        return Ok(resp.json().await?);
    }
    let status = resp.status();
    match resp.json::<OAuthError>().await {
        Ok(e) => anyhow::bail!("{}", e.error_description.unwrap_or(e.error)),
        Err(_) => anyhow::bail!("Server error (HTTP {status})"),
    }
}

/// Store a new session. `first_account`: this device's data has never been
/// synced to an account, so push all of it.
fn accept(state: &AppState, auth: &mut AuthState, t: TokenResponse, first_account: bool) -> anyhow::Result<()> {
    let db = state.db();
    secret::set(&db, &t.refresh_token)?;
    meta_set(&db, "account_user_id", &t.user.id)?;
    meta_set(&db, "account_email", t.user.email.as_deref().unwrap_or(""))?;
    meta_set(&db, "account_name", &t.user.display_name)?;
    meta_set(&db, "sync_error", "")?;
    if first_account {
        meta_set(&db, "sync_cursor", "0")?;
        mark_all_dirty(&db)?;
    }
    auth.access = Some((t.access_token, now_ms() + t.expires_in * 1000));
    Ok(())
}

fn mark_all_dirty(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "UPDATE feeds SET dirty=1;
         UPDATE article_state SET dirty=1;
         UPDATE books SET dirty=1, uploaded=0;
         UPDATE books SET p_dirty=1 WHERE p_updated_at>0;",
    )
}

/// The user signed in as a different account than this device last synced.
/// `accept`: remove the old account's local data and continue; otherwise undo.
#[tauri::command]
pub async fn confirm_account_switch(app: AppHandle, state: State<'_, AppState>, accept: bool) -> Result<()> {
    let mut auth = state.auth.lock().await;
    let Some(t) = auth.switch.take() else { return Ok(()) };
    if !accept {
        let server = server_url(&state.db())?.unwrap_or_default();
        let _ = state.http.post(format!("{server}/oauth/revoke")).form(&[("token", &t.refresh_token)]).send().await;
        emit(&app, AuthEvent::SignedOut);
        return Ok(());
    }
    {
        let db = state.db();
        db.execute_batch("DELETE FROM articles; DELETE FROM article_state; DELETE FROM feeds; DELETE FROM books;")?;
        meta_set(&db, "sync_cursor", "0")?;
    }
    if let Ok(entries) = std::fs::read_dir(&state.books_dir) {
        for e in entries.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let email = t.user.email.clone();
    self::accept(&state, &mut auth, t, false)?;
    drop(auth);
    emit(&app, AuthEvent::SignedIn { email });
    crate::sync::kick(&app);
    Ok(())
}

/// Sign out this device. Local data stays; signing back in to the same
/// account carries on where it left off.
#[tauri::command]
pub async fn sign_out(app: AppHandle, state: State<'_, AppState>) -> Result<()> {
    let (server, token) = {
        let db = state.db();
        (server_url(&db)?.unwrap_or_default(), secret::get(&db))
    };
    if let Some(t) = token {
        let _ = state.http.post(format!("{server}/oauth/revoke")).form(&[("token", t)]).send().await;
    }
    clear_session(&state).await?;
    emit(&app, AuthEvent::SignedOut);
    Ok(())
}

async fn clear_session(state: &AppState) -> anyhow::Result<()> {
    state.auth.lock().await.access = None;
    secret::clear(&state.db())?;
    Ok(())
}

#[derive(Debug, thiserror::Error)]
#[error("Signed out. Sign in again in Settings to keep syncing.")]
pub struct SignedOut;

/// A valid access token, refreshing it if it's about to expire. Fails with
/// `SignedOut` when there is no session or the server rejected it.
pub async fn access_token(app: &AppHandle, state: &AppState, force_refresh: bool) -> anyhow::Result<(String, String)> {
    let mut auth = state.auth.lock().await;
    let (server, refresh) = {
        let db = state.db();
        (server_url(&db)?.ok_or(SignedOut)?, secret::get(&db).ok_or(SignedOut)?)
    };
    if !force_refresh {
        if let Some((t, exp)) = &auth.access {
            if *exp - 60_000 > now_ms() {
                return Ok((server, t.clone()));
            }
        }
    }
    let resp = state
        .http
        .post(format!("{server}/oauth/token"))
        .form(&[("grant_type", "refresh_token"), ("refresh_token", &refresh), ("client_id", CLIENT_ID)])
        .send()
        .await?;
    if resp.status() == reqwest::StatusCode::BAD_REQUEST {
        // invalid_grant: revoked from another device, password reset, or expired.
        drop(auth);
        clear_session(state).await?;
        emit(app, AuthEvent::SignedOut);
        return Err(SignedOut.into());
    }
    let t = token_response(resp).await?;
    {
        let db = state.db();
        secret::set(&db, &t.refresh_token)?;
        meta_set(&db, "account_email", t.user.email.as_deref().unwrap_or(""))?;
        meta_set(&db, "account_name", &t.user.display_name)?;
    }
    auth.access = Some((t.access_token.clone(), now_ms() + t.expires_in * 1000));
    Ok((server, t.access_token))
}

/// Authenticated request to the server; retries once with a fresh token on 401.
pub async fn send(
    app: &AppHandle,
    state: &AppState,
    build: impl Fn(&reqwest::Client, &str, &str) -> reqwest::RequestBuilder,
) -> anyhow::Result<reqwest::Response> {
    let (server, token) = access_token(app, state, false).await?;
    let resp = build(&state.http, &server, &token).send().await?;
    if resp.status() != reqwest::StatusCode::UNAUTHORIZED {
        return Ok(resp);
    }
    let (server, token) = access_token(app, state, true).await?;
    Ok(build(&state.http, &server, &token).send().await?)
}

#[tauri::command]
pub async fn list_sessions(app: AppHandle, state: State<'_, AppState>) -> Result<Vec<SessionInfo>> {
    let resp = send(&app, &state, |c, s, t| c.get(format!("{s}/v1/sessions")).bearer_auth(t)).await?;
    Ok(resp.error_for_status()?.json().await?)
}

#[tauri::command]
pub async fn revoke_session(app: AppHandle, state: State<'_, AppState>, id: String) -> Result<()> {
    send(&app, &state, |c, s, t| c.delete(format!("{s}/v1/sessions/{id}")).bearer_auth(t)).await?.error_for_status()?;
    Ok(())
}

/// Open the server's account page (passkeys, linked logins, delete account).
#[tauri::command]
pub fn open_account_page(app: AppHandle, state: State<'_, AppState>, page: Option<String>) -> Result<()> {
    let server = server_url(&state.db())?.ok_or_else(|| anyhow::anyhow!("No server configured"))?;
    let path = match page.as_deref() {
        Some("delete") => "/account/delete",
        _ => "/account",
    };
    app.opener().open_url(format!("{server}{path}"), None::<&str>)?;
    Ok(())
}

// ---- Redirect receivers -----------------------------------------------------

mod redirect {
    use super::*;

    /// Desktop: a one-shot HTTP listener on 127.0.0.1 (RFC 8252 §7.3).
    #[cfg(desktop)]
    pub async fn listen(app: &AppHandle, expected_state: String) -> anyhow::Result<String> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(15 * 60);
            loop {
                let Ok(Ok((mut sock, _))) = tokio::time::timeout_at(deadline, listener.accept()).await else { return };
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let target = req.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("");
                let Ok(u) = url::Url::parse(&format!("http://127.0.0.1{target}")) else { continue };
                if u.path() != lectern_proto::LOOPBACK_REDIRECT_PATH {
                    let _ = sock
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                    continue;
                }
                let params: HashMap<String, String> = u.query_pairs().into_owned().collect();
                if params.get("state") != Some(&expected_state) {
                    let _ = sock
                        .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                    continue;
                }
                let ok = params.contains_key("code");
                let body = format!(
                    "<!doctype html><meta charset=utf-8><title>Lectern</title>\
                     <body style=\"font-family:system-ui;display:grid;place-items:center;height:90vh;margin:0\">\
                     <div style=\"text-align:center\"><h2>{}</h2><p>You can close this tab and return to Lectern.</p></div>",
                    if ok { "You're signed in" } else { "Sign-in cancelled" }
                );
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
                complete(&app, params).await;
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.set_focus();
                }
                return;
            }
        });
        Ok(format!("http://127.0.0.1:{port}{}", lectern_proto::LOOPBACK_REDIRECT_PATH))
    }

    /// Mobile: the `lectern://auth/callback` deep link (registered in `lib.rs`).
    #[cfg(mobile)]
    pub async fn listen(_app: &AppHandle, _expected_state: String) -> anyhow::Result<String> {
        Ok(lectern_proto::MOBILE_REDIRECT_URI.to_string())
    }
}

/// Deep-link entry point (mobile).
#[cfg(mobile)]
pub fn handle_deep_link(app: &AppHandle, url: &url::Url) {
    if !url.as_str().starts_with(lectern_proto::MOBILE_REDIRECT_URI) {
        return;
    }
    let params: HashMap<String, String> = url.query_pairs().into_owned().collect();
    let app = app.clone();
    tauri::async_runtime::spawn(async move { complete(&app, params).await });
}
