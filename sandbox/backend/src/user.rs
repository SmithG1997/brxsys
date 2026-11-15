//! Who is calling: the system's proxy names the signed-in user in `X-Brxsys-User`, and the
//! package a call comes from in `X-Brxsys-Source-Pkg`. Everything but the health check needs one
//! of them. A package's call made for a user (marked `X-Brxsys-For-User`, e.g. from a VM with the
//! sandbox's key) is the package's, not the user's: it can't manage the VMs.

use axum::{extract::FromRequestParts, http::request::Parts};

use crate::error::ApiError;

/// Set by the system on a package's call made for a user.
const MADE_FOR_USER: &str = "x-brxsys-for-user";

pub struct User;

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
            .filter(|id| id.parse::<i64>().is_ok())
            .map(|_| Self)
            .ok_or(ApiError::Unauthorized)
    }
}

/// Who calls a tool: the package it comes from (the agent, with its package token), else the
/// signed-in user. Shells are kept per caller.
pub struct Caller(pub String);

impl<S: Send + Sync> FromRequestParts<S> for Caller {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, ApiError> {
        let header = |name: &str| {
            parts
                .headers
                .get(name)
                .and_then(|value| value.to_str().ok())
                .filter(|value| !value.is_empty())
        };
        header("x-brxsys-source-pkg")
            .map(|package| format!("pkg:{package}"))
            .or_else(|| header("x-brxsys-user").map(|user| format!("user:{user}")))
            .map(Self)
            .ok_or(ApiError::Unauthorized)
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
    }
}
