//! Hosted browser pages: sign in / sign up / reset, consent, account management.
pub mod pages;

use axum::{
    body::Body,
    extract::{Path, Request, State},
    http::{header, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
    Form, Router,
};
use axum_extra::extract::PrivateCookieJar;
use serde::Deserialize;

use crate::{
    app::AppState,
    auth::{browser, oidc, passkey, password, tokens},
    db::User,
    error::{render, WebError, WebResult},
};

/// Sign-in endpoints (rate limited by the caller).
pub fn auth_routes() -> Router<AppState> {
    Router::new()
        .route("/login", get(login_page).post(password::login))
        .route("/signup", get(signup_page).post(password::signup))
        .route("/verify", get(password::verify))
        .route("/forgot", get(forgot_page).post(password::forgot))
        .route("/reset", get(password::reset_page).post(password::reset))
        .route("/auth/{provider}/start", get(oidc::start))
        .route("/auth/{provider}/callback", get(oidc::callback_get).post(oidc::callback_post))
        .route("/passkey/login/start", post(passkey::login_start))
        .route("/passkey/login/finish", post(passkey::login_finish))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(|| async { Redirect::to("/account") }))
        .route("/logout", post(logout))
        .route("/account", get(account))
        .route("/account/delete", get(delete_page).post(delete_account))
        .route("/account/identities/{provider}/delete", post(unlink))
        .route("/passkey/register/start", post(passkey::register_start))
        .route("/passkey/register/finish", post(passkey::register_finish))
        .route("/passkey/{id}/delete", post(passkey::delete))
        .route("/static/style.css", get(|| async { asset("text/css", include_str!("../../static/style.css")) }))
        .route(
            "/static/passkey.js",
            get(|| async { asset("text/javascript", include_str!("../../static/passkey.js")) }),
        )
}

fn asset(mime: &'static str, body: &'static str) -> Response {
    ([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, "public, max-age=3600")], body).into_response()
}

/// CSRF defense for browser POSTs: reject requests a browser marks as cross-site.
/// Exempt: the app's token endpoints (not browsers) and provider callbacks
/// (Apple posts cross-site by design; the OIDC state check protects it).
pub async fn same_origin(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let exempt = path.starts_with("/v1/")
        || path == "/oauth/token"
        || path == "/oauth/revoke"
        || (path.starts_with("/auth/") && path.ends_with("/callback"));
    if req.method() == Method::POST && !exempt {
        let own = state.cfg.public_url.origin().ascii_serialization();
        let header = |name| req.headers().get(name).and_then(|v: &header::HeaderValue| v.to_str().ok());
        // Modern browsers say where a request came from in Sec-Fetch-Site. Older
        // ones only send Origin (which can be "null" under strict referrer policies).
        let allowed = match header("sec-fetch-site") {
            Some(site) => site == "same-origin" || site == "none",
            None => header("origin").is_none_or(|o| o == own),
        };
        if !allowed {
            return (StatusCode::FORBIDDEN, Body::from("cross-site request blocked")).into_response();
        }
    }
    next.run(req).await
}

pub fn with_security_headers<S: Clone + Send + Sync + 'static>(r: Router<S>) -> Router<S> {
    use tower_http::set_header::SetResponseHeaderLayer;
    r.layer(SetResponseHeaderLayer::if_not_present(
        header::CONTENT_SECURITY_POLICY,
        header::HeaderValue::from_static(
            "default-src 'self'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'",
        ),
    ))
    .layer(SetResponseHeaderLayer::if_not_present(
        header::REFERRER_POLICY,
        header::HeaderValue::from_static("same-origin"),
    ))
    .layer(SetResponseHeaderLayer::if_not_present(
        header::X_CONTENT_TYPE_OPTIONS,
        header::HeaderValue::from_static("nosniff"),
    ))
}

async fn login_page(State(state): State<AppState>, jar: PrivateCookieJar) -> Response {
    render(&pages::Login::new(&state, &jar))
}

