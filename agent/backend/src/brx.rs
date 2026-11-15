//! The agent's tool for calling the system's packages over HTTP, e.g. the kanban's API, as the
//! model sees it: `brx_request`. The call goes through the system as this package, made for the
//! session's user and naming the session (see the system's proxy), so the package sees who it's
//! for and which session acted. The package's token stays here, out of the chat, and no VM is
//! needed. It reaches only `/pkg/<package>/…`, nothing else of the system or the internet.

use std::time::Duration;

use brxsys_tool_api::{ToolDefinition, ToolOutput};
use reqwest::{Method, Url};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::system_api::SystemApi;

/// What the tools' names start with, as a package's name would.
pub const NAME: &str = "brx";
/// The headers the system reads to make a package's call for a user, and to pass on the session.
pub const FOR_USER: &str = "brxsys-for-user";
pub const SESSION: &str = "brxsys-session";
/// A call that takes longer is given up.
const TIMEOUT: Duration = Duration::from_secs(120);
/// What an answer's body is cut to, for the model.
const MAX_BODY_BYTES: usize = 30_000;
const METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];

pub fn definitions() -> Vec<ToolDefinition> {
    vec![ToolDefinition {
        name: "request".into(),
        description: "Call a package's HTTP API on the brxsys system, e.g. the kanban's, as the \
                      user of this session: the package sees that user, and that this session \
                      made the call. Reaches only the system's packages, at \
                      /pkg/<package><path>. Returns the status and the body, cut short when \
                      long."
            .into(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "package": {
                    "type": "string",
                    "description": "The package's name, e.g. kanban.",
                },
                "method": { "type": "string", "enum": METHODS },
                "path": {
                    "type": "string",
                    "description": "The path in the package, with the query if any, e.g. \
                                    /api/tasks/42.",
                },
                "body": { "description": "A JSON body, for POST, PUT and PATCH." },
            },
            "required": ["package", "method", "path"],
            "additionalProperties": false,
        }),
        requires_approval: false,
    }]
}

#[derive(Deserialize)]
struct RequestInput {
    package: String,
    method: String,
    path: String,
    #[serde(default)]
    body: Option<Value>,
}

/// Runs the tool for the session `session` of `user`.
pub async fn call(
    api: &SystemApi,
    user: i64,
    session: i64,
    name: &str,
    input: Value,
) -> ToolOutput {
    if name != "request" {
        return ToolOutput::error(format!("there's no tool called {name}"));
    }
    let input: RequestInput = match serde_json::from_value(input) {
        Ok(input) => input,
        Err(err) => return ToolOutput::error(format!("invalid input: {err}")),
    };
    request(api, user, session, input)
        .await
        .unwrap_or_else(ToolOutput::error)
}

async fn request(
    api: &SystemApi,
    user: i64,
    session: i64,
    input: RequestInput,
) -> Result<ToolOutput, String> {
    let (system, token) = api.system()?;
    let url = package_url(system, &input.package, &input.path)?;
    let method = input.method.trim().to_ascii_uppercase();
    if !METHODS.contains(&method.as_str()) {
        return Err(format!("method must be one of {}", METHODS.join(", ")));
    }
    let method = Method::from_bytes(method.as_bytes()).map_err(|err| err.to_string())?;
    let mut request = api
        .http
        .request(method, url)
        .timeout(TIMEOUT)
        .bearer_auth(token)
        .header(FOR_USER, user)
        .header(SESSION, session);
    if let Some(body) = &input.body {
        request = request.json(body);
    }
    let response = request
        .send()
        .await
        .map_err(|err| format!("couldn't reach {}: {err}", input.package))?;
    let status = response.status();
    let bytes = response
        .bytes()
        .await
        .map_err(|err| format!("couldn't read the answer: {err}"))?;
    let text = match serde_json::from_slice::<Value>(&bytes) {
        Ok(json) => serde_json::to_string_pretty(&json).unwrap_or_default(),
        Err(_) => String::from_utf8_lossy(&bytes).into_owned(),
    };
    let text = format!("{status}\n\n{}", cut(text));
    Ok(match status.is_success() {
        true => ToolOutput::text(text),
        false => ToolOutput::error(text),
    })
}

