//! Web Push notifications: the system's VAPID key and the devices (browsers) users register to
//! get notifications on. Each signed-in user sees and manages only their own devices.

mod devices;
mod vapid;

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::State,
    routing::{get, patch},
};
use serde::Serialize;
use sqlx::SqlitePool;

use crate::auth::{AuthState, AuthUser, Jwt};

pub use vapid::Vapid;

/// The notifications API's state.
#[derive(Clone)]
pub struct Notifications {
    db: SqlitePool,
    jwt: Arc<Jwt>,
    vapid: Arc<Vapid>,
}

impl Notifications {
    /// Loads the VAPID key, generating it on first start.
    pub async fn new(db: SqlitePool, jwt: Arc<Jwt>) -> Result<Self, String> {
        let vapid = Arc::new(Vapid::load(&db).await?);
        Ok(Self { db, jwt, vapid })
    }
}

impl AuthState for Notifications {
    fn db(&self) -> &SqlitePool {
        &self.db
    }

    fn jwt(&self) -> &Jwt {
        &self.jwt
    }
}

pub fn router() -> Router<Notifications> {
    Router::new()
        .route("/vapid-key", get(vapid_key))
        .route("/devices", get(devices::list).post(devices::register))
        .route(
            "/devices/{id}",
            patch(devices::rename).delete(devices::remove),
        )
}

#[derive(Serialize)]
struct VapidKey {
    /// base64url, for `pushManager.subscribe({ applicationServerKey })`.
    public_key: String,
}

