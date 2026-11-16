use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;

use crate::incus;

/// An API error, answered as `{"error": "..."}`.
#[derive(Debug)]
pub enum ApiError {
    BadRequest(String),
    Unauthorized,
    /// A package made the call for a user (the system marks it with `X-Brxsys-For-User`): it
    /// doesn't count as the user in person.
    MadeForUser,
    /// The provider API is for packages (the environment core), not users.
    OnlyPackages,
    NotFound,
    /// An environment this provider doesn't have.
    NoEnvironment(String),
    Conflict(String),
    /// Something this needs doesn't answer (Incus, in time), with why.
    Unavailable(String),
    Incus(incus::Error),
}

impl From<incus::Error> for ApiError {
    fn from(err: incus::Error) -> Self {
        if err.status == 404 {
            Self::NotFound
        } else {
            Self::Incus(err)
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Self::BadRequest(message) => (StatusCode::BAD_REQUEST, message),
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "sign in first".into()),
            Self::MadeForUser => (
                StatusCode::FORBIDDEN,
                "a package's call made for a user can't act as the user here".into(),
            ),
            Self::OnlyPackages => (
                StatusCode::UNAUTHORIZED,
                "only packages (the environment core) call this".into(),
            ),
            Self::NotFound => (StatusCode::NOT_FOUND, "not found".into()),
            Self::NoEnvironment(name) => (
                StatusCode::NOT_FOUND,
                format!("there's no environment called {name:?} here"),
            ),
            Self::Conflict(message) => (StatusCode::CONFLICT, message),
            Self::Unavailable(message) => (StatusCode::SERVICE_UNAVAILABLE, message),
            Self::Incus(err) => {
                tracing::warn!(status = err.status, error = %err.message, "Incus refused");
                let status = StatusCode::from_u16(err.status)
                    .ok()
                    .filter(|status| status.is_client_error() || status.is_server_error())
                    .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
                (status, err.message)
            }
        };
        (status, Json(json!({ "error": message }))).into_response()
    }
}
