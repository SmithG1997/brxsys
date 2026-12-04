//! The skills the agent serves as a package (the skills API, see `brxsys-tool-api`), for every
//! agent on the system, its own runs included: it lists them through the system like any
//! package's, as `<package>/<name>`. They're for what the system itself offers and has no package
//! of its own to explain it, e.g. push notifications. Served with the frontmatter made from the
//! listing, and with the package's name where it's installed in place of `{{package}}`, so the
//! paths in them are right (e.g. `/pages/dev_agent/` through a dev tunnel). Skills aren't secret:
//! anyone may read them.
//!
//! These are not the agent's own skills in the shared folder (see `skills.rs`), which the user
//! can change.

use axum::{
    Json, Router,
    extract::Path,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use brxsys_tool_api::{SKILL_FILE, SKILLS_PATH, SkillSummary};

use crate::system;

struct Served {
    name: &'static str,
    description: &'static str,
    /// `SKILL.md` without its frontmatter.
    body: &'static str,
}

const SKILLS: &[Served] = &[Served {
    name: "notifications",
    description: "Sending a push notification to the user's phone or browser with the system's \
                  POST /api/notifications, by curl from a VM or a script: when to notify (the \
                  user asked to be told, a long job finished or failed, something needs their \
                  input) and when not, the title, body and url to send, the user to send to, and \
                  what the answers mean; the notification center; and a reminder recipe, a \
                  scheduled script that starts or writes to an agent chat session (with or without \
                  a reply) and notifies with a link to it. Use when asked to notify, ping, alert or \
                  remind the user, \"let me know when it's done\", or when a script should notify \
                  its user or write into a chat session.",
    body: include_str!("package_skills/notifications/SKILL.md"),
}];

pub fn router<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(SKILLS_PATH, get(list))
        .route("/ai/v1/skills/{name}/{*path}", get(file))
}

async fn list() -> Json<Vec<SkillSummary>> {
    Json(
        SKILLS
            .iter()
            .map(|skill| SkillSummary {
                name: skill.name.into(),
                description: skill.description.into(),
                pinned: false,
                files: Vec::new(),
            })
            .collect(),
    )
}

async fn file(Path((name, path)): Path<(String, String)>) -> Response {
    let Some(skill) = SKILLS.iter().find(|skill| skill.name == name) else {
        return (StatusCode::NOT_FOUND, "no such skill").into_response();
    };
    if path != SKILL_FILE {
        return (StatusCode::NOT_FOUND, "no such file").into_response();
    }
    let text = format!(
        "---\nname: {}\ndescription: {}\n---\n\n{}",
        skill.name,
        // A JSON string is a YAML one too, quoted the same way.
        serde_json::to_string(skill.description).unwrap_or_default(),
        skill.body,
    );
    (
        [(header::CONTENT_TYPE, "text/markdown; charset=utf-8")],
        text.replace("{{package}}", &system::package_name()),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skills;

    async fn served(name: &str, path: &str) -> (StatusCode, String) {
        let response = file(Path((name.into(), path.into()))).await;
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    #[tokio::test]
    async fn serves_the_skills_with_frontmatter_and_the_package_name() {
        for skill in SKILLS {
            let (status, text) = served(skill.name, SKILL_FILE).await;
            assert_eq!(status, StatusCode::OK);
            assert!(text.starts_with(&format!("---\nname: {}\ndescription: \"", skill.name)));
            assert!(!text.contains("{{package}}"), "{}", skill.name);
        }
        let (_, text) = served("notifications", SKILL_FILE).await;
        assert!(text.contains(&format!("/pages/{}/#<session id>", system::package_name())));
        for part in [
            "$BRX_URL/api/notifications",
            "\"user\":\"<username>\"",
            "BRX_USERNAME",
            "delivered: 0",
            "Settings → Notifications",
            "**429**",
            "**404**",
            "**400**",
            "notification center",
            "kept for 3 days",
            "/api/automations/sessions",
            "reply: false",
            "\"user\": $BRX_USER_ID",
            "--argjson user \"$BRX_USER_ID\"",
            "jq -r .url",
        ] {
            assert!(text.contains(part), "{part}");
        }
        assert_eq!(served("notifications", "nope.md").await.0, StatusCode::NOT_FOUND);
        assert_eq!(served("nope", SKILL_FILE).await.0, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn lists_skills_the_agent_takes() {
        let Json(list) = list().await;
        assert_eq!(list.len(), SKILLS.len());
        assert_eq!(list[0].name, "notifications");
        for skill in &list {
            assert_eq!(skills::check_summary(skill), Ok(()), "{}", skill.name);
        }
    }
}
