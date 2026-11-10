//! End-to-end tests against a real Postgres. `#[sqlx::test]` creates a fresh
//! database per test from DATABASE_URL (see `mise run db:up`).
mod common;

use std::sync::Arc;

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
};
use common::*;
use lectern_proto::TokenResponse;
use sha2::{Digest, Sha256};
use sqlx::PgPool;

#[sqlx::test(migrations = "./migrations")]
async fn sign_up_sign_in_and_sync(pool: PgPool) {
    let h = setup(pool);
    let t = h.sign_in("ada@example.com").await;
    assert_eq!(t.user.email.as_deref(), Some("ada@example.com"));

    let r = h.sync(&t.access_token, 0, vec![feed("f1", 10)]).await;
    assert_eq!(r.changes.len(), 1);
    assert_eq!(r.cursor, 1);
    assert!(!r.more);

    // Older write loses under LWW; nothing new after the cursor.
    let r = h.sync(&t.access_token, 1, vec![feed("f1", 5)]).await;
    assert!(r.changes.is_empty());

    let me = h.api("GET", "/v1/me", &t.access_token, None).await;
    assert_eq!(me.status, StatusCode::OK);
    let sessions = h.api("GET", "/v1/sessions", &t.access_token, None).await;
    let s: Vec<lectern_proto::SessionInfo> = sessions.json();
    assert_eq!(s.len(), 1);
    assert!(s[0].current);
    assert_eq!(s[0].device_name, "Test laptop");
}

