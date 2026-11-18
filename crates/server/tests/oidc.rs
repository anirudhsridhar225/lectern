//! "Continue with Google / Apple" against a local mock OpenID provider that
//! signs real ID tokens (RS256) and checks what the server sends it.
mod common;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
    Form, Json, Router,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use common::*;
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use lectern_proto::TokenResponse;
use lectern_server::config::{AppleConfig, GoogleConfig};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::PgPool;

const RSA: &str = include_str!("fixtures/oidc_rsa.pem");
const JWKS: &str = include_str!("fixtures/oidc_jwks.json");
const APPLE_P8: &str = include_str!("fixtures/apple_key.p8");
const APPLE_PUB: &str = include_str!("fixtures/apple_key_pub.pem");

#[derive(Default)]
struct MockState {
    /// code -> ID token claims to return for it
    codes: HashMap<String, Value>,
    /// last form posted to /token, per provider
    token_requests: HashMap<String, HashMap<String, String>>,
}

#[derive(Clone)]
struct Mock {
    base: String,
    st: Arc<Mutex<MockState>>,
}

async fn token(
    State(m): State<Mock>,
    Path(id): Path<String>,
    Form(f): Form<HashMap<String, String>>,
) -> (StatusCode, Json<Value>) {
    let mut st = m.st.lock().unwrap();
    st.token_requests.insert(id.clone(), f.clone());
    let secret_ok = match id.as_str() {
        "google" => f.get("client_secret").map(String::as_str) == Some("google-secret"),
        "apple" => {
            // Apple's client secret: ES256 JWT from the team key.
            let mut v = Validation::new(Algorithm::ES256);
            v.set_audience(&["https://appleid.apple.com"]);
            v.set_issuer(&["TEAM123"]);
            let key = DecodingKey::from_ec_pem(APPLE_PUB.as_bytes()).unwrap();
            jsonwebtoken::decode::<Value>(f.get("client_secret").map(String::as_str).unwrap_or(""), &key, &v)
                .is_ok_and(|d| d.claims["sub"] == "com.example.lectern.web")
        }
        _ => false,
    };
    if !secret_ok {
        return (StatusCode::UNAUTHORIZED, Json(json!({"error": "invalid_client"})));
    }
    let Some(claims) = f.get("code").and_then(|c| st.codes.remove(c)) else {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": "invalid_grant"})));
    };
    let mut h = Header::new(Algorithm::RS256);
    h.kid = Some("test-key".into());
    let id_token = jsonwebtoken::encode(&h, &claims, &EncodingKey::from_rsa_pem(RSA.as_bytes()).unwrap()).unwrap();
    (StatusCode::OK, Json(json!({"access_token": "x", "token_type": "Bearer", "id_token": id_token})))
}

async fn start_mock() -> Mock {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let m = Mock { base, st: Default::default() };
    let app = Router::new()
        .route("/{id}/token", post(token))
        .route("/{id}/jwks", get(|| async { ([("content-type", "application/json")], JWKS) }))
        .with_state(m.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    m
}

async fn setup(pool: PgPool) -> (Harness, Mock) {
    let mock = start_mock().await;
    let base = mock.base.clone();
    let h = setup_with(pool, |c| {
        c.google = Some(GoogleConfig { client_id: "google-client".into(), client_secret: "google-secret".into() });
        c.apple = Some(AppleConfig {
            services_id: "com.example.lectern.web".into(),
            team_id: "TEAM123".into(),
            key_id: "KEY123".into(),
            private_key: APPLE_P8.into(),
        });
        c.oidc_endpoint_override = Some(base);
    });
    (h, mock)
}

struct Started {
    state: String,
    nonce: String,
    challenge: String,
    redirect_uri: String,
    response_mode: Option<String>,
}

/// GET /auth/{p}/start and parse the redirect to the provider.
async fn start(h: &Harness, b: &mut Browser, provider: &str, link: bool) -> Started {
    let uri = if link { format!("/auth/{provider}/start?link=true") } else { format!("/auth/{provider}/start") };
    let r = h.get(b, &uri).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.text());
    let u = url::Url::parse(r.location.as_deref().unwrap()).unwrap();
    assert!(u.path().ends_with(&format!("/{provider}/authorize")), "{u}");
    let q: HashMap<_, _> = u.query_pairs().into_owned().collect();
    assert_eq!(q["code_challenge_method"], "S256");
    Started {
        state: q["state"].clone(),
        nonce: q["nonce"].clone(),
        challenge: q["code_challenge"].clone(),
        redirect_uri: q["redirect_uri"].clone(),
        response_mode: q.get("response_mode").cloned(),
    }
}

