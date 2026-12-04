use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;

/// Error type for API handlers, rendered as `{ "error": "..." }`.
/// Internal errors are logged and hidden from the client.
#[derive(Debug)]
pub enum ApiError {
    Unauthorized,
    InvalidCredentials,
    /// Authenticated, but not as the kind of caller this needs.
    Forbidden(String),
    NotFound,
    BadRequest(String),
    Conflict(String),
    /// The request body is over a limit.
    TooLarge(String),
    /// Over a rate limit.
    TooManyRequests(String),
    /// The package requests permissions the caller didn't grant.
    PermissionsRequired(Vec<String>),
    Internal(String),
}

impl ApiError {
    pub fn internal(err: impl std::fmt::Display) -> Self {
        Self::Internal(err.to_string())
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(err: sqlx::Error) -> Self {
        Self::internal(err)
    }
}

impl From<bollard::errors::Error> for ApiError {
    fn from(err: bollard::errors::Error) -> Self {
        Self::internal(format!("docker: {err}"))
    }
}

impl From<std::io::Error> for ApiError {
    fn from(err: std::io::Error) -> Self {
        Self::internal(err)
    }
}

#[derive(Serialize)]
struct ErrorBody {
    error: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    permissions: Option<Vec<String>>,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, error, permissions) = match self {
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "unauthorized".into(), None),
            Self::InvalidCredentials => (
                StatusCode::UNAUTHORIZED,
                "invalid username or password".into(),
                None,
            ),
            Self::Forbidden(message) => (StatusCode::FORBIDDEN, message, None),
            Self::NotFound => (StatusCode::NOT_FOUND, "not found".into(), None),
            Self::BadRequest(message) => (StatusCode::BAD_REQUEST, message, None),
            Self::Conflict(message) => (StatusCode::CONFLICT, message, None),
            Self::TooLarge(message) => (StatusCode::PAYLOAD_TOO_LARGE, message, None),
            Self::TooManyRequests(message) => (StatusCode::TOO_MANY_REQUESTS, message, None),
            Self::PermissionsRequired(permissions) => (
                StatusCode::FORBIDDEN,
                "the package requests permissions that were not granted".into(),
                Some(permissions),
            ),
            Self::Internal(err) => {
                tracing::error!(%err, "internal error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal error".into(),
                    None,
                )
            }
        };
        (status, Json(ErrorBody { error, permissions })).into_response()
    }
}
