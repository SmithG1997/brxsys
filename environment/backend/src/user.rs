//! Who is calling: the system's proxy names the signed-in user in `X-Brxsys-User`, and the
//! package a call comes from in `X-Brxsys-Source-Pkg`. A package's call made for a user (marked
//! `X-Brxsys-For-User`, e.g. from an environment with its provider's key) is the package's, not the
//! user's.

use axum::{extract::FromRequestParts, http::request::Parts};

use crate::error::ApiError;

/// Set by the system on a package's call made for a user.
const MADE_FOR_USER: &str = "x-brxsys-for-user";

fn header<'a>(parts: &'a Parts, name: &str) -> Option<&'a str> {
    parts
        .headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty())
}

/// The signed-in user in person: the page's calls.
pub struct User;

impl<S: Send + Sync> FromRequestParts<S> for User {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, ApiError> {
        if parts.headers.contains_key(MADE_FOR_USER) {
            return Err(ApiError::MadeForUser);
        }
        header(parts, "x-brxsys-user")
            .filter(|id| id.parse::<i64>().is_ok())
            .map(|_| Self)
            .ok_or(ApiError::Unauthorized)
    }
}

/// Who calls: the package it comes from (the agent with its package token, or a provider), else
/// the signed-in user. Shells are kept per caller.
pub struct Caller(pub String);

impl<S: Send + Sync> FromRequestParts<S> for Caller {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, ApiError> {
        header(parts, "x-brxsys-source-pkg")
            .map(|package| format!("pkg:{package}"))
            .or_else(|| header(parts, "x-brxsys-user").map(|user| format!("user:{user}")))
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

    #[tokio::test]
    async fn tells_users_from_packages() {
        let user =
            |headers| async move { User::from_request_parts(&mut parts(headers), &()).await };
        assert!(user(&[("x-brxsys-user", "1")]).await.is_ok());
        assert!(matches!(user(&[]).await, Err(ApiError::Unauthorized)));
        let for_user = [
            ("x-brxsys-user", "1"),
            ("x-brxsys-source-pkg", "environment-incus"),
            ("x-brxsys-for-user", "1"),
        ];
        assert!(matches!(user(&for_user).await, Err(ApiError::MadeForUser)));

        let caller = Caller::from_request_parts(&mut parts(&for_user), &()).await;
        assert_eq!(caller.unwrap().0, "pkg:environment-incus");
        let caller = Caller::from_request_parts(&mut parts(&[("x-brxsys-user", "2")]), &()).await;
        assert_eq!(caller.unwrap().0, "user:2");
        assert!(
            Caller::from_request_parts(&mut parts(&[]), &())
                .await
                .is_err()
        );
    }
}
