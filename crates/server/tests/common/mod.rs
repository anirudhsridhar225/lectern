//! Shared test harness: drives the router in-process like a browser (cookies)
//! and like the app (bearer tokens).
#![allow(dead_code)]
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
    Router,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use http_body_util::BodyExt;
use lectern_proto::{Record, SyncRequest, SyncResponse, TokenResponse};
use lectern_server::{
    app::{router, AppState},
    config::Config,
    mail::{Email, Mailer},
};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tower::ServiceExt;

pub const REDIRECT: &str = "http://127.0.0.1:5555/callback";
pub const VERIFIER: &str = "a-pkce-verifier-that-is-long-enough-for-the-spec-0123456789";

pub struct Harness {
    pub app: Router,
    pub outbox: Arc<Mutex<Vec<Email>>>,
    pub pool: PgPool,
    pub blob_dir: std::path::PathBuf,
}

/// A browser: remembers cookies between requests.
#[derive(Default)]
pub struct Browser {
    pub cookies: HashMap<String, String>,
}

pub struct Resp {
    pub status: StatusCode,
    pub location: Option<String>,
    pub body: Vec<u8>,
}

impl Resp {
    pub fn json<T: serde::de::DeserializeOwned>(&self) -> T {
        serde_json::from_slice(&self.body).unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&self.body)))
    }
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

pub fn setup_with(pool: PgPool, tweak: impl FnOnce(&mut Config)) -> Harness {
    let dir = std::env::temp_dir().join(format!("lectern-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut cfg = Config::for_tests(String::new(), dir.clone());
    tweak(&mut cfg);
    let outbox = Arc::new(Mutex::new(vec![]));
    let state = AppState::new(cfg, pool.clone(), Mailer::Memory(outbox.clone())).unwrap();
    Harness { app: router(state), outbox, pool, blob_dir: dir }
}

pub fn setup(pool: PgPool) -> Harness {
    setup_with(pool, |_| {})
}

pub fn challenge() -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(VERIFIER.as_bytes()))
}

pub fn form(pairs: &[(&str, &str)]) -> String {
    url::form_urlencoded::Serializer::new(String::new()).extend_pairs(pairs).finish()
}

impl Harness {
    pub fn blob_dir(&self) -> &std::path::Path {
        &self.blob_dir
    }

    pub async fn send(&self, b: Option<&mut Browser>, req: Request<Body>) -> Resp {
        let mut req = req;
        if let Some(b) = &b {
            let c: Vec<String> = b.cookies.iter().map(|(k, v)| format!("{k}={v}")).collect();
            if !c.is_empty() {
                req.headers_mut().insert(header::COOKIE, c.join("; ").parse().unwrap());
            }
        }
        let res = self.app.clone().oneshot(req).await.unwrap();
        if let Some(b) = b {
            for sc in res.headers().get_all(header::SET_COOKIE) {
                let sc = sc.to_str().unwrap();
                let (kv, _) = sc.split_once(';').unwrap_or((sc, ""));
                let (k, v) = kv.split_once('=').unwrap();
                if v.is_empty() || sc.contains("Max-Age=0") {
                    b.cookies.remove(k);
                } else {
                    b.cookies.insert(k.into(), v.into());
                }
            }
        }
        let status = res.status();
        let location = res.headers().get(header::LOCATION).map(|v| v.to_str().unwrap().to_string());
        let body = res.into_body().collect().await.unwrap().to_bytes().to_vec();
        Resp { status, location, body }
    }

    pub async fn get(&self, b: &mut Browser, uri: &str) -> Resp {
        self.send(Some(b), Request::get(uri).body(Body::empty()).unwrap()).await
    }

    pub async fn post_form(&self, b: Option<&mut Browser>, uri: &str, pairs: &[(&str, &str)]) -> Resp {
        let req = Request::post(uri)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Body::from(form(pairs)))
            .unwrap();
        self.send(b, req).await
    }

    pub async fn api(&self, method: &str, uri: &str, token: &str, body: Option<serde_json::Value>) -> Resp {
        let mut r = Request::builder().method(method).uri(uri).header(header::AUTHORIZATION, format!("Bearer {token}"));
        let body = match body {
            Some(v) => {
                r = r.header(header::CONTENT_TYPE, "application/json");
                Body::from(v.to_string())
            }
            None => Body::empty(),
        };
        self.send(None, r.body(body).unwrap()).await
    }

    pub fn last_link(&self, path: &str) -> String {
        let outbox = self.outbox.lock().unwrap();
        let body = &outbox.last().expect("an email was sent").body;
        let start = body.find(path).expect("link in email");
        body[start..].split_whitespace().next().unwrap().to_string()
    }

    pub fn authorize_url(&self, state: &str) -> String {
        format!(
            "/oauth/authorize?{}",
            form(&[
                ("response_type", "code"),
                ("client_id", "lectern"),
                ("redirect_uri", REDIRECT),
                ("code_challenge", &challenge()),
                ("code_challenge_method", "S256"),
                ("state", state),
                ("device_name", "Test laptop"),
            ])
        )
    }

    /// Full app sign-in for a new account: authorize → sign up → verify email → code.
    pub async fn new_account_code(&self, email: &str) -> String {
        let mut b = Browser::default();
        let r = self.get(&mut b, &self.authorize_url("xyz")).await;
        assert_eq!(r.status, StatusCode::SEE_OTHER);
        assert_eq!(r.location.as_deref(), Some("/login"));
        let r =
            self.post_form(Some(&mut b), "/signup", &[("email", email), ("password", "correct horse battery")]).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.text());
        let link = self.last_link("http://localhost:8787/verify");
        let r = self.get(&mut b, link.trim_start_matches("http://localhost:8787")).await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.text());
        let to = url::Url::parse(r.location.as_deref().unwrap()).unwrap();
        assert!(to.as_str().starts_with(REDIRECT), "{to}");
        let q: HashMap<_, _> = to.query_pairs().into_owned().collect();
        assert_eq!(q["state"], "xyz");
        q["code"].clone()
    }

    pub async fn exchange(&self, code: &str, verifier: &str) -> Resp {
        self.post_form(
            None,
            "/oauth/token",
            &[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("code_verifier", verifier),
                ("redirect_uri", REDIRECT),
                ("client_id", "lectern"),
            ],
        )
        .await
    }

    pub async fn sign_in(&self, email: &str) -> TokenResponse {
        let code = self.new_account_code(email).await;
        let r = self.exchange(&code, VERIFIER).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.text());
        r.json()
    }

    pub async fn refresh(&self, rt: &str) -> Resp {
        self.post_form(None, "/oauth/token", &[("grant_type", "refresh_token"), ("refresh_token", rt)]).await
    }

    pub async fn sync(&self, token: &str, since: i64, changes: Vec<Record>) -> SyncResponse {
        let r = self
            .api("POST", "/v1/sync", token, Some(serde_json::to_value(SyncRequest { since, changes }).unwrap()))
            .await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.text());
        r.json()
    }
}

pub fn feed(id: &str, updated_at: i64) -> Record {
    Record {
        kind: "feed".into(),
        id: id.into(),
        updated_at,
        device_id: "dev-a".into(),
        deleted: false,
        data: json!({"url": format!("https://example.com/{id}.xml"), "title": id, "site_url": "", "folder": ""}),
    }
}
