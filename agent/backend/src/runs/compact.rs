//! `/compact`: a run that replaces the conversation the model sees with a summary of it. The
//! session's model writes the summary from the conversation since the last one, written out as
//! text. It's stored as the user's message, marked (see [`MARKER`]), and from then on the model
//! gets the conversation from it on (see [`since_compaction`]). The messages before it stay, for
//! the page.
//!
//! A run that answers compacts the session by itself, too, when its context is nearly full (see
//! [`due`]): before each request to the model, between rounds of tool calls as well. Its summary is
//! marked with how full the context was ([`AUTO`]), and the run goes on from it.

use brxsys_provider_api::{ContentBlock, Event, Message as ProviderMessage, MessagesRequest, Role};
use futures_util::StreamExt;
use serde_json::{Value, json};

use super::{Context, Request, Run};
use crate::{
    providers::Providers,
    sessions::{ContextChange, Message},
};

/// The field that marks a text block as a compaction's summary.
pub const MARKER: &str = "compaction";
/// The field that marks a summary as written by itself, with how full the context was, in percent.
const AUTO: &str = "auto";
/// How full the context may get, in percent of the model's window, before a run compacts it.
const AUTO_PERCENT: u64 = 80;
/// The window assumed for a model whose provider doesn't say: smaller than the current models',
/// so it compacts too early rather than too late.
const DEFAULT_WINDOW: u64 = 128_000;
/// How much of a tool call's input, and of its result, the summary is written from, in characters.
const MAX_INPUT: usize = 2_000;
const MAX_RESULT: usize = 2_000;

const PROMPT: &str = "You write the summary that replaces a conversation between a user and the \
brxsys agent, an assistant that works on the user's self-hosted system with tools. The agent goes \
on from your summary alone: the conversation is gone from its view. Write what it needs to go on \
as if nothing was lost: what the user wants and asked for, in their words where it matters; what \
was done and found, with the exact names, paths, commands, URLs, ids and versions; decisions and \
why; the user's preferences and corrections; what's in progress, what's left, and open questions. \
Leave out what no longer matters, such as dead ends that taught nothing. Never write out secrets \
such as passwords, tokens or keys. Answer with only the summary, in Markdown.";

/// Starts the stored summary, so the model knows what it is.
const HEADER: &str = "[This conversation was compacted. A summary of what came before, which \
you no longer see:]";
/// The same for a summary written by itself, in the middle of the work.
const AUTO_HEADER: &str = "[This conversation was compacted automatically, as the context was \
getting full. A summary of what came before, which you no longer see. Go on from where it \
stopped:]";
/// What a summary written by itself adds to the task.
const AUTO_TASK: &str = "The conversation is cut off in the middle of the agent's work, which goes \
on from your summary at once. End the summary with what the agent was doing and what it does \
next, including the user's last request if it isn't done yet.";

/// Why a run compacts the session.
#[derive(Clone, Copy)]
pub(super) enum Trigger<'a> {
    /// `/compact`, with the user's instructions for the summary, if any.
    Command { instructions: Option<&'a str> },
    /// By itself: the context was this full, in percent.
    Auto { percent: u64 },
}

/// Whether the context is full enough that a run compacts it before its next request: how full,
/// in percent, if so. `used` is unknown until a reply says what it took, and after a compaction.
pub(super) fn due(used: Option<u64>, window: Option<u64>) -> Option<u64> {
    let used = u128::from(used?);
    let window = u128::from(window.unwrap_or(DEFAULT_WINDOW).max(1));
    let percent = used * 100 / window;
    (percent >= u128::from(AUTO_PERCENT)).then(|| u64::try_from(percent).unwrap_or(u64::MAX))
}

/// The conversation from the last compaction's summary on: what the model gets.
pub fn since_compaction(messages: &[Message]) -> &[Message] {
    let start = messages.iter().rposition(is_compaction).unwrap_or(0);
    &messages[start..]
}

