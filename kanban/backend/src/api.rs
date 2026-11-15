//! The HTTP API under `/api`. Everything but `/health` needs a signed-in user.

use axum::{Json, Router, routing::get};
use serde::Serialize;

use crate::{
    AppState, attachments, automations, boards, comments, events, folders, pipelines, settings,
    tasks, types,
};

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .merge(folders::router())
        .merge(boards::router())
        .merge(tasks::router())
        .merge(comments::router())
        .merge(attachments::router())
        .merge(types::router())
        .merge(events::router())
        .merge(settings::router())
        .merge(pipelines::router())
        .merge(automations::router())
        .with_state(state)
}

#[derive(Serialize)]
struct Health {
    status: &'static str,
    version: &'static str,
}

async fn health() -> Json<Health> {
    Json(Health {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
    })
}

#[cfg(test)]
mod tests {
    use axum::{
        body::{Body, to_bytes},
        http::{Method, Request, StatusCode},
    };
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use std::sync::Arc;

    use crate::{
        AppState, agent::Agent, automations::Automations, events::Events, scripts::Scripts,
    };

    struct Api {
        app: axum::Router,
        _dir: tempfile::TempDir,
    }

    impl Api {
        async fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let db = crate::db::open(&dir.path().join("board.db")).await.unwrap();
            let state = AppState {
                db,
                events: Events::new(),
                files: dir.path().to_path_buf().into(),
                // Nothing answers there: no test here gets as far as an agent.
                automations: Arc::new(Automations::new(
                    Agent::at("http://127.0.0.1:9"),
                    Scripts::at("http://127.0.0.1:9"),
                    "kanban".into(),
                )),
            };
            Self {
                app: super::router(state),
                _dir: dir,
            }
        }

        async fn send(
            &self,
            method: Method,
            path: &str,
            body: Body,
            user: &str,
        ) -> (StatusCode, Value) {
            let request = Request::builder()
                .method(method)
                .uri(path)
                .header("x-brxsys-user", "1")
                .header("x-brxsys-username", user)
                .header("content-type", "application/json")
                .body(body)
                .unwrap();
            let response = self.app.clone().oneshot(request).await.unwrap();
            let status = response.status();
            let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            (
                status,
                serde_json::from_slice(&bytes).unwrap_or(Value::Null),
            )
        }

        async fn call(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
            let body = if body.is_null() {
                Body::empty()
            } else {
                Body::from(body.to_string())
            };
            self.send(method, path, body, "alice").await
        }