async fn vapid_key(_user: AuthUser, State(state): State<Notifications>) -> Json<VapidKey> {
    Json(VapidKey {
        public_key: state.vapid.public_key().to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use axum::{
        body::Body,
        http::{
            Request, StatusCode,
            header::{AUTHORIZATION, CONTENT_TYPE, USER_AGENT},
        },
    };
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use sea_query::{Expr, ExprTrait, Iden, Query};
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use super::*;
    use crate::{auth::package_tokens, db, db::BuildSqlite, users};

    const ANDROID_CHROME: &str = "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, \
        like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36";

    struct Setup {
        app: Router,
        db: SqlitePool,
        alice: String,
        alice_id: i64,
        bob: String,
        /// Alice inside a package page.
        scoped: String,
        package: String,
        _temp: tempfile::TempDir,
    }

    async fn setup() -> Setup {
        let temp = tempfile::tempdir().unwrap();
        let pool = db::connect(&temp.path().join("db.sqlite")).await.unwrap();
        db::migrate(&pool).await.unwrap();
        let jwt = Arc::new(Jwt::new(b"test secret"));
        let mut tokens = Vec::new();
        for name in ["alice", "bob"] {
            users::upsert(&pool, name, "hash").await.unwrap();
            let user = users::find_by_username(&pool, name).await.unwrap().unwrap();
            tokens.push((user.id, jwt.issue(&user).unwrap()));
        }
        let (bob_id, bob) = tokens.pop().unwrap();
        let (alice_id, alice) = tokens.pop().unwrap();
        assert_ne!(alice_id, bob_id);
        let scoped = jwt.issue_scoped(alice_id, "alice", "agent").unwrap();
        let package = package_tokens::issue(&pool, "demo").await.unwrap();
        let notifications = Notifications::new(pool.clone(), jwt).await.unwrap();
        Setup {
            app: Router::new().nest("/api/notifications", router().with_state(notifications)),
            db: pool,
            alice,
            alice_id,
            bob,
            scoped,
            package,
            _temp: temp,
        }
    }

    async fn call(
        app: &Router,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
        user_agent: Option<&str>,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(format!("/api/notifications{path}"));
        if let Some(token) = token {
            request = request.header(AUTHORIZATION, format!("Bearer {token}"));
        }
        if let Some(user_agent) = user_agent {
            request = request.header(USER_AGENT, user_agent);
        }
        let body = match body {
            Some(body) => {
                request = request.header(CONTENT_TYPE, "application/json");
                Body::from(body.to_string())
            }
            None => Body::empty(),
        };
        let response = app
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    /// A browser subscription's keys: a real P-256 public key and a 16-byte auth secret.
    fn keys(seed: u8) -> Value {
        let key = p256::SecretKey::from_slice(&[seed; 32]).unwrap();
        let point =
            p256::elliptic_curve::sec1::ToEncodedPoint::to_encoded_point(&key.public_key(), false);
        json!({
            "p256dh": URL_SAFE_NO_PAD.encode(point),
            "auth": URL_SAFE_NO_PAD.encode([seed; 16]),
        })
    }

    fn subscription(endpoint: &str, seed: u8) -> Value {
        json!({ "endpoint": endpoint, "keys": keys(seed) })
    }

    async fn list(app: &Router, token: &str) -> Vec<Value> {
        let (status, body) = call(app, "GET", "/devices", Some(token), None, None).await;
        assert_eq!(status, StatusCode::OK);
        body.as_array().unwrap().clone()
    }

    async fn stored_keys(db: &SqlitePool, id: i64) -> (String, String) {
        sqlx::query_as::<_, (String, String)>("SELECT p256dh, auth FROM push_devices WHERE id = ?")
            .bind(id)
            .fetch_one(db)
            .await
            .unwrap()
    }

    const ENDPOINT: &str = "https://fcm.googleapis.com/fcm/send/abc:123";

    #[tokio::test]
    async fn serves_the_vapid_public_key_to_users() {
        let s = setup().await;
        let (status, body) = call(&s.app, "GET", "/vapid-key", Some(&s.alice), None, None).await;
        assert_eq!(status, StatusCode::OK);
        let key = body["public_key"].as_str().unwrap();
        assert_eq!(URL_SAFE_NO_PAD.decode(key).unwrap().len(), 65);

        let (status, _) = call(&s.app, "GET", "/vapid-key", None, None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let (status, _) = call(&s.app, "GET", "/vapid-key", Some(&s.package), None, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn registers_and_re_registers_a_device() {
        let s = setup().await;
        let (status, device) = call(
            &s.app,
            "POST",
            "/devices",
            Some(&s.alice),
            Some(subscription(ENDPOINT, 1)),
            Some(ANDROID_CHROME),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let id = device["id"].as_i64().unwrap();
        assert_eq!(device["endpoint"], ENDPOINT);
        assert_eq!(device["name"], "Chrome on Android");
        assert!(device["created_at"].as_str().unwrap().ends_with('Z'));
        assert_eq!(device["last_used_at"], Value::Null);
        assert!(device.get("keys").is_none() && device.get("auth").is_none());
        assert_eq!(list(&s.app, &s.alice).await, std::slice::from_ref(&device));

        // Renamed, then registered again with new keys (the browser renewed its subscription):
        // the same row is updated and keeps its name.
        let (status, _) = call(
            &s.app,
            "PATCH",
            &format!("/devices/{id}"),
            Some(&s.alice),
            Some(json!({ "name": "  My phone " })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, again) = call(
            &s.app,
            "POST",
            "/devices",
            Some(&s.scoped),
            Some(subscription(ENDPOINT, 2)),
            Some(ANDROID_CHROME),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(again["id"], id);
        assert_eq!(again["name"], "My phone");
        assert_eq!(again["created_at"], device["created_at"]);
        let new_keys = keys(2);
        assert_eq!(
            stored_keys(&s.db, id).await,
            (
                new_keys["p256dh"].as_str().unwrap().to_owned(),
                new_keys["auth"].as_str().unwrap().to_owned()
            )
        );

        // A name given with the registration replaces it.
        let mut named = subscription(ENDPOINT, 2);
        named["name"] = json!("Work phone");
        let (status, again) = call(
            &s.app,
            "POST",
            "/devices",
            Some(&s.alice),
            Some(named),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(again["name"], "Work phone");
        assert_eq!(list(&s.app, &s.alice).await.len(), 1);

        // Another browser is another device; without a user agent it's just "Device".
        let (status, other) = call(
            &s.app,
            "POST",
            "/devices",
            Some(&s.alice),
            Some(subscription(
                "https://updates.push.services.mozilla.com/wpush/v2/x",
                3,
            )),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(other["name"], "Device");
        let devices = list(&s.app, &s.alice).await;
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0]["id"], other["id"], "newest first");
    }

    #[tokio::test]
    async fn padded_keys_are_stored_without_padding() {
        let s = setup().await;
        let mut body = subscription(ENDPOINT, 1);
        let auth = body["keys"]["auth"].as_str().unwrap().to_owned();
        body["keys"]["auth"] = json!(format!("{auth}=="));
        let (status, device) =
            call(&s.app, "POST", "/devices", Some(&s.alice), Some(body), None).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(
            stored_keys(&s.db, device["id"].as_i64().unwrap()).await.1,
            auth
        );
    }

    #[tokio::test]
    async fn refuses_bad_registrations() {
        let s = setup().await;
        let good = keys(1);
        let point = URL_SAFE_NO_PAD
            .decode(good["p256dh"].as_str().unwrap())
            .unwrap();
        let mut not_on_curve = point.clone();
        not_on_curve[64] ^= 1;
        let cases = [
            json!({ "endpoint": "http://push.example.com/x", "keys": good }),
            json!({ "endpoint": "not a url", "keys": good }),
            json!({ "endpoint": "https:///nohost", "keys": good }),
            json!({ "endpoint": format!("https://push.example.com/{}", "x".repeat(2048)), "keys": good }),
            json!({ "endpoint": ENDPOINT, "keys": { "p256dh": "!!!", "auth": good["auth"] } }),
            json!({ "endpoint": ENDPOINT, "keys": { "p256dh": URL_SAFE_NO_PAD.encode(&point[..33]), "auth": good["auth"] } }),
            json!({ "endpoint": ENDPOINT, "keys": { "p256dh": URL_SAFE_NO_PAD.encode(not_on_curve), "auth": good["auth"] } }),
            json!({ "endpoint": ENDPOINT, "keys": { "p256dh": good["p256dh"], "auth": URL_SAFE_NO_PAD.encode([1u8; 8]) } }),
            json!({ "endpoint": ENDPOINT, "keys": good, "name": "x".repeat(65) }),
        ];
        for body in cases {
            let (status, error) = call(
                &s.app,
                "POST",
                "/devices",
                Some(&s.alice),
                Some(body.clone()),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
            assert!(error["error"].is_string(), "{body}");
        }
        // Missing fields are refused by the JSON extractor.
        let (status, _) = call(
            &s.app,
            "POST",
            "/devices",
            Some(&s.alice),
            Some(json!({ "endpoint": ENDPOINT })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(list(&s.app, &s.alice).await.is_empty());

        // Packages have no user to register for.
        let (status, _) = call(
            &s.app,
            "POST",
            "/devices",
            Some(&s.package),
            Some(subscription(ENDPOINT, 1)),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn renames_and_deletes_only_own_devices() {
        let s = setup().await;
        let (_, device) = call(
            &s.app,
            "POST",
            "/devices",
            Some(&s.alice),
            Some(subscription(ENDPOINT, 1)),
            Some(ANDROID_CHROME),
        )
        .await;
        let path = format!("/devices/{}", device["id"]);

        // Bob doesn't see it, and can't rename or delete it.
        assert!(list(&s.app, &s.bob).await.is_empty());
        let (status, _) = call(
            &s.app,
            "PATCH",
            &path,
            Some(&s.bob),
            Some(json!({ "name": "Mine now" })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = call(&s.app, "DELETE", &path, Some(&s.bob), None, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(list(&s.app, &s.alice).await, std::slice::from_ref(&device));

        // Alice renames it; a blank or too long name is refused.
        for name in ["", "   ", &"x".repeat(65)] {
            let (status, _) = call(
                &s.app,
                "PATCH",
                &path,
                Some(&s.alice),
                Some(json!({ "name": name })),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{name:?}");
        }
        let (status, renamed) = call(
            &s.app,
            "PATCH",
            &path,
            Some(&s.alice),
            Some(json!({ "name": "Pixel" })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(renamed["name"], "Pixel");
        assert_eq!(renamed["id"], device["id"]);
        assert_eq!(list(&s.app, &s.alice).await[0]["name"], "Pixel");

        let (status, _) = call(&s.app, "DELETE", &path, Some(&s.alice), None, None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert!(list(&s.app, &s.alice).await.is_empty());
        let (status, _) = call(&s.app, "DELETE", &path, Some(&s.alice), None, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = call(
            &s.app,
            "PATCH",
            "/devices/999",
            Some(&s.alice),
            Some(json!({ "name": "x" })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn an_endpoint_registered_by_another_user_moves_to_them() {
        let s = setup().await;
        let (_, device) = call(
            &s.app,
            "POST",
            "/devices",
            Some(&s.alice),
            Some(subscription(ENDPOINT, 1)),
            None,
        )
        .await;
        call(
            &s.app,
            "PATCH",
            &format!("/devices/{}", device["id"]),
            Some(&s.alice),
            Some(json!({ "name": "Alice's phone" })),
            None,
        )
        .await;

        // Bob signs in on the same browser and registers it.
        let (status, moved) = call(
            &s.app,
            "POST",
            "/devices",
            Some(&s.bob),
            Some(subscription(ENDPOINT, 1)),
            Some(ANDROID_CHROME),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(moved["id"], device["id"]);
        assert_eq!(moved["name"], "Chrome on Android", "not Alice's name");
        assert!(list(&s.app, &s.alice).await.is_empty());
        assert_eq!(list(&s.app, &s.bob).await, [moved]);
    }

    #[tokio::test]
    async fn deleting_a_user_deletes_their_devices() {
        let s = setup().await;
        for (token, endpoint) in [(&s.alice, ENDPOINT), (&s.bob, "https://push.example.com/b")] {
            let (status, _) = call(
                &s.app,
                "POST",
                "/devices",
                Some(token),
                Some(subscription(endpoint, 1)),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::CREATED);
        }

        #[derive(Iden)]
        enum Users {
            Table,
            Id,
        }
        let (sql, values) = Query::delete()
            .from_table(Users::Table)
            .and_where(Expr::col(Users::Id).eq(s.alice_id))
            .build_sqlite();
        sqlx::query_with(sql, values).execute(&s.db).await.unwrap();

        let owners: Vec<i64> = sqlx::query_scalar("SELECT user_id FROM push_devices")
            .fetch_all(&s.db)
            .await
            .unwrap();
        assert_eq!(owners.len(), 1);
        assert_ne!(owners[0], s.alice_id);
    }
}
