use std::{path::Path, str::FromStr, time::Duration};

use sqlx::{
    SqlitePool,
    migrate::Migrator,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};

static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// Opens `state.db` and brings its schema up to date. It lives in the data dir, so a snapshot
/// restore also rolls back the migrations of a newer version.
pub async fn open(path: &Path) -> Result<SqlitePool, sqlx::Error> {
    if let Some(dir) = path.parent() {
        tokio::fs::create_dir_all(dir).await?;
    }

    let options = SqliteConnectOptions::from_str("sqlite://")?
        .filename(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5));

    let pool = SqlitePoolOptions::new()
        .max_connections(8)
        .connect_with(options)
        .await?;
    MIGRATOR.run(&pool).await?;
    Ok(pool)
}

#[cfg(test)]
mod tests {
    use sqlx::{Connection, SqliteConnection};

    use super::*;

    /// Shared task types become each board's own, and tasks keep their kind of type.
    #[tokio::test]
    async fn task_types_move_to_their_boards() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("board.db");
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true)
            .foreign_keys(true);
        let mut conn = SqliteConnection::connect_with(&options).await.unwrap();
        let first = MIGRATOR.iter().next().unwrap();
        sqlx::raw_sql(first.sql.clone())
            .execute(&mut conn)
            .await
            .unwrap();
        sqlx::raw_sql(
            "INSERT INTO boards (id, name) VALUES (1, 'One'), (2, 'Two');
             INSERT INTO columns (id, board_id, name, position) VALUES (1, 1, 'To do', 0), (2, 2, 'To do', 0);
             INSERT INTO tasks (board_id, column_id, type_id, position, title, created_by) VALUES
                 (1, 1, (SELECT id FROM task_types WHERE name = 'Bug'), 0, 'a bug', 'me'),
                 (2, 2, (SELECT id FROM task_types WHERE name = 'Epic'), 0, 'an epic', 'me');",
        )
        .execute(&mut conn)
        .await
        .unwrap();
        // Recorded as applied, as the real run would have.
        sqlx::query(
            "CREATE TABLE _sqlx_migrations (version BIGINT PRIMARY KEY, description TEXT NOT NULL,
                 installed_on TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP, success BOOLEAN NOT NULL,
                 checksum BLOB NOT NULL, execution_time BIGINT NOT NULL)",
        )
        .execute(&mut conn)
        .await
        .unwrap();
        sqlx::query("INSERT INTO _sqlx_migrations VALUES (?, ?, CURRENT_TIMESTAMP, 1, ?, 0)")
            .bind(first.version)
            .bind(&*first.description)
            .bind(&*first.checksum)
            .execute(&mut conn)
            .await
            .unwrap();
        conn.close().await.unwrap();

        let pool = open(&path).await.unwrap();
        let rows: Vec<(String, i64, String)> = sqlx::query_as(
            "SELECT t.title, ty.board_id, ty.name FROM tasks t JOIN task_types ty ON ty.id = t.type_id ORDER BY t.id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            rows,
            [
                ("a bug".into(), 1, "Bug".into()),
                ("an epic".into(), 2, "Epic".into())
            ]
        );
        let per_board: Vec<i64> = sqlx::query_scalar(
            "SELECT COUNT(*) FROM task_types GROUP BY board_id ORDER BY board_id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(per_board, [5, 5]);
        let problems: Vec<(String,)> = sqlx::query_as("PRAGMA foreign_key_check")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert!(problems.is_empty());
        let on: bool = sqlx::query_scalar("PRAGMA foreign_keys")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(on);
    }
}
