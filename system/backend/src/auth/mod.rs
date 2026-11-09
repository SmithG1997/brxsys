pub mod api_tokens;
mod jwt;
mod opaque;
pub mod package_tokens;
mod password;

use std::fmt;

use axum::{
    Json, Router,
    extract::{FromRequestParts, State},
    http::{header::AUTHORIZATION, request::Parts},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

pub use jwt::Jwt;

use crate::{AppState, error::ApiError, settings, users};

/// Signing key is generated on first start and kept in the DB, so tokens survive restarts.
/// Deleting the `jwt_secret` setting logs everyone out.
pub async fn load_jwt(db: &SqlitePool) -> Result<Jwt, sqlx::Error> {
    let secret = settings::get_or_init(db, "jwt_secret", jwt::generate_secret).await?;
    Ok(Jwt::new(&secret))
}

/// Ensures the admin user exists with the configured password.
pub async fn seed_admin(db: &SqlitePool, username: &str, password: &str) -> Result<(), String> {
    let hash = password::hash(password.to_owned()).await?;
    users::upsert(db, username, &hash)
        .await
        .map_err(|err| err.to_string())
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/login", post(login))
        .route("/me", get(me))
}

/// Who makes a request, from its `Authorization: Bearer <token>` header: a user (user JWT or
/// personal API token) or a package (package token). Add it as a handler argument to require
/// authentication. Every caller is allowed the same; the identity says who did what.
#[derive(Debug, Clone)]
pub enum Caller {
    User(AuthUser),
    Package(String),
}

impl Caller {
    /// The user's or the package's name.
    pub fn name(&self) -> &str {
        match self {
            Self::User(user) => &user.username,
            Self::Package(package) => package,
        }
    }
}

/// `user admin` or `package hello_world`, for logs.
impl fmt::Display for Caller {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::User(user) => write!(f, "user {}", user.username),
            Self::Package(package) => write!(f, "package {package}"),
        }
    }
}

impl FromRequestParts<AppState> for Caller {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let token = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .ok_or(ApiError::Unauthorized)?;
        // The prefix says which kind of token it is; anything else must be a user JWT.
        if token.starts_with(package_tokens::PREFIX) {
            return package_tokens::authenticate(&state.db, token)
                .await?
                .map(Self::Package)
                .ok_or(ApiError::Unauthorized);
        }
        if token.starts_with(api_tokens::PREFIX) {
            return api_tokens::authenticate(&state.db, token)
                .await?
                .map(Self::User)
                .ok_or(ApiError::Unauthorized);
        }
        let claims = state.jwt.verify(token).ok_or(ApiError::Unauthorized)?;
        let id = claims.sub.parse().map_err(|_| ApiError::Unauthorized)?;
        Ok(Self::User(AuthUser {
            id,
            username: claims.username,
        }))
    }
}

/// A [`Caller`] that is a user. For what belongs to a user account, like its personal API tokens;
/// a package calling these is refused.
#[derive(Debug, Clone)]
pub struct AuthUser {
    pub id: i64,
    pub username: String,
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        match Caller::from_request_parts(parts, state).await? {
            Caller::User(user) => Ok(user),
            Caller::Package(_) => Err(ApiError::Forbidden(
                "this is for users; packages can't use it".into(),
            )),
        }
    }
}

#[derive(Deserialize)]
struct LoginRequest {
    username: String,
    password: String,
}

#[derive(Serialize)]
struct LoginResponse {
    token: String,
    user: users::User,
}

async fn login(
    State(state): State<AppState>,
    Json(req): Json<LoginRequest>,
) -> Result<Json<LoginResponse>, ApiError> {
    let user = users::find_by_username(&state.db, &req.username).await?;
    let hash = user.as_ref().map(|user| user.password_hash.clone());
    let valid = password::verify(req.password, hash).await;
    let user = user.filter(|_| valid).ok_or(ApiError::InvalidCredentials)?;

    let token = state.jwt.issue(&user).map_err(ApiError::internal)?;
    Ok(Json(LoginResponse { token, user }))
}

/// Re-reads the user, so a token for a deleted user stops working here.
async fn me(State(state): State<AppState>, auth: AuthUser) -> Result<Json<users::User>, ApiError> {
    users::find_by_id(&state.db, auth.id)
        .await?
        .map(Json)
        .ok_or(ApiError::Unauthorized)
}
