use std::{
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use axum::{
    extract::{DefaultBodyLimit, FromRef},
    routing::get,
    Router,
};
use axum_extra::extract::cookie::Key;
use sqlx::PgPool;
use tower_governor::{
    governor::GovernorConfigBuilder,
    key_extractor::{KeyExtractor, PeerIpKeyExtractor, SmartIpKeyExtractor},
    GovernorError, GovernorLayer,
};
use webauthn_rs::{Webauthn, WebauthnBuilder};

use crate::{api, auth, config::Config, mail::Mailer, web};

#[derive(Clone)]
pub struct AppState(pub Arc<Inner>);

pub struct Inner {
    pub cfg: Config,
    pub db: PgPool,
    pub mailer: Mailer,
    pub webauthn: Webauthn,
    pub http: reqwest::Client,
    pub cookie_key: Key,
    pub oidc: auth::oidc::Providers,
}

impl std::ops::Deref for AppState {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl FromRef<AppState> for Key {
    fn from_ref(s: &AppState) -> Key {
        s.cookie_key.clone()
    }
}

impl AppState {
    pub fn new(cfg: Config, db: PgPool, mailer: Mailer) -> anyhow::Result<Self> {
        let rp_id = cfg
            .public_url
            .host_str()
            .ok_or_else(|| anyhow::anyhow!("LECTERN_PUBLIC_URL has no host"))?
            .to_string();
        let webauthn = WebauthnBuilder::new(&rp_id, &cfg.public_url)?.rp_name("Lectern").build()?;
        let http = reqwest::Client::builder()
            .user_agent(concat!("lectern-server/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(20))
            .build()?;
        let cookie_key = Key::from(&cfg.cookie_key);
        let oidc = auth::oidc::Providers::from_config(&cfg);
        Ok(AppState(Arc::new(Inner { cfg, db, mailer, webauthn, http, cookie_key, oidc })))
    }
}

pub fn router(state: AppState) -> Router {
    let mut auth = Router::new().merge(auth::oauth::routes()).merge(web::auth_routes());
    if state.cfg.rate_limit {
        // Sign-in, sign-up, reset and token endpoints: 1 request/s per IP, bursts of 20.
        let gov = GovernorConfigBuilder::default()
            .per_second(1)
            .burst_size(20)
            .key_extractor(ClientIp { trust_proxy: state.cfg.behind_proxy })
            .finish()
            .expect("valid rate-limit config");
        auth = auth.layer(GovernorLayer::new(Arc::new(gov)));
    }

    let app = Router::new()
        .route("/health", get(|| async { "ok" }))
        .merge(auth)
        .merge(web::routes())
        .nest("/v1", api::routes())
        .layer(axum::middleware::from_fn_with_state(state.clone(), web::same_origin));
    web::with_security_headers(app)
        .layer(DefaultBodyLimit::max(1024 * 1024 * 1024))
        .layer(tower_http::trace::TraceLayer::new_for_http())
        .with_state(state)
}

/// Client IP for rate limiting: the TCP peer, or `X-Forwarded-For`/`Forwarded`
/// when the server runs behind a reverse proxy (`LECTERN_BEHIND_PROXY=true`).
#[derive(Clone)]
struct ClientIp {
    trust_proxy: bool,
}

impl KeyExtractor for ClientIp {
    type Key = IpAddr;
    fn extract<T>(&self, req: &axum::http::Request<T>) -> Result<IpAddr, GovernorError> {
        if self.trust_proxy {
            SmartIpKeyExtractor.extract(req)
        } else {
            PeerIpKeyExtractor.extract(req)
        }
    }
}

pub async fn serve(state: AppState) -> anyhow::Result<()> {
    let addr = state.cfg.addr.clone();
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!("lectern server listening on {addr}, public URL {}", state.cfg.public_url);
    axum::serve(listener, router(state).into_make_service_with_connect_info::<SocketAddr>()).await?;
    Ok(())
}
