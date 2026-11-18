use askama::Template;
use axum_extra::extract::PrivateCookieJar;
use time::{macros::format_description, OffsetDateTime, UtcOffset};
use uuid::Uuid;

use crate::{
    app::AppState,
    auth::{browser, password::MIN_PASSWORD},
    db::User,
};

pub struct ProviderLink {
    pub id: String,
    pub label: String,
}

fn providers(state: &AppState) -> Vec<ProviderLink> {
    state.oidc.list.iter().map(|p| ProviderLink { id: p.id.into(), label: p.label.into() }).collect()
}

/// "Signing in to Lectern on <device>" banner when an app is waiting.
fn app_device(jar: &PrivateCookieJar) -> Option<String> {
    browser::authz(jar).map(|r| if r.device_name.is_empty() { "this device".into() } else { r.device_name })
}

#[derive(Template)]
#[template(path = "login.html")]
pub struct Login {
    pub providers: Vec<ProviderLink>,
    pub signups: bool,
    pub device: Option<String>,
    pub email: String,
    pub error: Option<String>,
}

impl Login {
    pub fn new(state: &AppState, jar: &PrivateCookieJar) -> Self {
        Login {
            providers: providers(state),
            signups: state.cfg.allow_signups,
            device: app_device(jar),
            email: String::new(),
            error: None,
        }
    }
    pub fn with_email(mut self, email: &str) -> Self {
        self.email = email.trim().to_string();
        self
    }
    pub fn with_error(mut self, e: &str) -> Self {
        self.error = Some(e.into());
        self
    }
}

#[derive(Template)]
#[template(path = "signup.html")]
pub struct Signup {
    pub providers: Vec<ProviderLink>,
    pub device: Option<String>,
    pub email: String,
    pub name: String,
    pub min: usize,
    pub error: Option<String>,
}

impl Signup {
    pub fn new(state: &AppState, jar: &PrivateCookieJar) -> Self {
        Signup {
            providers: providers(state),
            device: app_device(jar),
            email: String::new(),
            name: String::new(),
            min: MIN_PASSWORD,
            error: None,
        }
    }
    pub fn with(mut self, email: &str, name: &str) -> Self {
        self.email = email.trim().into();
        self.name = name.trim().into();
        self
    }
    pub fn with_error(mut self, e: &str) -> Self {
        self.error = Some(e.into());
        self
    }
}

#[derive(Template)]
#[template(path = "forgot.html")]
pub struct Forgot {}

#[derive(Template)]
#[template(path = "reset.html")]
pub struct Reset {
    pub token: String,
    pub error: Option<String>,
    pub min: usize,
}

#[derive(Template)]
#[template(path = "message.html")]
pub struct Message {
    pub title: String,
    pub body: String,
    pub link: Option<(String, String)>,
}

impl Message {
    pub fn new(title: &str, body: &str) -> Self {
        Message { title: title.into(), body: body.into(), link: None }
    }
    pub fn render_html(&self) -> axum::response::Html<String> {
        axum::response::Html(self.render().unwrap_or_else(|_| self.body.clone()))
    }
}

#[derive(Template)]
#[template(path = "consent.html")]
pub struct Consent {
    pub label: String,
    pub email: String,
    pub device: String,
}

impl Consent {
    pub fn new(_state: &AppState, user: &User, device: &str) -> Self {
        Consent {
            label: user.label(),
            email: user.email.clone().unwrap_or_default(),
            device: if device.is_empty() { "this device".into() } else { device.into() },
        }
    }
}

pub struct PasskeyRow {
    pub id: Uuid,
    pub name: String,
    pub created: String,
    pub last_used: String,
}

pub struct IdentityRow {
    pub provider: String,
    pub label: String,
    pub email: String,
}

#[derive(Template)]
#[template(path = "account.html")]
pub struct Account {
    pub label: String,
    pub email: String,
    pub has_password: bool,
    pub passkeys: Vec<PasskeyRow>,
    pub identities: Vec<IdentityRow>,
    pub linkable: Vec<ProviderLink>,
}

/// "Nov 7, 2026", in UTC.
fn day(t: OffsetDateTime) -> String {
    let f = format_description!("[month repr:short] [day padding:none], [year]");
    t.to_offset(UtcOffset::UTC).format(f).unwrap_or_default()
}

impl Account {
    pub async fn load(state: &AppState, user: &User) -> anyhow::Result<Self> {
        type Row = (Uuid, String, OffsetDateTime, Option<OffsetDateTime>);
        let pk: Vec<Row> = sqlx::query_as(
            "SELECT id, name, created_at, last_used_at FROM passkeys WHERE user_id = $1 ORDER BY created_at",
        )
        .bind(user.id)
        .fetch_all(&state.db)
        .await?;
        let ids: Vec<(String, Option<String>)> =
            sqlx::query_as("SELECT provider, email FROM identities WHERE user_id = $1 ORDER BY created_at")
                .bind(user.id)
                .fetch_all(&state.db)
                .await?;
        let label_of = |id: &str| state.oidc.get(id).map(|p| p.label.to_string()).unwrap_or_else(|| id.to_string());
        let linked: Vec<String> = ids.iter().map(|(p, _)| p.clone()).collect();
        Ok(Account {
            label: user.label(),
            email: user.email.clone().unwrap_or_default(),
            has_password: user.password_hash.is_some(),
            passkeys: pk
                .into_iter()
                .map(|(id, name, created, used)| PasskeyRow {
                    id,
                    name,
                    created: day(created),
                    last_used: used.map(day).unwrap_or_else(|| "never".into()),
                })
                .collect(),
            identities: ids
                .into_iter()
                .map(|(p, e)| IdentityRow { label: label_of(&p), provider: p, email: e.unwrap_or_default() })
                .collect(),
            linkable: providers(state).into_iter().filter(|p| !linked.contains(&p.id)).collect(),
        })
    }
}

#[derive(Template)]
#[template(path = "delete.html")]
pub struct DeleteAccount {
    pub label: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn day_is_short_month_unpadded_day_year_in_utc() {
        assert_eq!(day(datetime!(2026-11-07 09:30 UTC)), "Nov 7, 2026");
        assert_eq!(day(datetime!(2026-01-31 23:59 UTC)), "Jan 31, 2026");
        // Stored with another offset: shown as the UTC day.
        assert_eq!(day(datetime!(2026-03-01 01:00 +05:30)), "Feb 28, 2026");
    }
}
