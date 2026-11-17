//! Drafts: what the user typed in a composer and hasn't sent, kept as they type (the page saves it
//! a moment after they stop), so it's there again after the page closed, or on another device. A
//! session has one; so does the composer of a new session, one per user. Saving one doesn't count
//! as the session's activity.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::get,
};
use serde::{Deserialize, Serialize};

use crate::{
    AppState,
    error::ApiError,
    sessions::MAX_MESSAGE_LEN,
    user::User,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/draft", get(new_session).put(save_new_session))
        .route("/sessions/{id}/draft", get(session).put(save_session))
}

#[derive(Serialize, Deserialize)]
struct Draft {
    /// Empty when there's none.
    text: String,
}

fn validate(draft: &Draft) -> Result<(), ApiError> {
    if draft.text.len() > MAX_MESSAGE_LEN {
        return Err(ApiError::BadRequest(format!(
            "a draft must be at most {MAX_MESSAGE_LEN} bytes"
        )));
    }
    Ok(())
}

async fn session(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Draft>, ApiError> {
    let text: Option<String> = sqlx::query_scalar("SELECT draft FROM sessions WHERE id = ? AND user_id = ?")
        .bind(id)
        .bind(user.0)
        .fetch_optional(&state.db)
        .await?;
    Ok(Json(Draft {
        text: text.ok_or(ApiError::NotFound)?,
    }))
}

async fn save_session(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<Draft>,
) -> Result<StatusCode, ApiError> {
    validate(&body)?;
    let updated = sqlx::query("UPDATE sessions SET draft = ? WHERE id = ? AND user_id = ?")
        .bind(&body.text)
        .bind(id)
        .bind(user.0)
        .execute(&state.db)
        .await?
        .rows_affected();
    if updated == 0 {
        return Err(ApiError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn new_session(user: User, State(state): State<AppState>) -> Result<Json<Draft>, ApiError> {
    let text: Option<String> = sqlx::query_scalar("SELECT text FROM new_session_drafts WHERE user_id = ?")
        .bind(user.0)
        .fetch_optional(&state.db)
        .await?;
    Ok(Json(Draft {
        text: text.unwrap_or_default(),
    }))
}

async fn save_new_session(
    user: User,
    State(state): State<AppState>,
    Json(body): Json<Draft>,
) -> Result<StatusCode, ApiError> {
    validate(&body)?;
    if body.text.is_empty() {
        sqlx::query("DELETE FROM new_session_drafts WHERE user_id = ?")
            .bind(user.0)
            .execute(&state.db)
            .await?;
    } else {
        sqlx::query(
            "INSERT INTO new_session_drafts (user_id, text) VALUES (?, ?)
             ON CONFLICT (user_id) DO UPDATE SET text = excluded.text",
        )
        .bind(user.0)
        .bind(&body.text)
        .execute(&state.db)
        .await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::json;

    use crate::automations::tests::Agent;

    #[tokio::test]
    async fn keeps_drafts_per_session_and_for_a_new_one() {
        let agent = Agent::new().await;
        let (_, made) = agent
            .call("POST", "/sessions", Some(1), Some(json!({ "title": "drafted" })))
            .await;
        let id = made["id"].as_i64().unwrap();
        let path = format!("/sessions/{id}/draft");

        let (code, draft) = agent.call("GET", &path, Some(1), None).await;
        assert_eq!((code, draft), (StatusCode::OK, json!({ "text": "" })));
        let typed = json!({ "text": "half a thought\n  with lines " });
        let (code, _) = agent.call("PUT", &path, Some(1), Some(typed.clone())).await;
        assert_eq!(code, StatusCode::NO_CONTENT);
        assert_eq!(agent.call("GET", &path, Some(1), None).await.1, typed, "kept as typed");

        // Saving it isn't activity: the session keeps its place in the list.
        let (_, sessions) = agent.call("GET", "/sessions", Some(1), None).await;
        assert_eq!(sessions[0]["updated_at"], made["updated_at"]);
        assert!(sessions[0].get("draft").is_none(), "not in the list");

        // Another user's session isn't there for them.
        assert_eq!(agent.call("GET", &path, Some(2), None).await.0, StatusCode::NOT_FOUND);
        let theirs = json!({ "text": "mine" });
        assert_eq!(agent.call("PUT", &path, Some(2), Some(theirs)).await.0, StatusCode::NOT_FOUND);
        assert_eq!(agent.call("GET", &path, Some(1), None).await.1, typed);
        let missing = "/sessions/999/draft";
        assert_eq!(agent.call("GET", missing, Some(1), None).await.0, StatusCode::NOT_FOUND);

        let long = json!({ "text": "x".repeat(100_001) });
        assert_eq!(agent.call("PUT", &path, Some(1), Some(long)).await.0, StatusCode::BAD_REQUEST);

        // A new session's draft: one per user.
        assert_eq!(agent.call("GET", "/draft", Some(1), None).await.1, json!({ "text": "" }));
        let new = json!({ "text": "a new one" });
        assert_eq!(agent.call("PUT", "/draft", Some(1), Some(new.clone())).await.0, StatusCode::NO_CONTENT);
        let newer = json!({ "text": "a newer one" });
        assert_eq!(agent.call("PUT", "/draft", Some(1), Some(newer.clone())).await.0, StatusCode::NO_CONTENT);
        assert_eq!(agent.call("GET", "/draft", Some(1), None).await.1, newer);
        assert_eq!(agent.call("GET", "/draft", Some(2), None).await.1, json!({ "text": "" }));
        let empty = json!({ "text": "" });
        assert_eq!(agent.call("PUT", "/draft", Some(1), Some(empty.clone())).await.0, StatusCode::NO_CONTENT);
        assert_eq!(agent.call("GET", "/draft", Some(1), None).await.1, empty);
    }
}
