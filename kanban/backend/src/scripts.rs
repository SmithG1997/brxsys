//! The scripts package, which runs the pipelines' script steps (see `automations.rs`). It's called
//! through the system's proxy with the kanban's token, for the run's user (`brxsys-for-user`), so
//! the script's `BRX_USER_ID` is the user who moved the task. SCRIPTS_PACKAGE names it (`scripts`
//! unless set); in dev, SCRIPTS_SYSTEM_URL and SCRIPTS_SYSTEM_TOKEN call it on another system than
//! the one in BRXSYS_URL, as AGENT_SYSTEM_* do for the agent.

use std::{env, time::Duration};

use serde::Deserialize;
use serde_json::{Map, Value, json};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const CALL_TIMEOUT: Duration = Duration::from_secs(30);
/// Who a call is for, as the system's proxy reads it.
const FOR_USER: &str = "brxsys-for-user";

#[derive(Clone)]
pub struct Scripts {
    /// The package's name, and its address with the token to call it, if the system is known.
    pub package: String,
    target: Option<(String, Option<String>)>,
    http: reqwest::Client,
}

/// A script run, as far as the kanban needs it.
#[derive(Deserialize, Debug, Clone)]
pub struct ScriptRun {
    pub id: i64,
    /// queued, running, succeeded, failed, timed_out or stopped.
    pub status: String,
    #[serde(default)]
    pub exit_code: Option<i64>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub output: Option<String>,
}

impl ScriptRun {
    /// Whether it has ended: its status won't change any more.
    pub fn ended(&self) -> bool {
        !matches!(self.status.as_str(), "queued" | "running")
    }
}

/// What a run is started with.
pub struct StartRun<'a> {
    pub script: &'a str,
    pub params: &'a Value,
    pub timeout_s: Option<i64>,
    /// The kanban's step, the run's `source_ref`.
    pub step_id: i64,
    /// Extra env vars, all `KANBAN_*`.
    pub env: Vec<(&'static str, String)>,
}

impl Scripts {
    pub fn from_env() -> Self {
        let var = |name| {
            env::var(name)
                .ok()
                .filter(|value: &String| !value.is_empty())
        };
        let package = var("SCRIPTS_PACKAGE").unwrap_or_else(|| "scripts".into());
        let system = var("SCRIPTS_SYSTEM_URL").zip(var("SCRIPTS_SYSTEM_TOKEN"));
        let target = system
            .or_else(|| var("BRXSYS_URL").zip(var("BRXSYS_TOKEN")))
            .map(|(url, token)| {
                let url = format!("{}/pkg/{package}", url.trim_end_matches('/'));
                (url, Some(token))
            });
        Self::new(package, target)
    }

    /// A scripts package answering at `url` itself, as in tests.
    #[cfg(test)]
    pub fn at(url: &str) -> Self {
        Self::new(
            "scripts".into(),
            Some((url.trim_end_matches('/').into(), None)),
        )
    }

    fn new(package: String, target: Option<(String, Option<String>)>) -> Self {
        // reqwest's TLS needs a crypto provider (see main.rs); tests build one without main.
        let _ = rustls::crypto::ring::default_provider().install_default();
        Self {
            package,
            target,
            http: reqwest::Client::builder()
                .connect_timeout(CONNECT_TIMEOUT)
                .timeout(CALL_TIMEOUT)
                .build()
                .expect("failed to build the HTTP client"),
        }
    }

    /// A call for the user.
    fn request(
        &self,
        method: reqwest::Method,
        path: &str,
        user: i64,
    ) -> Result<reqwest::RequestBuilder, String> {
        let (url, token) = self
            .target
            .as_ref()
            .ok_or("the kanban doesn't know where the system is")?;
        let request = self
            .http
            .request(method, format!("{url}/api{path}"))
            .header(FOR_USER, user.to_string());
        Ok(match token {
            Some(token) => request.bearer_auth(token),
            None => request,
        })
    }

    /// Sends a request; `None` for a 404.
    async fn send(
        &self,
        request: reqwest::RequestBuilder,
    ) -> Result<Option<reqwest::Response>, String> {
        let response = request
            .send()
            .await
            .map_err(|err| format!("couldn't reach {}: {err}", self.package))?;
        let status = response.status();
        if status == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !status.is_success() {
            let body: Value = response.json().await.unwrap_or_default();
            return Err(body["error"].as_str().map_or_else(
                || format!("{} answered {status}", self.package),
                str::to_owned,
            ));
        }
        Ok(Some(response))
    }

    /// The scripts the user can pick from, as the package lists them; `None` when the package
    /// isn't there.
    pub async fn list(&self, user: i64) -> Result<Option<Vec<Value>>, String> {
        let request = self.request(reqwest::Method::GET, "/scripts", user)?;
        match self.send(request).await? {
            Some(response) => response
                .json()
                .await
                .map(Some)
                .map_err(|err| err.to_string()),
            None => Ok(None),
        }
    }

    /// Starts a run of the script for the user, from the kanban's step.
    pub async fn start(&self, user: i64, start: StartRun<'_>) -> Result<ScriptRun, String> {
        let env: Map<String, Value> = start
            .env
            .into_iter()
            .map(|(name, value)| (name.to_owned(), Value::String(value)))
            .collect();
        let mut body = json!({
            "params": start.params,
            "source": "kanban",
            "source_ref": start.step_id.to_string(),
            "env": env,
        });
        if let Some(timeout_s) = start.timeout_s {
            body["timeout_s"] = json!(timeout_s);
        }
        let path = format!("/scripts/{}/runs", encode(start.script));
        let request = self
            .request(reqwest::Method::POST, &path, user)?
            .json(&body);
        let response = self.send(request).await?.ok_or_else(|| {
            format!(
                "{} has no script named “{}” (or isn't installed)",
                self.package, start.script
            )
        })?;
        response.json().await.map_err(|err| err.to_string())
    }

    /// The run with its output; `None` once it's gone.
    pub async fn run(&self, user: i64, run: i64) -> Result<Option<ScriptRun>, String> {
        let request = self.request(reqwest::Method::GET, &format!("/runs/{run}"), user)?;
        match self.send(request).await? {
            Some(response) => response
                .json()
                .await
                .map(Some)
                .map_err(|err| err.to_string()),
            None => Ok(None),
        }
    }

    /// Stops the run. One that has ended or is gone already is fine.
    pub async fn stop(&self, user: i64, run: i64) -> Result<(), String> {
        let request = self.request(reqwest::Method::POST, &format!("/runs/{run}/stop"), user)?;
        let response = request
            .send()
            .await
            .map_err(|err| format!("couldn't reach {}: {err}", self.package))?;
        let status = response.status();
        if status.is_success()
            || status == reqwest::StatusCode::CONFLICT
            || status == reqwest::StatusCode::NOT_FOUND
        {
            Ok(())
        } else {
            Err(format!("{} answered {status}", self.package))
        }
    }
}

/// A script's name as a path segment. Names are `a-z0-9-`; anything else is escaped, so a bad
/// name can't reach another path.
fn encode(name: &str) -> String {
    name.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' {
                (byte as char).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_are_escaped_in_paths() {
        assert_eq!(super::encode("deploy-1"), "deploy-1");
        assert_eq!(super::encode("../x y"), "%2E%2E%2Fx%20y");
    }
}
