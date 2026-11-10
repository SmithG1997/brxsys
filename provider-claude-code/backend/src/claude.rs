//! Answering through `claude -p`: one process per request, with no tools, streaming stream-json.
//!
//! A caller's `session` maps to a Claude Code session. When a request continues the conversation
//! exactly as the last answer left it, that session is resumed with only the new message, so
//! Claude Code keeps its history and prompt cache. Otherwise (no session id, a restart, an edited
//! or compacted conversation) a new session starts from the conversation written out as text.

use std::{
    collections::HashMap,
    path::PathBuf,
    process::Stdio,
    sync::{Arc, Mutex},
};

use brxsys_provider_api::{Event, MessagesRequest, Role, StopReason, Usage};
use serde_json::Value;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::mpsc,
};

use crate::account::Account;

/// How much of stderr is kept, for when `claude` fails without saying why on stdout.
const STDERR_TAIL: usize = 2000;

pub struct Sessions {
    /// Where every run starts. Claude Code files its sessions by working directory, so it must
    /// stay the same for them to resume; with no tools, it's never read.
    workdir: PathBuf,
    conversations: Mutex<HashMap<String, Arc<tokio::sync::Mutex<Conversation>>>>,
}

/// A caller's conversation as Claude Code has it: its session, and the turns it holds.
#[derive(Default)]
struct Conversation {
    claude_session: Option<String>,
    turns: Vec<Turn>,
}

type Turn = (Role, String);

impl Sessions {
    pub fn new(workdir: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            workdir,
            conversations: Mutex::default(),
        })
    }

    fn conversation(&self, session: &str) -> Arc<tokio::sync::Mutex<Conversation>> {
        let mut conversations = self.conversations.lock().unwrap();
        Arc::clone(conversations.entry(session.to_owned()).or_default())
    }
}

/// Answers the request onto `tx`, ending with `stop` or `error`. Stops early when `tx`'s
/// receiver goes away (the caller left), killing `claude`.
pub async fn answer(
    account: &Account,
    sessions: &Sessions,
    request: MessagesRequest,
    tx: mpsc::Sender<Event>,
) {
    let Some(token) = account.token() else {
        let message = "Claude Code isn't signed in: add a token in its settings".into();
        let _ = tx
            .send(Event::Error {
                message,
                retryable: false,
            })
            .await;
        return;
    };

    let mut turns: Vec<Turn> = request
        .messages
        .iter()
        .map(|message| (message.role, message.text()))
        .collect();
    let (_, prompt) = turns.pop().expect("checked by the handler");

    // One answer at a time per conversation: a new request waits for the last one, which ends as
    // soon as its caller has gone.
    let conversation = request
        .session
        .as_deref()
        .map(|session| sessions.conversation(session));
    let mut held = match &conversation {
        Some(conversation) => Some(conversation.lock().await),
        None => None,
    };

    let resume = held
        .as_deref()
        .and_then(|held| held.claude_session.clone().filter(|_| held.turns == turns));
    let claude_session = resume
        .clone()
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let input = match resume {
        Some(_) => prompt.clone(),
        None => render(&turns, &prompt),
    };
    tracing::debug!(
        session = request.session.as_deref(),
        resume = resume.is_some(),
        turns = turns.len(),
        "answering"
    );
    if let Some(held) = held.as_deref_mut() {
        // Until this answer is complete, the session isn't known to match anything.
        held.claude_session = None;
    }

    let run = Run {
        claude: account.claude().into(),
        workdir: sessions.workdir.clone(),
        token,
        session: claude_session.clone(),
        resume: resume.is_some(),
    };
    match run.stream(&request, &input, &tx).await {
        Ok(reply) => {
            if let Some(held) = held.as_deref_mut() {
                turns.push((Role::User, prompt));
                turns.push((Role::Assistant, reply));
                held.turns = turns;
                held.claude_session = Some(claude_session);
            }
        }
        Err(Failure::Failed { message, retryable }) => {
            tracing::warn!(%message, "claude failed");
            let _ = tx.send(Event::Error { message, retryable }).await;
        }
        Err(Failure::CallerLeft) => {}
    }
}

enum Failure {
    Failed { message: String, retryable: bool },
    CallerLeft,
}

fn failed(message: String) -> Failure {
    Failure::Failed {
        message,
        retryable: true,
    }
}

struct Run {
    claude: PathBuf,
    workdir: PathBuf,
    token: String,
    session: String,
    resume: bool,
}

