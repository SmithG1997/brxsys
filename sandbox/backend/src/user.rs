//! Who is calling: the system's proxy names the signed-in user in `X-Brxsys-User`. Everything but
//! the health check needs one.

use axum::{extract::FromRequestParts, http::request::Parts};

use crate::error::ApiError;

pub struct User;

impl<S: Send + Sync> FromRequestParts<S> for User {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, ApiError> {
        parts
            .headers
            .get("x-brxsys-user")
            .and_then(|value| value.to_str().ok())
            .filter(|id| id.parse::<i64>().is_ok())
            .map(|_| Self)
            .ok_or(ApiError::Unauthorized)
    }
}
