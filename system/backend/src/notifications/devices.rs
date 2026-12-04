//! The devices a user registered for push: one per browser subscription, keyed by its endpoint.

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, Uri, header::USER_AGENT},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sea_query::{Expr, ExprTrait, Iden, Order, Query, SimpleExpr};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use super::Notifications;
use crate::{
    auth::AuthUser,
    db::{BuildSqlite, utc},
    error::ApiError,
};

const MAX_NAME_LEN: usize = 64;
/// Push services' endpoints are well under this; it only keeps junk out.
const MAX_ENDPOINT_LEN: usize = 2048;
/// An uncompressed P-256 point, as browsers give `p256dh`.
const P256DH_LEN: usize = 65;
/// The auth secret's length (RFC 8291).
const AUTH_LEN: usize = 16;

#[derive(Iden)]
pub(super) enum PushDevices {
    Table,
    Id,
    UserId,
    Endpoint,
    P256dh,
    Auth,
    Name,
    CreatedAt,
    LastUsedAt,
}

const COLUMNS: [PushDevices; 5] = [
    PushDevices::Id,
    PushDevices::Endpoint,
    PushDevices::Name,
    PushDevices::CreatedAt,
    PushDevices::LastUsedAt,
];

#[derive(FromRow)]
struct DeviceRow {
    id: i64,
    endpoint: String,
    name: String,
    created_at: String,
    last_used_at: Option<String>,
}

/// A device as the API lists it. The subscription's keys stay in the system: only sending needs
/// them. The endpoint lets a browser find its own entry.
#[derive(Serialize)]
pub struct DeviceView {
    id: i64,
    endpoint: String,
    name: String,
    created_at: String,
    last_used_at: Option<String>,
}

impl From<DeviceRow> for DeviceView {
    fn from(row: DeviceRow) -> Self {
        Self {
            id: row.id,
            endpoint: row.endpoint,
            name: row.name,
            created_at: utc(&row.created_at),
            last_used_at: row.last_used_at.as_deref().map(utc),
        }
    }
}

/// The caller's own devices, newest first.
pub async fn list(
    user: AuthUser,
    State(state): State<Notifications>,
) -> Result<Json<Vec<DeviceView>>, ApiError> {
    let (sql, values) = Query::select()
        .columns(COLUMNS)
        .from(PushDevices::Table)
        .and_where(Expr::col(PushDevices::UserId).eq(user.id))
        .order_by(PushDevices::Id, Order::Desc)
        .build_sqlite();
    let rows: Vec<DeviceRow> = sqlx::query_as_with(sql, values)
        .fetch_all(&state.db)
        .await?;
    Ok(Json(rows.into_iter().map(DeviceView::from).collect()))
}

