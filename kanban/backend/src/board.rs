//! The board: its columns and cards, and the events every change records.
//!
//! Each change runs in one transaction with its event, and the event is broadcast once it's
//! committed, so watchers (the live page now, automations later) never see a change that didn't
//! happen.

use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{FromRow, Sqlite, SqlitePool, Transaction};
use tokio::sync::broadcast;

use crate::error::ApiError;

const MAX_TITLE: usize = 200;
const MAX_DESCRIPTION: usize = 20_000;

#[derive(Serialize, FromRow, Debug, Clone, PartialEq)]
pub struct Column {
    pub id: i64,
    pub name: String,
    pub position: i64,
}

#[derive(Serialize, FromRow, Debug, Clone, PartialEq)]
pub struct Card {
    pub id: i64,
    pub column_id: i64,
    pub position: i64,
    pub title: String,
    pub description: String,
    pub created_by: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Serialize)]
pub struct Snapshot {
    pub columns: Vec<Column>,
    /// Every card, by column and position.
    pub cards: Vec<Card>,
}

/// Something that happened on the board.
#[derive(Serialize, Debug, Clone)]
pub struct Event {
    pub id: i64,
    pub card_id: Option<i64>,
    pub kind: String,
    pub data: Value,
    pub actor: String,
    pub at: String,
}

#[derive(FromRow)]
struct EventRow {
    id: i64,
    card_id: Option<i64>,
    kind: String,
    data: String,
    actor: String,
    at: String,
}

impl From<EventRow> for Event {
    fn from(row: EventRow) -> Self {
        Self {
            id: row.id,
            card_id: row.card_id,
            kind: row.kind,
            data: serde_json::from_str(&row.data).unwrap_or(Value::Null),
            actor: row.actor,
            at: row.at,
        }
    }
}

/// The board's store, and the channel its events go out on.
#[derive(Clone)]
pub struct Board {
    pool: SqlitePool,
    events: broadcast::Sender<Event>,
}

impl Board {
    pub fn new(pool: SqlitePool) -> Self {
        Self {
            pool,
            events: broadcast::channel(256).0,
        }
    }

    /// Events as they happen, from now on.
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    pub async fn snapshot(&self) -> Result<Snapshot, ApiError> {
        let columns = sqlx::query_as("SELECT id, name, position FROM columns ORDER BY position, id")
            .fetch_all(&self.pool)
            .await?;
        let cards = sqlx::query_as(
            "SELECT cards.* FROM cards JOIN columns ON columns.id = cards.column_id
             ORDER BY columns.position, cards.position, cards.id",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(Snapshot { columns, cards })
    }

    /// The latest events, newest first.
    pub async fn recent_events(&self, limit: i64) -> Result<Vec<Event>, ApiError> {
        let rows: Vec<EventRow> = sqlx::query_as("SELECT * FROM events ORDER BY id DESC LIMIT ?")
            .bind(limit.clamp(1, 500))
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.into_iter().map(Event::from).collect())
    }

