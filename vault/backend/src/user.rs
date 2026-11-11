//! Who is calling: the system's proxy names the signed-in user in `X-Brxsys-User`, and the
//! package a call comes from in `X-Brxsys-Source-Pkg`.

use axum::{extract::FromRequestParts, http::request::Parts};

use crate::error::ApiError;

/// The signed-in user's id.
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

/// Who is calling to read: a user, or a package without one (and so a sandbox's VM, which calls
/// with the sandbox's key). The vault's own page calls as the user.
pub enum Caller {
    User(User),
    Package(String),
}

impl Caller {
    pub fn user(&self) -> Option<User> {
        match self {
            Self::User(user) => Some(*user),
            Self::Package(_) => None,
        }
    }
}

/// `user 1` or `package sandbox`, for logs.
impl std::fmt::Display for Caller {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::User(user) => write!(f, "user {}", user.0),
            Self::Package(package) => write!(f, "package {package}"),
        }
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Caller {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        if let Ok(user) = User::from_request_parts(parts, state).await {
            return Ok(Self::User(user));
        }
        parts
            .headers
            .get("x-brxsys-source-pkg")
            .and_then(|value| value.to_str().ok())
            .map(|package| Self::Package(package.to_owned()))
            .ok_or(ApiError::NoCaller)
    }
}
