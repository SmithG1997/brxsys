//! The agent's tools (see `brxsys-tool-api`): listing and running scripts, reading and stopping
//! their runs, and their schedules. Scripts themselves are written with the agent's shared-folder
//! tools in `/shared/scripts/<name>/`, so there are no tools to edit them. Everything is done as
//! the user the agent's session is with (`ToolCall.user`).

use std::time::Duration;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::HeaderMap,
    routing::{get, post},
};
use brxsys_tool_api::{TOOLS_PATH, ToolCall, ToolDefinition, ToolOutput};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    AppState,
    error::ApiError,
    runner::{Source, Start},
    runs::{self, Run},
    schedules::{self, NewSchedule, ScheduleChange},
    user::User,
};

/// How long `run` waits for its run to end, unless told otherwise, and at most.
const DEFAULT_WAIT_S: u64 = 60;
const MAX_WAIT_S: u64 = 300;
/// How long `stop` waits for the run to end before answering.
const STOP_WAIT: Duration = Duration::from_secs(15);
/// The most output a tool gives back: its end.
pub const MAX_TOOL_OUTPUT: usize = 20 * 1024;
const DEFAULT_RUNS: i64 = 20;
const MAX_RUNS: i64 = 100;

pub fn router() -> Router<AppState> {
    Router::new()
        .route(TOOLS_PATH, get(list))
        .route(&format!("{TOOLS_PATH}/{{name}}"), post(call))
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
    let name = json!({
        "type": "string",
        "description": "The script's name: its folder's in /shared/scripts.",
    });
    let params = json!({
        "type": "object",
        "description": "The run's params, as the script's `parameters` schema says. The script \
                        gets them as JSON on stdin and in SCRIPT_PARAMS.",
    });
    let id = |what: &str| json!({ "type": "integer", "description": format!("The {what}'s id.") });
    let cron = json!({
        "type": "string",
        "description": "When it runs: a cron expression of 5 fields (minute, hour, day of month, \
                        month, day of week), e.g. \"0 * * * *\" for every hour.",
    });
    let timezone = json!({
        "type": "string",
        "description": "The IANA time zone the cron expression is read in, e.g. Europe/Budapest; \
                        UTC by default.",
    });
    let note = json!({ "type": "string", "description": "What it's for, for people reading it." });
    vec![
        tool(
            "list",
            "List the scripts in /shared/scripts: name, description, parameters (JSON Schema), \
             image or build, command and timeout, or the error that keeps one from running (e.g. \
             in its script.yml). Scripts are folders written with the shared-folder tools; read \
             the scripts/scripts skill for how.",
            json!({}),
            &[],
        ),
        tool(
            "run",
            "Run a script, as the user, and wait for it to end, up to wait_s. Returns its status, \
             exit code and output (stdout and stderr together, the last 20 KB) if it ended in \
             time; else its run id, to read it later with runs or stop it with stop.",
            json!({
                "name": name,
                "params": params,
                "wait_s": {
                    "type": "integer",
                    "minimum": 0,
                    "maximum": MAX_WAIT_S,
                    "default": DEFAULT_WAIT_S,
                    "description": "Seconds to wait for the run to end.",
                },
            }),
            &["name"],
        ),
        tool(
            "runs",
            "With id: one run with its status, exit code, error and output (the last 20 KB). \
             Without: the latest runs, newest first, of one script or of all, without output.",
            json!({
                "name": { "type": "string", "description": "Only this script's runs." },
                "id": id("run"),
                "limit": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": MAX_RUNS,
                    "default": DEFAULT_RUNS,
                    "description": "How many runs to list.",
                },
            }),
            &[],
        ),
        tool(
            "stop",
            "Stop a queued or running run. Returns how it ended.",
            json!({ "id": id("run") }),
            &["id"],
        ),
        tool(
            "schedules",
            "List the schedules that run scripts on their own: id, script, cron expression, time \
             zone, params, whether it's enabled, its next time and its last run.",
            json!({ "name": { "type": "string", "description": "Only this script's schedules." } }),
            &[],
        ),
        tool(
            "schedule",
            "Schedule a script to run on a cron expression, as the user, with these params. A \
             time that comes while its last run is still going on is skipped. Returns the \
             schedule with its next time.",
            json!({
                "name": name,
                "cron": cron,
                "timezone": timezone,
                "params": params,
                "note": note,
            }),
            &["name", "cron"],
        ),
        tool(
            "schedule_update",
            "Change a schedule: any of its script, cron expression, time zone, params, note, or \
             whether it's enabled (a disabled one doesn't run). Returns the schedule.",
            json!({
                "id": id("schedule"),
                "name": name,
                "cron": cron,
                "timezone": timezone,
                "params": params,
                "enabled": { "type": "boolean" },
                "note": note,
            }),
            &["id"],
        ),
        tool(
            "unschedule",
            "Delete a schedule. Its past runs stay.",
            json!({ "id": id("schedule") }),
            &["id"],
        ),
    ]
}

