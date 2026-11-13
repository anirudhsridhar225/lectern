//! "Sign in with Google / Apple" via OpenID Connect (authorization code + PKCE).
//! Endpoints are fixed per provider; ID tokens are verified against the
//! provider's published keys (JWKS).
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use axum::{
    extract::{Path, Query, State},
    response::{IntoResponse, Redirect, Response},
    Form,
};
use axum_extra::extract::{cookie::SameSite, PrivateCookieJar};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::Utc;
use jsonwebtoken::{jwk::JwkSet, Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::RwLock;
use uuid::Uuid;

use crate::{
    app::AppState,
    auth::browser,
    config::{AppleConfig, Config},
    db::User,
    error::{WebError, WebResult},
    util,
};

const FLOW_COOKIE: &str = "lectern_oidc";
const FLOW_TTL_SECS: i64 = 10 * 60;
const JWKS_TTL: Duration = Duration::from_secs(3600);

#[derive(Clone)]
pub enum Secret {
    Static(String),
    /// Apple: a short-lived ES256 JWT signed with the team's key.
    Apple(AppleConfig),
}

#[derive(Clone)]
pub struct Provider {
    pub id: &'static str,
    pub label: &'static str,
    client_id: String,
    secret: Secret,
    auth_url: String,
    token_url: String,
    jwks_url: String,
    issuers: Vec<String>,
    scope: &'static str,
    form_post: bool,
}

#[derive(Default)]
pub struct Providers {
    pub list: Vec<Provider>,
    jwks: RwLock<HashMap<&'static str, (Instant, JwkSet)>>,
}

impl Providers {
    pub fn from_config(cfg: &Config) -> Self {
        let mut list = vec![];
        if let Some(g) = &cfg.google {
            list.push(Provider {
                id: "google",
                label: "Google",
                client_id: g.client_id.clone(),
                secret: Secret::Static(g.client_secret.clone()),
                auth_url: "https://accounts.google.com/o/oauth2/v2/auth".into(),
                token_url: "https://oauth2.googleapis.com/token".into(),
                jwks_url: "https://www.googleapis.com/oauth2/v3/certs".into(),
                issuers: vec!["https://accounts.google.com".into(), "accounts.google.com".into()],
                scope: "openid email profile",
                form_post: false,
            });
        }
        if let Some(a) = &cfg.apple {
            list.push(Provider {
                id: "apple",
                label: "Apple",
                client_id: a.services_id.clone(),
                secret: Secret::Apple(a.clone()),
                auth_url: "https://appleid.apple.com/auth/authorize".into(),
                token_url: "https://appleid.apple.com/auth/token".into(),
                jwks_url: "https://appleid.apple.com/auth/keys".into(),
                issuers: vec!["https://appleid.apple.com".into()],
                scope: "name email",
                // Apple requires form_post when asking for name/email.
                form_post: true,
            });
        }
        // Tests point every provider at a local mock: {base}/{id}/{authorize,token,jwks}, issuer {base}/{id}.
        if let Some(base) = &cfg.oidc_endpoint_override {
            for p in &mut list {
                let root = format!("{}/{}", base.trim_end_matches('/'), p.id);
                p.auth_url = format!("{root}/authorize");
                p.token_url = format!("{root}/token");
                p.jwks_url = format!("{root}/jwks");
                p.issuers = vec![root];
            }
        }
        Providers { list, jwks: RwLock::default() }
    }

    pub fn get(&self, id: &str) -> Option<&Provider> {
        self.list.iter().find(|p| p.id == id)
    }

    async fn key(&self, http: &reqwest::Client, p: &Provider, kid: &str) -> anyhow::Result<DecodingKey> {
        {
            let cache = self.jwks.read().await;
            if let Some((at, set)) = cache.get(p.id) {
                if at.elapsed() < JWKS_TTL {
                    if let Some(k) = set.find(kid) {
                        return Ok(DecodingKey::from_jwk(k)?);
                    }
                }
            }
        }
        // Missing or stale (providers rotate keys): refetch once.
        let set: JwkSet = http.get(&p.jwks_url).send().await?.error_for_status()?.json().await?;
        let key = set.find(kid).map(DecodingKey::from_jwk).transpose()?;
        self.jwks.write().await.insert(p.id, (Instant::now(), set));
        key.ok_or_else(|| anyhow::anyhow!("{}: unknown signing key {kid}", p.id))
    }
}

impl Provider {
    fn redirect_uri(&self, cfg: &Config) -> String {
        cfg.url(&format!("/auth/{}/callback", self.id))
    }

    fn client_secret(&self) -> anyhow::Result<String> {
        match &self.secret {
            Secret::Static(s) => Ok(s.clone()),
            Secret::Apple(a) => {
                #[derive(Serialize)]
                struct C<'a> {
                    iss: &'a str,
                    iat: i64,
                    exp: i64,
                    aud: &'a str,
                    sub: &'a str,
                }
                let now = Utc::now().timestamp();
                let mut h = Header::new(Algorithm::ES256);
                h.kid = Some(a.key_id.clone());
                let c = C {
                    iss: &a.team_id,
                    iat: now,
                    exp: now + 300,
                    aud: "https://appleid.apple.com",
                    sub: &a.services_id,
                };
                Ok(jsonwebtoken::encode(&h, &c, &EncodingKey::from_ec_pem(a.private_key.as_bytes())?)?)
            }
        }
    }
}

