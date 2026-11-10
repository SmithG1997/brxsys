//! Model providers: packages (or dev tunnels) with the `brxsys.ai-provider` label, called through
//! the system's proxy (see `brxsys-provider-api`). A provider that doesn't say what models it has,
//! or has none (e.g. it isn't signed in), isn't offered.

use std::{env, time::Duration};

use axum::{Json, Router, extract::State, routing::get};
use brxsys_provider_api::{
    Effort, Event, LABEL, MESSAGES_PATH, MODELS_PATH, MessagesRequest, Model, ModelList, VERSION,
    sse,
};
use futures_util::{Stream, StreamExt, future::join_all};
use serde::{Deserialize, Serialize};

use crate::{AppState, user::User};

/// How long a provider gets to list its models; a slow one is left out rather than holding up the
/// page.
const LIST_TIMEOUT: Duration = Duration::from_secs(5);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Talks to the system: its address and the package's token come in BRXSYS_URL and BRXSYS_TOKEN.
#[derive(Clone)]
pub struct Providers {
    system: Option<(String, String)>,
    http: reqwest::Client,
}

#[derive(Serialize)]
pub struct Provider {
    /// The package's name: what a session stores, and where it's called.
    id: String,
    name: String,
    /// A dev tunnel rather than an installed package.
    dev: bool,
    models: Vec<Model>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    kind: String,
}

impl Providers {
    pub fn from_env() -> Self {
        let var = |name| {
            env::var(name)
                .ok()
                .filter(|value: &String| !value.is_empty())
        };
        let system = var("BRXSYS_URL")
            .map(|url| url.trim_end_matches('/').to_owned())
            .zip(var("BRXSYS_TOKEN"));
        if system.is_none() {
            tracing::warn!("BRXSYS_URL or BRXSYS_TOKEN isn't set; no providers can be found");
        }
        Self {
            system,
            // No overall timeout: answers stream for as long as the model writes.
            http: reqwest::Client::builder()
                .connect_timeout(CONNECT_TIMEOUT)
                .build()
                .expect("failed to build the HTTP client"),
        }
    }

    /// The providers that answer with models, by name.
    pub async fn list(&self) -> Vec<Provider> {
        let Some((url, token)) = &self.system else {
            return Vec::new();
        };
        let packages: Vec<Package> = match self
            .http
            .get(format!("{url}/api/packages?label={LABEL}={VERSION}"))
            .timeout(LIST_TIMEOUT)
            .bearer_auth(token)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
        {
            Ok(response) => response.json().await.unwrap_or_default(),
            Err(err) => {
                tracing::warn!(%err, "couldn't list the providers");
                return Vec::new();
            }
        };

        let answers = join_all(packages.into_iter().map(|package| async move {
            let list = self
                .http
                .get(format!("{url}/pkg/{}{MODELS_PATH}", package.name))
                .timeout(LIST_TIMEOUT)
                .bearer_auth(token)
                .send()
                .await
                .and_then(reqwest::Response::error_for_status);
            let list = match list {
                Ok(response) => response.json::<ModelList>().await,
                Err(err) => Err(err),
            };
            match list {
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

    /// Asks a provider for an answer. The stream ends with its `stop` or `error` event; when the
    /// answer breaks off before one, it ends with an error made here.
    pub async fn answer(
        &self,
        provider: &str,
        request: &MessagesRequest,
    ) -> Result<impl Stream<Item = Event> + use<>, String> {
        let (url, token) = self
            .system
            .as_ref()
            .ok_or("BRXSYS_URL or BRXSYS_TOKEN isn't set, so no provider can be reached")?;
        let response = self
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
/// default among them.
fn provider(package: Package, list: ModelList) -> Provider {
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
    }
}
