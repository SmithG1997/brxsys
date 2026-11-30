//! Model providers: packages (or dev tunnels) with the `brxsys.ai-provider` label, called through
//! the system's proxy (see `brxsys-provider-api`). A provider that doesn't say what models it has,
//! or has none (e.g. it isn't signed in), isn't offered.

use std::time::Duration;

use axum::{Json, Router, extract::State, routing::get};
use brxsys_provider_api::{
    Effort, Event, LABEL, MESSAGES_PATH, MODELS_PATH, MessagesRequest, Model, ModelList, VERSION,
    sse,
};
use futures_util::{Stream, StreamExt, future::join_all};
use serde::Serialize;

use crate::{
    AppState,
    system_api::{Package, SystemApi},
    user::User,
};

/// How long a provider gets to list its models; a slow one is left out rather than holding up the
/// page.
const LIST_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub struct Providers {
    api: SystemApi,
}

#[derive(Serialize)]
pub struct Provider {
    /// The package's name: what a session stores, and where it's called.
    pub id: String,
    pub name: String,
    /// A dev tunnel rather than an installed package.
    pub dev: bool,
    pub models: Vec<Model>,
}

impl Providers {
    pub fn new(api: SystemApi) -> Self {
        Self { api }
    }

    /// The providers that answer with models, by name.
    pub async fn list(&self) -> Vec<Provider> {
        let Ok((url, token)) = self.api.system() else {
            return Vec::new();
        };
        let packages = match self.api.packages(LABEL, VERSION).await {
            Ok(packages) => packages,
            Err(err) => {
                tracing::warn!(%err, "couldn't list the providers");
                return Vec::new();
            }
        };

        let answers = join_all(packages.into_iter().map(|package| async move {
            match self.models(url, token, &package.name).await {
                Ok(list) => Some(provider(package, list)),
                Err(err) => {
                    tracing::warn!(provider = package.name, %err, "a provider didn't answer");
                    None
                }
            }
        }))
        .await;

        let mut providers: Vec<_> = answers
            .into_iter()
            .flatten()
            .filter(|provider| !provider.models.is_empty())
            .collect();
        providers.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
        providers
    }

    /// What a provider says its models are.
    async fn models(&self, url: &str, token: &str, provider: &str) -> reqwest::Result<ModelList> {
        self.api
            .http
            .get(format!("{url}/pkg/{provider}{MODELS_PATH}"))
            .timeout(LIST_TIMEOUT)
            .bearer_auth(token)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)?
            .json()
            .await
    }

    /// The model as its provider says it is now (how many tokens its context holds, whether it
    /// can see images); `None` when the provider doesn't have it or doesn't answer.
    pub async fn model(&self, provider: &str, model: &str) -> Option<Model> {
        let (url, token) = self.api.system().ok()?;
        match self.models(url, token, provider).await {
            Ok(list) => {
                let mut model = list.models.into_iter().find(|m| m.id == model)?;
                model.context_window = model.context_window.filter(|window| *window > 0);
                Some(model)
            }
            Err(err) => {
                tracing::warn!(provider, %err, "a provider didn't say its models");
                None
            }
        }
    }

    /// The model for a quick job on the side of a session: its provider's small model, or else
    /// the session's own. `None` when the provider doesn't answer, or has neither.
    pub async fn quick_model(&self, provider: &str, model: &str) -> Option<Model> {
        let provider = self.list().await.into_iter().find(|p| p.id == provider)?;
        let models = provider.models;
        let small = models.iter().find(|m| m.small);
        small.or_else(|| models.iter().find(|m| m.id == model)).cloned()
    }

    /// Asks a provider for an answer. The stream ends with its `stop` or `error` event; when the
    /// answer breaks off before one, it ends with an error made here.
    pub async fn answer(
        &self,
        provider: &str,
        request: &MessagesRequest,
    ) -> Result<impl Stream<Item = Event> + use<>, String> {
        let (url, token) = self
            .api
            .system()
            .map_err(|err| format!("{err}, so no provider can be reached"))?;
        let response = self
            .api
            .http
            .post(format!("{url}/pkg/{provider}{MESSAGES_PATH}"))
            .bearer_auth(token)
            .json(request)
            .send()
            .await
            .map_err(|err| format!("couldn't reach {provider}: {err}"))?;
        if !response.status().is_success() {
            let status = response.status();
            let body: serde_json::Value = response.json().await.unwrap_or_default();
            let error = body["error"].as_str().unwrap_or("no details");
            return Err(format!(
                "{provider} refused the request ({status}): {error}"
            ));
        }

        let state = (response.bytes_stream(), sse::Decoder::default(), false);
        Ok(futures_util::stream::unfold(
            state,
            |(mut bytes, mut decoder, done)| async move {
                if done {
                    return None;
                }
                loop {
                    if let Some(event) = decoder.next_event() {
                        let done = event.is_last();
                        return Some((event, (bytes, decoder, done)));
                    }
                    let message = match bytes.next().await {
                        Some(Ok(chunk)) => {
                            decoder.push(&chunk);
                            continue;
                        }
                        Some(Err(err)) => format!("the answer broke off: {err}"),
                        None => "the answer ended early".to_owned(),
                    };
                    let event = Event::Error {
                        message,
                        retryable: true,
                    };
                    return Some((event, (bytes, decoder, true)));
                }
            },
        ))
    }
}