    /// Adds a card at the bottom of a column.
    pub async fn create_card(
        &self,
        actor: &str,
        column_id: i64,
        title: &str,
        description: &str,
    ) -> Result<Card, ApiError> {
        let title = check_title(title)?;
        check_description(description)?;
        let mut tx = self.pool.begin().await?;
        ensure_column(&mut tx, column_id).await?;
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO cards (column_id, position, title, description, created_by)
             VALUES (?1, (SELECT COALESCE(MAX(position) + 1, 0) FROM cards WHERE column_id = ?1),
                     ?2, ?3, ?4)
             RETURNING id",
        )
        .bind(column_id)
        .bind(title)
        .bind(description)
        .bind(actor)
        .fetch_one(&mut *tx)
        .await?;
        let event = record(&mut tx, Some(id), "created", json!({ "column_id": column_id }), actor)
            .await?;
        let card = card(&mut tx, id).await?;
        tx.commit().await?;
        self.publish(event);
        Ok(card)
    }

    /// Changes a card's title and/or description.
    pub async fn update_card(
        &self,
        actor: &str,
        id: i64,
        title: Option<&str>,
        description: Option<&str>,
    ) -> Result<Card, ApiError> {
        let title = title.map(check_title).transpose()?;
        if let Some(description) = description {
            check_description(description)?;
        }
        let mut tx = self.pool.begin().await?;
        let before = card(&mut tx, id).await?;
        let mut changed = Vec::new();
        if title.is_some_and(|title| title != before.title) {
            changed.push("title");
        }
        if description.is_some_and(|description| description != before.description) {
            changed.push("description");
        }
        if changed.is_empty() {
            return Ok(before);
        }
        sqlx::query(
            "UPDATE cards SET title = COALESCE(?2, title), description = COALESCE(?3, description),
                 updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ?1",
        )
        .bind(id)
        .bind(title)
        .bind(description)
        .execute(&mut *tx)
        .await?;
        let event = record(&mut tx, Some(id), "updated", json!({ "fields": changed }), actor).await?;
        let card = card(&mut tx, id).await?;
        tx.commit().await?;
        self.publish(event);
        Ok(card)
    }

    /// Moves a card to `index` in a column (its own, to reorder), shifting the cards below it.
    /// An index past the end puts it at the bottom.
    pub async fn move_card(
        &self,
        actor: &str,
        id: i64,
        column_id: i64,
        index: usize,
    ) -> Result<Card, ApiError> {
        let mut tx = self.pool.begin().await?;
        let before = card(&mut tx, id).await?;
        ensure_column(&mut tx, column_id).await?;
        let mut order: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM cards WHERE column_id = ? AND id != ? ORDER BY position, id",
        )
        .bind(column_id)
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        let index = index.min(order.len());
        if column_id == before.column_id && before.position == index as i64 {
            return Ok(before);
        }
        order.insert(index, id);

        sqlx::query(
            "UPDATE cards SET column_id = ?2, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ?1",
        )
        .bind(id)
        .bind(column_id)
        .execute(&mut *tx)
        .await?;
        renumber(&mut tx, &order).await?;
        if column_id != before.column_id {
            // Close the gap it left.
            let rest: Vec<i64> =
                sqlx::query_scalar("SELECT id FROM cards WHERE column_id = ? ORDER BY position, id")
                    .bind(before.column_id)
                    .fetch_all(&mut *tx)
                    .await?;
            renumber(&mut tx, &rest).await?;
        }
        let event = record(
            &mut tx,
            Some(id),
            "moved",
            json!({ "from_column": before.column_id, "to_column": column_id, "index": index }),
            actor,
        )
        .await?;
        let card = card(&mut tx, id).await?;
        tx.commit().await?;
        self.publish(event);
        Ok(card)
    }

    pub async fn delete_card(&self, actor: &str, id: i64) -> Result<(), ApiError> {
        let mut tx = self.pool.begin().await?;
        let before = card(&mut tx, id).await?;
        sqlx::query("DELETE FROM cards WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        let rest: Vec<i64> =
            sqlx::query_scalar("SELECT id FROM cards WHERE column_id = ? ORDER BY position, id")
                .bind(before.column_id)
                .fetch_all(&mut *tx)
                .await?;
        renumber(&mut tx, &rest).await?;
        let event = record(
            &mut tx,
            Some(id),
            "deleted",
            json!({ "column_id": before.column_id, "title": before.title }),
            actor,
        )
        .await?;
        tx.commit().await?;
        self.publish(event);
        Ok(())
    }

    fn publish(&self, event: Event) {
        tracing::debug!(id = event.id, kind = event.kind, card = event.card_id, "event");
        // No receivers is fine: nobody's watching.
        let _ = self.events.send(event);
    }
}

fn check_title(title: &str) -> Result<&str, ApiError> {
    let title = title.trim();
    if title.is_empty() {
        return Err(ApiError::BadRequest("a card needs a title".into()));
    }
    if title.chars().count() > MAX_TITLE {
        return Err(ApiError::BadRequest(format!(
            "a title can be at most {MAX_TITLE} characters"
        )));
    }
    Ok(title)
}

fn check_description(description: &str) -> Result<(), ApiError> {
    if description.chars().count() > MAX_DESCRIPTION {
        return Err(ApiError::BadRequest(format!(
            "a description can be at most {MAX_DESCRIPTION} characters"
        )));
    }
    Ok(())
}

async fn ensure_column(tx: &mut Transaction<'_, Sqlite>, id: i64) -> Result<(), ApiError> {
    let found: Option<i64> = sqlx::query_scalar("SELECT id FROM columns WHERE id = ?")
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?;
    found
        .map(drop)
        .ok_or_else(|| ApiError::BadRequest(format!("there's no column {id}")))
}

async fn card(tx: &mut Transaction<'_, Sqlite>, id: i64) -> Result<Card, ApiError> {
    sqlx::query_as("SELECT * FROM cards WHERE id = ?")
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(ApiError::NotFound)
}

