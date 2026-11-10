use std::time::Duration;

use jsonwebtoken::{
    Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode, get_current_timestamp,
};
use serde::{Deserialize, Serialize};

use crate::users::User;

const TOKEN_TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// Package-scoped tokens are short-lived; the page refreshes its token through its parent frame.
pub const SCOPED_TOKEN_TTL: Duration = Duration::from_secs(15 * 60);
const SECRET_LEN: usize = 64;

#[derive(Debug, Serialize, Deserialize)]
pub struct Claims {
    /// User id. JWT requires `sub` to be a string.
    pub sub: String,
    pub username: String,
    /// Set on package-scoped tokens: the package the user is using.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pkg: Option<String>,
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
        self.sign(user.id, &user.username, None, TOKEN_TTL)
    }

    /// A token for `user` inside `package`, e.g. for the package's page in an iframe.
    pub fn issue_scoped(
        &self,
        user_id: i64,
        username: &str,
        package: &str,
    ) -> Result<String, jsonwebtoken::errors::Error> {
        self.sign(user_id, username, Some(package), SCOPED_TOKEN_TTL)
    }

    fn sign(
        &self,
        user_id: i64,
        username: &str,
        package: Option<&str>,
        ttl: Duration,
    ) -> Result<String, jsonwebtoken::errors::Error> {
        let now = get_current_timestamp();
        let claims = Claims {
            sub: user_id.to_string(),
            username: username.to_owned(),
            pkg: package.map(str::to_owned),
            iat: now,
            exp: now + ttl.as_secs(),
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
