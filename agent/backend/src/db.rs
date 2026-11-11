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
    use super::*;

    /// A deleted session's id isn't handed out again, also when it was the newest; messages still
    /// go with their sessions.
    #[tokio::test]
    async fn session_ids_are_never_reused() {
        let dir = tempfile::tempdir().unwrap();
        let pool = open(&dir.path().join("state.db")).await.unwrap();
        let new_session = || async {
            sqlx::query_scalar::<_, i64>(
                "INSERT INTO sessions (user_id, title) VALUES (1, 't') RETURNING id",
            )
            .fetch_one(&pool)
            .await
            .unwrap()
        };
        let first = new_session().await;
        sqlx::query("INSERT INTO messages (session_id, role, content) VALUES (?, 'user', '[]')")
            .bind(first)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM sessions WHERE id = ?")
            .bind(first)
            .execute(&pool)
            .await
            .unwrap();
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(left, 0, "messages go with their session");
        assert!(new_session().await > first);
        pool.close().await;
    }
}