fn claims(
    m: &Mock,
    provider: &str,
    client_id: &str,
    sub: &str,
    email: Option<&str>,
    verified: Value,
    nonce: &str,
) -> Value {
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let mut c = json!({
        "iss": format!("{}/{provider}", m.base), "aud": client_id, "sub": sub,
        "iat": now, "exp": now + 600, "nonce": nonce, "email_verified": verified,
    });
    if let Some(e) = email {
        c["email"] = json!(e);
    }
    c
}

/// Provider says yes: register `code` with the mock and hit our callback.
async fn finish(h: &Harness, b: &mut Browser, m: &Mock, provider: &str, s: &Started, claims: Value) -> Resp {
    let code = format!("code-{}", uuid::Uuid::new_v4());
    m.st.lock().unwrap().codes.insert(code.clone(), claims);
    let r = h.get(b, &format!("/auth/{provider}/callback?code={code}&state={}", s.state)).await;
    // PKCE towards the provider: the verifier we sent matches the challenge we advertised.
    if let Some(form) = m.st.lock().unwrap().token_requests.get(provider) {
        if form.get("code") == Some(&code) {
            let v = &form["code_verifier"];
            assert_eq!(URL_SAFE_NO_PAD.encode(Sha256::digest(v.as_bytes())), s.challenge);
            assert_eq!(form["redirect_uri"], s.redirect_uri);
        }
    }
    r
}

/// App starts sign-in, user picks Google: returns the app's token response.
async fn google_app_sign_in(h: &Harness, m: &Mock, sub: &str, email: Option<&str>, verified: bool) -> TokenResponse {
    let mut b = Browser::default();
    h.get(&mut b, &h.authorize_url("st")).await;
    let login = h.get(&mut b, "/login").await;
    assert!(login.text().contains("Continue with Google") && login.text().contains("Continue with Apple"));
    let s = start(h, &mut b, "google", false).await;
    let mut c = claims(m, "google", "google-client", sub, email, json!(verified), &s.nonce);
    c["name"] = json!("Grace Hopper");
    let r = finish(h, &mut b, m, "google", &s, c).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.text());
    let to = url::Url::parse(r.location.as_deref().unwrap()).unwrap();
    let q: HashMap<_, _> = to.query_pairs().into_owned().collect();
    let t = h.exchange(&q["code"], VERIFIER).await;
    assert_eq!(t.status, StatusCode::OK, "{}", t.text());
    t.json()
}

#[sqlx::test(migrations = "./migrations")]
async fn google_creates_account_and_signs_in_again(pool: PgPool) {
    let (h, m) = setup(pool).await;
    let t = google_app_sign_in(&h, &m, "g-1", Some("grace@example.com"), true).await;
    assert_eq!(t.user.email.as_deref(), Some("grace@example.com"));
    assert_eq!(t.user.display_name, "Grace Hopper");
    // Same Google account later -> same Lectern user.
    let again = google_app_sign_in(&h, &m, "g-1", Some("grace@example.com"), true).await;
    assert_eq!(again.user.id, t.user.id);
}

#[sqlx::test(migrations = "./migrations")]
async fn google_links_to_verified_password_account(pool: PgPool) {
    let (h, m) = setup(pool).await;
    let pw = h.sign_in("same@example.com").await;
    let g = google_app_sign_in(&h, &m, "g-2", Some("same@example.com"), true).await;
    assert_eq!(g.user.id, pw.user.id);
}

