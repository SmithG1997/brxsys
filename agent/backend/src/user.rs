//! Who is calling: the system's proxy names the signed-in user in `X-Brxsys-User`.

use axum::{extract::FromRequestParts, http::request::Parts};

use crate::error::ApiError;

/// The signed-in user's id. Everything in the chat belongs to one user and is only shown to them.
#[derive(Clone, Copy)]
pub struct User(pub i64);

impl<S: Send + Sync> FromRequestParts<S> for User {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, ApiError> {
        parts
            .headers
            .get("x-brxsys-user")
            .and_then(|value| value.to_str().ok())
            .and_then(|id| id.parse().ok())
            .map(Self)
            .ok_or(ApiError::Unauthorized)
    }
}