/// State kept in a cookie between the redirect to the provider and its callback.
#[derive(Serialize, Deserialize)]
struct Flow {
    provider: String,
    state: String,
    nonce: String,
    verifier: String,
    /// Linking to the signed-in account (from /account) instead of signing in.
    link: bool,
    exp: i64,
}

#[derive(Deserialize)]
pub struct StartQuery {
    #[serde(default)]
    link: bool,
}

pub async fn start(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    Path(provider): Path<String>,
    Query(q): Query<StartQuery>,
) -> WebResult<Response> {
    let p = state.oidc.get(&provider).ok_or_else(|| WebError::bad_request("That sign-in method isn't available."))?;
    let flow = Flow {
        provider: p.id.into(),
        state: util::random_token(),
        nonce: util::random_token(),
        verifier: util::random_token(),
        link: q.link,
        exp: Utc::now().timestamp() + FLOW_TTL_SECS,
    };
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(flow.verifier.as_bytes()));
    let mut url = url::Url::parse(&p.auth_url)?;
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", &p.client_id)
        .append_pair("redirect_uri", &p.redirect_uri(&state.cfg))
        .append_pair("scope", p.scope)
        .append_pair("state", &flow.state)
        .append_pair("nonce", &flow.nonce)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256");
    if p.form_post {
        url.query_pairs_mut().append_pair("response_mode", "form_post");
    }
    if p.id == "google" {
        url.query_pairs_mut().append_pair("prompt", "select_account");
    }
    let c = browser::cookie(&state, FLOW_COOKIE, serde_json::to_string(&flow)?, FLOW_TTL_SECS, SameSite::Lax);
    Ok((jar.add(c), Redirect::to(url.as_str())).into_response())
}

#[derive(Deserialize, Default)]
pub struct CallbackParams {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    /// Apple, first sign-in only: `{"name":{"firstName":..,"lastName":..}}`.
    user: Option<String>,
}

pub async fn callback_get(
    st: State<AppState>,
    jar: PrivateCookieJar,
    path: Path<String>,
    Query(q): Query<CallbackParams>,
) -> WebResult<Response> {
    callback(st, jar, path, q).await
}

/// Apple posts the result cross-site, so the browser leaves out our SameSite=Lax
/// cookies. Bounce it to the GET handler as a top-level navigation, which carries them.
pub async fn callback_post(
    State(state): State<AppState>,
    Path(provider): Path<String>,
    Form(f): Form<CallbackParams>,
) -> WebResult<Response> {
    let mut url = url::Url::parse(&state.cfg.url(&format!("/auth/{provider}/callback")))?;
    {
        let mut q = url.query_pairs_mut();
        for (k, v) in [("code", &f.code), ("state", &f.state), ("error", &f.error), ("user", &f.user)] {
            if let Some(v) = v {
                q.append_pair(k, v);
            }
        }
    }
    Ok(Redirect::to(url.as_str()).into_response())
}

#[derive(Deserialize)]
struct TokenResp {
    id_token: String,
}

#[derive(Deserialize)]
struct IdClaims {
    sub: String,
    nonce: Option<String>,
    email: Option<String>,
    #[serde(default, deserialize_with = "bool_or_string")]
    email_verified: bool,
    name: Option<String>,
}

/// Apple sends `email_verified` as the string "true"; Google as a boolean.
fn bool_or_string<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum B {
        B(bool),
        S(String),
    }
    Ok(match Option::<B>::deserialize(d)? {
        Some(B::B(b)) => b,
        Some(B::S(s)) => s == "true",
        None => false,
    })
}

