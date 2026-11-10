//! The brxsys tool API: how packages give the agent tools. It's the agent's interface; tool
//! packages depend on this crate and implement it. A tool package is a package (or a dev tunnel)
//! with the label [`LABEL`] set to the API version it speaks, [`VERSION`]. It's called through the
//! system's proxy with the agent's package token, at `/pkg/<package>/` followed by the paths below.
//!
//! Version 1:
//! - `GET` [`TOOLS_PATH`] returns its tools, as [`ToolDefinition`]s.
//! - `POST` [`TOOLS_PATH`]`/<name>` runs one: a [`ToolCall`] in, a [`ToolOutput`] out. A call that
//!   fails answers an HTTP error with `{ "error": "..." }` instead, which the model gets as the
//!   tool's error.
//!
//! The model sees a package's tools as `<package>_<name>`, so names are short and plain:
//! lowercase letters, digits and `_`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const LABEL: &str = "brxsys.ai-tools";
pub const VERSION: &str = "1";
pub const TOOLS_PATH: &str = "/ai/v1/tools";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ToolDefinition {
    pub name: String,
    /// What it does and when to use it, for the model.
    pub description: String,
    /// JSON Schema of its input, an object.
    pub input_schema: Value,
    /// Whether the user has to approve each call before it runs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub requires_approval: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ToolCall {
    /// As the tool's `input_schema` describes; the model wrote it, so it's checked.
    pub input: Value,
    /// The caller's id for the conversation, opaque. A package may keep state per session (e.g.
    /// open shells), next to the calling package (`X-Brxsys-Source-Pkg`).
    pub session: String,
    /// The system's id of the user the conversation is with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<i64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ToolOutput {
    pub content: Vec<Content>,
    /// Whether it failed; the content says why.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_error: bool,
}

impl ToolOutput {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            content: vec![Content::Text { text: text.into() }],
            is_error: false,
        }
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self {
            is_error: true,
            ..Self::text(text)
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Content {
    Text {
        text: String,
    },
    /// A kind from a newer version of the API.
    #[serde(other)]
    Unknown,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_and_writes_the_wire_format() {
        let tool: ToolDefinition = serde_json::from_value(json!({
            "name": "shell", "description": "d", "input_schema": {"type": "object"},
        }))
        .unwrap();
        assert!(!tool.requires_approval);
        assert_eq!(
            serde_json::to_value(ToolOutput::error("no")).unwrap(),
            json!({"content": [{"type": "text", "text": "no"}], "is_error": true})
        );
        let output: ToolOutput =
            serde_json::from_value(json!({"content": [{"type": "image"}]})).unwrap();
        assert_eq!(output.content, [Content::Unknown]);
    }
}
