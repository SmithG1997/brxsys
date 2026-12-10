//! The model router: an auto model is a model of the routes provider (see `routes.rs`) with a
//! route for each [`Tier`], e.g. Opus for planning and a fast model for implementing. Sessions,
//! subagents and automations pick one like any model, and each of its requests goes to the route of
//! one tier.
//!
//! Auto models are kept with the routes, in the same table, so the two share ids and names. A
//! tier's route answers as it does on its own: when its entry's usage limit is reached, its runs
//! stop until a user continues it.

use std::collections::BTreeMap;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, put},
};
use serde::{Deserialize, Serialize};

use crate::{
    AppState,
    error::ApiError,
    routes::{self, Route, Routes},
    user::User,
};

/// What a request of an auto model is for, which picks its route.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    /// Understanding the task and deciding what to do: a strong model.
    Plan,
    /// Carrying out what was decided: a faster, cheaper model.
    Implement,
}

impl Tier {
    /// Every tier, in the order they're shown. An auto model has a route for each; a new tier
    /// needs a variant here, and a rule for when requests use it.
    pub const ALL: [Self; 2] = [Self::Plan, Self::Implement];
    /// The tier for the quick jobs on the side of a session (compaction summaries, skill searches)
    /// and for subagents: the cheap one.
    pub const SIDE: Self = Self::Implement;

    /// As it's stored and sent.
    pub fn name(self) -> &'static str {
        match self {
            Self::Plan => "plan",
            Self::Implement => "implement",
        }
    }
}

/// An auto model: a name, and the route of each tier.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Auto {
    pub id: i64,
    pub name: String,
    /// The route of each tier, by id.
    pub tiers: BTreeMap<Tier, i64>,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    name: String,
    tiers: String,
}

impl Row {
    fn auto(self) -> Auto {
        Auto {
            id: self.id,
            name: self.name,
            tiers: serde_json::from_str(&self.tiers).unwrap_or_default(),
        }
    }
}

impl Routes {
    pub async fn autos(&self) -> Result<Vec<Auto>, sqlx::Error> {
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT id, name, tiers FROM routes WHERE tiers IS NOT NULL ORDER BY name",
        )
        .fetch_all(&self.db)
        .await?;
        Ok(rows.into_iter().map(Row::auto).collect())
    }

    /// The auto model a model id of the routes provider names.
    pub async fn find_auto(&self, model: &str) -> Option<Auto> {
        let id: i64 = model.parse().ok()?;
        let row: Option<Row> =
            sqlx::query_as("SELECT id, name, tiers FROM routes WHERE id = ? AND tiers IS NOT NULL")
                .bind(id)
                .fetch_optional(&self.db)
                .await
                .inspect_err(|err| tracing::warn!(?err, "couldn't read an auto model"))
                .ok()?;
        row.map(Row::auto)
    }

    /// The route of the auto model's tier.
    pub async fn tier_route(&self, auto: &Auto, tier: Tier) -> Result<Route, String> {
        let gone = || {
            format!(
                "the route of the auto model “{}” for the {} tier doesn't exist any more",
                auto.name,
                tier.name()
            )
        };
        let id = auto.tiers.get(&tier).ok_or_else(gone)?;
        self.find(&id.to_string()).await.ok_or_else(gone)
    }

    /// The names of the auto models that use the route.
    pub async fn used_by(&self, route: i64) -> Result<Vec<String>, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT name FROM routes WHERE tiers IS NOT NULL
             AND EXISTS (SELECT 1 FROM json_each(routes.tiers) WHERE json_each.value = ?)
             ORDER BY name",
        )
        .bind(route)
        .fetch_all(&self.db)
        .await
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/auto-models", get(list).post(create))
        .route("/auto-models/{id}", put(update).delete(remove))
}

#[derive(Deserialize)]
struct Body {
    name: String,
    /// The route of each tier, by id.
    tiers: BTreeMap<Tier, i64>,
}