async fn callback(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    Path(provider): Path<String>,
    params: CallbackParams,
) -> WebResult<Response> {
    let flow: Flow = browser::get_json(&jar, FLOW_COOKIE)
        .filter(|f: &Flow| f.provider == provider && f.exp > Utc::now().timestamp())
        .ok_or_else(|| WebError::bad_request("This sign-in attempt expired. Please try again."))?;
    let jar = browser::remove(jar, FLOW_COOKIE);
    if params.error.is_some() {
        // User cancelled at the provider.
        return Ok((jar, Redirect::to(if flow.link { "/account" } else { "/login" })).into_response());
    }
    if params.state.as_deref() != Some(flow.state.as_str()) {
        return Err(WebError::bad_request("Sign-in state didn't match. Please try again."));
    }
    let code = params.code.ok_or_else(|| WebError::bad_request("The provider didn't return a sign-in code."))?;
    let p = state.oidc.get(&provider).ok_or_else(|| WebError::bad_request("Unknown provider."))?;

    let tok: TokenResp = state
        .http
        .post(&p.token_url)
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", &p.redirect_uri(&state.cfg)),
            ("client_id", &p.client_id),
            ("client_secret", &p.client_secret()?),
            ("code_verifier", &flow.verifier),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let kid = jsonwebtoken::decode_header(&tok.id_token)?.kid.ok_or_else(|| anyhow::anyhow!("id_token has no kid"))?;
    let key = state.oidc.key(&state.http, p, &kid).await?;
    let mut v = Validation::new(Algorithm::RS256);
    v.set_audience(&[&p.client_id]);
    v.set_issuer(&p.issuers);
    let claims = jsonwebtoken::decode::<IdClaims>(&tok.id_token, &key, &v)?.claims;
    if claims.nonce.as_deref() != Some(flow.nonce.as_str()) {
        return Err(WebError::bad_request("Sign-in nonce didn't match. Please try again."));
    }

    let name = claims.name.clone().or_else(|| apple_name(params.user.as_deref())).unwrap_or_default();
    let email = claims.email.as_deref().and_then(util::normalize_email).filter(|_| claims.email_verified);

    let linked: Option<(Uuid,)> = sqlx::query_as("SELECT user_id FROM identities WHERE provider = $1 AND subject = $2")
        .bind(p.id)
        .bind(&claims.sub)
        .fetch_optional(&state.db)
        .await?;

    if flow.link {
        let me = browser::current_user(&state, &jar)
            .await?
            .ok_or_else(|| WebError::bad_request("Sign in first, then link accounts from your account page."))?;
        match linked {
            Some((uid,)) if uid != me.id => {
                return Err(WebError::bad_request(format!(
                    "That {} account is already used by a different Lectern account.",
                    p.label
                )))
            }
            Some(_) => {}
            None => link(&state, me.id, p.id, &claims.sub, claims.email.as_deref()).await?,
        }
        return Ok((jar, Redirect::to("/account")).into_response());
    }

    let user = match linked {
        Some((uid,)) => User::by_id(&state.db, uid).await?.ok_or_else(|| anyhow::anyhow!("linked user missing"))?,
        None => {
            let existing = match &email {
                Some(e) => User::by_email(&state.db, e).await?,
                None => None,
            };
            let user = match existing {
                Some(u) => {
                    if u.email_verified_at.is_none() {
                        // Someone signed up with this address but never confirmed it. The
                        // provider just proved ownership, so drop the unconfirmed password.
                        sqlx::query(
                            "UPDATE users SET email_verified_at = now(), password_hash = NULL,
                                              session_epoch = session_epoch + 1 WHERE id = $1",
                        )
                        .bind(u.id)
                        .execute(&state.db)
                        .await?;
                    }
                    u
                }
                None => {
                    if !state.cfg.allow_signups {
                        return Err(WebError::bad_request("This server isn't accepting new accounts."));
                    }
                    User::create(&state.db, email.as_deref(), email.is_some(), None, &name)
                        .await?
                        .ok_or_else(|| anyhow::anyhow!("email taken during sign-up race"))?
                }
            };
            link(&state, user.id, p.id, &claims.sub, claims.email.as_deref()).await?;
            User::by_id(&state.db, user.id).await?.ok_or_else(|| anyhow::anyhow!("user missing"))?
        }
    };
    browser::finish_login(&state, jar, &user).await
}

async fn link(state: &AppState, user_id: Uuid, provider: &str, subject: &str, email: Option<&str>) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO identities(provider, subject, user_id, email) VALUES($1, $2, $3, $4) ON CONFLICT DO NOTHING",
    )
    .bind(provider)
    .bind(subject)
    .bind(user_id)
    .bind(email)
    .execute(&state.db)
    .await?;
    Ok(())
}

fn apple_name(user_json: Option<&str>) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(user_json?).ok()?;
    let n = v.get("name")?;
    let part = |k: &str| n.get(k).and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    let full = format!("{} {}", part("firstName"), part("lastName")).trim().to_string();
    (!full.is_empty()).then_some(full)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_verified_formats() {
        let a: IdClaims = serde_json::from_str(r#"{"sub":"1","email_verified":"true"}"#).unwrap();
        let b: IdClaims = serde_json::from_str(r#"{"sub":"1","email_verified":true}"#).unwrap();
        let c: IdClaims = serde_json::from_str(r#"{"sub":"1"}"#).unwrap();
        assert!(a.email_verified && b.email_verified && !c.email_verified);
    }

    #[test]
    fn apple_user_name() {
        assert_eq!(
            apple_name(Some(r#"{"name":{"firstName":"Ada","lastName":"Lovelace"}}"#)).as_deref(),
            Some("Ada Lovelace")
        );
        assert_eq!(apple_name(Some("{}")), None);
    }
}
