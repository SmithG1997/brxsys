//! Sessions that other packages start for a user, such as the kanban's automations: each is an
//! ordinary session of the user's, in a folder of its own at the top of their tree, so they can
//! open it, follow it and answer it like any other.
//!
//! The calls come from a package's backend, which has no user of its own, so the user is named
//! in the call. A package calls with its package token, and the system says which package it is
//! in `X-Brxsys-Source-Pkg`. A call that carries a user (a page, or a dev setup calling with a
//! user's API token) may only act as that user.

use axum::{
    Json, Router,
    extract::{FromRequestParts, Path, Query, State},
    http::{StatusCode, request::Parts},
    routing::{get, post},
};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};

use crate::{
    AppState,
    error::ApiError,
    folders,
    providers::Provider,
    sessions::{self, ModelChoice},
    user::User,
};

/// Where a session goes when the call doesn't say.
const DEFAULT_FOLDER: &str = ".automations";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/automations/sessions", post(start))
        .route("/automations/sessions/{id}", get(status).delete(delete))
        .route("/automations/sessions/{id}/stop", post(stop))
}

/// Who calls: a package's backend, or a call with a user (who may only act as themselves).
pub struct Caller {
    user: Option<i64>,
    package: Option<String>,
}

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
        let caller = Self {
            user: header("x-brxsys-user").and_then(|id| id.parse().ok()),
            package: header("x-brxsys-source-pkg").map(str::to_owned),
        };
        if caller.user.is_none() && caller.package.is_none() {
            return Err(ApiError::Unauthorized);
        }
        Ok(caller)
    }
}

impl Caller {
    /// The user the call acts as.
    fn acting_as(&self, user: i64) -> Result<User, ApiError> {
        match self.user {
            Some(own) if own != user => Err(ApiError::Forbidden(
                "a call with a user can only act as that user".into(),
            )),
            _ => Ok(User(user)),
        }
    }
}

#[derive(Deserialize)]
struct Start {
    /// The system's id of the user the session is for.
    user: i64,
    title: String,
    /// The first message, as the user's.
    text: String,
    /// One of the providers' models, by its id or its name; the user's last choice when left
    /// out or empty.
    #[serde(default)]
    model: Option<String>,
    /// `normal` or `relaxed`.
    #[serde(default)]
    approvals: Option<String>,
    /// The folder at the top of the user's tree it goes in, made if it isn't there.
    #[serde(default)]
    folder: Option<String>,
}

#[derive(Serialize)]
struct Started {
    id: i64,
    folder_id: i64,
    provider: String,
    model: String,
}

/// Makes a session for the user and sends its first message; the run goes on by itself. 409 when
/// there's no model to answer with.
async fn start(
    caller: Caller,
    State(state): State<AppState>,
    Json(body): Json<Start>,
) -> Result<(StatusCode, Json<Started>), ApiError> {
    let user = caller.acting_as(body.user)?;
    let wanted = body.model.as_deref().map(str::trim).unwrap_or_default();
    let providers = state.providers.list().await;
    let last = sessions::last_model(&state.db, user).await?;
    let model = choose_model(&providers, wanted, &last)?;
    let folder = folders::top_level(
        &state.db,
        user,
        body.folder.as_deref().unwrap_or(DEFAULT_FOLDER),
    )
    .await?;
    let approvals = body.approvals.as_deref().unwrap_or("normal");
    let session = sessions::insert(
        &state,
        user,
        Some(folder),
        &body.title,
        model.clone(),
        approvals,
    )
    .await?;
    let events = sessions::start_turn(&state, user, session.id, &body.text, model.clone()).await;
    let events = match events {
        Ok(events) => events,
        Err(err) => {
            // A session that never got its message is of no use to anyone.
            let _ = sessions::remove(&state, user, session.id).await;
            return Err(err);
        }
    };
    // The run goes on without anyone following it; its events are just let go.
    tokio::spawn(events.for_each(|_| async {}));
    tracing::info!(
        session = session.id,
        user = user.0,
        package = caller.package.as_deref().unwrap_or("-"),
        "started a session for a package"
    );
    Ok((
        StatusCode::CREATED,
        Json(Started {
            id: session.id,
            folder_id: folder,
            provider: model.provider.unwrap_or_default(),
            model: model.model.unwrap_or_default(),
        }),
    ))
}

