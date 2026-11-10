//! `POST /ai/v1/messages`: a conversation in, the reply out as events.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Effort;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MessagesRequest {
    /// One of the provider's models.
    pub model: String,
    /// One of the model's levels; its default when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    /// The whole conversation, oldest first, ending with the user's message: providers keep no
    /// state they need (see `session`).
    pub messages: Vec<Message>,
    /// Tools the model may call. None yet: a provider refuses a request that has some.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<Tool>,
    /// The caller's id for this conversation. A provider may use it to continue where the last
    /// request left off, but must answer the same without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Message {
    pub role: Role,
    pub content: Vec<ContentBlock>,
}

impl Message {
    /// The text blocks, joined by blank lines.
    pub fn text(&self) -> String {
        self.content
            .iter()
            .filter_map(|block| match block {
                ContentBlock::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

/// A piece of a message, shaped like Anthropic's: `{"type": "text", "text": "..."}`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentBlock {
    Text {
        text: String,
    },
    /// The model's reasoning before a reply, as the provider shows it (it may be a summary, or
    /// empty). Passed back with the reply it belongs to; providers may ignore it.
    Thinking {
        thinking: String,
    },
    /// A kind from a newer version of the API.
    #[serde(other)]
    Unknown,
}

/// A tool the model may call. Not used yet.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Tool {
    pub name: String,
    pub description: String,
    /// JSON Schema of the tool's input.
    pub input_schema: Value,
}

/// One server-sent event of an answer; the SSE event name is its `type`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// More of the reply's text.
    Text { text: String },
    /// More of the reasoning.
    Thinking { thinking: String },
    /// Tokens the answer took, sent once before `stop`.
    Usage(Usage),
    /// The answer is complete; the last event.
    Stop { reason: StopReason },
    /// The answer failed; the last event. What came before it may be kept.
    Error {
        message: String,
        /// Whether trying again may work (e.g. an overload), unlike a revoked sign-in.
        retryable: bool,
    },
    /// A kind from a newer version of the API.
    #[serde(other)]
    Unknown,
}

impl Event {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Text { .. } => "text",
            Self::Thinking { .. } => "thinking",
            Self::Usage(_) => "usage",
            Self::Stop { .. } => "stop",
            Self::Error { .. } => "error",
            Self::Unknown => "unknown",
        }
    }

    /// Whether nothing comes after it.
    pub fn is_last(&self) -> bool {
        matches!(self, Self::Stop { .. } | Self::Error { .. })
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    #[serde(default)]
    pub cache_read: u64,
    #[serde(default)]
    pub cache_write: u64,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    EndTurn,
    MaxTokens,
    Refusal,
    #[serde(other)]
    Unknown,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_and_writes_the_wire_format() {
        let request: MessagesRequest = serde_json::from_value(json!({
            "model": "m",
            "effort": "high",
            "messages": [{"role": "user", "content": [
                {"type": "text", "text": "a"}, {"type": "image", "source": {}}, {"type": "text", "text": "b"}
            ]}],
        }))
        .unwrap();
        assert_eq!(request.effort, Some(Effort::High));
        assert_eq!(request.messages[0].content[1], ContentBlock::Unknown);
        assert_eq!(request.messages[0].text(), "a\n\nb");
        assert!(request.tools.is_empty() && request.session.is_none());

        let event = Event::Stop {
            reason: StopReason::EndTurn,
        };
        assert_eq!(
            serde_json::to_value(&event).unwrap(),
            json!({"type": "stop", "reason": "end_turn"})
        );
        let usage: Event =
            serde_json::from_value(json!({"type": "usage", "input": 1, "output": 2})).unwrap();
        assert_eq!(
            usage,
            Event::Usage(Usage {
                input: 1,
                output: 2,
                cache_read: 0,
                cache_write: 0
            })
        );
        let later: Event = serde_json::from_value(json!({"type": "tool_use", "id": "x"})).unwrap();
        assert_eq!(later, Event::Unknown);
    }
}
