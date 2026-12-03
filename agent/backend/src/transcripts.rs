//! The agent's tool for reading back another of the user's sessions, e.g. an earlier step of an
//! automation, to see why it failed. The model sees it as `sessions_read`.

use brxsys_tool_api::{ToolDefinition, ToolOutput};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;

use crate::{
    attachments,
    error::ApiError,
    images,
    sessions::{self, Message},
    user::User,
};

/// What the tools' names start with, as a package's name would.
pub const NAME: &str = "sessions";
/// What a transcript is cut to: the start and the end are kept, as the end says how it went.
const MAX_BYTES: usize = 80_000;
const HEAD_BYTES: usize = 8_000;
/// What one tool call's input or result is cut to.
const MAX_PART_CHARS: usize = 1_500;

pub fn definitions() -> Vec<ToolDefinition> {
    vec![ToolDefinition {
        name: "read".into(),
        description: "Read another of the user's sessions by its id: its messages as text, with \
                      tool calls and their results cut short. A long one keeps its start and \
                      its end."
            .into(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "id": { "type": "integer", "description": "The session's id." },
            },
            "required": ["id"],
            "additionalProperties": false,
        }),
        requires_approval: false,
    }]
}

#[derive(Deserialize)]
struct ReadInput {
    id: i64,
}

pub async fn call(db: &SqlitePool, user: i64, name: &str, input: Value) -> ToolOutput {
    if name != "read" {
        return ToolOutput::error(format!("there's no tool called {name}"));
    }
    let input: ReadInput = match serde_json::from_value(input) {
        Ok(input) => input,
        Err(err) => return ToolOutput::error(format!("invalid input: {err}")),
    };
    match sessions::transcript(db, User(user), input.id).await {
        Ok((title, messages)) => ToolOutput::text(render(input.id, &title, &messages)),
        Err(ApiError::NotFound) => {
            ToolOutput::error(format!("the user has no session {}", input.id))
        }
        Err(err) => ToolOutput::error(format!("couldn't read it: {err:?}")),
    }
}

/// The session as text: a heading per message, its text, and its tool calls and results short.
fn render(id: i64, title: &str, messages: &[Message]) -> String {
    let mut out = format!("# Session {id}: {title}\n");
    for message in messages {
        out.push_str(&format!("\n## {}\n", message.role));
        for block in message.content.as_array().into_iter().flatten() {
            let part = match block["type"].as_str() {
                Some("text") => block["text"].as_str().unwrap_or_default().to_owned(),
                Some("tool_use") => format!(
                    "[called {} with {}]",
                    block["name"].as_str().unwrap_or("?"),
                    cut(&block["input"].to_string())
                ),
                Some("image") => images::placeholder(block).unwrap_or_default(),
                Some("file") => attachments::line(block).unwrap_or_default(),
                Some("tool_result") => {
                    let text: Vec<String> = block["content"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|part| {
                            part["text"]
                                .as_str()
                                .map(str::to_owned)
                                .or_else(|| images::placeholder(part))
                        })
                        .collect();
                    let failed = if block["is_error"].as_bool() == Some(true) {
                        " (failed)"
                    } else {
                        ""
                    };
                    format!("[result{failed}: {}]", cut(&text.join("\n")))
                }
                // Thinking and what the agent adds for itself (notes) are left out.
                _ => continue,
            };
            out.push_str(&part);
            out.push('\n');
        }
    }
    shorten(out)
}

fn cut(text: &str) -> String {
    if text.chars().count() <= MAX_PART_CHARS {
        return text.to_owned();
    }
    let kept: String = text.chars().take(MAX_PART_CHARS).collect();
    format!("{kept}… [cut]")
}

/// Keeps the start and the end of a long transcript.
fn shorten(text: String) -> String {
    if text.len() <= MAX_BYTES {
        return text;
    }
    let head = text.floor_char_boundary(HEAD_BYTES);
    let tail = text.ceil_char_boundary(text.len() - (MAX_BYTES - HEAD_BYTES));
    format!(
        "{}\n\n[… {} bytes left out …]\n\n{}",
        &text[..head],
        tail - head,
        &text[tail..]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_text_calls_and_results() {
        let messages: Vec<Message> = serde_json::from_value(json!([
            { "id": 1, "role": "user", "created_at": "", "content": [
                { "type": "text", "text": "[note]", "approvals": "relaxed" },
                { "type": "text", "text": "Check it" },
            ]},
            { "id": 2, "role": "assistant", "created_at": "", "content": [
                { "type": "thinking", "thinking": "hmm" },
                { "type": "tool_use", "id": "t", "name": "shell", "input": { "command": "x".repeat(2000) } },
            ]},
            { "id": 3, "role": "user", "created_at": "", "content": [
                { "type": "tool_result", "tool_use_id": "t", "is_error": true,
                  "content": [{ "type": "text", "text": "boom" }] },
            ]},
        ]))
        .unwrap();
        let text = render(7, "Check", &messages);
        assert!(text.starts_with("# Session 7: Check\n\n## user\n"));
        assert!(text.contains("Check it\n"));
        assert!(!text.contains("hmm"));
        assert!(text.contains("[called shell with {\"command\":\"xxx"));
        assert!(text.contains("… [cut]]"));
        assert!(text.contains("[result (failed): boom]"));
    }

    #[test]
    fn names_images_by_their_file() {
        let messages: Vec<Message> = serde_json::from_value(json!([
            { "id": 1, "role": "user", "created_at": "", "content": [
                { "type": "tool_result", "tool_use_id": "t", "content": [
                    { "type": "text", "text": "shot" },
                    { "type": "image", "file_id": "abc", "media_type": "image/png", "width": 1, "height": 1 },
                ]},
            ]},
        ]))
        .unwrap();
        assert!(render(1, "t", &messages).contains("[result: shot\n[image: abc]]"));
    }

    #[test]
    fn keeps_the_start_and_the_end() {
        let long = format!("start{}end", "é".repeat(MAX_BYTES));
        let short = shorten(long);
        assert!(short.len() < MAX_BYTES + 100);
        assert!(short.starts_with("start") && short.ends_with("end"));
        assert!(short.contains("bytes left out"));
    }
}
