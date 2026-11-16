use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;

/// Error type for API handlers, rendered as `{ "error": "..." }`.
#[derive(Debug)]
pub enum ApiError {
    /// The call carries no user (or, where a package may call, no package): it didn't come through
    /// the system's proxy.
    Unauthorized,
    /// A package made the call for a user (the system marks it with `X-Brxsys-For-User`): it
    /// doesn't count as the user in person.
    MadeForUser,
    NotFound(String),
}

#[derive(Serialize)]
struct ErrorBody {
    error: String,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, error) = match self {
            Self::Unauthorized => (
                StatusCode::UNAUTHORIZED,
                "a signed-in user or a package is required".into(),
            ),
            Self::MadeForUser => (
                StatusCode::FORBIDDEN,
                "a package's call made for a user can't act as the user here".into(),
            ),
            Self::NotFound(message) => (StatusCode::NOT_FOUND, message),
        };
        (status, Json(ErrorBody { error })).into_response()
    }
}
