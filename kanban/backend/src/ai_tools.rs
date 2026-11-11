//! The kanban's tools for the agent (see `brxsys-tool-api`), for the sessions of automations:
//! reading a task and a run, and reporting how a step went. The model sees them as
//! `<package>_<name>`, e.g. `kanban_finish`.

use axum::{
    Json, Router,
    extract::{FromRequestParts, Path, State},
    http::request::Parts,
    routing::{get, post},
};
use brxsys_tool_api::{TOOLS_PATH, ToolCall, ToolDefinition, ToolOutput};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{AppState, automations, comments, error::ApiError, tasks};

pub fn router() -> Router<AppState> {
    Router::new()
        .route(TOOLS_PATH, get(list))
        .route(&format!("{TOOLS_PATH}/{{name}}"), post(call))
}

/// Who calls a tool: a package (the agent, with its package token), or a user (in dev, the agent
/// may call with a user's API token).
pub struct Caller {
    package: Option<String>,
    user: Option<i64>,
}

impl Caller {
    /// Whether the caller may report for a session of `agent`'s that's `user`'s.
    pub fn may_act_for(&self, agent: &str, user: i64) -> bool {
        match (&self.package, self.user) {
            (Some(package), _) => package == agent,
            (None, Some(own)) => own == user,
            (None, None) => false,
        }
    }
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
            package: header("x-brxsys-source-pkg").map(str::to_owned),
            user: header("x-brxsys-user").and_then(|id| id.parse().ok()),
        };
        if caller.package.is_none() && caller.user.is_none() {
            return Err(ApiError::Unauthorized);
        }
        Ok(caller)
    }
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> ToolDefinition {
    ToolDefinition {
        name: name.into(),
        description: description.into(),
        input_schema: json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        }),
        requires_approval: false,
    }
}

fn definitions() -> Vec<ToolDefinition> {
    vec![
        tool(
            "task",
            "Read a task of the kanban: its title, type, where it is, its description, \
             subtasks, dependencies and comments.",
            json!({ "id": { "type": "integer", "description": "The task's number, e.g. 12 for #12." } }),
            &["id"],
        ),
        tool(
            "run",
            "Read a run of a kanban automation: where it started, how it stands, and its steps \
             so far, each with its round, status, agent session and what it reported.",
            json!({ "id": { "type": "integer", "description": "The run's id." } }),
            &["id"],
        ),
        tool(
            "finish",
            "Report how your step of a kanban automation went, once you're done with it: the \
             automation goes on from its success or its failure. Only for a session that is a \
             step of an automation, and once per step.",
            json!({
                "outcome": { "type": "string", "enum": ["success", "failure"] },
                "summary": {
                    "type": "string",
                    "description": "What you did and found, in a few sentences, for the next \
                                    steps and the people on the board.",
                },
            }),
            &["outcome", "summary"],
        ),
    ]
}

async fn list() -> Json<Vec<ToolDefinition>> {
    Json(definitions())
}

#[derive(Deserialize)]
struct IdInput {
    id: i64,
}

#[derive(Deserialize)]
struct FinishInput {
    outcome: String,
    #[serde(default)]
    summary: String,
}

async fn call(
    caller: Caller,
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(call): Json<ToolCall>,
) -> Result<Json<ToolOutput>, ApiError> {
    if !definitions().iter().any(|tool| tool.name == name) {
        return Err(ApiError::NotFound);
    }
    let output = run(&state, &caller, &name, call).await;
    Ok(Json(match output {
        Ok(text) => ToolOutput::text(text),
        Err(error) => ToolOutput::error(error),
    }))
}

fn input<T: for<'de> Deserialize<'de>>(input: Value) -> Result<T, String> {
    serde_json::from_value(input).map_err(|err| format!("invalid input: {err}"))
}

async fn run(
    state: &AppState,
    caller: &Caller,
    name: &str,
    call: ToolCall,
) -> Result<String, String> {
    match name {
        "task" => {
            let IdInput { id } = input(call.input)?;
            task_text(state, id).await
        }
        "run" => {
            let IdInput { id } = input(call.input)?;
            run_text(state, id).await
        }
        "finish" => {
            let input: FinishInput = input(call.input)?;
            let success = match input.outcome.as_str() {
                "success" => true,
                "failure" => false,
                _ => return Err("the outcome is success or failure".into()),
            };
            let session: i64 = call
                .session
                .parse()
                .map_err(|_| "this session isn't a step of an automation".to_owned())?;
            state
                .automations
                .finish(state, session, caller, success, &input.summary)
                .await
        }
        _ => Err(format!("there's no tool called {name}")),
    }
}

fn internal(err: ApiError) -> String {
    match err {
        ApiError::NotFound => "not found".into(),
        err => {
            tracing::error!(?err, "a tool failed");
            "the kanban couldn't read it".into()
        }
    }
}

async fn task_text(state: &AppState, id: i64) -> Result<String, String> {
    let mut conn = state
        .db
        .acquire()
        .await
        .map_err(|err| internal(err.into()))?;
    let task = tasks::find(&mut conn, id).await.map_err(|err| match err {
        ApiError::NotFound => format!("there's no task #{id}"),
        err => internal(err),
    })?;
    let detail = tasks::describe(&mut conn, &task).await.map_err(internal)?;
    let comments = comments::of_task(&mut conn, id).await.map_err(internal)?;
    let mut text = format!("# #{} {}\n\n{detail}", task.id, task.title);
    if let Some(flag) = &task.flag {
        text += &format!("Flagged: {flag}\n");
    }
    text += "\n## Description\n\n";
    text += if task.description.trim().is_empty() {
        "(none)"
    } else {
        &task.description
    };
    text += "\n";
    if !comments.is_empty() {
        text += "\n## Comments\n";
        for comment in comments {
            text += &format!(
                "\n### {} at {}\n\n{}\n",
                comment.author, comment.created_at, comment.body
            );
        }
    }
    Ok(text)
}

async fn run_text(state: &AppState, id: i64) -> Result<String, String> {
    let mut conn = state
        .db
        .acquire()
        .await
        .map_err(|err| internal(err.into()))?;
    let run = automations::run_view(&mut conn, id)
        .await
        .map_err(|err| match err {
            ApiError::NotFound => format!("there's no run {id}"),
            err => internal(err),
        })?;
    let value = serde_json::to_value(&run).map_err(|err| err.to_string())?;
    let mut text = format!(
        "# Run {id} for task #{}\n\nStarted in {} by {} at {}. Status: {}{}.\n\n## Steps\n",
        value["task_id"],
        value["column_name"].as_str().unwrap_or_default(),
        value["username"].as_str().unwrap_or_default(),
        value["started_at"].as_str().unwrap_or_default(),
        value["status"].as_str().unwrap_or_default(),
        match value["reason"].as_str() {
            Some(reason) if !reason.is_empty() => format!(" ({reason})"),
            _ => String::new(),
        },
    );
    for step in value["steps"].as_array().into_iter().flatten() {
        let session = match step["session_id"].as_i64() {
            Some(session) if step["session_removed"] == true => {
                format!("session {session}, deleted")
            }
            Some(session) => format!("session {session}"),
            None => "no session".into(),
        };
        text += &format!(
            "\n- “{}”, round {}: {} ({session})",
            step["name"].as_str().unwrap_or_default(),
            step["round"],
            step["status"].as_str().unwrap_or_default(),
        );
        if let Some(summary) = step["summary"].as_str().filter(|s| !s.is_empty()) {
            text += &format!("\n  {}", summary.replace('\n', "\n  "));
        }
    }
    Ok(text)
}