/// The model to start with: the one asked for, by id or name (case aside), from whichever
/// provider has it; else the user's last choice while its provider still has it; else the first
/// provider's first model.
fn choose_model(
    providers: &[Provider],
    wanted: &str,
    last: &ModelChoice,
) -> Result<ModelChoice, ApiError> {
    let choice = |provider: &Provider, model: &brxsys_provider_api::Model, effort| ModelChoice {
        provider: Some(provider.id.clone()),
        model: Some(model.id.clone()),
        effort,
    };
    if !wanted.is_empty() {
        let found = providers.iter().find_map(|provider| {
            provider
                .models
                .iter()
                .find(|model| {
                    model.id.eq_ignore_ascii_case(wanted) || model.name.eq_ignore_ascii_case(wanted)
                })
                .map(|model| choice(provider, model, None))
        });
        return found.ok_or_else(|| {
            ApiError::Conflict(format!("no model provider has a model called “{wanted}”"))
        });
    }
    let still_there = providers.iter().find_map(|provider| {
        (Some(&provider.id) == last.provider.as_ref())
            .then(|| {
                provider
                    .models
                    .iter()
                    .find(|m| Some(&m.id) == last.model.as_ref())
            })
            .flatten()
            .map(|model| choice(provider, model, last.effort.clone()))
    });
    still_there
        .or_else(|| {
            let provider = providers.first()?;
            Some(choice(provider, provider.models.first()?, None))
        })
        .ok_or_else(|| ApiError::Conflict("there's no model provider to answer with".into()))
}

#[derive(Deserialize)]
struct Of {
    user: i64,
}

#[derive(Serialize)]
struct Status {
    id: i64,
    /// Whether a reply is on the way.
    running: bool,
    /// Whether its run waits for the user to approve a call.
    waiting: bool,
}

/// Whether the session is busy; 404 once it's gone.
async fn status(
    caller: Caller,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(of): Query<Of>,
) -> Result<Json<Status>, ApiError> {
    let user = caller.acting_as(of.user)?;
    sessions::transcript(&state.db, user, id).await?;
    Ok(Json(Status {
        id,
        running: state.runs.is_running(id),
        waiting: state.runs.is_waiting(id),
    }))
}

/// Stops the session's run, if it has one.
async fn stop(
    caller: Caller,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(of): Query<Of>,
) -> Result<StatusCode, ApiError> {
    let user = caller.acting_as(of.user)?;
    sessions::transcript(&state.db, user, id).await?;
    state.runs.stop(id);
    Ok(StatusCode::NO_CONTENT)
}

async fn delete(
    caller: Caller,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(of): Query<Of>,
) -> Result<StatusCode, ApiError> {
    let user = caller.acting_as(of.user)?;
    sessions::remove(&state, user, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use brxsys_provider_api::Model;

    use super::*;

    fn provider(id: &str, models: &[&str]) -> Provider {
        Provider {
            id: id.into(),
            name: id.into(),
            dev: false,
            models: models
                .iter()
                .map(|m| Model {
                    id: m.to_lowercase(),
                    name: (*m).into(),
                    efforts: vec![],
                    default_effort: None,
                    small: false,
                })
                .collect(),
        }
    }

    fn picked(choice: ModelChoice) -> (String, String) {
        (choice.provider.unwrap(), choice.model.unwrap())
    }

    #[test]
    fn chooses_a_model() {
        let providers = [provider("a", &["Fast", "Deep"]), provider("b", &["Other"])];
        let none = ModelChoice::default();
        let pair = |p: &str, m: &str| (p.to_owned(), m.to_owned());
        assert_eq!(
            picked(choose_model(&providers, "OTHER", &none).unwrap()),
            pair("b", "other")
        );
        assert_eq!(
            picked(choose_model(&providers, "deep", &none).unwrap()),
            pair("a", "deep")
        );
        assert!(matches!(
            choose_model(&providers, "missing", &none),
            Err(ApiError::Conflict(_))
        ));
        assert_eq!(
            picked(choose_model(&providers, "", &none).unwrap()),
            pair("a", "fast")
        );
        let last = ModelChoice {
            provider: Some("b".into()),
            model: Some("other".into()),
            effort: Some("high".into()),
        };
        let chosen = choose_model(&providers, "", &last).unwrap();
        assert_eq!(chosen.effort.as_deref(), Some("high"));
        assert_eq!(picked(chosen), pair("b", "other"));
        let gone = ModelChoice {
            provider: Some("c".into()),
            ..last
        };
        assert_eq!(
            picked(choose_model(&providers, "", &gone).unwrap()),
            pair("a", "fast")
        );
        assert!(choose_model(&[], "", &none).is_err());
    }
}
