use std::time::Duration;

use jsonwebtoken::{
    Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode, get_current_timestamp,
};
use serde::{Deserialize, Serialize};

use crate::users::User;

const TOKEN_TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const SECRET_LEN: usize = 64;

#[derive(Debug, Serialize, Deserialize)]
pub struct Claims {
    /// User id. JWT requires `sub` to be a string.
    pub sub: String,
    pub username: String,
    pub iat: u64,
    pub exp: u64,
}

pub struct Jwt {
    encoding: EncodingKey,
    decoding: DecodingKey,
    validation: Validation,
}

impl Jwt {
    pub fn new(secret: &[u8]) -> Self {
        Self {
            encoding: EncodingKey::from_secret(secret),
            decoding: DecodingKey::from_secret(secret),
            validation: Validation::new(Algorithm::HS256),
        }
    }

    pub fn issue(&self, user: &User) -> Result<String, jsonwebtoken::errors::Error> {
        let now = get_current_timestamp();
        let claims = Claims {
            sub: user.id.to_string(),
            username: user.username.clone(),
            iat: now,
            exp: now + TOKEN_TTL.as_secs(),
        };
        encode(&Header::new(Algorithm::HS256), &claims, &self.encoding)
    }

    pub fn verify(&self, token: &str) -> Option<Claims> {
        decode(token, &self.decoding, &self.validation)
            .map(|data| data.claims)
            .ok()
    }
}

pub fn generate_secret() -> Vec<u8> {
    let mut secret = vec![0; SECRET_LEN];
    getrandom::fill(&mut secret).expect("failed to read OS randomness");
    secret
}
