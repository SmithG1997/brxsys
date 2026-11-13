//! `GET /ai/v1/models`: what a provider can use now.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ModelList {
    /// The provider's name for people, e.g. "Claude Code".
    pub name: String,
    pub models: Vec<Model>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Model {
    /// What the provider is asked for, e.g. `claude-opus-5-5`.
    pub id: String,
    /// For people, e.g. "Claude Opus 5.5".
    pub name: String,
    /// The effort levels the model takes, lowest first; empty when it has none.
    #[serde(default)]
    pub efforts: Vec<Effort>,
    /// The level used when none is chosen; one of `efforts`.
    #[serde(default)]
    pub default_effort: Option<Effort>,
    /// A small model: quicker and cheaper, for simple jobs on the side, such as picking from a
    /// list. A provider marks at most one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub small: bool,
    /// How many tokens the model's context holds: the prompt (system prompt, tools and messages)
    /// and the reply together. `None` when the provider doesn't say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
}

/// How hard a model works on an answer: more effort, deeper thinking and more tokens. Providers
/// map it onto what their models take.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
    Medium,
    High,
    Xhigh,
    Max,
    /// A level from a newer version of the API; callers skip it.
    #[serde(other)]
    Unknown,
}

impl Effort {
    pub const ALL: [Self; 5] = [Self::Low, Self::Medium, Self::High, Self::Xhigh, Self::Max];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Xhigh => "xhigh",
            Self::Max => "max",
            Self::Unknown => "unknown",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|effort| effort.as_str() == value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_model_list() {
        let list: ModelList = serde_json::from_str(
            r#"{"name": "P", "models": [
                {"id": "a", "name": "A", "efforts": ["low", "ultra", "max"], "default_effort": "max",
                 "context_window": 200000},
                {"id": "b", "name": "B"}
            ]}"#,
        )
        .unwrap();
        assert_eq!(
            list.models[0].efforts,
            [Effort::Low, Effort::Unknown, Effort::Max]
        );
        assert_eq!(list.models[0].default_effort, Some(Effort::Max));
        assert!(list.models[1].efforts.is_empty());
        assert_eq!(list.models[0].context_window, Some(200_000));
        assert_eq!(list.models[1].context_window, None);
        let written = serde_json::to_value(&list.models[1]).unwrap();
        assert!(written.get("context_window").is_none(), "{written}");
        assert_eq!(Effort::parse("xhigh"), Some(Effort::Xhigh));
        assert_eq!(Effort::parse("unknown"), None);
    }
}
