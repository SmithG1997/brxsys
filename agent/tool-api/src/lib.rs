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
//!
//! A tool's output is text, and images ([`Content::Image`], shaped like MCP's `ImageContent`): PNG,
//! JPEG, GIF or WebP ([`IMAGE_TYPES`]). The agent scales big images down, takes a few per call
//! and turns them into text for models that can't see images. An agent that doesn't know images
//! reads them as [`Content::Unknown`] and skips them.
//!
//! **Skills, version 1.** A package with the label [`SKILLS_LABEL`] set to [`VERSION`] gives the
//! agent skills: written-down ways of doing kinds of tasks, in the Agent Skills format (a
//! `SKILL.md` with `name` and `description` frontmatter, and any files it points to).
//! - `GET` [`SKILLS_PATH`] returns them, as [`SkillSummary`]s.
//! - `GET` [`SKILLS_PATH`]`/<name>/<path>` returns one of a skill's files as text, `SKILL.md` or
//!   one of its `files`.
//!
//! The model sees them as `<package>/<name>`, finds them with its skill search and reads them, but
//! can't change them. Names are like the agent's own skills': lowercase letters, digits and single
//! hyphens, at most 64.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const LABEL: &str = "brxsys.ai-tools";
pub const VERSION: &str = "1";
pub const TOOLS_PATH: &str = "/ai/v1/tools";
pub const SKILLS_LABEL: &str = "brxsys.ai-skills";
pub const SKILLS_PATH: &str = "/ai/v1/skills";
pub const SKILL_FILE: &str = "SKILL.md";
/// The media types of the images a tool may return.
pub const IMAGE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SkillSummary {
    pub name: String,
    /// What it's for and when to use it, as in its frontmatter: searches match against it.
    pub description: String,
    /// Whether its name and description are in every prompt of the agent, so the model always
    /// knows it. For what applies to most tasks: it costs every run.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// Its other files, by path, e.g. `reference/api.md`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
}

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
    /// An image, as MCP has it: `{"type": "image", "mimeType": "image/png", "data": "<base64>"}`.
    /// One of [`IMAGE_TYPES`]. Missing fields read as empty, so that one broken image is
    /// left out with a note rather than failing the whole output.
    Image {
        #[serde(rename = "mimeType", default)]
        mime_type: String,
        /// The image file's bytes, base64-encoded (standard alphabet, with padding).
        #[serde(default)]
        data: String,
    },
    /// A kind from a newer version of the API.
    #[serde(other)]
    Unknown,
}

impl Content {
    /// An image from its file's bytes.
    pub fn image(mime_type: impl Into<String>, data: impl Into<String>) -> Self {
        Self::Image {
            mime_type: mime_type.into(),
            data: data.into(),
        }
    }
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
            serde_json::from_value(json!({"content": [{"type": "audio"}]})).unwrap();
        assert_eq!(output.content, [Content::Unknown]);
    }

    #[test]
    fn reads_and_writes_images_as_mcp_does() {
        let wire = json!({"content": [
            {"type": "text", "text": "a screenshot"},
            {"type": "image", "mimeType": "image/png", "data": "iVBORw0KGgo="},
        ]});
        let output: ToolOutput = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(
            output.content[1],
            Content::image("image/png", "iVBORw0KGgo=")
        );
        assert_eq!(serde_json::to_value(&output).unwrap(), wire);
        // A broken one still reads, for the agent to leave out with a note.
        let broken: ToolOutput = serde_json::from_value(
            json!({"content": [{"type": "image", "mimeType": "image/png"}]}),
        )
        .unwrap();
        assert_eq!(broken.content, [Content::image("image/png", "")]);
    }
}
