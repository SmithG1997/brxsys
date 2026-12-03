//! Who is calling: the system's proxy names the signed-in user in `X-Brxsys-User`, and the
//! package a call comes from in `X-Brxsys-Source-Pkg`. Everything but the health check needs one
//! of them: the pages' API a user, the provider API a package (the environment core). A package's
//! call made for a user (marked `X-Brxsys-For-User`, e.g. from a VM with this package's key) is
//! the package's, not the user's: it can't manage the VMs.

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

/// A package calling the provider API (the environment core, with its package token), by name.
/// Shells are kept per calling package and its session.
pub struct Package(pub String);

impl<S: Send + Sync> FromRequestParts<S> for Package {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, ApiError> {
        parts
            .headers
            .get("x-brxsys-source-pkg")
            .and_then(|value| value.to_str().ok())
            .filter(|value| !value.is_empty())
            .map(|package| Self(package.to_owned()))
            .ok_or(ApiError::OnlyPackages)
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
            ("x-brxsys-source-pkg", "environment"),
            ("x-brxsys-for-user", "1"),
        ];
        assert!(matches!(user(&for_user).await, Err(ApiError::MadeForUser)));
    }

    #[tokio::test]
    async fn the_provider_api_is_for_packages() {
        let package =
            |headers| async move { Package::from_request_parts(&mut parts(headers), &()).await };
        assert!(matches!(
            package(&[("x-brxsys-user", "1")]).await,
            Err(ApiError::OnlyPackages)
        ));
        let Ok(Package(name)) = package(&[("x-brxsys-source-pkg", "environment")]).await else {
            panic!("a package's call");
        };
        assert_eq!(name, "environment");
    }
}
