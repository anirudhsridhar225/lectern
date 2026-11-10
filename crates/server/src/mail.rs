//! Outgoing email. Without SMTP configured, messages are logged (local dev);
//! tests use the in-memory outbox.
use std::sync::{Arc, Mutex};

use lettre::{
    message::header::ContentType, AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
};

use crate::config::SmtpConfig;

#[derive(Clone, Debug)]
pub struct Email {
    pub to: String,
    pub subject: String,
    pub body: String,
}

#[derive(Clone)]
pub enum Mailer {
    Smtp { transport: AsyncSmtpTransport<Tokio1Executor>, from: String },
    Log,
    Memory(Arc<Mutex<Vec<Email>>>),
}

impl Mailer {
    pub fn from_config(cfg: Option<&SmtpConfig>) -> anyhow::Result<Self> {
        Ok(match cfg {
            Some(c) => Mailer::Smtp {
                transport: AsyncSmtpTransport::<Tokio1Executor>::from_url(&c.url)?.build(),
                from: c.from.clone(),
            },
            None => {
                tracing::warn!("LECTERN_SMTP_URL not set: emails will be printed to the log instead of sent");
                Mailer::Log
            }
        })
    }

    pub async fn send(&self, email: Email) -> anyhow::Result<()> {
        match self {
            Mailer::Smtp { transport, from } => {
                let msg = Message::builder()
                    .from(from.parse()?)
                    .to(email.to.parse()?)
                    .subject(&email.subject)
                    .header(ContentType::TEXT_PLAIN)
                    .body(email.body)?;
                transport.send(msg).await?;
            }
            Mailer::Log => {
                tracing::info!("email to {}: {}\n{}", email.to, email.subject, email.body);
            }
            Mailer::Memory(outbox) => outbox.lock().unwrap().push(email),
        }
        Ok(())
    }
}

pub fn verify_email(to: &str, link: &str) -> Email {
    Email {
        to: to.into(),
        subject: "Confirm your Lectern email".into(),
        body: format!(
            "Welcome to Lectern!\n\nConfirm your email address by opening this link:\n\n{link}\n\n\
             The link expires in 24 hours. If you didn't create an account, ignore this email.\n"
        ),
    }
}

pub fn reset_password(to: &str, link: &str) -> Email {
    Email {
        to: to.into(),
        subject: "Reset your Lectern password".into(),
        body: format!(
            "Someone asked to reset the password for this Lectern account.\n\n\
             To choose a new password, open this link:\n\n{link}\n\n\
             The link expires in 1 hour. If this wasn't you, ignore this email; your password is unchanged.\n"
        ),
    }
}
