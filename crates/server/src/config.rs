//! Server configuration, read from environment variables (see docs/building.md).
use std::path::PathBuf;

use anyhow::{bail, Context};
use sha2::{Digest, Sha256, Sha512};
use url::Url;

#[derive(Clone)]
pub struct Config {
    /// Public base URL, e.g. `https://sync.example.com`. Used for links in emails,
    /// OAuth redirect URIs and as the WebAuthn relying-party origin.
    pub public_url: Url,
    pub addr: String,
    pub database_url: String,
    pub blob_dir: PathBuf,
    /// HMAC key for access tokens.
    pub jwt_key: Vec<u8>,
    /// 64-byte key for encrypted browser cookies.
    pub cookie_key: Vec<u8>,
    pub allow_signups: bool,
    pub smtp: Option<SmtpConfig>,
    pub google: Option<GoogleConfig>,
    pub apple: Option<AppleConfig>,
    /// Trust `X-Forwarded-For` for rate limiting (set when behind a reverse proxy).
    pub behind_proxy: bool,
    /// Rate-limit auth endpoints (always on outside tests).
    pub rate_limit: bool,
    /// Tests only: serve every OIDC provider from this base URL (a local mock).
    pub oidc_endpoint_override: Option<String>,
}

#[derive(Clone)]
pub struct SmtpConfig {
    pub url: String,
    pub from: String,
}

#[derive(Clone)]
pub struct GoogleConfig {
    pub client_id: String,
    pub client_secret: String,
}

#[derive(Clone)]
pub struct AppleConfig {
    /// The Services ID (used as OAuth client_id).
    pub services_id: String,
    pub team_id: String,
    pub key_id: String,
    /// Contents of the `.p8` private key (PEM).
    pub private_key: String,
}

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn flag(name: &str, default: bool) -> anyhow::Result<bool> {
    match var(name).as_deref().map(str::to_ascii_lowercase).as_deref() {
        None => Ok(default),
        Some("1" | "true" | "yes" | "on") => Ok(true),
        Some("0" | "false" | "no" | "off") => Ok(false),
        Some(v) => bail!("{name}: expected true/false, got {v:?}"),
    }
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let public_url: Url = var("LECTERN_PUBLIC_URL")
            .context("LECTERN_PUBLIC_URL must be set (e.g. https://sync.example.com)")?
            .parse()
            .context("LECTERN_PUBLIC_URL is not a valid URL")?;
        let secret = var("LECTERN_SECRET").context("LECTERN_SECRET must be set (try: openssl rand -hex 32)")?;
        if secret.len() < 32 {
            bail!("LECTERN_SECRET must be at least 32 characters");
        }
        let data = PathBuf::from(var("LECTERN_DATA").unwrap_or_else(|| "sync-data".into()));

        let smtp = match (var("LECTERN_SMTP_URL"), var("LECTERN_SMTP_FROM")) {
            (Some(url), Some(from)) => Some(SmtpConfig { url, from }),
            (None, None) => None,
            _ => bail!("set both LECTERN_SMTP_URL and LECTERN_SMTP_FROM, or neither"),
        };
        let google = match (var("LECTERN_GOOGLE_CLIENT_ID"), var("LECTERN_GOOGLE_CLIENT_SECRET")) {
            (Some(client_id), Some(client_secret)) => Some(GoogleConfig { client_id, client_secret }),
            (None, None) => None,
            _ => bail!("set both LECTERN_GOOGLE_CLIENT_ID and LECTERN_GOOGLE_CLIENT_SECRET, or neither"),
        };
        let apple_key = match (var("LECTERN_APPLE_PRIVATE_KEY"), var("LECTERN_APPLE_PRIVATE_KEY_FILE")) {
            (Some(k), _) => Some(k.replace("\\n", "\n")),
            (None, Some(path)) => Some(std::fs::read_to_string(&path).with_context(|| format!("reading {path}"))?),
            (None, None) => None,
        };
        let apple = match (
            var("LECTERN_APPLE_SERVICES_ID"),
            var("LECTERN_APPLE_TEAM_ID"),
            var("LECTERN_APPLE_KEY_ID"),
            apple_key,
        ) {
            (Some(services_id), Some(team_id), Some(key_id), Some(private_key)) => {
                Some(AppleConfig { services_id, team_id, key_id, private_key })
            }
            (None, None, None, None) => None,
            _ => bail!("Apple sign-in needs LECTERN_APPLE_SERVICES_ID, _TEAM_ID, _KEY_ID and _PRIVATE_KEY(_FILE)"),
        };

        Ok(Config {
            public_url,
            addr: var("LECTERN_ADDR").unwrap_or_else(|| "0.0.0.0:8787".into()),
            database_url: var("DATABASE_URL").context("DATABASE_URL must be set (postgres://…)")?,
            blob_dir: data.join("blobs"),
            jwt_key: Sha256::digest(format!("lectern-jwt:{secret}")).to_vec(),
            cookie_key: Sha512::digest(format!("lectern-cookie:{secret}")).to_vec(),
            allow_signups: flag("LECTERN_ALLOW_SIGNUPS", true)?,
            behind_proxy: flag("LECTERN_BEHIND_PROXY", false)?,
            rate_limit: true,
            oidc_endpoint_override: None,
            smtp,
            google,
            apple,
        })
    }

    /// Absolute URL for a server path (`path` starts with `/`).
    pub fn url(&self, path: &str) -> String {
        format!("{}{}", self.public_url.as_str().trim_end_matches('/'), path)
    }

    /// Cookies get the `Secure` flag unless the server is plain-HTTP (local dev).
    pub fn secure_cookies(&self) -> bool {
        self.public_url.scheme() == "https"
    }

    /// Config for tests: no SMTP, no providers.
    pub fn for_tests(database_url: String, blob_dir: PathBuf) -> Self {
        let secret = "test-secret-test-secret-test-secret";
        Config {
            public_url: "http://localhost:8787".parse().unwrap(),
            addr: "127.0.0.1:0".into(),
            database_url,
            blob_dir,
            jwt_key: Sha256::digest(format!("lectern-jwt:{secret}")).to_vec(),
            cookie_key: Sha512::digest(format!("lectern-cookie:{secret}")).to_vec(),
            allow_signups: true,
            behind_proxy: false,
            rate_limit: false,
            oidc_endpoint_override: None,
            smtp: None,
            google: None,
            apple: None,
        }
    }
}