impl Run {
    /// Runs `claude` and sends its answer's events. Returns the reply's text.
    async fn stream(
        &self,
        request: &MessagesRequest,
        input: &str,
        tx: &mpsc::Sender<Event>,
    ) -> Result<String, Failure> {
        let mut command = Command::new(&self.claude);
        command
            .args(["-p", "--output-format", "stream-json", "--verbose"])
            .arg("--include-partial-messages")
            // No tools, MCP servers, skills or settings: Claude only answers.
            .args([
                "--tools",
                "",
                "--strict-mcp-config",
                "--disable-slash-commands",
            ])
            .args(["--setting-sources", ""])
            .args(["--model", &request.model])
            .args([
                if self.resume {
                    "--resume"
                } else {
                    "--session-id"
                },
                &self.session,
            ])
            .current_dir(&self.workdir)
            .env("CLAUDE_CODE_OAUTH_TOKEN", &self.token)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if let Some(effort) = request.effort {
            command.args(["--effort", effort.as_str()]);
        }
        if let Some(system) = request
            .system
            .as_deref()
            .filter(|system| !system.is_empty())
        {
            command.args(["--system-prompt", system]);
        }

        let mut child = command
            .spawn()
            .map_err(|err| failed(format!("couldn't start Claude Code: {err}")))?;
        // The prompt goes in on stdin, so its length isn't limited by the command line.
        let mut stdin = child.stdin.take().expect("piped");
        let input = input.to_owned();
        tokio::spawn(async move {
            let _ = stdin.write_all(input.as_bytes()).await;
        });
        let mut stderr = child.stderr.take().expect("piped");
        let stderr = tokio::spawn(async move {
            let mut buffer = Vec::new();
            let _ = stderr.read_to_end(&mut buffer).await;
            let text = String::from_utf8_lossy(&buffer).into_owned();
            let start = text.len().saturating_sub(STDERR_TAIL);
            text[text.floor_char_boundary(start)..].trim().to_owned()
        });

        let mut lines = BufReader::new(child.stdout.take().expect("piped")).lines();
        let mut parser = Parser::default();
        loop {
            let line = tokio::select! {
                line = lines.next_line() => line,
                // Returning drops the child, which kills it.
                () = tx.closed() => return Err(Failure::CallerLeft),
            };
            let Ok(Some(line)) = line else { break };
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            for event in parser.feed(&message) {
                if tx.send(event).await.is_err() {
                    return Err(Failure::CallerLeft);
                }
            }
            if let Some(result) = parser.result.take() {
                return result;
            }
        }

        let status = child.wait().await.ok();
        let stderr = stderr.await.unwrap_or_default();
        Err(failed(match (stderr.is_empty(), status) {
            (false, _) => format!("Claude Code failed: {stderr}"),
            (true, Some(status)) => format!("Claude Code ended without an answer ({status})"),
            (true, None) => "Claude Code ended without an answer".into(),
        }))
    }
}

/// Turns `claude`'s stream-json lines into events.
#[derive(Default)]
struct Parser {
    /// Whether the current assistant message came as deltas (`--include-partial-messages`).
    streamed: bool,
    /// The reply's text, from the complete assistant messages.
    reply: Vec<String>,
    stop_reason: Option<String>,
    /// Set by the `result` line: the reply, or why it failed.
    result: Option<Result<String, Failure>>,
}

impl Parser {
    fn feed(&mut self, message: &Value) -> Vec<Event> {
        match message["type"].as_str() {
            Some("stream_event") => self.stream_event(&message["event"]),
            Some("assistant") => self.assistant(&message["message"], &message["error"]),
            Some("result") => self.finish(message),
            _ => Vec::new(),
        }
    }

    fn stream_event(&mut self, event: &Value) -> Vec<Event> {
        match event["type"].as_str() {
            Some("message_start") => self.streamed = false,
            Some("content_block_delta") => {
                let delta = &event["delta"];
                let field = |key: &str| delta[key].as_str().map(str::to_owned);
                let event = match delta["type"].as_str() {
                    Some("text_delta") => field("text").map(|text| Event::Text { text }),
                    Some("thinking_delta") => {
                        field("thinking").map(|thinking| Event::Thinking { thinking })
                    }
                    _ => None,
                };
                if let Some(event) = event {
                    self.streamed = true;
                    return vec![event];
                }
            }
            Some("message_delta") => {
                if let Some(reason) = event["delta"]["stop_reason"].as_str() {
                    self.stop_reason = Some(reason.to_owned());
                }
            }
            _ => {}
        }
        Vec::new()
    }