async fn signup_page(State(state): State<AppState>, jar: PrivateCookieJar) -> Response {
    if !state.cfg.allow_signups {
        return render(&pages::Message::new("Sign-ups are closed", "This server isn't accepting new accounts."));
    }
    render(&pages::Signup::new(&state, &jar))
}

async fn forgot_page() -> Response {
    render(&pages::Forgot {})
}

async fn logout(jar: PrivateCookieJar) -> impl IntoResponse {
    (browser::clear_login(jar), Redirect::to("/login"))
}

async fn account(State(state): State<AppState>, jar: PrivateCookieJar) -> WebResult<Response> {
    let Some(user) = browser::current_user(&state, &jar).await? else {
        return Ok(Redirect::to("/login").into_response());
    };
    Ok(render(&pages::Account::load(&state, &user).await?))
}

#[derive(Deserialize)]
struct UnlinkPath {
    provider: String,
}

async fn unlink(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    Path(p): Path<UnlinkPath>,
) -> WebResult<Response> {
    let Some(user) = browser::current_user(&state, &jar).await? else {
        return Ok(Redirect::to("/login").into_response());
    };
    // Never remove the last way to sign in.
    let (others, passkeys): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM identities WHERE user_id = $1 AND provider <> $2),
                (SELECT count(*) FROM passkeys WHERE user_id = $1)",
    )
    .bind(user.id)
    .bind(&p.provider)
    .fetch_one(&state.db)
    .await?;
    if others == 0 && passkeys == 0 && user.password_hash.is_none() {
        return Err(WebError::bad_request(
            "That's your only way to sign in. Add a passkey or set a password (via “Forgot password”) first.",
        ));
    }
    sqlx::query("DELETE FROM identities WHERE user_id = $1 AND provider = $2")
        .bind(user.id)
        .bind(&p.provider)
        .execute(&state.db)
        .await?;
    Ok(Redirect::to("/account").into_response())
}

async fn delete_page(State(state): State<AppState>, jar: PrivateCookieJar) -> WebResult<Response> {
    let Some(user) = browser::current_user(&state, &jar).await? else {
        return Ok(Redirect::to("/login").into_response());
    };
    Ok(render(&pages::DeleteAccount { label: user.label() }))
}

#[derive(Deserialize)]
struct DeleteForm {
    confirm: String,
}

async fn delete_account(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    Form(f): Form<DeleteForm>,
) -> WebResult<Response> {
    let Some(user) = browser::current_user(&state, &jar).await? else {
        return Ok(Redirect::to("/login").into_response());
    };
    if f.confirm.trim() != "DELETE" {
        return Err(WebError::bad_request("Type DELETE to confirm."));
    }
    delete_user(&state, &user).await?;
    Ok((
        browser::clear_login(jar),
        render(&pages::Message::new("Account deleted", "Your account, synced data and uploaded books were removed.")),
    )
        .into_response())
}

/// Delete a user and everything they own, including book files no one else has.
pub async fn delete_user(state: &AppState, user: &User) -> anyhow::Result<()> {
    tokens::revoke_all(&state.db, user.id).await?;
    let mut tx = state.db.begin().await?;
    let orphans: Vec<(String,)> = sqlx::query_as(
        "SELECT sha FROM user_blobs ub WHERE user_id = $1
           AND NOT EXISTS (SELECT 1 FROM user_blobs o WHERE o.sha = ub.sha AND o.user_id <> $1)",
    )
    .bind(user.id)
    .fetch_all(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM users WHERE id = $1").bind(user.id).execute(&mut *tx).await?;
    for (sha,) in &orphans {
        sqlx::query("DELETE FROM blobs WHERE sha = $1 AND NOT EXISTS (SELECT 1 FROM user_blobs WHERE sha = $1)")
            .bind(sha)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    for (sha,) in orphans {
        let _ = tokio::fs::remove_file(state.cfg.blob_dir.join(&sha)).await;
    }
    Ok(())
}
