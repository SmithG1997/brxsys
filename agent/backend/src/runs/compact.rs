//! `/compact`: a run that replaces the conversation the model sees with a summary of it. The
//! session's model writes the summary from the conversation since the last one, written out as
//! text. It's stored as the user's message, marked (see [`MARKER`]), and from then on the model
//! gets the conversation from it on (see [`since_compaction`]). The messages before it stay, for
//! the page.
//!
//! A run that answers compacts the session by itself, too, when its context is nearly full (see
//! [`due`]): before each request to the model, between rounds of tool calls as well. Its summary is
//! marked with how full the context was ([`AUTO`]), and the run goes on from it. It keeps some
//! messages word for word after the summary ([`keep`]): the session's first one, and those the run
//! answers.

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
/// The field that marks a text block a compaction by itself kept word for word after its summary.
const KEPT: &str = "kept";
/// How much of a kept message's text stays, in characters: its start and its end.
const MAX_KEPT: usize = 20_000;
/// Start the kept messages' blocks, so the model knows what they are.
const FIRST_LABEL: &str = "[The conversation's first message, as it was:]";
const NEW_LABEL: &str = "[A message that came after the summarised conversation, as it was:]";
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
next, including the user's last request if it isn't done yet. The conversation's first message, \
and any message newer than this conversation, follow your summary word for word: don't repeat \
them.";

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

/// What a compaction by itself summarises, and what it keeps word for word after the summary: how
/// many of `messages` (the session's) it summarises, and the kept text blocks.
///
/// It keeps the session's first message, which may say what the whole session is for (an
/// automation step's brief, with the token it reports with, which a summary leaves out), and the
/// messages the run answers: those after its last reply that someone wrote (a user's, or a
/// package's in their name), not tool results. These aren't summarised. Only their text stays.
pub(super) fn keep(messages: &[Message]) -> (usize, Vec<Value>) {
    let new = messages
        .iter()
        .rev()
        .take_while(|message| {
            message.role == "user" && !is_compaction(message) && is_written(message)
        })
        .count();
    let split = messages.len() - new;
    let mut kept = Vec::new();
    // The first message is among the new ones only when nothing is summarised.
    if split > 0
        && let Some(first) = messages
            .first()
            .filter(|first| first.role == "user" && !is_compaction(first))
    {
        kept.extend(kept_block(FIRST_LABEL, first));
    }
    kept.extend(
        messages[split..]
            .iter()
            .filter_map(|message| kept_block(NEW_LABEL, message)),
    );
    (split, kept)
}

/// Whether someone wrote it: text, and no tool results.
fn is_written(message: &Message) -> bool {
    let blocks = message
        .content
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    blocks.iter().any(|block| block["type"] == "text")
        && !blocks.iter().any(|block| block["type"] == "tool_result")
}

/// The message's text as a kept block, after the label; nothing if it has no text.
fn kept_block(label: &str, message: &Message) -> Option<Value> {
    let text: Vec<_> = message
        .content
        .as_array()
        .into_iter()
        .flatten()
        .filter(|block| block["type"] == "text")
        .filter_map(|block| block["text"].as_str())
        .filter(|text| !text.trim().is_empty())
        .collect();
    if text.is_empty() {
        return None;
    }
    let text = clip_middle(&text.join("\n\n"), MAX_KEPT);
    Some(json!({ "type": "text", "text": format!("{label}\n\n{text}"), KEPT: true }))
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
    /// Writes and stores the summary of `messages`, the session's, followed by the `kept` blocks
    /// (see [`keep`]). Returns why it failed, if it did; nothing is stored then, and nothing when
    /// it's stopped.
    pub(super) async fn compact(
        &self,
        context: &Context,
        request: &Request,
        messages: &[Message],
        kept: Vec<Value>,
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
        let content = Value::Array([vec![block], kept].concat());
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

/// The text, or its start and its end when it's longer than `max` characters, saying how much was
/// left out between them.
fn clip_middle(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_owned();
    }
    let half = max / 2;
    let head: String = text.chars().take(half).collect();
    let tail: String = text.chars().skip(count - half).collect();
    format!(
        "{head}\n\n[… {} characters left out …]\n\n{tail}",
        count - 2 * half
    )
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
        assert_eq!(clip_middle("héllo", 5), "héllo");
        assert_eq!(
            clip_middle("héllo!", 4),
            "hé\n\n[… 2 characters left out …]\n\no!"
        );
    }

    #[test]
    fn keeps_the_first_message_and_the_unanswered_ones() {
        let text = |role, text: &str| message(role, json!([{ "type": "text", "text": text }]));
        let brief = text("user", "Step token: `abc`");
        let call = message(
            "assistant",
            json!([{ "type": "tool_use", "id": "t", "name": "x", "input": {} }]),
        );
        let results = message(
            "user",
            json!([{ "type": "tool_result", "tool_use_id": "t", "content": [] }]),
        );
        let first_kept = json!({
            "type": "text",
            "text": format!("{FIRST_LABEL}\n\nStep token: `abc`"),
            KEPT: true,
        });

        // In the middle of a run: everything is summarised, the brief kept.
        let messages = [brief.clone(), call.clone(), results.clone()];
        assert_eq!(keep(&messages), (3, vec![first_kept.clone()]));

        // Before a run: the new messages aren't summarised, but kept, after the brief.
        let watchdog = message(
            "user",
            json!([{ "type": "text", "text": "go on", "watchdog": "kanban" }]),
        );
        let messages = [
            brief.clone(),
            text("assistant", "done"),
            summary(),
            text("assistant", "more"),
            text("user", "third"),
            watchdog,
        ];
        let (split, kept) = keep(&messages);
        assert_eq!(split, 4);
        assert_eq!(
            kept,
            [
                first_kept,
                json!({ "type": "text", "text": format!("{NEW_LABEL}\n\nthird"), KEPT: true }),
                json!({ "type": "text", "text": format!("{NEW_LABEL}\n\ngo on"), KEPT: true }),
            ]
        );

        // Only new messages: nothing to summarise, and the first one is kept once.
        assert_eq!(keep(std::slice::from_ref(&brief)).0, 0);
        assert_eq!(keep(&[brief]).1.len(), 1);
        // Nothing new after a summary.
        assert_eq!(keep(&[summary()]), (1, vec![]));
    }
}