/// The URL of a path in a package, checked to stay in it: `..` or an encoded one can't climb out
/// to the system's own API.
fn package_url(system: &str, package: &str, path: &str) -> Result<Url, String> {
    let valid_name = !package.is_empty()
        && package
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if !valid_name {
        return Err(format!("{package:?} isn't a package's name"));
    }
    if !path.starts_with('/') {
        return Err("the path must start with /".into());
    }
    let prefix = format!("/pkg/{package}/");
    let url = Url::parse(&format!("{system}/pkg/{package}{path}"))
        .map_err(|err| format!("invalid path: {err}"))?;
    let base = Url::parse(system).map_err(|err| format!("invalid system URL: {err}"))?;
    let base_path = base.path().trim_end_matches('/');
    let inside = url.origin() == base.origin()
        && url
            .path()
            .strip_prefix(base_path)
            .is_some_and(|rest| rest.starts_with(&prefix));
    if !inside {
        return Err(format!("the path must stay in the package, under {prefix}"));
    }
    Ok(url)
}

fn cut(mut text: String) -> String {
    if text.len() > MAX_BODY_BYTES {
        let cut = text.floor_char_boundary(MAX_BODY_BYTES);
        text.truncate(cut);
        text.push_str("\n\n[cut: the answer was too long]");
    }
    text
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use axum::{Json, Router, body::Bytes, http::HeaderMap, routing::any};

    use super::*;

    /// A system that answers every call with what it got: the method, path, headers and body.
    async fn echo_system() -> (String, Arc<Mutex<Vec<Value>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        let app = Router::new().fallback(any(
            move |method: Method, uri: axum::http::Uri, headers: HeaderMap, body: Bytes| {
                let log = Arc::clone(&log);
                async move {
                    let header = |name: &str| {
                        headers
                            .get(name)
                            .map(|value| value.to_str().unwrap().to_owned())
                    };
                    let got = json!({
                        "method": method.as_str(),
                        "path": uri.to_string(),
                        "auth": header("authorization"),
                        "for_user": header(FOR_USER),
                        "session": header(SESSION),
                        "body": String::from_utf8_lossy(&body),
                    });
                    log.lock().unwrap().push(got.clone());
                    let status = if uri.path().ends_with("/missing") {
                        axum::http::StatusCode::NOT_FOUND
                    } else {
                        axum::http::StatusCode::OK
                    };
                    (status, Json(got))
                }
            },
        ));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        (url, seen)
    }

    fn text(output: &ToolOutput) -> &str {
        match &output.content[..] {
            [brxsys_tool_api::Content::Text { text }] => text,
            _ => panic!("no text in {output:?}"),
        }
    }

    #[tokio::test]
    async fn calls_as_the_sessions_user() {
        let (url, seen) = echo_system().await;
        let api = SystemApi::at(&url, "secret");
        let input = json!({
            "package": "kanban", "method": "post", "path": "/api/tasks?x=1",
            "body": {"title": "T"},
        });
        let output = call(&api, 3, 45, "request", input).await;
        assert!(!output.is_error, "{output:?}");
        assert!(text(&output).starts_with("200 OK\n\n{"));
        let got = seen.lock().unwrap().pop().unwrap();
        assert_eq!(got["method"], "POST");
        assert_eq!(got["path"], "/pkg/kanban/api/tasks?x=1");
        assert_eq!(got["auth"], "Bearer secret");
        assert_eq!(got["for_user"], "3");
        assert_eq!(got["session"], "45");
        assert_eq!(got["body"], r#"{"title":"T"}"#);

        let missing = json!({"package": "kanban", "method": "GET", "path": "/missing"});
        let output = call(&api, 3, 45, "request", missing).await;
        assert!(output.is_error && text(&output).starts_with("404 Not Found"));
        let got = seen.lock().unwrap().pop().unwrap();
        assert_eq!(got["body"], "");
    }

    #[tokio::test]
    async fn stays_in_the_package() {
        let (url, seen) = echo_system().await;
        let api = SystemApi::at(&url, "secret");
        for (package, path) in [
            ("kanban", "/../../api/tokens"),
            ("kanban", "/%2e%2e/%2E%2E/api/tokens"),
            ("kanban", "api/tasks"),
            ("../api", "/tokens"),
            ("", "/x"),
        ] {
            let input = json!({"package": package, "method": "GET", "path": path});
            let output = call(&api, 1, 2, "request", input).await;
            assert!(output.is_error, "{package} {path} went through");
        }
        let input = json!({"package": "kanban", "method": "TRACE", "path": "/x"});
        assert!(call(&api, 1, 2, "request", input).await.is_error);
        assert!(seen.lock().unwrap().is_empty());
    }
}