/// A `PushSubscription` as its `toJSON()` gives it, with an optional name.
#[derive(Deserialize)]
pub struct RegisterRequest {
    endpoint: String,
    keys: SubscriptionKeys,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
struct SubscriptionKeys {
    p256dh: String,
    auth: String,
}

/// Registers the caller's browser. The endpoint identifies it: registering an endpoint again
/// (e.g. after the browser renewed its keys) updates that device instead of adding one, and keeps
/// its name unless a new one is given. An endpoint registered by another user moves to the caller,
/// since that's who's signed in on the browser now.
pub async fn register(
    user: AuthUser,
    State(state): State<Notifications>,
    headers: HeaderMap,
    Json(req): Json<RegisterRequest>,
) -> Result<(StatusCode, Json<DeviceView>), ApiError> {
    check_endpoint(&req.endpoint)?;
    let p256dh = decode_key(&req.keys.p256dh, "keys.p256dh")?;
    if p256dh.len() != P256DH_LEN || p256::PublicKey::from_sec1_bytes(&p256dh).is_err() {
        return Err(ApiError::BadRequest(
            "keys.p256dh must be an uncompressed P-256 public key".into(),
        ));
    }
    let auth = decode_key(&req.keys.auth, "keys.auth")?;
    if auth.len() != AUTH_LEN {
        return Err(ApiError::BadRequest(format!(
            "keys.auth must be {AUTH_LEN} bytes"
        )));
    }
    // Stored in one form, without padding, whatever the browser sent.
    let (p256dh, auth) = (URL_SAFE_NO_PAD.encode(p256dh), URL_SAFE_NO_PAD.encode(auth));
    let name = req.name.as_deref().map(check_name).transpose()?;

    // IMMEDIATE takes the write lock up front, so two registrations of one endpoint at once can't
    // both find it missing.
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let (sql, values) = Query::select()
        .columns([PushDevices::Id, PushDevices::UserId])
        .from(PushDevices::Table)
        .and_where(Expr::col(PushDevices::Endpoint).eq(req.endpoint.as_str()))
        .build_sqlite();
    let existing: Option<(i64, i64)> = sqlx::query_as_with(sql, values)
        .fetch_optional(&mut *tx)
        .await?;

    let (status, row): (StatusCode, DeviceRow) = match existing {
        None => {
            let name = name.unwrap_or_else(|| name_from_user_agent(&headers));
            let (sql, values) = Query::insert()
                .into_table(PushDevices::Table)
                .columns([
                    PushDevices::UserId,
                    PushDevices::Endpoint,
                    PushDevices::P256dh,
                    PushDevices::Auth,
                    PushDevices::Name,
                ])
                .values_panic([
                    user.id.into(),
                    req.endpoint.as_str().into(),
                    p256dh.into(),
                    auth.into(),
                    name.into(),
                ])
                .returning(Query::returning().columns(COLUMNS))
                .build_sqlite();
            let row = sqlx::query_as_with(sql, values).fetch_one(&mut *tx).await?;
            (StatusCode::CREATED, row)
        }
        Some((id, owner)) => {
            let moved = owner != user.id;
            let mut update = Query::update();
            update
                .table(PushDevices::Table)
                .value(PushDevices::P256dh, p256dh)
                .value(PushDevices::Auth, auth)
                .and_where(Expr::col(PushDevices::Id).eq(id))
                .returning(Query::returning().columns(COLUMNS));
            if moved {
                // A new device of the caller's, as far as they can tell.
                update
                    .value(PushDevices::UserId, user.id)
                    .value(PushDevices::CreatedAt, Expr::current_timestamp())
                    .value(
                        PushDevices::LastUsedAt,
                        SimpleExpr::Constant(None::<String>.into()),
                    );
            }
            match name {
                Some(name) => {
                    update.value(PushDevices::Name, name);
                }
                None if moved => {
                    update.value(PushDevices::Name, name_from_user_agent(&headers));
                }
                None => {}
            }
            let (sql, values) = update.build_sqlite();
            let row = sqlx::query_as_with(sql, values).fetch_one(&mut *tx).await?;
            if moved {
                tracing::info!(
                    device = id,
                    from = owner,
                    to = user.id,
                    "push device changed user"
                );
            }
            (StatusCode::OK, row)
        }
    };
    tx.commit().await?;
    if status == StatusCode::CREATED {
        tracing::info!(user = user.id, device = row.id, "registered push device");
    }
    Ok((status, Json(row.into())))
}

#[derive(Deserialize)]
pub struct RenameRequest {
    name: String,
}

pub async fn rename(
    user: AuthUser,
    State(state): State<Notifications>,
    Path(id): Path<i64>,
    Json(req): Json<RenameRequest>,
) -> Result<Json<DeviceView>, ApiError> {
    let name = check_name(&req.name)?;
    let (sql, values) = Query::update()
        .table(PushDevices::Table)
        .value(PushDevices::Name, name)
        .and_where(Expr::col(PushDevices::Id).eq(id))
        .and_where(Expr::col(PushDevices::UserId).eq(user.id))
        .returning(Query::returning().columns(COLUMNS))
        .build_sqlite();
    let row: DeviceRow = sqlx::query_as_with(sql, values)
        .fetch_optional(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;
    Ok(Json(row.into()))
}

/// Deletes one of the caller's devices: it gets no more notifications from this system.
pub async fn remove(
    user: AuthUser,
    State(state): State<Notifications>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let (sql, values) = Query::delete()
        .from_table(PushDevices::Table)
        .and_where(Expr::col(PushDevices::Id).eq(id))
        .and_where(Expr::col(PushDevices::UserId).eq(user.id))
        .build_sqlite();
    let result = sqlx::query_with(sql, values).execute(&state.db).await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    tracing::info!(user = user.id, device = id, "deleted push device");
    Ok(StatusCode::NO_CONTENT)
}

/// Push services are reached over https only (RFC 8030).
fn check_endpoint(endpoint: &str) -> Result<(), ApiError> {
    let invalid = || ApiError::BadRequest("endpoint must be an https URL".into());
    if endpoint.len() > MAX_ENDPOINT_LEN {
        return Err(ApiError::BadRequest(format!(
            "endpoint can be at most {MAX_ENDPOINT_LEN} characters"
        )));
    }
    let uri: Uri = endpoint.parse().map_err(|_| invalid())?;
    match (uri.scheme_str(), uri.host()) {
        (Some("https"), Some(host)) if !host.is_empty() => Ok(()),
        _ => Err(invalid()),
    }
}

/// base64url, as browsers encode subscription keys, with or without padding.
fn decode_key(value: &str, field: &str) -> Result<Vec<u8>, ApiError> {
    URL_SAFE_NO_PAD
        .decode(value.trim_end_matches('='))
        .map_err(|_| ApiError::BadRequest(format!("{field} must be base64url")))
}

fn check_name(name: &str) -> Result<String, ApiError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ApiError::BadRequest("the device needs a name".into()));
    }
    if name.chars().count() > MAX_NAME_LEN {
        return Err(ApiError::BadRequest(format!(
            "the name can be at most {MAX_NAME_LEN} characters"
        )));
    }
    Ok(name.to_owned())
}

