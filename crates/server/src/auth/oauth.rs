//! OAuth 2.0 authorization server for the Lectern app (public client,
//! authorization code + PKCE, RFC 6749 / 7636 / 8252).
use axum::{
    extract::{Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
    Form, Json, Router,
};
use axum_extra::extract::PrivateCookieJar;
use lectern_proto::{OAuthError, TokenResponse, CLIENT_ID, LOOPBACK_REDIRECT_PATH, MOBILE_REDIRECT_URI};
use serde::Deserialize;
use url::Url;

use crate::{
    app::AppState,
    auth::{
        browser::{self, AuthzRequest},
        tokens,
    },
    db::User,
    error::{render, WebError, WebResult},
    util,
    web::pages,
};

const CODE_TTL_SECS: f64 = 120.0;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/oauth/authorize", get(authorize))
        .route("/oauth/consent", post(consent))
        .route("/oauth/token", post(token))
        .route("/oauth/revoke", post(revoke))
}

/// Mobile custom scheme, or a loopback address on any port (RFC 8252 §7.3).
pub fn valid_redirect(uri: &str) -> bool {
    if uri == MOBILE_REDIRECT_URI {
        return true;
    }
    let Ok(u) = Url::parse(uri) else { return false };
    u.scheme() == "http"
        && matches!(u.host_str(), Some("127.0.0.1" | "[::1]" | "localhost"))
        && u.port().is_some()
        && u.path() == LOOPBACK_REDIRECT_PATH
        && u.query().is_none()
        && u.fragment().is_none()
        && u.username().is_empty()
}

fn redirect_with(uri: &str, params: &[(&str, &str)]) -> String {
    let mut u = Url::parse(uri).expect("validated redirect uri");
    u.query_pairs_mut().extend_pairs(params);
    u.to_string()
}

#[derive(Deserialize)]
pub struct AuthorizeQuery {
    response_type: Option<String>,
    client_id: Option<String>,
    redirect_uri: Option<String>,
    code_challenge: Option<String>,
    code_challenge_method: Option<String>,
    state: Option<String>,
    device_name: Option<String>,
}

async fn authorize(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    Query(q): Query<AuthorizeQuery>,
) -> WebResult<Response> {
    // Problems with the client or redirect URI must not redirect (RFC 6749 §4.1.2.1).
    if q.client_id.as_deref() != Some(CLIENT_ID) {
        return Err(WebError::bad_request("Unknown app. Update Lectern and try signing in again."));
    }
    let Some(redirect_uri) = q.redirect_uri.filter(|r| valid_redirect(r)) else {
        return Err(WebError::bad_request("This sign-in link has an invalid return address."));
    };
    let app_state = q.state.unwrap_or_default();
    let fail = |code: &str| {
        Ok(Redirect::to(&redirect_with(&redirect_uri, &[("error", code), ("state", &app_state)])).into_response())
    };
    if q.response_type.as_deref() != Some("code") {
        return fail("unsupported_response_type");
    }
    let challenge = q.code_challenge.unwrap_or_default();
    if q.code_challenge_method.as_deref() != Some("S256") || !(43..=128).contains(&challenge.len()) {
        return fail("invalid_request");
    }
    let req = AuthzRequest {
        redirect_uri,
        code_challenge: challenge,
        state: app_state,
        device_name: q.device_name.unwrap_or_default().chars().take(80).collect(),
        exp: 0,
    };
    let jar = browser::set_authz(&state, jar, req.clone());
    match browser::current_user(&state, &jar).await? {
        // Already signed in on this browser: ask before handing a session to the app.
        Some(user) => Ok((jar, render(&pages::Consent::new(&state, &user, &req.device_name))).into_response()),
        None => Ok((jar, Redirect::to("/login")).into_response()),
    }
}

#[derive(Deserialize)]
struct ConsentForm {
    action: String,
}

async fn consent(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    Form(f): Form<ConsentForm>,
) -> WebResult<Response> {
    let Some(req) = browser::authz(&jar) else {
        return Err(WebError::bad_request("This sign-in request expired. Start again from the app."));
    };
    match f.action.as_str() {
        "allow" => {
            let Some(user) = browser::current_user(&state, &jar).await? else {
                return Ok(Redirect::to("/login").into_response());
            };
            browser::finish_login(&state, jar, &user).await
        }
        "switch" => Ok((browser::clear_login(jar), Redirect::to("/login")).into_response()),
        _ => {
            let to = redirect_with(&req.redirect_uri, &[("error", "access_denied"), ("state", &req.state)]);
            Ok((browser::clear_authz(jar), Redirect::to(&to)).into_response())
        }
    }
}

