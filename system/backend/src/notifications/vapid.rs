//! The system's VAPID key pair (RFC 8292): browsers subscribe to push with its public key, and
//! push services accept only messages signed with its private key. It's generated on first start
//! and kept in the DB. It never changes on its own: a new key breaks every registered device.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use p256::{SecretKey, elliptic_curve::sec1::ToEncodedPoint};
use sqlx::SqlitePool;

use crate::settings;

/// The private key's setting: the raw 32-byte P-256 scalar.
const SETTING: &str = "vapid_private_key";

pub struct Vapid {
    /// The public key as an uncompressed SEC1 point, base64url without padding: the form
    /// `pushManager.subscribe` takes as `applicationServerKey`.
    public_key: String,
}

impl Vapid {
    /// Loads the key pair, generating and storing it on first start.
    pub async fn load(db: &SqlitePool) -> Result<Self, String> {
        let secret = settings::get_or_init(db, SETTING, generate_secret)
            .await
            .map_err(|err| err.to_string())?;
        let key = SecretKey::from_slice(&secret)
            .map_err(|_| format!("the stored {SETTING} is not a P-256 private key"))?;
        Ok(Self {
            public_key: URL_SAFE_NO_PAD.encode(key.public_key().to_encoded_point(false)),
        })
    }

    pub fn public_key(&self) -> &str {
        &self.public_key
    }
}

fn generate_secret() -> Vec<u8> {
    loop {
        let mut secret = [0u8; 32];
        getrandom::fill(&mut secret).expect("failed to read OS randomness");
        // Zero and values at or above the curve's order aren't keys; that's about 1 in 2^32.
        if SecretKey::from_slice(&secret).is_ok() {
            return secret.to_vec();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    #[tokio::test]
    async fn generates_a_p256_key_that_survives_a_restart() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("db.sqlite");

        let pool = db::connect(&path).await.unwrap();
        db::migrate(&pool).await.unwrap();
        let first = Vapid::load(&pool).await.unwrap();
        // Loading again in the same run doesn't make a new key either.
        assert_eq!(
            Vapid::load(&pool).await.unwrap().public_key(),
            first.public_key()
        );
        pool.close().await;

        let pool = db::connect(&path).await.unwrap();
        db::migrate(&pool).await.unwrap();
        let second = Vapid::load(&pool).await.unwrap();
        assert_eq!(second.public_key(), first.public_key());

        let point = URL_SAFE_NO_PAD.decode(first.public_key()).unwrap();
        assert_eq!(point.len(), 65);
        assert_eq!(point[0], 0x04, "uncompressed point");
        assert!(p256::PublicKey::from_sec1_bytes(&point).is_ok());
    }

    #[tokio::test]
    async fn refuses_a_broken_stored_key() {
        let temp = tempfile::tempdir().unwrap();
        let pool = db::connect(&temp.path().join("db.sqlite")).await.unwrap();
        db::migrate(&pool).await.unwrap();
        settings::get_or_init(&pool, SETTING, || vec![0; 32])
            .await
            .unwrap();
        assert!(Vapid::load(&pool).await.is_err());
    }
}