/// Gives the cards positions 0, 1, … in the given order.
async fn renumber(tx: &mut Transaction<'_, Sqlite>, order: &[i64]) -> Result<(), ApiError> {
    for (position, id) in order.iter().enumerate() {
        sqlx::query("UPDATE cards SET position = ? WHERE id = ?")
            .bind(position as i64)
            .bind(id)
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

async fn record(
    tx: &mut Transaction<'_, Sqlite>,
    card_id: Option<i64>,
    kind: &str,
    data: Value,
    actor: &str,
) -> Result<Event, ApiError> {
    let row: EventRow = sqlx::query_as(
        "INSERT INTO events (card_id, kind, data, actor) VALUES (?, ?, ?, ?) RETURNING *",
    )
    .bind(card_id)
    .bind(kind)
    .bind(data.to_string())
    .bind(actor)
    .fetch_one(&mut **tx)
    .await?;
    Ok(row.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn board() -> (Board, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::db::open(&dir.path().join("board.db")).await.unwrap();
        (Board::new(pool), dir)
    }

    /// Card titles per column, in order.
    async fn layout(board: &Board) -> Vec<Vec<String>> {
        let snapshot = board.snapshot().await.unwrap();
        snapshot
            .columns
            .iter()
            .map(|column| {
                let mut cards: Vec<_> = snapshot
                    .cards
                    .iter()
                    .filter(|card| card.column_id == column.id)
                    .collect();
                cards.sort_by_key(|card| card.position);
                cards.iter().map(|card| card.title.clone()).collect()
            })
            .collect()
    }

    #[tokio::test]
    async fn starts_with_the_pipeline_columns() {
        let (board, _dir) = board().await;
        let names: Vec<_> = board
            .snapshot()
            .await
            .unwrap()
            .columns
            .into_iter()
            .map(|column| column.name)
            .collect();
        assert_eq!(names, ["Backlog", "To do", "In progress", "Review", "Done"]);
    }

    #[tokio::test]
    async fn moves_reorder_both_columns() {
        let (board, _dir) = board().await;
        let columns = board.snapshot().await.unwrap().columns;
        let (backlog, todo) = (columns[0].id, columns[1].id);
        let a = board.create_card("me", backlog, "a", "").await.unwrap();
        board.create_card("me", backlog, "b", "").await.unwrap();
        let c = board.create_card("me", backlog, "c", "").await.unwrap();
        board.create_card("me", todo, "x", "").await.unwrap();

        board.move_card("me", c.id, backlog, 0).await.unwrap();
        assert_eq!(layout(&board).await[0], ["c", "a", "b"]);

        board.move_card("me", a.id, todo, 0).await.unwrap();
        let layout = layout(&board).await;
        assert_eq!(layout[0], ["c", "b"]);
        assert_eq!(layout[1], ["a", "x"]);

        // Past the end is the bottom.
        board.move_card("me", c.id, todo, 99).await.unwrap();
        assert_eq!(super::tests::layout(&board).await[1], ["a", "x", "c"]);
    }

    #[tokio::test]
    async fn records_and_broadcasts_events() {
        let (board, _dir) = board().await;
        let mut events = board.subscribe();
        let columns = board.snapshot().await.unwrap().columns;
        let card = board
            .create_card("alice", columns[0].id, "  Ship it  ", "")
            .await
            .unwrap();
        assert_eq!(card.title, "Ship it");
        board
            .move_card("bob", card.id, columns[2].id, 0)
            .await
            .unwrap();
        // A move to where it already is changes nothing.
        board
            .move_card("bob", card.id, columns[2].id, 0)
            .await
            .unwrap();
        board.delete_card("alice", card.id).await.unwrap();

        let kinds: Vec<_> = board
            .recent_events(10)
            .await
            .unwrap()
            .into_iter()
            .map(|event| (event.kind, event.actor))
            .collect();
        assert_eq!(
            kinds,
            [
                ("deleted".into(), "alice".into()),
                ("moved".into(), "bob".into()),
                ("created".into(), "alice".into()),
            ]
        );
        let moved = events.recv().await.and(events.recv().await).unwrap();
        assert_eq!(moved.data["to_column"], columns[2].id);
    }

    #[tokio::test]
    async fn rejects_bad_input() {
        let (board, _dir) = board().await;
        let column = board.snapshot().await.unwrap().columns[0].id;
        assert!(matches!(
            board.create_card("me", column, "   ", "").await,
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            board.create_card("me", 999, "t", "").await,
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            board.move_card("me", 42, column, 0).await,
            Err(ApiError::NotFound)
        ));
    }
}
