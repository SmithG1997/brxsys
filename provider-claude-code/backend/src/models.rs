//! The provider API's model list (see `brxsys-provider-api`): the Claude models the pinned Claude
//! Code CLI can use with a subscription, with the effort levels its `--effort` takes. Until the
//! provider is signed in, it can't answer, so the list is empty.

use axum::{Json, Router, extract::State, routing::get};
use brxsys_provider_api::{Effort, MODELS_PATH, Model, ModelList};

use crate::AppState;

/// Every current model takes all five levels; the defaults are the models' own. The context
/// windows are the standard ones, in tokens.
const MODELS: [(&str, &str, Effort, u64); 4] = [
    ("claude-opus-5-5", "Claude Opus 5.5", Effort::Medium, 200_000),
    ("claude-sonnet-5-5", "Claude Sonnet 5.5", Effort::High, 200_000),
    ("claude-fable-5-1", "Claude Fable 5.1", Effort::High, 200_000),
    ("claude-haiku-5-5", "Claude Haiku 5.5", Effort::Medium, 200_000),
];
/// The one marked small.
const SMALL: &str = "claude-haiku-5-5";

/// A model's name and effort levels, if it's one of the list.
pub fn find(id: &str) -> Option<(&'static str, &'static [Effort])> {
    MODELS
        .iter()
        .find(|(model, ..)| *model == id)
        .map(|&(_, name, ..)| (name, Effort::ALL.as_slice()))
}

pub fn router() -> Router<AppState> {
    Router::new().route(MODELS_PATH, get(list))
}

async fn list(State(state): State<AppState>) -> Json<ModelList> {
    let models = if state.account.signed_in() {
        MODELS
            .iter()
            .map(|&(id, name, default_effort, context_window)| Model {
                id: id.into(),
                name: name.into(),
                efforts: Effort::ALL.to_vec(),
                default_effort: Some(default_effort),
                small: id == SMALL,
                context_window: Some(context_window),
            })
            .collect()
    } else {
        Vec::new()
    };
    Json(ModelList {
        name: "Claude Code".into(),
        models,
    })
}
