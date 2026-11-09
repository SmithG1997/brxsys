use std::{path::Path, str::FromStr, time::Duration};

use sea_query::SqliteQueryBuilder;
use sea_query_sqlx::{SqlxBinder, SqlxValues};
use sqlx::{
    AssertSqlSafe, SqlitePool,
    migrate::Migrator,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};

static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

pub async fn connect(path: &Path) -> Result<SqlitePool, sqlx::Error> {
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

    SqlitePoolOptions::new()
        .max_connections(8)
        .connect_with(options)
        .await
}

pub async fn migrate(pool: &SqlitePool) -> Result<(), sqlx::migrate::MigrateError> {
    MIGRATOR.run(pool).await
}

/// Builds a sea-query statement for SQLite, ready for `sqlx::query_with`.
///
/// sqlx 0.9 rejects dynamic SQL strings unless wrapped in `AssertSqlSafe`. sea-query always binds
/// values as parameters, so its output is safe to mark.
pub trait BuildSqlite {
    fn build_sqlite(&self) -> (AssertSqlSafe<String>, SqlxValues);
}

impl<T: SqlxBinder> BuildSqlite for T {
    fn build_sqlite(&self) -> (AssertSqlSafe<String>, SqlxValues) {
        let (sql, values) = self.build_sqlx(SqliteQueryBuilder);
        (AssertSqlSafe(sql), values)
    }
}
