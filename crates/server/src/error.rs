use axum::{
    http::StatusCode,
    response::{Html, IntoResponse, Response},
    Json,
};
use serde_json::json;

/// Error for JSON API routes (`/v1/*`).
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("unauthorized")]
    Unauthorized,
    #[error("not found")]
    NotFound,
    #[error("{0}")]
    BadRequest(String),
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self {
        ApiError::Internal(e.into())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = match &self {
            ApiError::Unauthorized => StatusCode::UNAUTHORIZED,
            ApiError::NotFound => StatusCode::NOT_FOUND,
            ApiError::BadRequest(_) => StatusCode::BAD_REQUEST,
            ApiError::Internal(e) => {
                tracing::error!("internal error: {e:#}");
                StatusCode::INTERNAL_SERVER_ERROR
            }
        };
        let msg = match &self {
            ApiError::Internal(_) => "internal error".to_string(),
            e => e.to_string(),
        };
        (status, Json(json!({ "error": msg }))).into_response()
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

/// Error for browser pages: logs the cause and shows a plain error page.
#[derive(Debug)]
pub struct WebError(pub StatusCode, pub String);

impl WebError {
    pub fn bad_request(msg: impl Into<String>) -> Self {
        WebError(StatusCode::BAD_REQUEST, msg.into())
    }
}

impl<E: Into<anyhow::Error>> From<E> for WebError {
    fn from(e: E) -> Self {
        let e = e.into();
        tracing::error!("internal error: {e:#}");
        WebError(StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong. Please try again.".into())
    }
}

impl IntoResponse for WebError {
    fn into_response(self) -> Response {
        let body = crate::web::pages::Message {
            title: if self.0.is_server_error() { "Server error" } else { "Something's not right" }.into(),
            body: self.1,
            link: Some(("/login".into(), "Back to sign in".into())),
        }
        .render_html();
        (self.0, body).into_response()
    }
}

pub type WebResult<T> = Result<T, WebError>;

/// Render an askama template, turning template errors into a 500.
pub fn render<T: askama::Template>(t: &T) -> Response {
    match t.render() {
        Ok(s) => Html(s).into_response(),
        Err(e) => {
            tracing::error!("template error: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "template error").into_response()
        }
    }
}