#[sqlx::test(migrations = "./migrations")]
async fn google_takes_over_unconfirmed_signup(pool: PgPool) {
    let (h, m) = setup(pool).await;
    // Someone registers the address but never confirms it.
    h.post_form(None, "/signup", &[("email", "victim@example.com"), ("password", "squatter password")]).await;
    let g = google_app_sign_in(&h, &m, "g-3", Some("victim@example.com"), true).await;
    assert_eq!(g.user.email.as_deref(), Some("victim@example.com"));
    // The squatter's password no longer works.
    let mut b = Browser::default();
    let r = h
        .post_form(Some(&mut b), "/login", &[("email", "victim@example.com"), ("password", "squatter password")])
        .await;
    assert!(r.text().contains("match"), "{}", r.text());
}

#[sqlx::test(migrations = "./migrations")]
async fn unverified_provider_email_is_not_trusted(pool: PgPool) {
    let (h, m) = setup(pool).await;
    let pw = h.sign_in("owner@example.com").await;
    let g = google_app_sign_in(&h, &m, "g-4", Some("owner@example.com"), false).await;
    assert_ne!(g.user.id, pw.user.id);
    assert_eq!(g.user.email, None);
}

#[sqlx::test(migrations = "./migrations")]
async fn bad_id_tokens_are_rejected(pool: PgPool) {
    let (h, m) = setup(pool).await;
    let mut b = Browser::default();

    let s = start(&h, &mut b, "google", false).await;
    let r = finish(
        &h,
        &mut b,
        &m,
        "google",
        &s,
        claims(&m, "google", "google-client", "x", None, json!(true), "wrong-nonce"),
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "nonce");

    let s = start(&h, &mut b, "google", false).await;
    let r =
        finish(&h, &mut b, &m, "google", &s, claims(&m, "google", "someone-else", "x", None, json!(true), &s.nonce))
            .await;
    assert_eq!(r.status, StatusCode::INTERNAL_SERVER_ERROR, "audience");

    let s = start(&h, &mut b, "google", false).await;
    let mut c = claims(&m, "google", "google-client", "x", None, json!(true), &s.nonce);
    c["iss"] = json!("https://evil.example");
    assert_eq!(finish(&h, &mut b, &m, "google", &s, c).await.status, StatusCode::INTERNAL_SERVER_ERROR, "issuer");

    let s = start(&h, &mut b, "google", false).await;
    let r = h.get(&mut b, "/auth/google/callback?code=c&state=not-the-state").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "state");
    let _ = s;

    let users: i64 = sqlx::query_scalar("SELECT count(*) FROM users").fetch_one(&h.pool).await.unwrap();
    assert_eq!(users, 0);
}

#[sqlx::test(migrations = "./migrations")]
async fn apple_form_post_and_client_secret(pool: PgPool) {
    let (h, m) = setup(pool).await;
    let mut b = Browser::default();
    h.get(&mut b, &h.authorize_url("apple-st")).await;
    let s = start(&h, &mut b, "apple", false).await;
    assert_eq!(s.response_mode.as_deref(), Some("form_post"));

    let code = "apple-code";
    // Apple sends email_verified as a string.
    m.st.lock().unwrap().codes.insert(
        code.into(),
        claims(
            &m,
            "apple",
            "com.example.lectern.web",
            "apple-1",
            Some("tim@privaterelay.example"),
            json!("true"),
            &s.nonce,
        ),
    );
    // Cross-site POST from Apple carries no cookies; the server bounces it to a GET.
    let user = r#"{"name":{"firstName":"Tim","lastName":"Apple"}}"#;
    let r = h.post_form(None, "/auth/apple/callback", &[("code", code), ("state", &s.state), ("user", user)]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let bounce = r.location.unwrap();
    let path = bounce.trim_start_matches("http://localhost:8787");
    let r = h.get(&mut b, path).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.text());
    let to = url::Url::parse(r.location.as_deref().unwrap()).unwrap();
    let q: HashMap<_, _> = to.query_pairs().into_owned().collect();
    assert_eq!(q["state"], "apple-st");
    let t: TokenResponse = h.exchange(&q["code"], VERIFIER).await.json();
    assert_eq!(t.user.display_name, "Tim Apple");
    assert_eq!(t.user.email.as_deref(), Some("tim@privaterelay.example"));
}

