//! Email + password accounts: sign-up with email verification, sign-in, reset.
use std::sync::OnceLock;

use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use axum::{
    extract::{Query, State},
    response::{IntoResponse, Response},
    Form,
};
use axum_extra::extract::PrivateCookieJar;
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    app::AppState,
    auth::{browser, tokens},
    db::User,
    error::{render, WebResult},
    mail, util,
    web::pages,
};

pub const MIN_PASSWORD: usize = 10;
const MAX_PASSWORD: usize = 256;
const VERIFY_TTL_SECS: f64 = 24.0 * 3600.0;
const RESET_TTL_SECS: f64 = 3600.0;

pub async fn hash_password(pw: String) -> anyhow::Result<String> {
    tokio::task::spawn_blocking(move || {
        let salt = SaltString::generate(&mut OsRng);
        Argon2::default().hash_password(pw.as_bytes(), &salt).map(|h| h.to_string()).map_err(|e| anyhow::anyhow!("{e}"))
    })
    .await?
}

/// Verify a password. With no stored hash, burns the same CPU so response
/// time doesn't reveal whether the account exists.
pub async fn verify_password(pw: String, stored: Option<String>) -> anyhow::Result<bool> {
    static DUMMY: OnceLock<String> = OnceLock::new();
    let (hash, real) = match stored {
        Some(h) => (h, true),
        None => {
            let d = DUMMY.get_or_init(|| {
                let salt = SaltString::generate(&mut OsRng);
                Argon2::default().hash_password(b"dummy-password", &salt).unwrap().to_string()
            });
            (d.clone(), false)
        }
    };
    tokio::task::spawn_blocking(move || {
        let ok = PasswordHash::new(&hash).is_ok_and(|h| Argon2::default().verify_password(pw.as_bytes(), &h).is_ok());
        Ok(ok && real)
    })
    .await?
}

fn password_problem(pw: &str) -> Option<String> {
    let n = pw.chars().count();
    if n < MIN_PASSWORD {
        Some(format!("Use at least {MIN_PASSWORD} characters."))
    } else if n > MAX_PASSWORD {
        Some("That password is too long.".into())
    } else {
        None
    }
}

async fn email_token(state: &AppState, user_id: Uuid, purpose: &str, ttl: f64) -> anyhow::Result<String> {
    let t = util::random_token();
    sqlx::query(
        "INSERT INTO email_tokens(token_hash, user_id, purpose, expires_at)
         VALUES($1, $2, $3, now() + make_interval(secs => $4))",
    )
    .bind(util::hash(&t))
    .bind(user_id)
    .bind(purpose)
    .bind(ttl)
    .execute(&state.db)
    .await?;
    Ok(t)
}

/// Look up a live email token. `consume` deletes it.
async fn check_email_token(
    state: &AppState,
    token: &str,
    purpose: &str,
    consume: bool,
) -> anyhow::Result<Option<Uuid>> {
    let sql = if consume {
        "DELETE FROM email_tokens WHERE token_hash = $1 AND purpose = $2 AND expires_at > now() RETURNING user_id"
    } else {
        "SELECT user_id FROM email_tokens WHERE token_hash = $1 AND purpose = $2 AND expires_at > now()"
    };
    let row: Option<(Uuid,)> =
        sqlx::query_as(sql).bind(util::hash(token)).bind(purpose).fetch_optional(&state.db).await?;
    Ok(row.map(|r| r.0))
}

pub async fn send_verification(state: &AppState, user: &User) -> anyhow::Result<()> {
    let Some(email) = &user.email else { return Ok(()) };
    let t = email_token(state, user.id, "verify", VERIFY_TTL_SECS).await?;
    state.mailer.send(mail::verify_email(email, &state.cfg.url(&format!("/verify?token={t}")))).await
}

// ---- Handlers -------------------------------------------------------------

#[derive(Deserialize)]
pub struct LoginForm {
    email: String,
    password: String,
}

pub async fn login(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    Form(f): Form<LoginForm>,
) -> WebResult<Response> {
    let email = util::normalize_email(&f.email).unwrap_or_default();
    let user = User::by_email(&state.db, &email).await?;
    let ok = verify_password(f.password, user.as_ref().and_then(|u| u.password_hash.clone())).await?;
    let page = |error: &str| pages::Login::new(&state, &jar).with_email(&f.email).with_error(error);
    let Some(user) = user.filter(|_| ok) else {
        return Ok(render(&page("That email and password don't match.")));
    };
    if user.email_verified_at.is_none() {
        send_verification(&state, &user).await?;
        return Ok(render(&pages::Message::new(
            "Confirm your email first",
            "We sent a new confirmation link to your inbox. Open it to finish signing in.",
        )));
    }
    browser::finish_login(&state, jar, &user).await
}