/// Whether there's anything to compact: something said since the last summary.
pub fn has_news(messages: &[Message]) -> bool {
    since_compaction(messages)
        .iter()
        .any(|message| !is_compaction(message))
}

fn is_compaction(message: &Message) -> bool {
    message.content.as_array().is_some_and(|blocks| {
        blocks
            .iter()
            .any(|block| block.get(MARKER).and_then(Value::as_bool) == Some(true))
    })
}

impl Run {
    /// Writes and stores the summary of `messages`, the session's. Returns why it failed, if it
    /// did; nothing is stored then, and nothing when it's stopped.
    pub(super) async fn compact(
        &self,
        context: &Context,
        request: &Request,
        messages: &[Message],
        trigger: Trigger<'_>,
    ) -> Option<String> {
        let transcript = transcript(since_compaction(messages));
        if transcript.is_empty() {
            return Some("there's nothing to compact yet".into());
        }
        let mut task = format!("The conversation:\n\n{transcript}");
        match trigger {
            Trigger::Command {
                instructions: Some(instructions),
            } => task.push_str(&format!(
                "\n\nThe user's instructions for this summary: {instructions}"
            )),
            Trigger::Command { instructions: None } => {}
            Trigger::Auto { .. } => task.push_str(&format!("\n\n{AUTO_TASK}")),
        }
        let body = MessagesRequest {
            model: request.model.clone(),
            effort: request.effort,
            system: Some(PROMPT.into()),
            messages: vec![ProviderMessage {
                role: Role::User,
                content: vec![ContentBlock::Text { text: task }],
            }],
            tools: Vec::new(),
            // A one-off: nothing for the provider to continue.
            session: None,
        };
        let summary = tokio::select! {
            summary = summarize(&context.providers, &request.provider, &body) => summary,
            // Dropping the answer closes the connection, which stops the provider.
            () = self.stopped() => return None,
        };
        let summary = match summary {
            Ok(summary) if !summary.trim().is_empty() => summary,
            Ok(_) => return Some("the model wrote an empty summary".into()),
            Err(error) => return Some(error),
        };
        let header = match trigger {
            Trigger::Command { .. } => HEADER,
            Trigger::Auto { .. } => AUTO_HEADER,
        };
        let mut block = json!({
            "type": "text",
            "text": format!("{header}\n\n{}", summary.trim()),
            MARKER: true,
        });
        if let Trigger::Auto { percent } = trigger {
            block[AUTO] = json!(percent);
        }
        let content = json!([block]);
        // The model sees the summary instead of what it had: what was measured is out of date.
        let cleared = ContextChange::Cleared;
        self.store_content(&context.db, request.session, "user", &content, cleared)
            .await
            .err()
    }
}

/// The provider's answer's text, whole.
async fn summarize(
    providers: &Providers,
    provider: &str,
    request: &MessagesRequest,
) -> Result<String, String> {
    let failed = |message: String| format!("the summary failed: {message}");
    let answer = providers.answer(provider, request).await.map_err(failed)?;
    let mut answer = std::pin::pin!(answer);
    let mut summary = String::new();
    while let Some(event) = answer.next().await {
        match event {
            Event::Text { text } => summary.push_str(&text),
            Event::Error { message, .. } => return Err(failed(message)),
            Event::Stop { .. } => break,
            _ => {}
        }
    }
    Ok(summary)
}