#[sqlx::test(migrations = "./migrations")]
async fn link_and_unlink_from_account_page(pool: PgPool) {
    let (h, m) = setup(pool).await;
    // Signed-in browser (password account).
    let mut b = Browser::default();
    h.get(&mut b, &h.authorize_url("x")).await;
    h.post_form(Some(&mut b), "/signup", &[("email", "linker@example.com"), ("password", "correct horse battery")])
        .await;
    let link = h.last_link("http://localhost:8787/verify");
    h.get(&mut b, link.trim_start_matches("http://localhost:8787")).await;

    let s = start(&h, &mut b, "google", true).await;
    let r = finish(
        &h,
        &mut b,
        &m,
        "google",
        &s,
        claims(&m, "google", "google-client", "g-link", Some("other@gmail.example"), json!(true), &s.nonce),
    )
    .await;
    assert_eq!(r.location.as_deref(), Some("/account"));
    let page = h.get(&mut b, "/account").await.text();
    assert!(page.contains("other@gmail.example") && page.contains("Unlink"), "{page}");

    // Google sign-in now reaches the password account.
    let g = google_app_sign_in(&h, &m, "g-link", Some("other@gmail.example"), true).await;
    assert_eq!(g.user.email.as_deref(), Some("linker@example.com"));

    let r = h.post_form(Some(&mut b), "/account/identities/google/delete", &[]).await;
    assert_eq!(r.location.as_deref(), Some("/account"));
    assert!(!h.get(&mut b, "/account").await.text().contains("other@gmail.example"));
}

#[sqlx::test(migrations = "./migrations")]
async fn cannot_unlink_only_sign_in_method(pool: PgPool) {
    let (h, m) = setup(pool).await;
    let mut b = Browser::default();
    let s = start(&h, &mut b, "google", false).await;
    finish(
        &h,
        &mut b,
        &m,
        "google",
        &s,
        claims(&m, "google", "google-client", "solo", Some("solo@example.com"), json!(true), &s.nonce),
    )
    .await;
    let r = h.post_form(Some(&mut b), "/account/identities/google/delete", &[]).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.text().contains("only way to sign in"));
}

#[sqlx::test(migrations = "./migrations")]
async fn account_deletion_removes_data_and_orphan_files(pool: PgPool) {
    let (h, _m) = setup(pool).await;
    let a = h.sign_in("del@example.com").await;
    let other = h.sign_in("keep@example.com").await;
    let put = |tok: &str, bytes: &'static [u8]| {
        let sha = hex::encode(Sha256::digest(bytes));
        let req = axum::http::Request::put(format!("/v1/blobs/{sha}"))
            .header("authorization", format!("Bearer {tok}"))
            .body(axum::body::Body::from(bytes))
            .unwrap();
        (sha, req)
    };
    let (only_a, r1) = put(&a.access_token, b"only a has this");
    let (shared, r2) = put(&a.access_token, b"both have this");
    let (_, r3) = put(&other.access_token, b"both have this");
    for r in [r1, r2, r3] {
        assert_eq!(h.send(None, r).await.status, StatusCode::CREATED);
    }
    h.sync(&a.access_token, 0, vec![feed("f", 1)]).await;

    // Browser signed in as `a` (sign in with password), then delete.
    let mut b = Browser::default();
    h.post_form(Some(&mut b), "/login", &[("email", "del@example.com"), ("password", "correct horse battery")]).await;
    assert!(h.get(&mut b, "/account/delete").await.text().contains("DELETE"));
    let r = h.post_form(Some(&mut b), "/account/delete", &[("confirm", "DELETE")]).await;
    assert!(r.text().contains("Account deleted"), "{}", r.text());

    assert_eq!(h.api("GET", "/v1/me", &a.access_token, None).await.status, StatusCode::UNAUTHORIZED);
    let blobs: Vec<String> = sqlx::query_scalar("SELECT sha FROM blobs").fetch_all(&h.pool).await.unwrap();
    assert_eq!(blobs, vec![shared.clone()]);
    assert!(!h.blob_dir().join(&only_a).exists());
    assert!(h.blob_dir().join(&shared).exists());
    assert_eq!(h.api("GET", &format!("/v1/blobs/{shared}"), &other.access_token, None).await.status, StatusCode::OK);
    let records: i64 = sqlx::query_scalar("SELECT count(*) FROM records").fetch_one(&h.pool).await.unwrap();
    assert_eq!(records, 0);
}