/// A short label for a device without a name, e.g. "Firefox on Android", from its user agent.
fn name_from_user_agent(headers: &HeaderMap) -> String {
    let user_agent = headers
        .get(USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    // Order matters: most browsers also claim to be Chrome and Safari, and Android is Linux.
    let browser = [
        ("Edg", "Edge"),
        ("OPR/", "Opera"),
        ("SamsungBrowser/", "Samsung Internet"),
        ("Firefox/", "Firefox"),
        ("FxiOS/", "Firefox"),
        ("CriOS/", "Chrome"),
        ("Chrome/", "Chrome"),
        ("Safari/", "Safari"),
    ]
    .into_iter()
    .find(|(token, _)| user_agent.contains(token))
    .map(|(_, name)| name);
    let system = [
        ("iPhone", "iPhone"),
        ("iPad", "iPad"),
        ("Android", "Android"),
        ("CrOS", "ChromeOS"),
        ("Windows", "Windows"),
        ("Macintosh", "macOS"),
        ("Linux", "Linux"),
    ]
    .into_iter()
    .find(|(token, _)| user_agent.contains(token))
    .map(|(_, name)| name);
    match (browser, system) {
        (Some(browser), Some(system)) => format!("{browser} on {system}"),
        (Some(name), None) | (None, Some(name)) => name.to_owned(),
        (None, None) => "Device".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    fn name(user_agent: &str) -> String {
        let mut headers = HeaderMap::new();
        headers.insert(USER_AGENT, HeaderValue::from_str(user_agent).unwrap());
        name_from_user_agent(&headers)
    }

    #[test]
    fn names_devices_after_their_browser_and_system() {
        let cases = [
            (
                "Mozilla/5.0 (iPhone; CPU iPhone OS 17_5 like Mac OS X) AppleWebKit/605.1.15 \
                 (KHTML, like Gecko) Version/17.5 Mobile/15E148 Safari/604.1",
                "Safari on iPhone",
            ),
            (
                "Mozilla/5.0 (Android 14; Mobile; rv:132.0) Gecko/132.0 Firefox/132.0",
                "Firefox on Android",
            ),
            (
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) \
                 Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0",
                "Edge on Windows",
            ),
            (
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like \
                 Gecko) Chrome/131.0.0.0 Safari/537.36",
                "Chrome on macOS",
            ),
            (
                "Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0",
                "Firefox on Linux",
            ),
            ("curl/8.5.0", "Device"),
        ];
        for (user_agent, expected) in cases {
            assert_eq!(name(user_agent), expected, "{user_agent}");
        }
        assert_eq!(name_from_user_agent(&HeaderMap::new()), "Device");
    }
}
