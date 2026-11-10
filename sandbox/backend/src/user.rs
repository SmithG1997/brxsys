//! Who is calling: the system's proxy names the signed-in user in `X-Brxsys-User`, and the
//! package a call comes from in `X-Brxsys-Source-Pkg`. Everything but the health check needs one
//! of them.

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
