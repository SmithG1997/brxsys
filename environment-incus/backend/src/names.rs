//! The environment core (the package with the label `brxsys.environment-core`), as this provider
//! needs it: names are unique across all providers, so a new environment's name is checked with
//! the core before anything is made (see the provider API's README, "Names").

use std::time::Duration;

use brxsys_environment_provider_api::{CORE_LABEL, NAMES_PATH, NameCheck, VERSION};
use serde::Deserialize;

use crate::system::non_empty;

/// How long the system and the core get to answer.
const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub struct Core {
    /// The system's address without a trailing slash, and the package's token.
    system: Option<(String, String)>,
    http: reqwest::Client,
}

#[derive(Deserialize)]
struct Package {
    name: String,
}

impl Core {
    pub fn from_env() -> Self {
        let system = non_empty("BRXSYS_URL")
            .map(|url| url.trim_end_matches('/').to_owned())
            .zip(non_empty("BRXSYS_TOKEN"));
        Self {
            system,
            http: reqwest::Client::builder()
                .timeout(TIMEOUT)
                .build()
                .expect("failed to build the HTTP client"),
        }
    }

    /// Without a system: no name is checked (tests).
    #[cfg(test)]
    pub fn none() -> Self {
        Self {
            system: None,
            http: reqwest::Client::new(),
        }
    }

    /// A system at `url` (tests' fake core).
    #[cfg(test)]
    pub fn at(url: String) -> Self {
        Self {
            system: Some((url, "token".into())),
            http: reqwest::Client::new(),
        }
    }

    /// Why `name` can't be used, if a core says so. Every core the system has is asked (a dev
    /// tunnel's and the installed one may both be there). A core that can't be asked doesn't
    /// stop the environment from being made: it shows the clash, if there is one, once it's back.
    pub async fn name_taken(&self, name: &str) -> Option<String> {
        let (url, token) = self.system.as_ref()?;
        let cores: Vec<Package> = match self
            .get(
                &format!("{url}/api/packages?label={CORE_LABEL}={VERSION}"),
                token,
            )
            .await
        {
            Ok(cores) => cores,
            Err(err) => {
                tracing::warn!(err, "couldn't find the environment core to check a name");
                return None;
            }
        };
        for core in cores {
            let check = self
                .get::<NameCheck>(
                    &format!("{url}/pkg/{}{NAMES_PATH}/{name}", core.name),
                    token,
                )
                .await;
            match check {
                Ok(check) if !check.available => {
                    return Some(
                        check
                            .error
                            .unwrap_or_else(|| format!("{name} is taken by another environment")),
                    );
                }
                Ok(_) => {}
                Err(err) => {
                    tracing::warn!(core = core.name, err, "couldn't check a name with the core");
                }
            }
        }
        None
    }

    async fn get<T: for<'de> Deserialize<'de>>(&self, url: &str, token: &str) -> Result<T, String> {
        self.http
            .get(url)
            .bearer_auth(token)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|err| err.to_string())?
            .json()
            .await
            .map_err(|err| err.to_string())
    }
}