async fn list(_user: User) -> Json<Vec<ToolDefinition>> {
    Json(definitions())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RunInput {
    name: String,
    #[serde(default)]
    params: Option<Value>,
    #[serde(default)]
    wait_s: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RunsInput {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    id: Option<i64>,
    #[serde(default)]
    limit: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdInput {
    id: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SchedulesInput {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScheduleInput {
    name: String,
    cron: String,
    #[serde(default)]
    timezone: Option<String>,
    #[serde(default)]
    params: Option<Value>,
    #[serde(default)]
    note: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScheduleUpdateInput {
    id: i64,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    cron: Option<String>,
    #[serde(default)]
    timezone: Option<String>,
    #[serde(default)]
    params: Option<Value>,
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    note: Option<String>,
}

/// Runs a tool. What the model got wrong (bad input, an unknown script, a bad cron expression)
/// is the tool's error; HTTP errors are for calls that aren't calls (unknown tool, no caller).
async fn call(
    State(state): State<AppState>,
    caller: User,
    headers: HeaderMap,
    Path(name): Path<String>,
    Json(call): Json<ToolCall>,
) -> Result<Json<ToolOutput>, ApiError> {
    if !definitions().iter().any(|tool| tool.name == name) {
        return Err(ApiError::NotFound(format!("there's no tool {name}")));
    }
    let user = acting_user(caller, &headers, call.user);
    Ok(Json(match run(&state, &user, &name, call.input).await {
        Ok(text) => ToolOutput::text(text),
        Err(error) => ToolOutput::error(error),
    }))
}

/// Who the tool acts as: the user the agent's session is with. The agent calls with its package
/// token, so the system names only the package; the user's name isn't known then. A signed-in
/// user calling the tools directly is themself.
fn acting_user(caller: User, headers: &HeaderMap, user: Option<i64>) -> User {
    if headers.contains_key("x-brxsys-user") {
        return caller;
    }
    match user {
        Some(id) => User::new(Some(id), format!("user {id}")),
        None => caller,
    }
}

fn input<T: for<'de> Deserialize<'de>>(input: Value) -> Result<T, String> {
    // A tool without input may be called with null.
    let input = if input.is_null() { json!({}) } else { input };
    serde_json::from_value(input).map_err(|err| format!("invalid input: {err}"))
}

/// The error as the model sees it.
fn reason(error: ApiError) -> String {
    match error {
        ApiError::NotFound(message)
        | ApiError::BadRequest(message)
        | ApiError::Forbidden(message)
        | ApiError::Conflict(message) => message,
        ApiError::Unauthorized => "a signed-in user or a package is required".into(),
        ApiError::Internal(err) => {
            tracing::error!(%err, "a tool call failed");
            "internal error".into()
        }
    }
}

fn pretty(value: &impl Serialize) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}

async fn run(state: &AppState, user: &User, name: &str, value: Value) -> Result<String, String> {
    match name {
        "list" => {
            let _: Value = input(value)?;
            let scripts = runs::scripts(state).await.map_err(reason)?;
            if scripts.is_empty() {
                return Ok(
                    "There are no scripts yet: a script is a folder in /shared/scripts \
                           with a script.yml."
                        .into(),
                );
            }
            Ok(pretty(&scripts))
        }
        "run" => {
            let input: RunInput = input(value)?;
            let wait_s = input.wait_s.unwrap_or(DEFAULT_WAIT_S);
            if wait_s > MAX_WAIT_S {
                return Err(format!("wait_s can be at most {MAX_WAIT_S}"));
            }
            let params = match input.params {
                None | Some(Value::Null) => json!({}),
                Some(params) => params,
            };
            let id = state
                .runner
                .start(Start {
                    script: input.name,
                    params,
                    user_id: user.id,
                    username: user.name.clone(),
                    source: Source::Tool,
                    source_ref: None,
                    env: Vec::new(),
                    timeout_s: None,
                })
                .await
                .map_err(reason)?;
            if wait_s > 0 {
                state.runner.wait(id, Duration::from_secs(wait_s)).await;
            }
            let run = runs::run(state, id).await.map_err(reason)?;
            Ok(if run.ended() {
                run_text(&run)
            } else {
                format!(
                    "Run {id} of {} is still {} after {wait_s} s. Read it later with runs \
                     {{\"id\": {id}}}, or stop it with stop {{\"id\": {id}}}.",
                    run.script, run.status
                )
            })
        }
        "runs" => {
            let input: RunsInput = input(value)?;
            if let Some(id) = input.id {
                let run = runs::run(state, id).await.map_err(reason)?;
                return Ok(run_text(&run));
            }
            let limit = input.limit.unwrap_or(DEFAULT_RUNS);
            if !(1..=MAX_RUNS).contains(&limit) {
                return Err(format!("limit must be 1 to {MAX_RUNS}"));
            }
            let runs = runs::list(state, input.name, limit).await.map_err(reason)?;
            if runs.is_empty() {
                return Ok("There are no runs.".into());
            }
            Ok(pretty(&runs))
        }
        "stop" => {
            let input: IdInput = input(value)?;
            if !state.runner.stop(input.id, &user.name) {
                let run = runs::run(state, input.id).await.map_err(reason)?;
                return Err(format!(
                    "run {} has already ended: {}",
                    input.id, run.status
                ));
            }
            state.runner.wait(input.id, STOP_WAIT).await;
            let run = runs::run(state, input.id).await.map_err(reason)?;
            Ok(run_text(&run))
        }
        "schedules" => {
            let input: SchedulesInput = input(value)?;
            let schedules = schedules::views(state, input.name.as_deref())
                .await
                .map_err(reason)?;
            if schedules.is_empty() {
                return Ok("There are no schedules.".into());
            }
            Ok(pretty(&schedules))
        }
        "schedule" => {
            let input: ScheduleInput = input(value)?;
            let schedule = schedules::insert(
                state,
                user,
                NewSchedule {
                    script: input.name,
                    cron: input.cron,
                    timezone: input.timezone,
                    params: input.params,
                    enabled: None,
                    note: input.note,
                },
            )
            .await
            .map_err(reason)?;
            Ok(pretty(&schedule))
        }
        "schedule_update" => {
            let input: ScheduleUpdateInput = input(value)?;
            let schedule = schedules::change_schedule(
                state,
                input.id,
                ScheduleChange {
                    script: input.name,
                    cron: input.cron,
                    timezone: input.timezone,
                    params: input.params,
                    enabled: input.enabled,
                    note: input.note,
                },
            )
            .await
            .map_err(reason)?;
            Ok(pretty(&schedule))
        }
        "unschedule" => {
            let input: IdInput = input(value)?;
            schedules::remove(state, input.id).await.map_err(reason)?;
            Ok(format!("Deleted schedule {}.", input.id))
        }
        _ => Err(format!("there's no tool {name}")),
    }
}

/// A run as the model reads it: what it was and how it ended, then its output's end.
fn run_text(run: &Run) -> String {
    let mut text = format!("Run {} of {}: {}", run.id, run.script, run.status);
    if let Some(error) = &run.error {
        text.push_str(&format!(" ({error})"));
    }
    if let Some(code) = run.exit_code
        && !run
            .error
            .as_ref()
            .is_some_and(|error| error.starts_with("exited with code"))
    {
        text.push_str(&format!(", exit code {code}"));
    }
    text.push('.');
    text.push_str(&format!(
        "\nParams: {}\nStarted by {} ({}) at {}.",
        run.params, run.username, run.source, run.created_at
    ));
    let output = run.output.as_deref().unwrap_or_default();
    if output.is_empty() {
        text.push_str("\nNo output.");
        return text;
    }
    let (tail, cut) = tail(output, MAX_TOOL_OUTPUT);
    if cut || run.output_truncated {
        text.push_str(&format!(
            "\nOutput (cut: only its last {} KB):\n",
            tail.len().div_ceil(1024)
        ));
    } else {
        text.push_str("\nOutput:\n");
    }
    text.push_str(tail);
    text
}

/// The end of `text`, at most `max` bytes of it, starting at a line when one starts close
/// enough; and whether it's cut.
fn tail(text: &str, max: usize) -> (&str, bool) {
    if text.len() <= max {
        return (text, false);
    }
    let mut start = text.len() - max;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    let tail = &text[start..];
    // Drop the cut line's start, unless that's most of what's left.
    match tail.find('\n') {
        Some(newline) if newline < max / 4 => (&tail[newline + 1..], true),
        _ => (tail, true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_are_named_and_described_for_the_model() {
        let tools = definitions();
        let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "list",
                "run",
                "runs",
                "stop",
                "schedules",
                "schedule",
                "schedule_update",
                "unschedule"
            ]
        );
        for tool in &tools {
            assert!(
                tool.name
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte == b'_'),
                "{}",
                tool.name
            );
            assert!(!tool.requires_approval, "{}", tool.name);
            assert_eq!(tool.input_schema["type"], "object");
            for required in tool.input_schema["required"].as_array().unwrap() {
                let required = required.as_str().unwrap();
                assert!(
                    tool.input_schema["properties"].get(required).is_some(),
                    "{}: {required}",
                    tool.name
                );
            }
        }
    }

    #[test]
    fn long_output_keeps_its_end_from_a_line_start() {
        assert_eq!(tail("short", 10), ("short", false));
        let text = format!("{}\nsecond line\nthird", "x".repeat(100));
        let (end, cut) = tail(&text, 20);
        assert!(cut);
        assert_eq!(end, "second line\nthird");
        // A cut line is kept when dropping it would leave little.
        let ys = "y".repeat(50);
        let (end, cut) = tail(&ys, 20);
        assert!(cut);
        assert_eq!(end, "y".repeat(20));
        // Never in the middle of a character.
        let accents = "é".repeat(20);
        let (end, _) = tail(&accents, 11);
        assert_eq!(end, "é".repeat(5));
    }
}