/// Create a single-use code for `user` and build the redirect back to the app.
pub async fn issue_code_redirect(state: &AppState, user: &User, req: &AuthzRequest) -> anyhow::Result<String> {
    let code = util::random_token();
    sqlx::query(
        "INSERT INTO auth_codes(code_hash, user_id, redirect_uri, code_challenge, device_name, expires_at)
         VALUES($1, $2, $3, $4, $5, now() + make_interval(secs => $6))",
    )
    .bind(util::hash(&code))
    .bind(user.id)
    .bind(&req.redirect_uri)
    .bind(&req.code_challenge)
    .bind(&req.device_name)
    .bind(CODE_TTL_SECS)
    .execute(&state.db)
    .await?;
    Ok(redirect_with(&req.redirect_uri, &[("code", &code), ("state", &req.state)]))
}

#[derive(Deserialize)]
struct TokenForm {
    grant_type: String,
    code: Option<String>,
    code_verifier: Option<String>,
    redirect_uri: Option<String>,
    client_id: Option<String>,
    refresh_token: Option<String>,
}

fn oauth_error(code: &str, desc: &str) -> Response {
    let body = OAuthError { error: code.into(), error_description: Some(desc.into()) };
    (StatusCode::BAD_REQUEST, [(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

fn token_ok(state: &AppState, user: &User, session_id: uuid::Uuid, refresh_token: String) -> anyhow::Result<Response> {
    let body = TokenResponse {
        access_token: tokens::issue_access(state, user.id, session_id)?,
        token_type: "Bearer".into(),
        expires_in: tokens::expires_in(),
        refresh_token,
        user: user.me(),
    };
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(body)).into_response())
}

async fn token(State(state): State<AppState>, Form(f): Form<TokenForm>) -> Result<Response, crate::error::ApiError> {
    if f.client_id.as_deref().is_some_and(|c| c != CLIENT_ID) {
        return Ok(oauth_error("invalid_client", "unknown client"));
    }
    match f.grant_type.as_str() {
        "authorization_code" => {
            let (Some(code), Some(verifier), Some(redirect_uri)) = (f.code, f.code_verifier, f.redirect_uri) else {
                return Ok(oauth_error("invalid_request", "code, code_verifier and redirect_uri are required"));
            };
            // DELETE … RETURNING makes the code single-use even under concurrent requests.
            let row: Option<(uuid::Uuid, String, String, String, bool)> = sqlx::query_as(
                "DELETE FROM auth_codes WHERE code_hash = $1
                 RETURNING user_id, redirect_uri, code_challenge, device_name, expires_at > now()",
            )
            .bind(util::hash(&code))
            .fetch_optional(&state.db)
            .await?;
            let Some((user_id, want_redirect, challenge, device_name, fresh)) = row else {
                return Ok(oauth_error("invalid_grant", "unknown or already used code"));
            };
            if !fresh || want_redirect != redirect_uri || !util::pkce_matches(&verifier, &challenge) {
                return Ok(oauth_error("invalid_grant", "code expired or verifier mismatch"));
            }
            let Some(user) = User::by_id(&state.db, user_id).await? else {
                return Ok(oauth_error("invalid_grant", "account no longer exists"));
            };
            let (sid, refresh) = tokens::create_session(&state.db, user.id, &device_name).await?;
            Ok(token_ok(&state, &user, sid, refresh)?)
        }
        "refresh_token" => {
            let Some(rt) = f.refresh_token else {
                return Ok(oauth_error("invalid_request", "refresh_token is required"));
            };
            match tokens::refresh(&state.db, &rt).await? {
                tokens::Refresh::Ok { user, session_id, refresh_token } => {
                    Ok(token_ok(&state, &user, session_id, refresh_token)?)
                }
                tokens::Refresh::Invalid => Ok(oauth_error("invalid_grant", "session expired or revoked")),
            }
        }
        _ => Ok(oauth_error("unsupported_grant_type", "use authorization_code or refresh_token")),
    }
}

#[derive(Deserialize)]
struct RevokeForm {
    token: String,
}

/// RFC 7009: always 200, even for unknown tokens.
async fn revoke(
    State(state): State<AppState>,
    Form(f): Form<RevokeForm>,
) -> Result<StatusCode, crate::error::ApiError> {
    tokens::revoke_by_refresh(&state.db, &f.token).await?;
    Ok(StatusCode::OK)
}

#[cfg(test)]
mod tests {
    use super::valid_redirect;

    #[test]
    fn redirects() {
        assert!(valid_redirect("lectern://auth/callback"));
        assert!(valid_redirect("http://127.0.0.1:53111/callback"));
        assert!(valid_redirect("http://localhost:9/callback"));
        assert!(!valid_redirect("http://127.0.0.1/callback"));
        assert!(!valid_redirect("http://127.0.0.1:5000/other"));
        assert!(!valid_redirect("https://evil.example/callback"));
        assert!(!valid_redirect("http://127.0.0.1.evil.example:80/callback"));
        assert!(!valid_redirect("http://user@127.0.0.1:80/callback"));
        assert!(!valid_redirect("lectern://auth/callback/x"));
    }
}
