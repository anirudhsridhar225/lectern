//! Browser-side state for the hosted sign-in pages, kept in encrypted cookies:
//! who is signed in on this browser, and the pending app authorization request.
use axum::response::{IntoResponse, Redirect, Response};
use axum_extra::extract::{
    cookie::{Cookie, SameSite},
    PrivateCookieJar,
};
use chrono::Utc;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use uuid::Uuid;

use crate::{app::AppState, auth::oauth, db::User, error::WebResult};

const LOGIN: &str = "lectern_login";
const AUTHZ: &str = "lectern_authz";
const LOGIN_TTL_SECS: i64 = 30 * 24 * 3600;
const AUTHZ_TTL_SECS: i64 = 30 * 60;

#[derive(Serialize, Deserialize)]
struct LoginCookie {
    uid: Uuid,
    epoch: i32,
    exp: i64,
}

/// An app's `/oauth/authorize` request, parked while the user signs in.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthzRequest {
    pub redirect_uri: String,
    pub code_challenge: String,
    pub state: String,
    pub device_name: String,
    pub exp: i64,
}

pub fn cookie<'c>(
    state: &AppState,
    name: &'c str,
    value: String,
    max_age_secs: i64,
    same_site: SameSite,
) -> Cookie<'c> {
    let mut c = Cookie::new(name, value);
    c.set_http_only(true);
    c.set_path("/");
    c.set_same_site(same_site);
    // SameSite=None is only accepted on Secure cookies; browsers treat localhost as secure.
    c.set_secure(state.cfg.secure_cookies() || same_site == SameSite::None);
    c.set_max_age(time_secs(max_age_secs));
    c
}

fn time_secs(s: i64) -> time::Duration {
    time::Duration::seconds(s)
}

pub fn get_json<T: DeserializeOwned>(jar: &PrivateCookieJar, name: &str) -> Option<T> {
    jar.get(name).and_then(|c| serde_json::from_str(c.value()).ok())
}

pub fn remove(jar: PrivateCookieJar, name: &'static str) -> PrivateCookieJar {
    let mut c = Cookie::from(name);
    c.set_path("/");
    jar.remove(c)
}

/// The user signed in on this browser, if the cookie is valid and not invalidated.
pub async fn current_user(state: &AppState, jar: &PrivateCookieJar) -> anyhow::Result<Option<User>> {
    let Some(c) = get_json::<LoginCookie>(jar, LOGIN) else { return Ok(None) };
    if c.exp < Utc::now().timestamp() {
        return Ok(None);
    }
    Ok(User::by_id(&state.db, c.uid).await?.filter(|u| u.session_epoch == c.epoch))
}

pub fn set_login(state: &AppState, jar: PrivateCookieJar, user: &User) -> PrivateCookieJar {
    let v = LoginCookie { uid: user.id, epoch: user.session_epoch, exp: Utc::now().timestamp() + LOGIN_TTL_SECS };
    jar.add(cookie(state, LOGIN, serde_json::to_string(&v).unwrap(), LOGIN_TTL_SECS, SameSite::Lax))
}

pub fn clear_login(jar: PrivateCookieJar) -> PrivateCookieJar {
    remove(jar, LOGIN)
}

pub fn set_authz(state: &AppState, jar: PrivateCookieJar, mut req: AuthzRequest) -> PrivateCookieJar {
    req.exp = Utc::now().timestamp() + AUTHZ_TTL_SECS;
    jar.add(cookie(state, AUTHZ, serde_json::to_string(&req).unwrap(), AUTHZ_TTL_SECS, SameSite::Lax))
}

pub fn authz(jar: &PrivateCookieJar) -> Option<AuthzRequest> {
    get_json::<AuthzRequest>(jar, AUTHZ).filter(|r| r.exp > Utc::now().timestamp())
}

/// Called after any successful sign-in on the hosted pages. Signs the browser in
/// and, when an app is waiting, sends the authorization code straight back to it.
pub async fn finish_login(state: &AppState, jar: PrivateCookieJar, user: &User) -> WebResult<Response> {
    let (jar, to) = finish_login_target(state, jar, user).await?;
    Ok((jar, Redirect::to(&to)).into_response())
}

/// Like `finish_login`, but returns where to go instead of redirecting (for fetch() callers).
pub async fn finish_login_target(
    state: &AppState,
    jar: PrivateCookieJar,
    user: &User,
) -> anyhow::Result<(PrivateCookieJar, String)> {
    let jar = set_login(state, jar, user);
    Ok(match authz(&jar) {
        Some(req) => {
            let to = oauth::issue_code_redirect(state, user, &req).await?;
            (remove(jar, AUTHZ), to)
        }
        None => (jar, "/account".to_string()),
    })
}

pub fn clear_authz(jar: PrivateCookieJar) -> PrivateCookieJar {
    remove(jar, AUTHZ)
}