/// A name as a route's, and an existing route (not an auto model) for each tier.
async fn validate(routes: &Routes, body: Body) -> Result<(String, String), ApiError> {
    let name = body.name.trim().to_owned();
    let tiers: Vec<&str> = Tier::ALL.iter().map(|tier| tier.name()).collect();
    if !routes::valid_name(&name) || Tier::ALL.iter().any(|tier| !body.tiers.contains_key(tier)) {
        return Err(ApiError::BadRequest(format!(
            "an auto model needs a name of up to {} characters and a route for each tier ({})",
            routes::MAX_NAME_CHARS,
            tiers.join(", ")
        )));
    }
    for (tier, id) in &body.tiers {
        if routes.find(&id.to_string()).await.is_none() {
            return Err(ApiError::BadRequest(format!(
                "the {} tier's route doesn't exist (an auto model's tiers are routes, not auto \
                 models)",
                tier.name()
            )));
        }
    }
    let tiers = serde_json::to_string(&body.tiers).map_err(ApiError::internal)?;
    Ok((name, tiers))
}

async fn list(_user: User, State(state): State<AppState>) -> Result<Json<Vec<Auto>>, ApiError> {
    Ok(Json(state.providers.routes().autos().await?))
}

async fn create(
    _user: User,
    State(state): State<AppState>,
    Json(body): Json<Body>,
) -> Result<(StatusCode, Json<Auto>), ApiError> {
    let routes = state.providers.routes();
    let (name, tiers) = validate(routes, body).await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO routes (name, entries, tiers) VALUES (?, '[]', ?) RETURNING id",
    )
    .bind(name)
    .bind(tiers)
    .fetch_one(&routes.db)
    .await
    .map_err(routes::name_taken)?;
    let auto = routes
        .find_auto(&id.to_string())
        .await
        .ok_or(ApiError::NotFound)?;
    Ok((StatusCode::CREATED, Json(auto)))
}

async fn update(
    _user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<Body>,
) -> Result<Json<Auto>, ApiError> {
    let routes = state.providers.routes();
    let (name, tiers) = validate(routes, body).await?;
    let done =
        sqlx::query("UPDATE routes SET name = ?, tiers = ? WHERE id = ? AND tiers IS NOT NULL")
            .bind(name)
            .bind(tiers)
            .bind(id)
            .execute(&routes.db)
            .await
            .map_err(routes::name_taken)?;
    if done.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    let auto = routes
        .find_auto(&id.to_string())
        .await
        .ok_or(ApiError::NotFound)?;
    Ok(Json(auto))
}

