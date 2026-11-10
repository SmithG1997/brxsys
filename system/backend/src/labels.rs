//! Labels: a string map in a package's manifest, like Docker labels, e.g.
//! `"brxsys.ai-provider": "1"`. They mean nothing to the system; packages use them to find each
//! other through `GET /api/packages?label=...` and `GET /api/tunnels?label=...`.

use std::collections::BTreeMap;

use axum::extract::{FromRequestParts, Query};
use axum::http::request::Parts;

use crate::error::ApiError;

pub type Labels = BTreeMap<String, String>;

const MAX_LABELS: usize = 64;
const MAX_KEY: usize = 128;
const MAX_VALUE: usize = 1024;

pub fn validate(labels: &Labels) -> Result<(), String> {
    if labels.len() > MAX_LABELS {
        return Err(format!("too many labels: at most {MAX_LABELS}"));
    }
    for (key, value) in labels {
        if !is_valid_key(key) {
            return Err(format!(
                "invalid label {key:?}: use 1-{MAX_KEY} lowercase letters, digits, '.', '-', '_' or '/'"
            ));
        }
        if value.len() > MAX_VALUE || value.chars().any(char::is_control) {
            return Err(format!(
                "invalid value for label {key:?}: must be at most {MAX_VALUE} bytes, without control characters"
            ));
        }
    }
    Ok(())
}

/// Keys never contain `=`, so a filter's `<key>=<value>` splits unambiguously.
fn is_valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= MAX_KEY
        && key.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"._-/".contains(&byte)
        })
}

/// One `label` query parameter: `<key>` (has the label) or `<key>=<value>` (has it with that value).
#[derive(Debug, PartialEq)]
struct Filter {
    key: String,
    value: Option<String>,
}

impl Filter {
    fn parse(filter: &str) -> Result<Self, String> {
        let (key, value) = match filter.split_once('=') {
            Some((key, value)) => (key, Some(value.to_owned())),
            None => (filter, None),
        };
        if !is_valid_key(key) {
            return Err(format!("invalid label filter {filter:?}"));
        }
        Ok(Self {
            key: key.to_owned(),
            value,
        })
    }

    fn matches(&self, labels: &Labels) -> bool {
        match (labels.get(&self.key), &self.value) {
            (Some(actual), Some(wanted)) => actual == wanted,
            (found, None) => found.is_some(),
            (None, Some(_)) => false,
        }
    }
}

/// The `label` query parameters of a list request; repeatable, and all must match. Other
/// parameters are left to the handler.
pub struct LabelQuery(Vec<Filter>);

impl LabelQuery {
    pub fn matches(&self, labels: &Labels) -> bool {
        self.0.iter().all(|filter| filter.matches(labels))
    }
}

impl<S: Send + Sync> FromRequestParts<S> for LabelQuery {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        let Query(params) = Query::<Vec<(String, String)>>::from_request_parts(parts, state)
            .await
            .map_err(|err| ApiError::BadRequest(err.body_text()))?;
        params
            .iter()
            .filter(|(name, _)| name == "label")
            .map(|(_, filter)| Filter::parse(filter))
            .collect::<Result<_, _>>()
            .map(Self)
            .map_err(ApiError::BadRequest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(pairs: &[(&str, &str)]) -> Labels {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    }

    #[test]
    fn validation() {
        assert!(validate(&labels(&[("brxsys.ai-provider", "1"), ("a/b_c", "")])).is_ok());
        for key in ["", "Upper", "a=b", "a b", &"a".repeat(MAX_KEY + 1)] {
            assert!(validate(&labels(&[(key, "1")])).is_err(), "{key:?}");
        }
        assert!(validate(&labels(&[("a", "line\nbreak")])).is_err());
        assert!(validate(&labels(&[("a", &"x".repeat(MAX_VALUE + 1))])).is_err());
    }

    #[test]
    fn filters() {
        let query = |filters: &[&str]| {
            LabelQuery(
                filters
                    .iter()
                    .map(|filter| Filter::parse(filter).unwrap())
                    .collect(),
            )
        };
        let provider = labels(&[("brxsys.ai-provider", "1"), ("empty", "")]);

        assert!(query(&[]).matches(&provider));
        assert!(query(&["brxsys.ai-provider"]).matches(&provider));
        assert!(query(&["brxsys.ai-provider=1"]).matches(&provider));
        assert!(!query(&["brxsys.ai-provider=2"]).matches(&provider));
        assert!(query(&["empty="]).matches(&provider));
        assert!(query(&["empty"]).matches(&provider));
        assert!(!query(&["brxsys.ai-provider", "other"]).matches(&provider));
        assert!(!query(&["other"]).matches(&Labels::new()));

        // Only the first `=` splits, so values may contain one.
        assert_eq!(
            Filter::parse("a=b=c").unwrap(),
            Filter {
                key: "a".into(),
                value: Some("b=c".into())
            }
        );
        assert!(Filter::parse("").is_err());
        assert!(Filter::parse("=1").is_err());
    }
}