/// Keeps what the agent can use: models with an id and a name, and effort levels it knows, with a
/// default among them. Only the first model marked small stays marked.
fn provider(package: Package, list: ModelList) -> Provider {
    let mut small = false;
    let models = list
        .models
        .into_iter()
        .filter(|model| !model.id.is_empty() && !model.name.is_empty())
        .map(|mut model| {
            model.efforts.retain(|effort| *effort != Effort::Unknown);
            model.default_effort = model
                .default_effort
                .filter(|effort| model.efforts.contains(effort))
                .or_else(|| model.efforts.first().copied());
            if model.small && std::mem::replace(&mut small, true) {
                model.small = false;
            }
            model.context_window = model.context_window.filter(|window| *window > 0);
            model
        })
        .collect();
    let name = Some(list.name)
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| package.name.clone());
    Provider {
        id: package.name,
        name,
        dev: package.kind == "tunnel",
        models,
    }
}

pub fn router() -> Router<AppState> {
    Router::new().route("/providers", get(list))
}

async fn list(_user: User, State(state): State<AppState>) -> Json<Vec<Provider>> {
    Json(state.providers.list().await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_what_the_agent_can_use() {
        let model = |id: &str, efforts: Vec<Effort>, default_effort| Model {
            id: id.into(),
            name: id.to_uppercase(),
            efforts,
            default_effort,
            small: true,
            context_window: None,
            hint: None,
            vision: false,
        };
        let provider = provider(
            Package {
                name: "dev_p".into(),
                kind: "tunnel".into(),
            },
            ModelList {
                name: " ".into(),
                models: vec![
                    model(
                        "a",
                        vec![Effort::Unknown, Effort::Low, Effort::High],
                        Some(Effort::Unknown),
                    ),
                    model("b", vec![], Some(Effort::Max)),
                    model("", vec![], None),
                ],
            },
        );
        assert_eq!(provider.name, "dev_p");
        assert!(provider.dev);
        assert_eq!(provider.models.len(), 2);
        assert_eq!(provider.models[0].efforts, [Effort::Low, Effort::High]);
        assert_eq!(provider.models[0].default_effort, Some(Effort::Low));
        assert_eq!(provider.models[1].default_effort, None);
        let small: Vec<_> = provider.models.iter().map(|m| m.small).collect();
        assert_eq!(small, [true, false]);
    }

    #[test]
    fn passes_hints_through() {
        let model = |id: &str, hint: Option<&str>| Model {
            id: id.into(),
            name: id.to_uppercase(),
            efforts: vec![],
            default_effort: None,
            small: false,
            context_window: None,
            hint: hint.map(Into::into),
            vision: false,
        };
        let provider = provider(
            Package {
                name: "p".into(),
                kind: "package".into(),
            },
            ModelList {
                name: "P".into(),
                models: vec![model("a", Some("Quick and cheap.")), model("b", None)],
            },
        );
        let written = serde_json::to_value(&provider).unwrap();
        assert_eq!(written["models"][0]["hint"], "Quick and cheap.");
        assert!(written["models"][1].get("hint").is_none(), "{written}");
    }
}