    /// A complete assistant message. Its text is the reply's, and it's sent when it didn't come as
    /// deltas. One with an error (e.g. "Not logged in") is left to the result.
    fn assistant(&mut self, message: &Value, error: &Value) -> Vec<Event> {
        let streamed = std::mem::replace(&mut self.streamed, false);
        if !error.is_null() {
            return Vec::new();
        }
        let text: String = message["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|block| block["type"] == "text")
            .filter_map(|block| block["text"].as_str())
            .collect();
        if text.is_empty() {
            return Vec::new();
        }
        self.reply.push(text.clone());
        if streamed {
            Vec::new()
        } else {
            vec![Event::Text { text }]
        }
    }

    fn finish(&mut self, result: &Value) -> Vec<Event> {
        if result["is_error"].as_bool().unwrap_or(false) {
            let message = result["result"]
                .as_str()
                .filter(|message| !message.is_empty())
                .unwrap_or("Claude Code failed")
                .to_owned();
            // A refused sign-in won't get better by trying again.
            let status = result["api_error_status"].as_u64();
            let retryable = !matches!(status, Some(401 | 403));
            self.result = Some(Err(Failure::Failed { message, retryable }));
            return Vec::new();
        }
        self.result = Some(Ok(self.reply.join("\n\n")));
        let usage = &result["usage"];
        let count = |key: &str| usage[key].as_u64().unwrap_or(0);
        let stop_reason = self
            .stop_reason
            .as_deref()
            .or(result["stop_reason"].as_str());
        let reason = match stop_reason {
            Some("max_tokens") => StopReason::MaxTokens,
            Some("refusal") => StopReason::Refusal,
            _ => StopReason::EndTurn,
        };
        vec![
            Event::Usage(Usage {
                input: count("input_tokens"),
                output: count("output_tokens"),
                cache_read: count("cache_read_input_tokens"),
                cache_write: count("cache_creation_input_tokens"),
            }),
            Event::Stop { reason },
        ]
    }
}

/// A conversation Claude Code hasn't seen, as one prompt: the earlier turns, then the new message.
fn render(turns: &[Turn], prompt: &str) -> String {
    if turns.is_empty() {
        return prompt.to_owned();
    }
    let mut text = String::from(
        "This conversation started elsewhere. Here it is so far; continue it by answering the \
         last message.\n\n<conversation>\n",
    );
    for (role, content) in turns {
        let tag = match role {
            Role::User => "user",
            Role::Assistant => "assistant",
        };
        text.push_str(&format!("<{tag}>\n{content}\n</{tag}>\n"));
    }
    text.push_str("</conversation>\n\n");
    text.push_str(prompt);
    text
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn text(text: &str) -> Event {
        Event::Text { text: text.into() }
    }

    fn ok(parser: &mut Parser) -> Option<String> {
        match parser.result.take() {
            Some(Ok(reply)) => Some(reply),
            _ => None,
        }
    }

    #[test]
    fn streams_deltas_and_finishes() {
        let mut parser = Parser::default();
        let mut events = Vec::new();
        for line in [
            json!({"type": "system", "subtype": "init"}),
            json!({"type": "stream_event", "event": {"type": "message_start"}}),
            json!({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "thinking_delta", "thinking": "hm"}}}),
            json!({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": "Hel"}}}),
            json!({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": "lo"}}}),
            json!({"type": "stream_event", "event": {"type": "message_delta", "delta": {"stop_reason": "end_turn"}}}),
            json!({"type": "assistant", "message": {"content": [{"type": "thinking", "thinking": "hm"}, {"type": "text", "text": "Hello"}]}}),
            json!({"type": "result", "is_error": false, "usage": {"input_tokens": 3, "output_tokens": 2, "cache_read_input_tokens": 1}}),
        ] {
            events.extend(parser.feed(&line));
        }
        assert_eq!(
            events,
            [
                Event::Thinking {
                    thinking: "hm".into()
                },
                text("Hel"),
                text("lo"),
                Event::Usage(Usage {
                    input: 3,
                    output: 2,
                    cache_read: 1,
                    cache_write: 0
                }),
                Event::Stop {
                    reason: StopReason::EndTurn
                },
            ]
        );
        assert_eq!(ok(&mut parser).as_deref(), Some("Hello"));
    }

    #[test]
    fn sends_whole_messages_that_didnt_stream() {
        let mut parser = Parser::default();
        let message =
            json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "Hi"}]}});
        assert_eq!(parser.feed(&message), [text("Hi")]);
    }

    #[test]
    fn reports_errors_from_the_result() {
        let mut parser = Parser::default();
        let error = "Failed to authenticate. API Error: 401 OAuth access token is invalid.";
        let mut events = parser.feed(&json!({"type": "assistant", "error": "authentication_failed", "message": {"content": [{"type": "text", "text": error}]}}));
        events.extend(parser.feed(
            &json!({"type": "result", "is_error": true, "result": error, "api_error_status": 401}),
        ));
        assert!(events.is_empty());
        assert!(matches!(
            parser.result,
            Some(Err(Failure::Failed { ref message, retryable: false })) if message == error
        ));
    }

    #[test]
    fn writes_out_earlier_turns() {
        assert_eq!(render(&[], "hi"), "hi");
        let text = render(
            &[(Role::User, "a".into()), (Role::Assistant, "b".into())],
            "c",
        );
        assert!(
            text.ends_with(
                "<user>\na\n</user>\n<assistant>\nb\n</assistant>\n</conversation>\n\nc"
            )
        );
    }
}
