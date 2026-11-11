//! Who is calling: the system's proxy names the signed-in user in `X-Brxsys-User` and
//! `X-Brxsys-Username`, and a calling package in `X-Brxsys-Source-Pkg`. A package without a user
//! (e.g. the sandbox's VMs, with its package token) acts as itself.

use axum::{extract::FromRequestParts, http::request::Parts};

use crate::error::ApiError;

/// The caller. The board is shared, so who it is only says who did what, and whose agent
/// sessions the automations a user sets off run in.
#[derive(Clone, Debug)]
pub struct User {
    /// The system's user id; none for a package acting as itself.
    pub id: Option<i64>,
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
                .filter(|value| !value.is_empty())
        };
        if let Some(id) = header("x-brxsys-user").and_then(|id| id.parse::<i64>().ok()) {
            let name =
                header("x-brxsys-username").map_or_else(|| format!("user {id}"), str::to_owned);
            return Ok(Self { id: Some(id), name });
        }
        let package = header("x-brxsys-source-pkg").ok_or(ApiError::Unauthorized)?;
        Ok(Self {
            id: None,
            name: package.to_owned(),
        })
    }
}