#[derive(Deserialize)]
pub struct SignupForm {
    email: String,
    password: String,
    #[serde(default)]
    name: String,
}

pub async fn signup(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    Form(f): Form<SignupForm>,
) -> WebResult<Response> {
    if !state.cfg.allow_signups {
        return Ok(render(&pages::Message::new("Sign-ups are closed", "This server isn't accepting new accounts.")));
    }
    let page = |error: &str| pages::Signup::new(&state, &jar).with(&f.email, &f.name).with_error(error);
    let Some(email) = util::normalize_email(&f.email) else {
        return Ok(render(&page("Enter a valid email address.")));
    };
    if let Some(problem) = password_problem(&f.password) {
        return Ok(render(&page(&problem)));
    }
    let hash = hash_password(f.password).await?;
    let name: String = f.name.trim().chars().take(80).collect();
    match User::create(&state.db, Some(&email), false, Some(&hash), &name).await? {
        Some(user) => send_verification(&state, &user).await?,
        None => {
            // Don't reveal that the address is registered; tell the owner instead.
            let link = state.cfg.url("/forgot");
            state
                .mailer
                .send(mail::Email {
                    to: email.clone(),
                    subject: "You already have a Lectern account".into(),
                    body: format!(
                        "Someone tried to create a Lectern account with this email, but you already have one.\n\n\
                         Sign in as usual, or reset your password here:\n\n{link}\n"
                    ),
                })
                .await?;
        }
    }
    Ok(render(&pages::Message::new(
        "Check your email",
        &format!("We sent a link to {email}. Open it to confirm your address and finish signing in."),
    )))
}

#[derive(Deserialize)]
pub struct TokenQuery {
    token: String,
}

pub async fn verify(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    Query(q): Query<TokenQuery>,
) -> WebResult<Response> {
    let Some(uid) = check_email_token(&state, &q.token, "verify", true).await? else {
        return Ok(render(&pages::Message::new(
            "Link expired",
            "This confirmation link has expired or was already used. Sign in to get a new one.",
        )));
    };
    sqlx::query("UPDATE users SET email_verified_at = COALESCE(email_verified_at, now()) WHERE id = $1")
        .bind(uid)
        .execute(&state.db)
        .await?;
    let user = User::by_id(&state.db, uid).await?.ok_or_else(|| anyhow::anyhow!("user vanished"))?;
    browser::finish_login(&state, jar, &user).await
}

#[derive(Deserialize)]
pub struct ForgotForm {
    email: String,
}

pub async fn forgot(State(state): State<AppState>, Form(f): Form<ForgotForm>) -> WebResult<Response> {
    let email = util::normalize_email(&f.email).unwrap_or_default();
    if let Some(user) = User::by_email(&state.db, &email).await? {
        let t = email_token(&state, user.id, "reset", RESET_TTL_SECS).await?;
        state.mailer.send(mail::reset_password(&email, &state.cfg.url(&format!("/reset?token={t}")))).await?;
    }
    Ok(render(&pages::Message::new(
        "Check your email",
        "If that address has a Lectern account, we sent it a link to choose a new password.",
    )))
}

pub async fn reset_page(State(state): State<AppState>, Query(q): Query<TokenQuery>) -> WebResult<Response> {
    if check_email_token(&state, &q.token, "reset", false).await?.is_none() {
        return Ok(render(&pages::Message::new("Link expired", "This reset link has expired or was already used.")));
    }
    Ok(render(&pages::Reset { token: q.token, error: None, min: MIN_PASSWORD }))
}

#[derive(Deserialize)]
pub struct ResetForm {
    token: String,
    password: String,
}

pub async fn reset(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    Form(f): Form<ResetForm>,
) -> WebResult<Response> {
    if let Some(problem) = password_problem(&f.password) {
        return Ok(render(&pages::Reset { token: f.token, error: Some(problem), min: MIN_PASSWORD }));
    }
    let Some(uid) = check_email_token(&state, &f.token, "reset", true).await? else {
        return Ok(render(&pages::Message::new("Link expired", "This reset link has expired or was already used.")));
    };
    let hash = hash_password(f.password).await?;
    // New password: proves the inbox, and signs out every browser and device.
    sqlx::query(
        "UPDATE users SET password_hash = $2, email_verified_at = COALESCE(email_verified_at, now()),
                          session_epoch = session_epoch + 1
         WHERE id = $1",
    )
    .bind(uid)
    .bind(hash)
    .execute(&state.db)
    .await?;
    tokens::revoke_all(&state.db, uid).await?;
    let user = User::by_id(&state.db, uid).await?.ok_or_else(|| anyhow::anyhow!("user vanished"))?;
    browser::finish_login(&state, jar, &user).await.map(IntoResponse::into_response)
}