        /// The response's body, after checking the call worked.
        async fn ok(&self, method: Method, path: &str, body: Value) -> Value {
            let (status, value) = self.call(method, path, body).await;
            assert!(status.is_success(), "{path}: {status} {value}");
            value
        }
    }

    /// A board with the default columns: its id and its columns' ids.
    async fn board(api: &Api, name: &str, folder: Option<i64>) -> (i64, Vec<i64>) {
        let board = api
            .ok(
                Method::POST,
                "/boards",
                json!({ "name": name, "folder_id": folder }),
            )
            .await;
        let id = board["id"].as_i64().unwrap();
        let view = api
            .ok(Method::GET, &format!("/boards/{id}"), Value::Null)
            .await;
        let columns = view["columns"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_i64().unwrap())
            .collect();
        (id, columns)
    }

    async fn task(api: &Api, board: i64, title: &str, extra: Value) -> i64 {
        let mut body = json!({ "board_id": board, "title": title });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        api.ok(Method::POST, "/tasks", body).await["id"]
            .as_i64()
            .unwrap()
    }

    #[tokio::test]
    async fn needs_a_user() {
        let api = Api::new().await;
        let request = Request::builder().uri("/tree").body(Body::empty()).unwrap();
        let response = api.app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn folders_hold_boards_and_deleting_one_keeps_them() {
        let api = Api::new().await;
        let project = api
            .ok(Method::POST, "/folders", json!({ "name": "brxsys" }))
            .await["id"]
            .as_i64()
            .unwrap();
        let sub = api
            .ok(
                Method::POST,
                "/folders",
                json!({ "name": "Ops", "parent_id": project }),
            )
            .await["id"]
            .as_i64()
            .unwrap();
        let (b, _) = board(&api, "Incidents", Some(sub)).await;

        // Not into itself, however deep.
        let (status, _) = api
            .call(
                Method::PATCH,
                &format!("/folders/{project}"),
                json!({ "parent_id": sub }),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        api.ok(Method::DELETE, &format!("/folders/{sub}"), Value::Null)
            .await;
        let tree = api.ok(Method::GET, "/tree", Value::Null).await;
        assert_eq!(tree["folders"].as_array().unwrap().len(), 1);
        assert_eq!(tree["boards"][0]["id"], b);
        assert_eq!(tree["boards"][0]["folder_id"], project);

        api.ok(
            Method::PATCH,
            &format!("/boards/{b}"),
            json!({ "folder_id": null }),
        )
        .await;
        let tree = api.ok(Method::GET, "/tree", Value::Null).await;
        assert_eq!(tree["boards"][0]["folder_id"], Value::Null);
    }

    #[tokio::test]
    async fn columns_can_be_edited_but_not_emptied_of_tasks() {
        let api = Api::new().await;
        let (b, cols) = board(&api, "Dev", None).await;
        let review = api
            .ok(
                Method::POST,
                &format!("/boards/{b}/columns"),
                json!({ "name": "Review" }),
            )
            .await["id"]
            .as_i64()
            .unwrap();
        let order = api
            .ok(
                Method::POST,
                &format!("/columns/{review}/move"),
                json!({ "index": 2 }),
            )
            .await;
        let names: Vec<_> = order
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(names, ["To do", "In progress", "Review", "Done"]);

        task(&api, b, "busy", json!({ "column_id": cols[0] })).await;
        let (status, _) = api
            .call(
                Method::DELETE,
                &format!("/columns/{}", cols[0]),
                Value::Null,
            )
            .await;
        assert_eq!(status, StatusCode::CONFLICT);
        api.ok(Method::DELETE, &format!("/columns/{review}"), Value::Null)
            .await;
    }

    #[tokio::test]
    async fn tasks_move_within_and_between_boards() {
        let api = Api::new().await;
        let (b1, c1) = board(&api, "One", None).await;
        let (b2, c2) = board(&api, "Two", None).await;
        let a = task(&api, b1, "a", json!({})).await;
        task(&api, b1, "b", json!({})).await;
        let c = task(&api, b1, "c", json!({})).await;

        api.ok(
            Method::POST,
            &format!("/tasks/{c}/move"),
            json!({ "column_id": c1[0], "index": 0 }),
        )
        .await;
        let titles = |view: &Value, column: i64| -> Vec<String> {
            view["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|t| t["column_id"] == column)
                .map(|t| t["title"].as_str().unwrap().to_owned())
                .collect()
        };
        let view = api
            .ok(Method::GET, &format!("/boards/{b1}"), Value::Null)
            .await;
        assert_eq!(titles(&view, c1[0]), ["c", "a", "b"]);

        let moved = api
            .ok(
                Method::POST,
                &format!("/tasks/{a}/move"),
                json!({ "column_id": c2[1], "index": 5 }),
            )
            .await;
        assert_eq!(moved["board_id"], b2);
        let view = api
            .ok(Method::GET, &format!("/boards/{b1}"), Value::Null)
            .await;
        assert_eq!(titles(&view, c1[0]), ["c", "b"]);
        let view = api
            .ok(Method::GET, &format!("/boards/{b2}"), Value::Null)
            .await;
        assert_eq!(titles(&view, c2[1]), ["a"]);
    }

    #[tokio::test]
    async fn subtasks_dependencies_and_their_cycles() {
        let api = Api::new().await;
        let (b, cols) = board(&api, "Dev", None).await;
        let epic = type_id(&api, b, "Epic").await;
        let e = task(&api, b, "Automations", json!({ "type_id": epic })).await;
        let s1 = task(&api, b, "Table", json!({ "parent_id": e })).await;
        let s2 = task(&api, b, "Runner", json!({ "parent_id": e })).await;
        let s3 = task(&api, b, "Editor", json!({ "parent_id": e })).await;

        // A parent can't be its own subtask.
        let (status, _) = api
            .call(
                Method::PATCH,
                &format!("/tasks/{e}"),
                json!({ "parent_id": s1 }),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        // s3 waits on s2, which waits on s1: s1 can't wait on s3.
        api.ok(
            Method::POST,
            &format!("/tasks/{s2}/dependencies"),
            json!({ "depends_on": s1 }),
        )
        .await;
        api.ok(
            Method::POST,
            &format!("/tasks/{s3}/dependencies"),
            json!({ "depends_on": s2 }),
        )
        .await;
        let (status, _) = api
            .call(
                Method::POST,
                &format!("/tasks/{s1}/dependencies"),
                json!({ "depends_on": s3 }),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        let view = api
            .ok(Method::GET, &format!("/boards/{b}"), Value::Null)
            .await;
        let card = |id: i64| {
            view["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["id"] == id)
                .unwrap()
                .clone()
        };
        assert_eq!(card(e)["subtasks"], 3);
        assert_eq!(card(s2)["waiting_on"], 1);
        assert_eq!(card(s1)["parent_title"], "Automations");

        // Done unblocks: s1 to the done column.
        api.ok(
            Method::POST,
            &format!("/tasks/{s1}/move"),
            json!({ "column_id": cols[2], "index": 0 }),
        )
        .await;
        let detail = api
            .ok(Method::GET, &format!("/tasks/{s2}"), Value::Null)
            .await;
        assert_eq!(detail["depends_on"][0]["done"], true);
        assert_eq!(detail["blocks"][0]["id"], s3);
        let detail = api
            .ok(Method::GET, &format!("/tasks/{e}"), Value::Null)
            .await;
        assert_eq!(detail["subtasks"].as_array().unwrap().len(), 3);
        // s3 still waits on s2, which isn't done.
        let s3_ref = detail["subtasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == s3)
            .unwrap()
            .clone();
        assert_eq!(s3_ref["waiting_on"], 1);
        // A task's history.
        let history = api
            .ok(Method::GET, &format!("/events?task_id={s2}"), Value::Null)
            .await;
        let kinds: Vec<_> = history
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["kind"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(kinds, ["task.dependency_added", "task.created"]);

        // Deleting the epic keeps its subtasks.
        api.ok(Method::DELETE, &format!("/tasks/{e}"), Value::Null)
            .await;
        let detail = api
            .ok(Method::GET, &format!("/tasks/{s1}"), Value::Null)
            .await;
        assert_eq!(detail["parent"], Value::Null);
    }

    #[tokio::test]
    async fn comments_belong_to_their_author() {
        let api = Api::new().await;
        let (b, _) = board(&api, "Dev", None).await;
        let t = task(&api, b, "t", json!({})).await;
        let c = api
            .ok(
                Method::POST,
                &format!("/tasks/{t}/comments"),
                json!({ "body": "**hi**" }),
            )
            .await["id"]
            .as_i64()
            .unwrap();
        let (status, _) = api
            .send(
                Method::PATCH,
                &format!("/comments/{c}"),
                Body::from(json!({ "body": "x" }).to_string()),
                "bob",
            )
            .await;
        assert_eq!(status, StatusCode::CONFLICT);
        api.ok(
            Method::PATCH,
            &format!("/comments/{c}"),
            json!({ "body": "edited" }),
        )
        .await;
        let detail = api
            .ok(Method::GET, &format!("/tasks/{t}"), Value::Null)
            .await;
        assert_eq!(detail["comments"][0]["body"], "edited");
    }

    #[tokio::test]
    async fn attachments_are_stored_and_served() {
        let api = Api::new().await;
        let (b, _) = board(&api, "Dev", None).await;
        let t = task(&api, b, "t", json!({})).await;
        let request = Request::builder()
            .method(Method::POST)
            .uri(format!("/tasks/{t}/attachments?filename=..%2Fshot.png"))
            .header("x-brxsys-user", "1")
            .header("x-brxsys-username", "alice")
            .header("content-type", "image/png")
            .body(Body::from(vec![1u8, 2, 3]))
            .unwrap();
        let response = api.app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        let created: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(created["filename"], "shot.png");

        let request = Request::builder()
            .uri(format!("/attachments/{}", created["id"]))
            .header("x-brxsys-user", "1")
            .body(Body::empty())
            .unwrap();
        let response = api.app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.headers()["content-type"], "image/png");
        assert!(
            response.headers()["content-disposition"]
                .to_str()
                .unwrap()
                .starts_with("inline")
        );
        assert_eq!(
            to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap()
                .as_ref(),
            [1, 2, 3]
        );

        // Deleting the task removes its files.
        api.ok(Method::DELETE, &format!("/tasks/{t}"), Value::Null)
            .await;
        let (status, _) = api
            .call(
                Method::GET,
                &format!("/attachments/{}", created["id"]),
                Value::Null,
            )
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn each_board_has_its_own_types() {
        let api = Api::new().await;
        let (b1, _) = board(&api, "Dev", None).await;
        let (b2, c2) = board(&api, "Ops", None).await;
        let names = |types: &Value| -> Vec<String> {
            types
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t["name"].as_str().unwrap().to_owned())
                .collect()
        };
        let types = api
            .ok(
                Method::GET,
                &format!("/boards/{b1}/task-types"),
                Value::Null,
            )
            .await;
        assert_eq!(names(&types), ["Epic", "Story", "Task", "Bug", "Chore"]);

        // A type added to one board isn't on the other, and can't be used there.
        let spike = api
            .ok(
                Method::POST,
                &format!("/boards/{b1}/task-types"),
                json!({ "name": "Spike", "color": "peach", "icon": "zap" }),
            )
            .await["id"]
            .as_i64()
            .unwrap();
        let types = api
            .ok(
                Method::GET,
                &format!("/boards/{b2}/task-types"),
                Value::Null,
            )
            .await;
        assert!(!names(&types).contains(&"Spike".to_owned()));
        let (status, _) = api
            .call(
                Method::POST,
                "/tasks",
                json!({ "board_id": b2, "title": "x", "type_id": spike }),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, _) = api
            .call(
                Method::POST,
                &format!("/boards/{b1}/task-types"),
                json!({ "name": "spike", "color": "rose", "icon": "zap" }),
            )
            .await;
        assert_eq!(status, StatusCode::CONFLICT);

        // In use, it stays.
        let t = task(&api, b1, "t", json!({ "type_id": spike })).await;
        let (status, _) = api
            .call(Method::DELETE, &format!("/task-types/{spike}"), Value::Null)
            .await;
        assert_eq!(status, StatusCode::CONFLICT);

        // Moved to a board without Spike, it becomes that board's default; a Bug stays a Bug.
        let moved = api
            .ok(
                Method::POST,
                &format!("/tasks/{t}/move"),
                json!({ "column_id": c2[0], "index": 0 }),
            )
            .await;
        assert_eq!(moved["type_id"], type_id(&api, b2, "Task").await);
        let bug = task(
            &api,
            b1,
            "b",
            json!({ "type_id": type_id(&api, b1, "Bug").await }),
        )
        .await;
        let moved = api
            .ok(
                Method::POST,
                &format!("/tasks/{bug}/move"),
                json!({ "column_id": c2[0], "index": 0 }),
            )
            .await;
        assert_eq!(moved["type_id"], type_id(&api, b2, "Bug").await);

        api.ok(Method::DELETE, &format!("/task-types/{spike}"), Value::Null)
            .await;
        // New tasks are Tasks, and cards and links carry their type's look.
        let t = task(&api, b1, "t2", json!({})).await;
        let view = api
            .ok(Method::GET, &format!("/boards/{b1}"), Value::Null)
            .await;
        let card = view["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == t)
            .unwrap()
            .clone();
        assert_eq!(
            (card["type_name"].as_str(), card["type_icon"].as_str()),
            (Some("Task"), Some("check"))
        );
        assert_eq!(view["types"].as_array().unwrap().len(), 5);
    }

    /// The board's type of that name.
    async fn type_id(api: &Api, board: i64, name: &str) -> i64 {
        let types = api
            .ok(
                Method::GET,
                &format!("/boards/{board}/task-types"),
                Value::Null,
            )
            .await;
        types
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == name)
            .unwrap()["id"]
            .as_i64()
            .unwrap()
    }

    #[tokio::test]
    async fn ids_are_never_reused() {
        let api = Api::new().await;
        let (b, _) = board(&api, "Dev", None).await;
        let first = task(&api, b, "first", json!({})).await;
        api.ok(Method::DELETE, &format!("/tasks/{first}"), Value::Null)
            .await;
        // The newest task was deleted; the next one still gets a new number, and its history is
        // its own, not the deleted one's.
        let second = task(&api, b, "second", json!({})).await;
        assert!(second > first, "{second} reused {first}");
        let history = api
            .ok(
                Method::GET,
                &format!("/events?task_id={second}"),
                Value::Null,
            )
            .await;
        assert_eq!(history.as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn events_say_what_happened() {
        let api = Api::new().await;
        let (b, _) = board(&api, "Dev", None).await;
        let t = task(&api, b, "Ship it", json!({})).await;
        api.ok(
            Method::PATCH,
            &format!("/tasks/{t}"),
            json!({ "title": "Ship it now" }),
        )
        .await;
        let events = api
            .ok(Method::GET, &format!("/events?board_id={b}"), Value::Null)
            .await;
        let summaries: Vec<_> = events
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["summary"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            summaries,
            [
                format!("edited the title of #{t} “Ship it now”"),
                format!("added #{t} “Ship it” to To do"),
                "created the board “Dev”".to_owned(),
            ]
        );
    }

    #[tokio::test]
    async fn agent_limits_are_kept() {
        let api = Api::new().await;
        let defaults = api.ok(Method::GET, "/settings", Value::Null).await;
        assert_eq!(
            (
                &defaults["max_agents"],
                &defaults["max_agents_per_board"],
                &defaults["max_agents_per_task"]
            ),
            (&json!(4), &json!(2), &json!(2))
        );

        // A field left out stays; null removes the limit.
        let changed = api
            .ok(
                Method::PATCH,
                "/settings",
                json!({ "max_agents": 8, "max_agents_per_task": null }),
            )
            .await;
        assert_eq!(changed["max_agents"], 8);
        assert_eq!(changed["max_agents_per_board"], 2);
        assert!(changed["max_agents_per_task"].is_null());
        assert_eq!(api.ok(Method::GET, "/settings", Value::Null).await, changed);

        for bad in [
            json!({ "max_agents": 0 }),
            json!({ "max_agents_per_board": 101 }),
        ] {
            let (status, _) = api.call(Method::PATCH, "/settings", bad).await;
            assert_eq!(status, StatusCode::BAD_REQUEST);
        }

        let events = api.ok(Method::GET, "/events", Value::Null).await;
        assert_eq!(
            events[0]["summary"],
            "set the agent limits to 8 sessions in total, 2 tasks per board and no limit per task"
        );
        // Saving the same values again records nothing.
        api.ok(Method::PATCH, "/settings", json!({ "max_agents": 8 }))
            .await;
        let again = api.ok(Method::GET, "/events", Value::Null).await;
        assert_eq!(
            again.as_array().unwrap().len(),
            events.as_array().unwrap().len()
        );
    }

    async fn event_count(api: &Api, board: i64) -> usize {
        let path = format!("/events?board_id={board}");
        api.ok(Method::GET, &path, Value::Null)
            .await
            .as_array()
            .unwrap()
            .len()
    }

    #[tokio::test]
    async fn pipelines_are_graphs_saved_whole() {
        let api = Api::new().await;
        let (b, cols) = board(&api, "Dev", None).await;
        let (todo, doing, done) = (cols[0], cols[1], cols[2]);
        let (_, others) = board(&api, "Other", None).await;
        let path = format!("/columns/{doing}/pipeline");

        let empty = api
            .ok(Method::GET, &format!("/boards/{b}/pipelines"), Value::Null)
            .await;
        assert_eq!(empty.as_array().unwrap().len(), 3);
        assert!(empty[1]["nodes"].as_array().unwrap().is_empty());

        let agent = |key: &str, name: &str| {
            json!({ "key": key, "kind": "agent", "name": name,
                    "config": { "prompt": format!("Do {name}") } })
        };
        let link =
            |from: &str, port: &str, to: &str| json!({ "from": from, "port": port, "to": to });
        // Two steps started together and joined, a feedback loop between a check and a fixer
        // (joined with "any", as the check is reached first from the steps, later from the fixer),
        // and two ends.
        let saved = api
            .ok(
                Method::PUT,
                &path,
                json!({
                    "nodes": [
                        { "key": "s", "kind": "start", "x": 0, "y": 100 },
                        agent("impl", "Implement"),
                        agent("test", "Browser test"),
                        agent("check", "Run the checks"),
                        agent("fix", "Fix it"),
                        { "key": "j", "kind": "join" },
                        { "key": "j2", "kind": "join", "config": { "mode": "any" } },
                        { "key": "review", "kind": "move", "target_column_id": done },
                        { "key": "back", "kind": "move", "target_column_id": todo,
                          "config": { "outcome": "failure" } },
                        { "key": "flag", "kind": "fail", "name": "Give up" },
                    ],
                    "edges": [
                        link("s", "next", "impl"),
                        link("s", "next", "test"),
                        link("impl", "success", "j"),
                        link("test", "success", "j"),
                        link("j", "next", "j2"),
                        link("fix", "success", "j2"),
                        link("j2", "next", "check"),
                        link("check", "success", "review"),
                        link("check", "failure", "fix"),
                        link("fix", "failure", "back"),
                        link("impl", "failure", "flag"),
                        link("impl", "failure", "flag"),
                    ],
                }),
            )
            .await;
        let nodes = saved["nodes"].as_array().unwrap();
        let id = |i: usize| nodes[i]["id"].as_i64().unwrap();
        assert_eq!(nodes.len(), 10);
        assert_eq!(
            saved["edges"].as_array().unwrap().len(),
            11,
            "a repeated link is kept once"
        );
        assert_eq!(
            nodes[1]["config"],
            json!({ "prompt": "Do Implement", "color": "accent", "icon": "bot", "model": "",
                    "approvals": "relaxed", "max_rounds": 3, "max_nudges": 3 })
        );
        assert_eq!(nodes[5]["config"], json!({ "mode": "all" }));
        assert_eq!(nodes[6]["config"], json!({ "mode": "any" }));
        assert_eq!(nodes[7]["config"], json!({ "outcome": "success" }));
        assert_eq!(nodes[7]["target_column_id"], done);
        assert!(nodes[1]["target_column_id"].is_null());
        assert!(
            saved["edges"]
                .as_array()
                .unwrap()
                .contains(&json!({ "from": id(4), "port": "success", "to": id(6) }))
        );

        // Saving it back as it is changes nothing and records nothing.
        let count = event_count(&api, b).await;
        let again: Vec<Value> = nodes
            .iter()
            .map(|n| {
                let mut n = n.clone();
                n["key"] = json!(n["id"].to_string());
                n
            })
            .collect();
        let edges: Vec<Value> = saved["edges"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| json!({ "from": e["from"].to_string(), "port": e["port"], "to": e["to"].to_string() }))
            .collect();
        let same = api
            .ok(
                Method::PUT,
                &path,
                json!({ "nodes": again, "edges": edges }),
            )
            .await;
        assert_eq!(same, saved);
        assert_eq!(event_count(&api, b).await, count);

        // Dropping nodes drops their links; the others keep their ids.
        let kept = api
            .ok(
                Method::PUT,
                &path,
                json!({
                    "nodes": [again[0], again[1]],
                    "edges": [link(&id(0).to_string(), "next", &id(1).to_string())],
                }),
            )
            .await;
        assert_eq!(kept["nodes"][1]["id"], id(1));
        assert_eq!(
            kept["edges"],
            json!([{ "from": id(0), "port": "next", "to": id(1) }])
        );
        assert_eq!(event_count(&api, b).await, count + 1);

        let start = json!({ "key": "s", "kind": "start" });
        let a = agent("a", "A");
        for bad in [
            json!({ "nodes": [a] }),
            json!({ "nodes": [start, { "key": "t", "kind": "start" }] }),
            json!({ "nodes": [start, { "key": "s", "kind": "join" }] }),
            json!({ "nodes": [start, { "key": "i", "kind": "join" }, { "key": "j", "kind": "join" }],
                    "edges": [link("i", "next", "j"), link("j", "next", "i")] }),
            json!({ "nodes": [start, a, agent("b", "B")],
                    "edges": [link("s", "next", "a"), link("b", "success", "a")] }),
            json!({ "nodes": [start, { "key": "j", "kind": "join", "config": { "mode": "some" } }] }),
            json!({ "nodes": [start, a], "edges": [link("a", "success", "a")] }),
            json!({ "nodes": [start, a], "edges": [link("s", "branch-1", "a")] }),
            json!({ "nodes": [start, a, agent("b", "B")], "edges": [link("a", "question", "b")] }),
            json!({ "nodes": [start, a], "edges": [link("a", "success", "s")] }),
            json!({ "nodes": [start, a], "edges": [link("s", "next", "z")] }),
            json!({ "nodes": [start, { "key": "a", "kind": "agent", "name": " " }] }),
            json!({ "nodes": [start, { "key": "a", "kind": "robot" }] }),
            json!({ "nodes": [start, { "key": "a", "kind": "agent", "name": "A", "config": { "approvals": "never" } }] }),
            json!({ "nodes": [start, { "key": "a", "kind": "agent", "name": "A", "config": { "max_rounds": 0 } }] }),
            json!({ "nodes": [start, { "key": "a", "kind": "agent", "name": "A", "config": { "max_nudges": -1 } }] }),
            json!({ "nodes": [start, { "key": "a", "kind": "agent", "name": "A", "config": { "max_nudges": 11 } }] }),
            json!({ "nodes": [start, { "key": "p", "kind": "parallel" }] }),
            json!({ "nodes": [start, { "key": "m", "kind": "move", "target_column_id": doing }] }),
            json!({ "nodes": [start, { "key": "m", "kind": "move", "target_column_id": others[0] }] }),
            json!({ "nodes": [start, { "key": "m", "kind": "move", "config": { "outcome": "maybe" } }] }),
            json!({ "nodes": [{ "id": 9999, "key": "s", "kind": "start" }] }),
        ] {
            let (status, body) = api.call(Method::PUT, &path, bad.clone()).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}: {body}");
        }
        // Another column's node can't be taken over.
        let (status, _) = api
            .call(
                Method::PUT,
                &format!("/columns/{todo}/pipeline"),
                json!({ "nodes": [{ "id": id(0), "key": "s", "kind": "start" }] }),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        // A deleted column takes its pipeline along, and moves to it lose their column.
        api.ok(
            Method::PUT,
            &format!("/columns/{todo}/pipeline"),
            json!({ "nodes": [start, { "key": "m", "kind": "move", "target_column_id": done }],
                    "edges": [link("s", "next", "m")] }),
        )
        .await;
        api.ok(Method::DELETE, &format!("/columns/{done}"), Value::Null)
            .await;
        let left = api
            .ok(Method::GET, &format!("/boards/{b}/pipelines"), Value::Null)
            .await;
        assert_eq!(left.as_array().unwrap().len(), 2);
        assert_eq!(left[0]["nodes"][1]["kind"], "move");
        assert!(left[0]["nodes"][1]["target_column_id"].is_null());
    }
}
