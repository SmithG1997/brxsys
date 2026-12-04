//! The package's skills for the agent (the skills API, see `brxsys-tool-api`): how to write,
//! test and schedule a script. They're served with the frontmatter made from the listing, and
//! with the package's name where it's installed in place of `{{package}}`, so the API paths in
//! them are right (e.g. `/pkg/dev_scripts/api/...` through a dev tunnel). The package has no tools:
//! the skill has the agent call its HTTP API. Skills aren't secret: anyone may read them.

use axum::{
    Json, Router,
    extract::Path,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use brxsys_tool_api::{SKILL_FILE, SKILLS_PATH, SkillSummary};

use crate::system;

struct Shipped {
    name: &'static str,
    description: &'static str,
    /// `SKILL.md` without its frontmatter.
    body: &'static str,
}

const SKILLS: &[Shipped] = &[Shipped {
    name: "scripts",
    description: "Writing, testing, running and scheduling scripts: small programs (Python, \
                  shell, anything in a Docker image) in /shared/scripts/<name>/ with a \
                  script.yml, run in a container of their own through the scripts package's \
                  HTTP API (brx_request or curl), by hand or on a cron schedule (every hour, \
                  every day at 9, ...). The API's calls for runs, their output and schedules, the \
                  script.yml fields, image or build, parameters, the env for calling brxsys \
                  packages as the user, the shared folder, exit codes, output and limits, and \
                  reminders that write into an agent chat session and notify. Use when asked to \
                  write, run or schedule a script, a cron job, a reminder or a recurring or \
                  automated task.",
    body: include_str!("skills/scripts/SKILL.md"),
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
        text.replace("{{package}}", &package()),
    )
        .into_response()
}

/// Its name where it's installed.
fn package() -> String {
    system::non_empty("BRXSYS_PKG_NAME").unwrap_or_else(|| "scripts".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn served(name: &str, path: &str) -> (StatusCode, String) {
        let response = file(Path((name.into(), path.into()))).await;
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    #[tokio::test]
    async fn serves_the_skill_with_frontmatter_and_the_package_name() {
        for skill in SKILLS {
            assert!(skill.description.chars().count() <= 1024, "{}", skill.name);
            let (status, text) = served(skill.name, SKILL_FILE).await;
            assert_eq!(status, StatusCode::OK);
            assert!(text.starts_with(&format!("---\nname: {}\ndescription: \"", skill.name)));
            assert!(!text.contains("{{package}}"), "{}", skill.name);
        }
        let (_, scripts) = served("scripts", SKILL_FILE).await;
        let package = package();
        assert!(scripts.contains(&format!("`package` `{package}`")));
        assert!(scripts.contains(&format!("$BRX_URL/pkg/{package}/api/")));
        for call in [
            "`GET /api/scripts`",
            "`POST /api/scripts/<name>/runs`",
            "`GET /api/runs/<id>`",
            "`POST /api/schedules`",
            "`DELETE /api/schedules/<id>`",
        ] {
            assert!(scripts.contains(call), "{call}");
        }
        assert!(!scripts.contains(&format!("{package}_run")));
        assert!(scripts.contains("every hour"));
        assert!(scripts.contains("agent/notifications"), "the reminder recipe's pointer");
        assert_eq!(served("scripts", "nope.md").await.0, StatusCode::NOT_FOUND);
        assert_eq!(served("nope", SKILL_FILE).await.0, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn lists_the_skills() {
        let Json(skills) = list().await;
        assert_eq!(skills.len(), SKILLS.len());
        assert_eq!(skills[0].name, "scripts");
        assert!(skills[0].description.contains("schedule"));
        assert!(skills[0].description.contains("run"));
        assert!(skills[0].description.contains("every hour"));
    }
}
