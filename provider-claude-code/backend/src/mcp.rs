//! The request's tools as an MCP server for `claude`, over HTTP on localhost: one endpoint per
//! `claude` process, at `/mcp/<id>`. Claude Code calls the tools there, but the agent runs them:
//! the reply's tool calls are sent to the agent from `claude`'s output, and each MCP call is held
//! until the agent's next request brings its result. So `claude` waits inside its tool calls between
//! two requests, and goes on with the same process.
//!
//! An MCP call doesn't carry the id of the tool call it's for, so it's matched to the reply's calls
//! by name and input, in order.

use std::{
    collections::HashMap,
    convert::Infallible,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{
        IntoResponse, Response,
        sse::{Event as SseEvent, KeepAlive, Sse},
    },
    routing::post,
};
use brxsys_provider_api::{ContentBlock, Tool};
use futures_util::stream;
use serde_json::{Value, json};
use tokio::sync::watch;

/// The MCP server's name in `claude`: its tools are `mcp__agent__<name>`.
pub const SERVER: &str = "agent";
pub const TOOL_PREFIX: &str = "mcp__agent__";

pub struct Bridge {
    endpoints: Mutex<HashMap<String, Arc<Endpoint>>>,
    addr: SocketAddr,
}

/// The tools of one `claude` process, and its calls.
pub struct Endpoint {
    tools: Vec<Tool>,
    calls: Mutex<Calls>,
    /// Bumped when a call comes from the reply or a result comes from the agent.
    changed: watch::Sender<()>,
}

#[derive(Default)]
struct Calls {
    /// The reply's tool calls, in order, and whether an MCP call took each.
    uses: Vec<(String, String, Value, bool)>,
    results: HashMap<String, Value>,
}

/// An endpoint while its process lives; it's gone when this is dropped.
pub struct Opened {
    bridge: Arc<Bridge>,
    id: String,
    pub endpoint: Arc<Endpoint>,
}

impl Bridge {
    /// Serves on a free port on localhost.
    pub async fn start() -> std::io::Result<Arc<Self>> {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
        let bridge = Arc::new(Self {
            endpoints: Mutex::default(),
            addr: listener.local_addr()?,
        });
        let router = Router::new()
            .route("/mcp/{id}", post(handle).get(not_allowed).delete(not_allowed))
            .with_state(Arc::clone(&bridge));
        tokio::spawn(async move {
            if let Err(err) = axum::serve(listener, router).await {
                tracing::error!(%err, "the MCP bridge stopped");
            }
        });
        Ok(bridge)
    }

    pub fn open(self: &Arc<Self>, tools: Vec<Tool>) -> Opened {
        let id = uuid::Uuid::new_v4().to_string();
        let endpoint = Arc::new(Endpoint {
            tools,
            calls: Mutex::default(),
            changed: watch::Sender::new(()),
        });
        self.endpoints
            .lock()
            .unwrap()
            .insert(id.clone(), Arc::clone(&endpoint));
        Opened {
            bridge: Arc::clone(self),
            id,
            endpoint,
        }
    }
}

impl Opened {
    /// For `claude --mcp-config`.
    pub fn config(&self) -> String {
        let url = format!("http://{}/mcp/{}", self.bridge.addr, self.id);
        json!({ "mcpServers": { SERVER: { "type": "http", "url": url } } }).to_string()
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        self.bridge.endpoints.lock().unwrap().remove(&self.id);
    }
}

impl Endpoint {
    /// A tool call of the reply, as `claude` wrote it (the name without the prefix).
    pub fn expect(&self, id: &str, name: &str, input: &Value) {
        let mut calls = self.calls.lock().unwrap();
        calls
            .uses
            .push((id.into(), name.into(), input.clone(), false));
        drop(calls);
        self.changed.send_replace(());
    }

    /// The agent's result for a call: answers the MCP call, now or when it comes.
    pub fn answer(&self, id: &str, content: &[ContentBlock], is_error: bool) {
        let result = json!({ "content": mcp_content(content), "isError": is_error });
        self.calls
            .lock()
            .unwrap()
            .results
            .insert(id.into(), result);
        self.changed.send_replace(());
    }

    /// Waits for the call's result: takes the first of the reply's calls with the same name and
    /// input (or else name) that no other MCP call took, waiting for it to show up if needed.
    async fn call(&self, name: &str, input: &Value) -> Value {
        let mut changed = self.changed.subscribe();
        let id = loop {
            {
                let mut calls = self.calls.lock().unwrap();
                let free = |exact: bool| {
                    calls.uses.iter().position(|(_, use_name, use_input, taken)| {
                        !taken && use_name == name && (!exact || use_input == input)
                    })
                };
                if let Some(index) = free(true).or_else(|| free(false)) {
                    calls.uses[index].3 = true;
                    break calls.uses[index].0.clone();
                }
            }
            if changed.changed().await.is_err() {
                return Value::Null;
            }
        };
        loop {
            if let Some(result) = self.calls.lock().unwrap().results.remove(&id) {
                return result;
            }
            if changed.changed().await.is_err() {
                return Value::Null;
            }
        }
    }
}