#[sqlx::test(migrations = "./migrations")]
async fn users_are_isolated(pool: PgPool) {
    let h = setup(pool);
    let a = h.sign_in("a@example.com").await;
    let b = h.sign_in("b@example.com").await;

    h.sync(&a.access_token, 0, vec![feed("secret", 1)]).await;
    assert!(h.sync(&b.access_token, 0, vec![]).await.changes.is_empty());

    let bytes = b"%PDF-1.4 a book".to_vec();
    let sha = hex::encode(Sha256::digest(&bytes));
    let put = Request::put(format!("/v1/blobs/{sha}"))
        .header(header::AUTHORIZATION, format!("Bearer {}", a.access_token))
        .body(Body::from(bytes.clone()))
        .unwrap();
    assert_eq!(h.send(None, put).await.status, StatusCode::CREATED);
    assert_eq!(h.api("HEAD", &format!("/v1/blobs/{sha}"), &a.access_token, None).await.status, StatusCode::OK);
    assert_eq!(h.api("HEAD", &format!("/v1/blobs/{sha}"), &b.access_token, None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(h.api("GET", &format!("/v1/blobs/{sha}"), &b.access_token, None).await.status, StatusCode::NOT_FOUND);
    let got = h.api("GET", &format!("/v1/blobs/{sha}"), &a.access_token, None).await;
    assert_eq!(got.body, bytes);

    // Wrong bytes for a hash are rejected.
    let put = Request::put(format!("/v1/blobs/{sha}"))
        .header(header::AUTHORIZATION, format!("Bearer {}", b.access_token))
        .body(Body::from("not the book"))
        .unwrap();
    assert_eq!(h.send(None, put).await.status, StatusCode::BAD_REQUEST);
}

#[sqlx::test(migrations = "./migrations")]
async fn codes_are_single_use_and_pkce_bound(pool: PgPool) {
    let h = setup(pool);
    let code = h.new_account_code("c@example.com").await;
    let bad = h.exchange(&code, "some-other-verifier-some-other-verifier-0123").await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    assert_eq!(bad.json::<serde_json::Value>()["error"], "invalid_grant");
    // The failed attempt consumed the code.
    assert_eq!(h.exchange(&code, VERIFIER).await.status, StatusCode::BAD_REQUEST);
}

#[sqlx::test(migrations = "./migrations")]
async fn refresh_rotation_and_reuse_detection(pool: PgPool) {
    let h = setup(pool);
    let t = h.sign_in("d@example.com").await;

    let r1: TokenResponse = h.refresh(&t.refresh_token).await.json();
    // Retrying the old token right away (lost response) is allowed.
    let r2 = h.refresh(&t.refresh_token).await;
    assert_eq!(r2.status, StatusCode::OK);
    let r2: TokenResponse = r2.json();
    assert_ne!(r1.refresh_token, r2.refresh_token);

    // Long after rotation, presenting the old token revokes the session.
    sqlx::query("UPDATE sessions SET rotated_at = now() - interval '1 hour'").execute(&h.pool).await.unwrap();
    assert_eq!(h.refresh(&t.refresh_token).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(h.refresh(&r2.refresh_token).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(h.api("GET", "/v1/me", &r2.access_token, None).await.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "./migrations")]
async fn revoked_device_is_signed_out(pool: PgPool) {
    let h = setup(pool);
    let t = h.sign_in("e@example.com").await;
    let sessions: Vec<lectern_proto::SessionInfo> = h.api("GET", "/v1/sessions", &t.access_token, None).await.json();
    let del = h.api("DELETE", &format!("/v1/sessions/{}", sessions[0].id), &t.access_token, None).await;
    assert_eq!(del.status, StatusCode::NO_CONTENT);
    assert_eq!(h.api("GET", "/v1/me", &t.access_token, None).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(h.refresh(&t.refresh_token).await.status, StatusCode::BAD_REQUEST);
}

#[sqlx::test(migrations = "./migrations")]
async fn concurrent_syncs_keep_cursor_gapless(pool: PgPool) {
    let h = Arc::new(setup(pool));
    let t = h.sign_in("f@example.com").await;
    let mut tasks = vec![];
    for i in 0..8 {
        let h = h.clone();
        let tok = t.access_token.clone();
        tasks.push(tokio::spawn(async move {
            let recs = (0..5).map(|j| feed(&format!("f{i}-{j}"), 1)).collect();
            h.sync(&tok, 0, recs).await;
        }));
    }
    for task in tasks {
        task.await.unwrap();
    }
    let all = h.sync(&t.access_token, 0, vec![]).await;
    assert_eq!(all.changes.len(), 40);
    assert_eq!(all.cursor, 40);
    let seqs: Vec<i64> = sqlx::query_scalar("SELECT seq FROM records ORDER BY seq").fetch_all(&h.pool).await.unwrap();
    assert_eq!(seqs, (1..=40).collect::<Vec<_>>());
}

#[sqlx::test(migrations = "./migrations")]
async fn wrong_password_and_unverified_email(pool: PgPool) {
    let h = setup(pool);
    let mut b = Browser::default();
    h.post_form(Some(&mut b), "/signup", &[("email", "g@example.com"), ("password", "correct horse battery")]).await;
    let r =
        h.post_form(Some(&mut b), "/login", &[("email", "g@example.com"), ("password", "correct horse battery")]).await;
    assert!(r.text().contains("Confirm your email first"));
    let r = h.post_form(Some(&mut b), "/login", &[("email", "g@example.com"), ("password", "wrong password!!")]).await;
    assert!(r.text().contains("don&#39;t match") || r.text().contains("don't match"), "{}", r.text());
    assert!(!b.cookies.contains_key("lectern_login"));
}

#[sqlx::test(migrations = "./migrations")]
async fn duplicate_signup_does_not_reveal_account(pool: PgPool) {
    let h = setup(pool);
    h.sign_in("h@example.com").await;
    let r = h.post_form(None, "/signup", &[("email", "h@example.com"), ("password", "another password")]).await;
    assert!(r.text().contains("Check your email"));
    assert_eq!(h.outbox.lock().unwrap().last().unwrap().subject, "You already have a Lectern account");
}

#[sqlx::test(migrations = "./migrations")]
async fn password_reset_signs_out_devices(pool: PgPool) {
    let h = setup(pool);
    let t = h.sign_in("i@example.com").await;
    h.post_form(None, "/forgot", &[("email", "i@example.com")]).await;
    let link = h.last_link("http://localhost:8787/reset");
    let token = link.split("token=").nth(1).unwrap();
    let mut b = Browser::default();
    let r = h.post_form(Some(&mut b), "/reset", &[("token", token), ("password", "a brand new password")]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(h.api("GET", "/v1/me", &t.access_token, None).await.status, StatusCode::UNAUTHORIZED);
    // Link is single use.
    let r = h.post_form(Some(&mut b), "/reset", &[("token", token), ("password", "yet another password")]).await;
    assert!(r.text().contains("Link expired"));
}

#[sqlx::test(migrations = "./migrations")]
async fn signups_can_be_closed(pool: PgPool) {
    let h = setup_with(pool, |c| c.allow_signups = false);
    let r = h.post_form(None, "/signup", &[("email", "j@example.com"), ("password", "correct horse battery")]).await;
    assert!(r.text().contains("Sign-ups are closed"));
    assert!(h.outbox.lock().unwrap().is_empty());
}

#[sqlx::test(migrations = "./migrations")]
async fn cross_site_posts_are_blocked(pool: PgPool) {
    let h = setup(pool);
    let req = Request::post("/login")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(header::ORIGIN, "https://evil.example")
        .body(Body::from(form(&[("email", "a@b.c"), ("password", "x")])))
        .unwrap();
    assert_eq!(h.send(None, req).await.status, StatusCode::FORBIDDEN);

    let req = Request::post("/login")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header("sec-fetch-site", "cross-site")
        .body(Body::from(form(&[("email", "a@b.c"), ("password", "x")])))
        .unwrap();
    assert_eq!(h.send(None, req).await.status, StatusCode::FORBIDDEN);

    // What a real browser sends for its own form: Origin may be "null", but
    // Sec-Fetch-Site says same-origin.
    let req = Request::post("/login")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(header::ORIGIN, "null")
        .header("sec-fetch-site", "same-origin")
        .body(Body::from(form(&[("email", "a@b.c"), ("password", "x")])))
        .unwrap();
    assert_eq!(h.send(None, req).await.status, StatusCode::OK);
}

#[sqlx::test(migrations = "./migrations")]
async fn bad_redirect_uri_is_not_followed(pool: PgPool) {
    let h = setup(pool);
    let mut b = Browser::default();
    let r = h.get(&mut b, "/oauth/authorize?response_type=code&client_id=lectern&redirect_uri=https%3A%2F%2Fevil.example%2Fcallback&code_challenge=abc&code_challenge_method=S256&state=s").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.location.is_none());
}

#[sqlx::test(migrations = "./migrations")]
async fn signed_in_browser_gets_consent_screen(pool: PgPool) {
    let h = setup(pool);
    // First sign-in leaves the browser signed in.
    let mut b = Browser::default();
    h.get(&mut b, &h.authorize_url("one")).await;
    h.post_form(Some(&mut b), "/signup", &[("email", "k@example.com"), ("password", "correct horse battery")]).await;
    let link = h.last_link("http://localhost:8787/verify");
    h.get(&mut b, link.trim_start_matches("http://localhost:8787")).await;

    // A second app sign-in on the same browser asks first.
    let r = h.get(&mut b, &h.authorize_url("two")).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.text().contains("Continue as"));
    let r = h.post_form(Some(&mut b), "/oauth/consent", &[("action", "deny")]).await;
    assert!(r.location.unwrap().contains("error=access_denied"));

    h.get(&mut b, &h.authorize_url("three")).await;
    let r = h.post_form(Some(&mut b), "/oauth/consent", &[("action", "allow")]).await;
    let loc = r.location.unwrap();
    assert!(loc.starts_with(REDIRECT) && loc.contains("code=") && loc.contains("state=three"), "{loc}");
}
