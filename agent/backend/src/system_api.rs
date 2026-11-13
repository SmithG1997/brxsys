//! The system's API, as this package: its address and the package's token come in BRXSYS_URL and
//! BRXSYS_TOKEN. Providers and tool packages are found and called through it.

use std::{env, time::Duration};

use serde::Deserialize;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the system gets to list packages.
const LIST_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub struct SystemApi {
    /// The system's address without a trailing slash, and the package's token.
    system: Option<(String, String)>,
    pub http: reqwest::Client,
}

#[derive(Deserialize)]
pub struct Package {
    pub name: String,
    /// `tunnel` for a dev tunnel.
    pub kind: String,
}

impl SystemApi {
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
            tracing::warn!(
                "BRXSYS_URL or BRXSYS_TOKEN isn't set; no providers or tools can be found"
            );
        }
        Self {
            system,
            // No overall timeout: answers stream for as long as the model writes, and tools run
            // as long as they take.
            http: reqwest::Client::builder()
                .connect_timeout(CONNECT_TIMEOUT)
                .build()
                .expect("failed to build the HTTP client"),
        }
    }

    /// A system at `url`, e.g. a fake one in tests.
    #[cfg(test)]
    pub fn at(url: &str, token: &str) -> Self {
        Self {
            system: Some((url.into(), token.into())),
            http: reqwest::Client::new(),
        }
    }

    pub fn system(&self) -> Result<(&str, &str), String> {
        self.system
            .as_ref()
            .map(|(url, token)| (url.as_str(), token.as_str()))
            .ok_or_else(|| "BRXSYS_URL or BRXSYS_TOKEN isn't set".into())
    }

    /// The packages (and tunnels) with the label set to the value.
    pub async fn packages(&self, label: &str, value: &str) -> Result<Vec<Package>, String> {
        let (url, token) = self.system()?;
        let response = self
            .http
            .get(format!("{url}/api/packages?label={label}={value}"))
            .timeout(LIST_TIMEOUT)
            .bearer_auth(token)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|err| err.to_string())?;
        response.json().await.map_err(|err| err.to_string())
    }
}
