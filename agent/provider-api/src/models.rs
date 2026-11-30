//! `GET /ai/v1/models`: what a provider can use now.

use serde::{Deserialize, Deserializer, Serialize};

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
    /// and the reply together. `None` when the provider doesn't say, or says something that isn't a
    /// token count: an odd value mustn't make the provider's whole list unreadable.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_count"
    )]
    pub context_window: Option<u64>,
    /// One short sentence on what the model is good for, for a model choosing between models,
    /// e.g. "Strongest; slow and costly. For hard reasoning, design and tricky bugs." `None` when
    /// the provider doesn't say, or sends an empty or odd value.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_hint"
    )]
    pub hint: Option<String>,
    /// Whether the model can see images (since 1.1). Callers send
    /// [`Image`](crate::ContentBlock::Image) blocks only to models that can, and describe the
    /// images in text for the others. Anything
    /// but `true` reads as `false`.
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "lenient_flag"
    )]
    pub vision: bool,
}

/// A count, or `None` for anything else (a string, a negative or fractional number, null).
fn lenient_count<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u64>, D::Error> {
    Ok(serde_json::Value::deserialize(deserializer)?.as_u64())
}

/// `true`, or `false` for anything else (a string, a number, null).
fn lenient_flag<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    Ok(serde_json::Value::deserialize(deserializer)?.as_bool() == Some(true))
}

/// A text with something in it, trimmed, or `None` for anything else (an empty or blank string, a
/// number, null).
fn lenient_hint<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    Ok(serde_json::Value::deserialize(deserializer)?
        .as_str()
        .map(str::trim)
        .filter(|hint| !hint.is_empty())
        .map(str::to_owned))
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

        let odd: ModelList = serde_json::from_str(
            r#"{"name": "P", "models": [
                {"id": "a", "name": "A", "context_window": "200k"},
                {"id": "b", "name": "B", "context_window": -1},
                {"id": "c", "name": "C", "context_window": 1.5},
                {"id": "d", "name": "D", "context_window": null}
            ]}"#,
        )
        .unwrap();
        assert!(odd.models.iter().all(|model| model.context_window.is_none()));
        assert_eq!(Effort::parse("unknown"), None);
    }

    #[test]
    fn reads_hints_and_lists_without_them() {
        let list: ModelList = serde_json::from_str(
            r#"{"name": "P", "models": [
                {"id": "a", "name": "A", "hint": " Strongest; slow and costly. "},
                {"id": "b", "name": "B", "small": true},
                {"id": "c", "name": "C", "hint": ""},
                {"id": "d", "name": "D", "hint": 3},
                {"id": "e", "name": "E", "hint": null}
            ]}"#,
        )
        .unwrap();
        let hints: Vec<_> = list.models.iter().map(|m| m.hint.as_deref()).collect();
        assert_eq!(hints, [Some("Strongest; slow and costly."), None, None, None, None]);
        assert!(list.models[1].small);
        assert!(list.models.iter().all(|model| !model.vision));

        let written = serde_json::to_value(&list.models[0]).unwrap();
        assert_eq!(written["hint"], "Strongest; slow and costly.");
        let written = serde_json::to_value(&list.models[1]).unwrap();
        assert!(written.get("hint").is_none(), "{written}");
    }

    #[test]
    fn reads_and_writes_vision() {
        let list: ModelList = serde_json::from_str(
            r#"{"name": "P", "models": [
                {"id": "a", "name": "A", "vision": true}, {"id": "b", "name": "B"},
                {"id": "c", "name": "C", "vision": "yes"}, {"id": "d", "name": "D", "vision": null}
            ]}"#,
        )
        .unwrap();
        let vision: Vec<_> = list.models.iter().map(|m| m.vision).collect();
        assert_eq!(vision, [true, false, false, false]);
        assert_eq!(serde_json::to_value(&list.models[0]).unwrap()["vision"], true);
        let written = serde_json::to_value(&list.models[1]).unwrap();
        assert!(written.get("vision").is_none(), "{written}");
    }
}