async fn not_allowed() -> StatusCode {
    StatusCode::METHOD_NOT_ALLOWED
}

/// One JSON-RPC message of MCP's streamable HTTP transport. Answers come as JSON, except a tool
/// call's, which comes as server-sent events: it may wait for a long time, and the stream's
/// keep-alives show it's still there.
async fn handle(
    State(bridge): State<Arc<Bridge>>,
    Path(id): Path<String>,
    Json(message): Json<Value>,
) -> Response {
    let Some(endpoint) = bridge.endpoints.lock().unwrap().get(&id).cloned() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(rpc_id) = message.get("id").cloned() else {
        // A notification, e.g. `notifications/initialized`.
        return StatusCode::ACCEPTED.into_response();
    };
    let params = &message["params"];
    let reply = |result: Value| answer(&rpc_id, result);
    match message["method"].as_str() {
        Some("initialize") => {
            let version = params["protocolVersion"].as_str().unwrap_or("2025-06-18");
            Json(reply(json!({
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": SERVER, "version": env!("CARGO_PKG_VERSION") },
            })))
            .into_response()
        }
        Some("ping") => Json(reply(json!({}))).into_response(),
        Some("tools/list") => {
            let tools: Vec<_> = endpoint
                .tools
                .iter()
                .map(|tool| {
                    json!({
                        "name": tool.name,
                        "description": tool.description,
                        "inputSchema": tool.input_schema,
                    })
                })
                .collect();
            Json(reply(json!({ "tools": tools }))).into_response()
        }
        Some("tools/call") => {
            let name = params["name"].as_str().unwrap_or_default().to_owned();
            let input = match &params["arguments"] {
                Value::Null => json!({}),
                arguments => arguments.clone(),
            };
            let events = stream::once(async move {
                let result = endpoint.call(&name, &input).await;
                let data = answer(&rpc_id, result).to_string();
                Ok::<_, Infallible>(SseEvent::default().event("message").data(data))
            });
            Sse::new(events)
                .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
                .into_response()
        }
        method => {
            let error = json!({
                "jsonrpc": "2.0",
                "id": rpc_id,
                "error": { "code": -32601, "message": format!("unknown method {method:?}") },
            });
            Json(error).into_response()
        }
    }
}

/// A tool result's text and images as MCP content, in order. Other kinds don't occur in a tool
/// result, and are left out.
fn mcp_content(content: &[ContentBlock]) -> Vec<Value> {
    content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text { text } => Some(json!({ "type": "text", "text": text })),
            ContentBlock::Image { media_type, data } => {
                Some(json!({ "type": "image", "data": data, "mimeType": media_type }))
            }
            _ => None,
        })
        .collect()
}

fn answer(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn endpoint() -> Endpoint {
        Endpoint {
            tools: Vec::new(),
            calls: Mutex::default(),
            changed: watch::Sender::new(()),
        }
    }

    #[tokio::test]
    async fn matches_calls_to_the_reply() {
        let endpoint = Arc::new(endpoint());
        endpoint.expect("t1", "shell", &json!({"command": "a"}));
        endpoint.expect("t2", "shell", &json!({"command": "b"}));
        let text = |text: &str| vec![ContentBlock::Text { text: text.into() }];
        endpoint.answer("t2", &text("B"), false);

        // The second call first: matched by input, and already answered.
        let second = endpoint.call("shell", &json!({"command": "b"})).await;
        assert_eq!(second["content"][0]["text"], "B");

        // A call before the reply's call shows up, and before its result.
        let waiting = {
            let endpoint = Arc::clone(&endpoint);
            tokio::spawn(async move { endpoint.call("read", &json!({})).await })
        };
        tokio::task::yield_now().await;
        endpoint.expect("t3", "read", &json!({}));
        endpoint.answer("t3", &text("R"), true);
        let third = waiting.await.unwrap();
        assert_eq!(third["isError"], true);

        // Input written differently: the free call of that name.
        let first = {
            let endpoint = Arc::clone(&endpoint);
            tokio::spawn(async move { endpoint.call("shell", &json!({"command": "a "})).await })
        };
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert!(!first.is_finished());
        endpoint.answer("t1", &text("A"), false);
        assert_eq!(first.await.unwrap()["content"][0]["text"], "A");
    }

    #[tokio::test]
    async fn passes_images_on_in_order() {
        let endpoint = endpoint();
        endpoint.expect("t1", "screenshot", &json!({}));
        let content = [
            ContentBlock::Text {
                text: "before".into(),
            },
            ContentBlock::Image {
                media_type: "image/png".into(),
                data: "iVBORw0KGgo=".into(),
            },
            ContentBlock::Text {
                text: "after".into(),
            },
        ];
        endpoint.answer("t1", &content, false);
        let result = endpoint.call("screenshot", &json!({})).await;
        assert_eq!(
            result,
            json!({
                "content": [
                    { "type": "text", "text": "before" },
                    { "type": "image", "data": "iVBORw0KGgo=", "mimeType": "image/png" },
                    { "type": "text", "text": "after" },
                ],
                "isError": false,
            })
        );
    }
}
