//! Runs: one turn of a session, answered by its provider. A run lives in the backend, not in the
//! request that started it, so it goes on when the page closes, and reopening the session attaches
//! to it again. Runs are kept in memory: a restart cuts them off, keeping what was stored.
//!
//! A run is a loop: the provider answers, and when its reply calls tools, they run and the provider
//! is asked again with their results, until it replies without calling any. Each reply and each
//! round of results is stored as a message as soon as it's complete.

use std::{
    collections::HashMap,
    convert::Infallible,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::response::{
    IntoResponse,
    sse::{Event as SseEvent, KeepAlive, Sse},
};
use brxsys_provider_api::{
    ContentBlock, Effort, Event, Message as ProviderMessage, MessagesRequest, Role, StopReason,
};
use futures_util::{Stream, StreamExt, stream};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tokio::sync::{broadcast, watch};

use crate::{
    providers::Providers,
    sessions::{self, Message},
    tools::{self, Tools, Toolset},
};

const SYSTEM_PROMPT: &str = "You are the brxsys agent: an assistant running as a package on the \
user's brxsys system, a self-hosted platform that runs apps as packages. Packages on the system \
give you tools: use them to do what the user asks, and tell the user what you did. Without tools, \
you can only talk with the user here. Answer in Markdown.";

/// How many times a run asks the provider again with tool results before it gives up.
const MAX_ROUNDS: usize = 50;

#[derive(Default)]
pub struct Runs {
    active: Mutex<HashMap<i64, Arc<Run>>>,
}

struct Run {
    /// The reply so far, for a page that attaches mid-run. Events are sent while it's locked, so a
    /// page that copies it and subscribes in one go misses nothing and gets nothing twice.
    progress: Mutex<Vec<ContentBlock>>,
    events: broadcast::Sender<RunEvent>,
    stopped: watch::Sender<bool>,
}

/// What a page following a run gets, as server-sent events.
#[derive(Clone, Debug)]
pub enum RunEvent {
    Text(String),
    Thinking(String),
    /// A complete tool call of the reply. It runs once the reply is stored.
    ToolUse { id: String, name: String, input: Value },
    /// A stored message: the user's at the start, then each reply and each round of tool results.
    Message(Arc<Message>),
    Error(String),
    /// The last one.
    Done,
}

impl RunEvent {
    fn sse(&self) -> SseEvent {
        let (name, data) = match self {
            Self::Text(text) => ("text", json!({ "text": text })),
            Self::Thinking(thinking) => ("thinking", json!({ "thinking": thinking })),
            Self::ToolUse { id, name, input } => (
                "tool_use",
                json!({ "id": id, "name": name, "input": input }),
            ),
            Self::Message(message) => ("message", json!({ "message": &**message })),
            Self::Error(message) => ("error", json!({ "message": message })),
            Self::Done => ("done", json!({})),
        };
        SseEvent::default().event(name).data(data.to_string())
    }
}

/// What a run answers.
pub struct Request {
    pub session: i64,
    /// Whose session it is; tools get it.
    pub user: i64,
    pub provider: String,
    pub model: String,
    pub effort: Option<Effort>,
    /// The conversation, ending with the user's new message.
    pub messages: Vec<Message>,
}

/// What a run needs from the app.
#[derive(Clone)]
pub struct Context {
    pub db: SqlitePool,
    pub providers: Providers,
    pub tools: Tools,
}

impl Runs {
    pub fn is_running(&self, session: i64) -> bool {
        self.active.lock().unwrap().contains_key(&session)
    }

    /// Starts a run unless the session has one. Its events follow `first`.
    pub fn start(
        self: &Arc<Self>,
        context: Context,
        request: Request,
        first: RunEvent,
    ) -> Option<impl Stream<Item = Result<SseEvent, Infallible>> + use<>> {
        let mut active = self.active.lock().unwrap();
        if active.contains_key(&request.session) {
            return None;
        }
        // Subscribed before the run starts, so the starting page sees all of it.
        let (events, receiver) = broadcast::channel(1024);
        let run = Arc::new(Run {
            progress: Mutex::default(),
            events,
            stopped: watch::Sender::new(false),
        });
        active.insert(request.session, Arc::clone(&run));
        drop(active);

        let runs = Arc::clone(self);
        tokio::spawn(async move {
            let session = request.session;
            run.answer(&context, request).await;
            runs.active.lock().unwrap().remove(&session);
            let _ = run.events.send(RunEvent::Done);
        });
        Some(follow(vec![first], receiver))
    }

    /// The session's run from where it is: the reply so far, then the rest. Just `done` when it has
    /// none.
    pub fn attach(&self, session: i64) -> impl Stream<Item = Result<SseEvent, Infallible>> + use<> {
        let run = self.active.lock().unwrap().get(&session).cloned();
        let Some(run) = run else {
            return follow(vec![RunEvent::Done], broadcast::channel(1).1);
        };
        let progress = run.progress.lock().unwrap();
        let receiver = run.events.subscribe();
        let catch_up = progress
            .iter()
            .filter_map(|block| match block {
                ContentBlock::Text { text } => Some(RunEvent::Text(text.clone())),
                ContentBlock::Thinking { thinking } => Some(RunEvent::Thinking(thinking.clone())),
                ContentBlock::ToolUse { id, name, input } => Some(RunEvent::ToolUse {
                    id: id.clone(),
                    name: name.clone(),
                    input: input.clone(),
                }),
                _ => None,
            })
            .collect();
        drop(progress);
        follow(catch_up, receiver)
    }

    /// Stops the session's run, if it has one; what it said so far is kept, and tool calls it was
    /// waiting for are given up.
    pub fn stop(&self, session: i64) {
        if let Some(run) = self.active.lock().unwrap().get(&session) {
            run.stopped.send_replace(true);
        }
    }
}

/// How one answer of the provider ended.
enum Ending {
    Stopped(StopReason),
    Failed(String),
    /// The run was stopped.
    Cancelled,
}

impl Run {
    fn send(&self, event: RunEvent) {
        let mut progress = self.progress.lock().unwrap();
        match &event {
            RunEvent::Text(text) => match progress.last_mut() {
                Some(ContentBlock::Text { text: last }) => last.push_str(text),
                _ => progress.push(ContentBlock::Text { text: text.clone() }),
            },
            RunEvent::Thinking(thinking) => match progress.last_mut() {
                Some(ContentBlock::Thinking { thinking: last }) => last.push_str(thinking),
                _ => progress.push(ContentBlock::Thinking {
                    thinking: thinking.clone(),
                }),
            },
            RunEvent::ToolUse { id, name, input } => progress.push(ContentBlock::ToolUse {
                id: id.clone(),
                name: name.clone(),
                input: input.clone(),
            }),
            RunEvent::Message(_) | RunEvent::Error(_) | RunEvent::Done => {}
        }
        // Nobody watching is fine.
        let _ = self.events.send(event);
    }

    async fn stopped(&self) {
        let mut stopped = self.stopped.subscribe();
        let _ = stopped.wait_for(|stopped| *stopped).await;
    }

    async fn answer(&self, context: &Context, request: Request) {
        if let Some(error) = self.answer_rounds(context, request).await {
            self.send(RunEvent::Error(error));
        }
    }

    /// Returns why the run failed, if it did.
    async fn answer_rounds(&self, context: &Context, request: Request) -> Option<String> {
        let mut messages = match provider_messages(&request.messages) {
            Ok(messages) => messages,
            Err(err) => return Some(format!("a stored message couldn't be read: {err}")),
        };
        let toolset = context.tools.discover().await;
        let session = request.session;

        for round in 0.. {
            if round == MAX_ROUNDS {
                return Some(format!(
                    "stopped after {MAX_ROUNDS} rounds of tool calls; send a message to go on"
                ));
            }
            let body = MessagesRequest {
                model: request.model.clone(),
                effort: request.effort,
                system: Some(SYSTEM_PROMPT.into()),
                messages: messages.clone(),
                tools: toolset.definitions(),
                // Lets the provider continue its own session for this one.
                session: Some(format!("agent-session-{session}")),
            };
            let ending = self.relay(&context.providers, &request.provider, &body).await;

            // What was said is kept, also when it was stopped or broke off.
            let reply = std::mem::take(&mut *self.progress.lock().unwrap());
            if reply.is_empty() {
                return match ending {
                    Ending::Failed(error) => Some(error),
                    _ => None,
                };
            }
            let reply = ProviderMessage {
                role: Role::Assistant,
                content: reply,
            };
            if let Err(err) = self.store(&context.db, session, &reply).await {
                return Some(err);
            }
            let calls: Vec<_> = reply
                .tool_uses()
                .map(|(id, name, input)| (id.to_owned(), name.to_owned(), input.clone()))
                .collect();
            if calls.is_empty() {
                return match ending {
                    Ending::Failed(error) => Some(error),
                    _ => None,
                };
            }

            // Every call gets a result, also when they don't run, so the conversation goes on
            // from here.
            let results = match &ending {
                Ending::Stopped(StopReason::ToolUse) => {
                    self.run_tools(context, &toolset, &calls, session, request.user)
                        .await
                }
                _ => HashMap::new(),
            };
            let not_run = match &ending {
                Ending::Stopped(StopReason::ToolUse) | Ending::Cancelled => {
                    "the user stopped the run before this call finished"
                }
                _ => "the reply broke off, so this call didn't run",
            };
            let content = calls
                .iter()
                .map(|(id, _, _)| match results.get(id) {
                    Some((content, is_error)) => ContentBlock::ToolResult {
                        tool_use_id: id.clone(),
                        content: content.clone(),
                        is_error: *is_error,
                    },
                    None => ContentBlock::ToolResult {
                        tool_use_id: id.clone(),
                        content: vec![ContentBlock::Text {
                            text: not_run.into(),
                        }],
                        is_error: true,
                    },
                })
                .collect();
            let results_message = ProviderMessage {
                role: Role::User,
                content,
            };
            if let Err(err) = self.store(&context.db, session, &results_message).await {
                return Some(err);
            }
            match ending {
                Ending::Stopped(StopReason::ToolUse) if !*self.stopped.borrow() => {}
                Ending::Failed(error) => return Some(error),
                _ => return None,
            }
            messages.push(reply);
            messages.push(results_message);
        }
        None
    }

    /// Runs the calls one after another, in the reply's order, as a later one may depend on an
    /// earlier one (an edit, then a command that runs it). Stops when the run is stopped. Returns
    /// the results of those that finished, by call id.
    async fn run_tools(
        &self,
        context: &Context,
        toolset: &Toolset,
        calls: &[(String, String, Value)],
        session: i64,
        user: i64,
    ) -> HashMap<String, (Vec<ContentBlock>, bool)> {
        let mut results = HashMap::new();
        for (id, name, input) in calls {
            let output = tokio::select! {
                output = context.tools.call(toolset, name, input, session, user) => output,
                // Dropping the call closes its connection.
                () = self.stopped() => break,
            };
            results.insert(id.clone(), (tools::result_content(&output), output.is_error));
        }
        results
    }

    async fn store(
        &self,
        db: &SqlitePool,
        session: i64,
        message: &ProviderMessage,
    ) -> Result<(), String> {
        let role = match message.role {
            Role::User => "user",
            Role::Assistant => "assistant",
        };
        let content = serde_json::to_value(&message.content).expect("blocks serialize");
        match sessions::store_message(db, session, role, &content).await {
            Ok(message) => {
                self.send(RunEvent::Message(Arc::new(message)));
                Ok(())
            }
            Err(err) => {
                tracing::error!(?err, "couldn't store a message");
                Err("the reply couldn't be stored".into())
            }
        }
    }

    /// Passes the provider's answer on until it ends or the run is stopped.
    async fn relay(
        &self,
        providers: &Providers,
        provider: &str,
        request: &MessagesRequest,
    ) -> Ending {
        let answer = match providers.answer(provider, request).await {
            Ok(answer) => answer,
            Err(error) => return Ending::Failed(error),
        };
        let mut answer = std::pin::pin!(answer);
        loop {
            let event = tokio::select! {
                event = answer.next() => event,
                // Dropping the answer closes the connection, which stops the provider.
                () = self.stopped() => return Ending::Cancelled,
            };
            let Some(event) = event else {
                return Ending::Failed("the answer ended early".into());
            };
            match event {
                Event::Text { text } => self.send(RunEvent::Text(text)),
                Event::Thinking { thinking } => self.send(RunEvent::Thinking(thinking)),
                Event::ToolUse { id, name, input } => {
                    self.send(RunEvent::ToolUse { id, name, input });
                }
                Event::Error { message, .. } => return Ending::Failed(message),
                Event::Stop { reason } => return Ending::Stopped(reason),
                Event::Usage(_) | Event::Unknown => {}
            }
        }
    }
}

/// The stored messages as the provider takes them. Messages of the same role in a row are joined,
/// e.g. a new message after the results of a stopped run's tool calls.
fn provider_messages(stored: &[Message]) -> Result<Vec<ProviderMessage>, serde_json::Error> {
    let mut messages: Vec<ProviderMessage> = Vec::new();
    for message in stored {
        let message: ProviderMessage = serde_json::from_value(
            json!({ "role": message.role, "content": message.content }),
        )?;
        match messages.last_mut() {
            Some(last) if last.role == message.role => last.content.extend(message.content),
            _ => messages.push(message),
        }
    }
    Ok(messages)
}

/// `first`, then the run's events until it's done.
fn follow(
    first: Vec<RunEvent>,
    receiver: broadcast::Receiver<RunEvent>,
) -> impl Stream<Item = Result<SseEvent, Infallible>> + use<> {
    let done = first.iter().any(|event| matches!(event, RunEvent::Done));
    let live = stream::unfold((receiver, done), |(mut receiver, done)| async move {
        if done {
            return None;
        }
        loop {
            match receiver.recv().await {
                Ok(event) => {
                    let done = matches!(event, RunEvent::Done);
                    return Some((event, (receiver, done)));
                }
                // Too far behind to follow: the page reloads the stored messages when it's done.
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => {
                    return Some((RunEvent::Done, (receiver, true)));
                }
            }
        }
    });
    stream::iter(first).chain(live).map(|event| Ok(event.sse()))
}

/// The events as a response.
pub fn sse(
    events: impl Stream<Item = Result<SseEvent, Infallible>> + Send + 'static,
) -> impl IntoResponse {
    Sse::new(events).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_messages_of_the_same_role() {
        let stored: Vec<Message> = serde_json::from_value(json!([
            {"id": 1, "role": "user", "content": [{"type": "text", "text": "a"}], "created_at": ""},
            {"id": 2, "role": "assistant", "content": [{"type": "tool_use", "id": "t", "name": "x", "input": {}}], "created_at": ""},
            {"id": 3, "role": "user", "content": [{"type": "tool_result", "tool_use_id": "t", "content": []}], "created_at": ""},
            {"id": 4, "role": "user", "content": [{"type": "text", "text": "b"}], "created_at": ""},
        ]))
        .unwrap();
        let messages = provider_messages(&stored).unwrap();
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[2].content.len(), 2);
        assert_eq!(messages[2].text(), "b");
    }
}
