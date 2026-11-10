//! Runs: one turn of a session, answered by its provider. A run lives in the backend, not in the
//! request that started it, so it goes on when the page closes, and reopening the session attaches
//! to it again. Runs are kept in memory: a restart cuts them off, keeping what was stored.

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
use brxsys_provider_api::{Effort, Event, MessagesRequest};
use futures_util::{Stream, StreamExt, stream};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tokio::sync::{Notify, broadcast};

use crate::{
    providers::Providers,
    sessions::{self, Message},
};

/// The system prompt, until there's memory, skills and tools to put in it.
const SYSTEM_PROMPT: &str = "You are the brxsys agent: an assistant running as a package on the \
user's brxsys system, a self-hosted platform that runs apps as packages. You can't use tools yet, \
so you can only talk with the user here. Answer in Markdown.";

#[derive(Default)]
pub struct Runs {
    active: Mutex<HashMap<i64, Arc<Run>>>,
}

struct Run {
    /// What has come so far, for a page that attaches mid-run. Events are sent while it's locked,
    /// so a page that copies it and subscribes in one go misses nothing and gets nothing twice.
    progress: Mutex<Progress>,
    events: broadcast::Sender<RunEvent>,
    stop: Notify,
}

#[derive(Default, Clone)]
struct Progress {
    text: String,
    thinking: String,
}

/// What a page following a run gets, as server-sent events.
#[derive(Clone, Debug)]
pub enum RunEvent {
    Text(String),
    Thinking(String),
    /// A stored message: the user's at the start, the reply at the end.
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
    pub provider: String,
    pub model: String,
    pub effort: Option<Effort>,
    /// The conversation, ending with the user's new message.
    pub messages: Vec<Message>,
}

impl Runs {
    pub fn is_running(&self, session: i64) -> bool {
        self.active.lock().unwrap().contains_key(&session)
    }

    /// Starts a run unless the session has one. Its events follow `first`.
    pub fn start(
        self: &Arc<Self>,
        db: SqlitePool,
        providers: Providers,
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
            stop: Notify::new(),
        });
        active.insert(request.session, Arc::clone(&run));
        drop(active);

        let runs = Arc::clone(self);
        tokio::spawn(async move {
            let session = request.session;
            run.answer(&db, &providers, request).await;
            runs.active.lock().unwrap().remove(&session);
            let _ = run.events.send(RunEvent::Done);
        });
        Some(follow(vec![first], receiver))
    }

    /// The session's run from where it is: what has come so far, then the rest. Just `done` when
    /// it has none.
    pub fn attach(&self, session: i64) -> impl Stream<Item = Result<SseEvent, Infallible>> + use<> {
        let run = self.active.lock().unwrap().get(&session).cloned();
        let Some(run) = run else {
            return follow(vec![RunEvent::Done], broadcast::channel(1).1);
        };
        let progress = run.progress.lock().unwrap();
        let receiver = run.events.subscribe();
        let mut catch_up = Vec::new();
        if !progress.thinking.is_empty() {
            catch_up.push(RunEvent::Thinking(progress.thinking.clone()));
        }
        if !progress.text.is_empty() {
            catch_up.push(RunEvent::Text(progress.text.clone()));
        }
        drop(progress);
        follow(catch_up, receiver)
    }

    /// Stops the session's run, if it has one; what it said so far is kept.
    pub fn stop(&self, session: i64) {
        if let Some(run) = self.active.lock().unwrap().get(&session) {
            run.stop.notify_one();
        }
    }
}

impl Run {
    fn send(&self, event: RunEvent) {
        let mut progress = self.progress.lock().unwrap();
        match &event {
            RunEvent::Text(text) => progress.text.push_str(text),
            RunEvent::Thinking(thinking) => progress.thinking.push_str(thinking),
            _ => {}
        }
        // Nobody watching is fine.
        let _ = self.events.send(event);
    }

    async fn answer(&self, db: &SqlitePool, providers: &Providers, request: Request) {
        let messages = request
            .messages
            .iter()
            .map(|message| {
                serde_json::from_value(json!({ "role": message.role, "content": message.content }))
            })
            .collect::<Result<_, _>>();
        let error = match messages {
            Err(err) => Some(format!("a stored message couldn't be read: {err}")),
            Ok(messages) => {
                let body = MessagesRequest {
                    model: request.model,
                    effort: request.effort,
                    system: Some(SYSTEM_PROMPT.into()),
                    messages,
                    tools: Vec::new(),
                    // Lets the provider continue its own session for this one.
                    session: Some(format!("agent-session-{}", request.session)),
                };
                self.relay(providers, &request.provider, &body).await
            }
        };

        // What was said is kept, also when it was stopped or broke off.
        let Progress { text, thinking } = self.progress.lock().unwrap().clone();
        if !text.is_empty() || !thinking.is_empty() {
            let mut content = Vec::new();
            if !thinking.is_empty() {
                content.push(json!({ "type": "thinking", "thinking": thinking }));
            }
            if !text.is_empty() {
                content.push(json!({ "type": "text", "text": text }));
            }
            match sessions::store_reply(db, request.session, &Value::Array(content)).await {
                Ok(message) => self.send(RunEvent::Message(Arc::new(message))),
                Err(err) => tracing::error!(?err, "couldn't store a reply"),
            }
        }
        if let Some(error) = error {
            tracing::warn!(session = request.session, %error, "run failed");
            self.send(RunEvent::Error(error));
        }
    }

    /// Passes the provider's answer on until it ends or the run is stopped. Returns its error.
    async fn relay(
        &self,
        providers: &Providers,
        provider: &str,
        request: &MessagesRequest,
    ) -> Option<String> {
        let answer = match providers.answer(provider, request).await {
            Ok(answer) => answer,
            Err(error) => return Some(error),
        };
        let mut answer = std::pin::pin!(answer);
        loop {
            let event = tokio::select! {
                event = answer.next() => event,
                // Dropping the answer closes the connection, which stops the provider.
                () = self.stop.notified() => return None,
            };
            match event? {
                Event::Text { text } => self.send(RunEvent::Text(text)),
                Event::Thinking { thinking } => self.send(RunEvent::Thinking(thinking)),
                Event::Error { message, .. } => return Some(message),
                Event::Stop { .. } => return None,
                Event::Usage(_) | Event::Unknown => {}
            }
        }
    }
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
