//! A VM's snapshots: Incus keeps them in the storage pool next to its disk. Taking one of a running
//! VM saves its disk as it is (not its memory); restoring one puts the disk back, and Incus stops
//! a running VM for that and starts it again after.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{Method, StatusCode},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{AppState, error::ApiError, user::User, vms};

#[derive(Serialize, Debug, PartialEq)]
pub struct Snapshot {
    pub name: String,
    pub created_at: Option<String>,
}

impl Snapshot {
    fn from_incus(snapshot: &Value) -> Self {
        let text = |value: &Value| value.as_str().map(str::to_owned);
        // Listed as `<instance>/<snapshot>`.
        let name = text(&snapshot["name"]).unwrap_or_default();
        let name = name.rsplit('/').next().unwrap_or_default().to_owned();
        Self {
            name,
            created_at: text(&snapshot["created_at"]),
        }
    }
}

/// What Incus takes as a snapshot name, kept simple as it's part of the URLs: up to 63 letters,
/// digits, `-`, `_` and `.`, starting with a letter or digit.
pub fn valid_snapshot_name(name: &str) -> bool {
    name.len() <= 63
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/vms/{name}/snapshots", get(list).post(create))
        .route(
            "/vms/{name}/snapshots/{snapshot}",
            axum::routing::delete(remove),
        )
        .route("/vms/{name}/snapshots/{snapshot}/restore", post(restore))
}

/// The VM, made (not being made or failed).
async fn made(state: &AppState, name: String) -> Result<String, ApiError> {
    if !vms::valid_name(&name) {
        return Err(ApiError::NotFound);
    }
    let vm = vms::find(state, &name).await?;
    if matches!(vm.status.as_str(), "creating" | "failed") {
        return Err(ApiError::Conflict("it isn't made yet".into()));
    }
    Ok(name)
}

fn checked(snapshot: String) -> Result<String, ApiError> {
    if valid_snapshot_name(&snapshot) {
        Ok(snapshot)
    } else {
        Err(ApiError::NotFound)
    }
}

/// The VM's snapshots, the newest first.
async fn list(
    _user: User,
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<Json<Vec<Snapshot>>, ApiError> {
    let name = made(&state, name).await?;
    let snapshots = state
        .incus
        .get(&format!("/1.0/instances/{name}/snapshots?recursion=1"))
        .await?;
    let mut snapshots: Vec<Snapshot> = snapshots
        .as_array()
        .into_iter()
        .flatten()
        .map(Snapshot::from_incus)
        .collect();
    // RFC 3339 times in UTC sort as text.
    snapshots.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(Json(snapshots))
}

#[derive(Deserialize)]
struct CreateRequest {
    /// Incus names it (`snap0`, `snap1`, …) when it's empty.
    #[serde(default)]
    name: String,
}

async fn create(
    _user: User,
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(req): Json<CreateRequest>,
) -> Result<StatusCode, ApiError> {
    let name = made(&state, name).await?;
    let snapshot = req.name.trim();
    if !snapshot.is_empty() && !valid_snapshot_name(snapshot) {
        return Err(ApiError::BadRequest(
            "a snapshot's name is up to 63 letters, digits, -, _ and ., starting with a letter or \
             digit"
                .into(),
        ));
    }
    let path = format!("/1.0/instances/{name}/snapshots");
    if !snapshot.is_empty() {
        match state.incus.get(&format!("{path}/{snapshot}")).await {
            Ok(_) => {
                return Err(ApiError::Conflict(format!(
                    "there's already a snapshot called {snapshot}"
                )));
            }
            Err(err) if err.status == 404 => {}
            Err(err) => return Err(err.into()),
        }
    }
    let body = json!({ "name": snapshot, "stateful": false });
    state.incus.run(Method::POST, &path, Some(&body)).await?;
    tracing::info!(name, snapshot, "took a snapshot");
    Ok(StatusCode::CREATED)
}

async fn restore(
    _user: User,
    State(state): State<AppState>,
    Path((name, snapshot)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let name = made(&state, name).await?;
    let snapshot = checked(snapshot)?;
    // Not found as a 404 of its own: a 404 from the PUT would read as the VM missing.
    state
        .incus
        .get(&format!("/1.0/instances/{name}/snapshots/{snapshot}"))
        .await?;
    let body = json!({ "restore": snapshot });
    state
        .incus
        .run(Method::PUT, &format!("/1.0/instances/{name}"), Some(&body))
        .await?;
    tracing::info!(name, snapshot, "restored a snapshot");
    Ok(StatusCode::NO_CONTENT)
}

async fn remove(
    _user: User,
    State(state): State<AppState>,
    Path((name, snapshot)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let name = made(&state, name).await?;
    let snapshot = checked(snapshot)?;
    state
        .incus
        .run(
            Method::DELETE,
            &format!("/1.0/instances/{name}/snapshots/{snapshot}"),
            None,
        )
        .await?;
    tracing::info!(name, snapshot, "deleted a snapshot");
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_names() {
        for valid in ["snap0", "before-upgrade", "v1.2_x", "0"] {
            assert!(valid_snapshot_name(valid), "{valid}");
        }
        for invalid in ["", "-a", ".a", "a/b", "a b", "a?b", &"a".repeat(64)] {
            assert!(!valid_snapshot_name(invalid), "{invalid:?}");
        }
    }

    #[test]
    fn reads_incus_snapshots() {
        let snapshot = Snapshot::from_incus(&json!({
            "name": "dev/snap0",
            "created_at": "2026-11-16T01:00:00Z",
        }));
        assert_eq!(
            snapshot,
            Snapshot {
                name: "snap0".into(),
                created_at: Some("2026-11-16T01:00:00Z".into()),
            }
        );
    }
}
