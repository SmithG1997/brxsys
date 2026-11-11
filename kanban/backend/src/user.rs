//! Who is calling: the system's proxy names the signed-in user in `X-Brxsys-User` and
//! `X-Brxsys-Username`.

use axum::{extract::FromRequestParts, http::request::Parts};

use crate::error::ApiError;

/// The signed-in user. The board is shared, so the user is only needed to say who did what, and
/// whose agent sessions the automations they set off run in.
#[derive(Clone, Debug)]
pub struct User {
    pub id: i64,
    pub name: String,
}

impl<S: Send + Sync> FromRequestParts<S> for User {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, ApiError> {
        let header = |name: &str| {
            parts
                .headers
                .get(name)
                .and_then(|value| value.to_str().ok())
        };
        let id: i64 = header("x-brxsys-user")
            .and_then(|id| id.parse().ok())
            .ok_or(ApiError::Unauthorized)?;
        let name = header("x-brxsys-username")
            .filter(|name| !name.is_empty())
            .map_or_else(|| format!("user {id}"), str::to_owned);
        Ok(Self { id, name })
    }
}