/// The conversation as text: who said what, and the tool calls with their results, clipped.
/// Reasoning is left out.
fn transcript(messages: &[Message]) -> String {
    let mut parts = Vec::new();
    for message in messages {
        let assistant = message.role == "assistant";
        for block in message.content.as_array().into_iter().flatten() {
            let part = match block["type"].as_str() {
                Some("text") => {
                    let text = block["text"].as_str().unwrap_or_default().trim();
                    if text.is_empty() {
                        continue;
                    }
                    if block.get(MARKER).is_some() {
                        text.to_owned()
                    } else if assistant {
                        format!("Agent: {text}")
                    } else {
                        format!("User: {text}")
                    }
                }
                Some("tool_use") => format!(
                    "Agent called {}: {}",
                    block["name"].as_str().unwrap_or("a tool"),
                    clip(&block["input"].to_string(), MAX_INPUT)
                ),
                Some("tool_result") => {
                    let text: Vec<_> = block["content"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|block| block["text"].as_str())
                        .collect();
                    let label = if block["is_error"].as_bool() == Some(true) {
                        "Error"
                    } else {
                        "Result"
                    };
                    format!("{label}: {}", clip(&text.join("\n"), MAX_RESULT))
                }
                _ => continue,
            };
            parts.push(part);
        }
    }
    parts.join("\n\n")
}

/// The start of the text, at most `max` characters, saying how much was left out.
fn clip(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => {
            let left = text[end..].chars().count();
            format!("{}… [{left} more characters]", &text[..end])
        }
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(role: &str, content: Value) -> Message {
        serde_json::from_value(
            json!({ "id": 0, "role": role, "content": content, "created_at": "" }),
        )
        .unwrap()
    }

    fn summary() -> Message {
        message(
            "user",
            json!([{ "type": "text", "text": "[summary] S", MARKER: true }]),
        )
    }

    #[test]
    fn starts_at_the_last_summary() {
        let hi = message("user", json!([{ "type": "text", "text": "hi" }]));
        let reply = message("assistant", json!([{ "type": "text", "text": "hello" }]));
        assert_eq!(since_compaction(&[hi.clone(), reply.clone()]).len(), 2);
        let messages = [hi.clone(), reply.clone(), summary(), hi.clone()];
        let since = since_compaction(&messages);
        assert_eq!(since.len(), 2);
        assert!(is_compaction(&since[0]));
        assert!(has_news(&messages));
        assert!(!has_news(&[hi, reply, summary()]));
        assert!(!has_news(&[]));
    }

    #[test]
    fn writes_out_the_conversation() {
        let long = "x".repeat(MAX_RESULT + 5);
        let messages = [
            summary(),
            message("user", json!([{ "type": "text", "text": "list it" }])),
            message(
                "assistant",
                json!([
                    { "type": "thinking", "thinking": "hidden" },
                    { "type": "text", "text": "Listing." },
                    { "type": "tool_use", "id": "t", "name": "shared_list", "input": { "path": "/shared" } },
                ]),
            ),
            message(
                "user",
                json!([{ "type": "tool_result", "tool_use_id": "t", "content": [{ "type": "text", "text": long }], "is_error": true }]),
            ),
        ];
        let text = transcript(&messages);
        assert!(text.starts_with("[summary] S\n\nUser: list it\n\nAgent: Listing.\n\n"));
        assert!(text.contains(r#"Agent called shared_list: {"path":"/shared"}"#));
        assert!(text.ends_with("… [5 more characters]"));
        assert!(text.contains("Error: xxx"));
        assert!(!text.contains("hidden"));
    }

    #[test]
    fn is_due_from_80_percent() {
        assert_eq!(due(None, Some(1000)), None, "nothing known");
        assert_eq!(due(Some(799), Some(1000)), None);
        assert_eq!(due(Some(800), Some(1000)), Some(80));
        assert_eq!(due(Some(1500), Some(1000)), Some(150));
        // Without a window, the default one.
        assert_eq!(due(Some(100_000), None), None);
        assert_eq!(due(Some(102_400), None), Some(80));
        assert_eq!(due(Some(u64::MAX), Some(1)), Some(u64::MAX), "no overflow");
    }

    #[test]
    fn clips_on_characters() {
        assert_eq!(clip("héllo", 10), "héllo");
        assert_eq!(clip("héllo", 2), "hé… [3 more characters]");
    }
}