async fn remove(
    _user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let done = sqlx::query("DELETE FROM routes WHERE id = ? AND tiers IS NOT NULL")
        .bind(id)
        .execute(&state.providers.routes().db)
        .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use brxsys_provider_api::MessagesRequest;
    use futures_util::StreamExt;
    use serde_json::{Value, json};

    use super::*;
    use crate::{automations::tests::Agent, routes::ROUTES};

    /// Two routes of the fake provider, one for each tier, and an auto model of them; their ids.
    pub(crate) async fn auto_model(agent: &Agent) -> (i64, i64, i64) {
        let mut ids = Vec::new();
        for (name, model) in [("Big", "fake-1"), ("Small", "fake-2")] {
            let route =
                json!({ "name": name, "entries": [{ "provider": "fake", "model": model }] });
            let (code, made) = agent.call("POST", "/routes", Some(1), Some(route)).await;
            assert_eq!(code, StatusCode::CREATED, "{made}");
            ids.push(made["id"].as_i64().unwrap());
        }
        let body = json!({ "name": "Auto", "tiers": { "plan": ids[0], "implement": ids[1] } });
        let (code, made) = agent
            .call("POST", "/auto-models", Some(1), Some(body))
            .await;
        assert_eq!(code, StatusCode::CREATED, "{made}");
        (made["id"].as_i64().unwrap(), ids[0], ids[1])
    }

    #[tokio::test]
    async fn manages_auto_models() {
        let agent = Agent::new().await;
        let (auto, big, small) = auto_model(&agent).await;
        let create = async |name: &str, tiers: Value| {
            let body = json!({ "name": name, "tiers": tiers });
            agent
                .call("POST", "/auto-models", Some(1), Some(body))
                .await
                .0
        };

        // A route for each tier, and only routes.
        let bad = StatusCode::BAD_REQUEST;
        assert_eq!(create("x", json!({ "plan": big })).await, bad);
        assert_eq!(
            create("x", json!({ "plan": big, "implement": auto })).await,
            bad
        );
        assert_eq!(
            create("x", json!({ "plan": big, "implement": 999 })).await,
            bad
        );
        assert_eq!(
            create(" ", json!({ "plan": big, "implement": small })).await,
            bad
        );
        let unknown = json!({ "plan": big, "implement": small, "review": small });
        assert_eq!(create("x", unknown).await, StatusCode::UNPROCESSABLE_ENTITY);
        // Routes and auto models share their names.
        let taken = create("Big", json!({ "plan": big, "implement": small })).await;
        assert_eq!(taken, StatusCode::CONFLICT);
        // Only the user's own calls.
        let body = json!({ "name": "x", "tiers": { "plan": big, "implement": small } });
        let (code, _) = agent.call("POST", "/auto-models", None, Some(body)).await;
        assert_eq!(code, StatusCode::UNAUTHORIZED);

        let (_, autos) = agent.call("GET", "/auto-models", Some(1), None).await;
        assert_eq!(
            autos,
            json!([{ "id": auto, "name": "Auto", "tiers": { "plan": big, "implement": small } }])
        );
        // The routes are the others.
        let (_, routes) = agent.call("GET", "/routes", Some(1), None).await;
        let names: Vec<&str> = routes
            .as_array()
            .unwrap()
            .iter()
            .map(|route| route["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["Big", "Small"]);
        let path = format!("/routes/{auto}/continue");
        let (code, _) = agent.call("POST", &path, Some(1), None).await;
        assert_eq!(code, StatusCode::NOT_FOUND);

        // Listed after the routes, as a model of the routes provider.
        let (_, providers) = agent.call("GET", "/providers", Some(1), None).await;
        let routes = providers
            .as_array()
            .unwrap()
            .iter()
            .find(|provider| provider["id"] == ROUTES)
            .unwrap();
        let model = &routes["models"][2];
        assert_eq!(model["id"], auto.to_string());
        assert_eq!(model["name"], "Auto");
        // The smaller window of the two: fake-2 doesn't say.
        assert_eq!(model["context_window"], 10_000);
        assert_eq!(
            model["hint"],
            "An auto model, picking a route per request: plan with Big, implement with Small."
        );

        // A route an auto model uses stays.
        let path = format!("/routes/{small}");
        let (code, refused) = agent.call("DELETE", &path, Some(1), None).await;
        assert_eq!(code, StatusCode::CONFLICT);
        assert!(
            refused["error"].as_str().unwrap().contains("Auto"),
            "{refused}"
        );

        let body = json!({ "name": "Swapped", "tiers": { "plan": small, "implement": big } });
        let path = format!("/auto-models/{auto}");
        let (code, updated) = agent.call("PUT", &path, Some(1), Some(body.clone())).await;
        assert_eq!(code, StatusCode::OK, "{updated}");
        assert_eq!(updated["tiers"]["plan"], small);
        // A route isn't an auto model.
        let path = format!("/auto-models/{big}");
        let (code, _) = agent.call("PUT", &path, Some(1), Some(body)).await;
        assert_eq!(code, StatusCode::NOT_FOUND);
        let (code, _) = agent.call("DELETE", &path, Some(1), None).await;
        assert_eq!(code, StatusCode::NOT_FOUND);

        let path = format!("/auto-models/{auto}");
        let (code, _) = agent.call("DELETE", &path, Some(1), None).await;
        assert_eq!(code, StatusCode::NO_CONTENT);
        let path = format!("/routes/{small}");
        let (code, _) = agent.call("DELETE", &path, Some(1), None).await;
        assert_eq!(code, StatusCode::NO_CONTENT);
    }

    /// Asked directly, as the quick jobs ask, an auto model answers with its side tier.
    #[tokio::test]
    async fn quick_jobs_use_the_side_tier() {
        let agent = Agent::new().await;
        let (auto, _, _) = auto_model(&agent).await;
        let request = MessagesRequest {
            model: auto.to_string(),
            effort: None,
            system: None,
            messages: vec![],
            tools: vec![],
            session: None,
        };
        let providers = &agent.state.providers;
        let (served, answer) = providers.answer(ROUTES, &request, None).await.unwrap();
        assert_eq!(served.tier, Some(Tier::SIDE));
        assert_eq!(served.route.as_deref(), Some("Small"));
        assert_eq!((&*served.provider, &*served.model), ("fake", "fake-2"));
        assert!(answer.collect::<Vec<_>>().await.last().unwrap().is_last());
        let (served, _) = providers
            .answer(ROUTES, &request, Some(Tier::Plan))
            .await
            .unwrap();
        assert_eq!(served.model, "fake-1");
    }
}
