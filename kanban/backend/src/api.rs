//! The HTTP API under `/api`. Everything but `/health` needs a signed-in user.

use std::{convert::Infallible, time::Duration};

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::sse::{self, KeepAlive, Sse},
    routing::{get, patch, post},
};
use futures_util::{Stream, stream};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast::error::RecvError;

use crate::{
    board::{Board, Card, Event, Snapshot},
    error::ApiError,
    user::User,
};

pub fn router(board: Board) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/board", get(snapshot))
        .route("/cards", post(create_card))
        .route("/cards/{id}", patch(update_card).delete(delete_card))
        .route("/cards/{id}/move", post(move_card))
        .route("/events", get(events))
        .route("/events/stream", get(stream_events))
        .with_state(board)
}

#[derive(Serialize)]
struct Health {
    status: &'static str,
    version: &'static str,
}

async fn health() -> Json<Health> {
    Json(Health {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
    })
}

async fn snapshot(_: User, State(board): State<Board>) -> Result<Json<Snapshot>, ApiError> {
    Ok(Json(board.snapshot().await?))
}

#[derive(Deserialize)]
struct NewCard {
    column_id: i64,
    title: String,
    #[serde(default)]
    description: String,
}

async fn create_card(
    user: User,
    State(board): State<Board>,
    Json(body): Json<NewCard>,
) -> Result<(StatusCode, Json<Card>), ApiError> {
    let card = board
        .create_card(&user.name, body.column_id, &body.title, &body.description)
        .await?;
    Ok((StatusCode::CREATED, Json(card)))
}

#[derive(Deserialize)]
struct CardChanges {
    title: Option<String>,
    description: Option<String>,
}

async fn update_card(
    user: User,
    State(board): State<Board>,
    Path(id): Path<i64>,
    Json(body): Json<CardChanges>,
) -> Result<Json<Card>, ApiError> {
    let card = board
        .update_card(
            &user.name,
            id,
            body.title.as_deref(),
            body.description.as_deref(),
        )
        .await?;
    Ok(Json(card))
}

#[derive(Deserialize)]
struct Move {
    column_id: i64,
    /// Where in the column, 0 for the top.
    index: usize,
}

async fn move_card(
    user: User,
    State(board): State<Board>,
    Path(id): Path<i64>,
    Json(body): Json<Move>,
) -> Result<Json<Card>, ApiError> {
    let card = board
        .move_card(&user.name, id, body.column_id, body.index)
        .await?;
    Ok(Json(card))
}

async fn delete_card(
    user: User,
    State(board): State<Board>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    board.delete_card(&user.name, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct EventsQuery {
    limit: Option<i64>,
}

async fn events(
    _: User,
    State(board): State<Board>,
    Query(query): Query<EventsQuery>,
) -> Result<Json<Vec<Event>>, ApiError> {
    Ok(Json(board.recent_events(query.limit.unwrap_or(50)).await?))
}

/// The board's events as they happen, as server-sent events: `event` messages with the event as
/// JSON, and `resync` when this watcher fell behind and missed some (reload the board then).
async fn stream_events(
    _: User,
    State(board): State<Board>,
) -> Sse<impl Stream<Item = Result<sse::Event, Infallible>>> {
    let events = stream::unfold(board.subscribe(), |mut events| async move {
        let message = match events.recv().await {
            Ok(event) => sse::Event::default()
                .event("event")
                .json_data(&event)
                .unwrap_or_else(|_| sse::Event::default().event("resync").data("")),
            Err(RecvError::Lagged(_)) => sse::Event::default().event("resync").data(""),
            Err(RecvError::Closed) => return None,
        };
        Some((Ok(message), events))
    });
    // A first message, so the page knows the stream is up and can load the board after it.
    let ready = stream::once(async { Ok(sse::Event::default().event("ready").data("")) });
    Sse::new(stream::StreamExt::chain(ready, events))
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(20)))
}
