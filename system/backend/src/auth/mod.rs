pub mod api_tokens;
mod jwt;
mod password;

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

/// The caller of a request carrying a valid `Authorization: Bearer <token>` header, where the
/// token is a user JWT or a personal API token. Add it as a handler argument to require
/// authentication.
#[derive(Debug, Clone)]
pub struct AuthUser {
    pub id: i64,
    #[allow(dead_code)]
    pub username: String,
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let token = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .ok_or(ApiError::Unauthorized)?;
        if token.starts_with(api_tokens::PREFIX) {
            return api_tokens::authenticate(&state.db, token)
                .await?
                .ok_or(ApiError::Unauthorized);
        }
        let claims = state.jwt.verify(token).ok_or(ApiError::Unauthorized)?;
        let id = claims.sub.parse().map_err(|_| ApiError::Unauthorized)?;
        Ok(Self {
            id,
            username: claims.username,
        })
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
