//! The provider API's answers (see `brxsys-provider-api`): `POST /ai/v1/messages`, streamed as
//! server-sent events while `claude` answers.

use std::{convert::Infallible, time::Duration};

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::{
        IntoResponse, Response,
        sse::{Event as SseEvent, KeepAlive, Sse},
    },
    routing::post,
};
use brxsys_provider_api::{ContentBlock, MESSAGES_PATH, Message, MessagesRequest, Role};
use futures_util::stream;
use tokio::sync::mpsc;

use crate::{AppState, claude, models};

pub fn router() -> Router<AppState> {
    Router::new().route(MESSAGES_PATH, post(messages))
}

async fn messages(State(state): State<AppState>, Json(request): Json<MessagesRequest>) -> Response {
    if let Err(message) = check(&request) {
        let body = Json(serde_json::json!({ "error": message }));
        return (StatusCode::BAD_REQUEST, body).into_response();
    }

    // The answer runs on its own and stops when the caller goes away: the response's stream is
    // dropped, and with it the receiver.
    let (tx, rx) = mpsc::channel(64);
    tokio::spawn(async move { claude::answer(&state.account, &state.sessions, request, tx).await });
    let events = stream::unfold(rx, |mut rx| async move {
        let event = rx.recv().await?;
        let sse = SseEvent::default()
            .event(event.name())
            .data(serde_json::to_string(&event).expect("events serialize"));
        Some((Ok::<_, Infallible>(sse), rx))
    });
    Sse::new(events)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
        .into_response()
}

fn check(request: &MessagesRequest) -> Result<(), String> {
    let model =
        models::find(&request.model).ok_or_else(|| format!("unknown model {:?}", request.model))?;
    if let Some(effort) = request.effort
        && !model.1.contains(&effort)
    {
        return Err(format!(
            "{} doesn't take effort {:?}",
            model.0,
            effort.as_str()
        ));
    }
    if let Some(tool) = request.tools.iter().find(|tool| !valid_tool_name(&tool.name)) {
        return Err(format!("invalid tool name {:?}", tool.name));
    }
    match request.messages.last() {
        Some(last)
            if last.role == Role::User
                && (!last.text().trim().is_empty()
                    || last.tool_results().next().is_some()
                    || has_image(last)) =>
        {
            Ok(())
        }
        _ => Err(
            "the conversation must end with a user message with text, images or tool results"
                .into(),
        ),
    }
}

fn has_image(message: &Message) -> bool {
    message
        .content
        .iter()
        .any(|block| matches!(block, ContentBlock::Image { .. }))
}

/// What Claude takes, with room for the MCP server's prefix.
fn valid_tool_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() + crate::mcp::TOOL_PREFIX.len() <= 128
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn request(content: serde_json::Value) -> MessagesRequest {
        serde_json::from_value(json!({
            "model": "claude-haiku-5-5",
            "messages": [{"role": "user", "content": content}],
        }))
        .unwrap()
    }

    #[test]
    fn takes_a_last_message_with_text_images_or_tool_results() {
        let image = json!({"type": "image", "media_type": "image/png", "data": "iVBORw0KGgo="});
        assert!(check(&request(json!([{"type": "text", "text": "hi"}]))).is_ok());
        assert!(check(&request(json!([image]))).is_ok());
        let result = json!({"type": "tool_result", "tool_use_id": "t1", "content": [image]});
        assert!(check(&request(json!([result]))).is_ok());
        assert!(check(&request(json!([{"type": "text", "text": " "}]))).is_err());
    }
}
