use chrono::{DateTime, Utc};
use sqlx::{postgres::PgPoolOptions, FromRow, PgPool};
use uuid::Uuid;

pub async fn connect(url: &str) -> anyhow::Result<PgPool> {
    let pool = PgPoolOptions::new().max_connections(16).connect(url).await?;
    migrate(&pool).await?;
    Ok(pool)
}

pub async fn migrate(pool: &PgPool) -> anyhow::Result<()> {
    sqlx::migrate!("./migrations").run(pool).await?;
    Ok(())
}

#[derive(Debug, Clone, FromRow)]
pub struct User {
    pub id: Uuid,
    pub email: Option<String>,
    pub email_verified_at: Option<DateTime<Utc>>,
    pub password_hash: Option<String>,
    pub display_name: String,
    pub session_epoch: i32,
}

/// Columns for `User`, as a macro so queries stay `&'static str` (sqlx 0.9 only
/// accepts static SQL without `AssertSqlSafe`).
macro_rules! user_cols {
    () => {
        "id, email::text AS email, email_verified_at, password_hash, display_name, session_epoch"
    };
}

impl User {
    pub fn me(&self) -> lectern_proto::Me {
        lectern_proto::Me {
            id: self.id.to_string(),
            email: self.email.clone(),
            display_name: self.display_name.clone(),
        }
    }

    /// Name to show on pages: display name, else email, else "your account".
    pub fn label(&self) -> String {
        if !self.display_name.is_empty() {
            self.display_name.clone()
        } else {
            self.email.clone().unwrap_or_else(|| "your account".into())
        }
    }

    pub async fn by_id(db: &PgPool, id: Uuid) -> sqlx::Result<Option<User>> {
        sqlx::query_as(concat!("SELECT ", user_cols!(), " FROM users WHERE id = $1")).bind(id).fetch_optional(db).await
    }

    pub async fn by_email(db: &PgPool, email: &str) -> sqlx::Result<Option<User>> {
        sqlx::query_as(concat!("SELECT ", user_cols!(), " FROM users WHERE email = $1"))
            .bind(email)
            .fetch_optional(db)
            .await
    }

    /// Create a user. Returns None if the email is already taken.
    pub async fn create(
        db: &PgPool,
        email: Option<&str>,
        verified: bool,
        password_hash: Option<&str>,
        display_name: &str,
    ) -> sqlx::Result<Option<User>> {
        sqlx::query_as(concat!(
            "INSERT INTO users(id, email, email_verified_at, password_hash, display_name)
             VALUES($1, $2, CASE WHEN $3 THEN now() END, $4, $5)
             ON CONFLICT (email) DO NOTHING
             RETURNING ",
            user_cols!()
        ))
        .bind(Uuid::new_v4())
        .bind(email)
        .bind(verified)
        .bind(password_hash)
        .bind(display_name)
        .fetch_optional(db)
        .await
    }
}

/// Delete expired one-time rows. Run periodically.
pub async fn cleanup(db: &PgPool) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM auth_codes WHERE expires_at < now()").execute(db).await?;
    sqlx::query("DELETE FROM email_tokens WHERE expires_at < now()").execute(db).await?;
    sqlx::query("DELETE FROM webauthn_challenges WHERE expires_at < now()").execute(db).await?;
    sqlx::query("DELETE FROM sessions WHERE revoked_at < now() - interval '30 days'").execute(db).await?;
    Ok(())
}
