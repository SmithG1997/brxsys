//! Who is calling: the system's proxy names the signed-in user in `X-Brxsys-User`, and the
//! package a call comes from in `X-Brxsys-Source-Pkg`. A package's call made for a user (marked
//! `X-Brxsys-For-User`, e.g. from a VM with the sandbox's key) is the package's, not the user's:
//! it mustn't reach the user's private entries.

use axum::{extract::FromRequestParts, http::request::Parts};

use crate::error::ApiError;

/// Set by the system on a package's call made for a user.
const MADE_FOR_USER: &str = "x-brxsys-for-user";

/// The signed-in user's id.
#[derive(Clone, Copy)]
pub struct User(pub i64);

impl<S: Send + Sync> FromRequestParts<S> for User {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, ApiError> {
        if parts.headers.contains_key(MADE_FOR_USER) {
            return Err(ApiError::MadeForUser);
        }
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
/// with the sandbox's key, also when it names a user). The vault's own page calls as the user.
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

#[cfg(test)]
mod tests {
    use axum::http::Request;

    use super::*;

    fn parts(headers: &[(&str, &str)]) -> Parts {
        let mut request = Request::get("/");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        request.body(()).unwrap().into_parts().0
    }

    async fn user(headers: &[(&str, &str)]) -> Result<User, ApiError> {
        User::from_request_parts(&mut parts(headers), &()).await
    }

    #[tokio::test]
    async fn a_package_call_made_for_a_user_is_not_the_user() {
        assert!(user(&[("x-brxsys-user", "1")]).await.is_ok());
        let for_user = [
            ("x-brxsys-user", "1"),
            ("x-brxsys-source-pkg", "sandbox"),
            ("x-brxsys-for-user", "1"),
        ];
        assert!(matches!(user(&for_user).await, Err(ApiError::MadeForUser)));
        let caller = Caller::from_request_parts(&mut parts(&for_user), &()).await;
        assert!(matches!(caller, Ok(Caller::Package(package)) if package == "sandbox"));
    }
}
