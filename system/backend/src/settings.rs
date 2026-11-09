use sea_query::{Expr, ExprTrait, Iden, OnConflict, Query};
use sqlx::SqlitePool;

use crate::db::BuildSqlite;

#[derive(Iden)]
enum Settings {
    Table,
    Key,
    Value,
}

/// Returns the stored value for `key`, or stores and returns `init()` if it is missing.
pub async fn get_or_init(
    db: &SqlitePool,
    key: &str,
    init: impl FnOnce() -> Vec<u8>,
) -> Result<Vec<u8>, sqlx::Error> {
    // INSERT OR IGNORE then SELECT, so concurrent starters agree on the same value.
    let (sql, values) = Query::insert()
        .into_table(Settings::Table)
        .columns([Settings::Key, Settings::Value])
        .values_panic([key.into(), init().into()])
        .on_conflict(OnConflict::column(Settings::Key).do_nothing().to_owned())
        .build_sqlite();
    sqlx::query_with(sql, values).execute(db).await?;

    let (sql, values) = Query::select()
        .column(Settings::Value)
        .from(Settings::Table)
        .and_where(Expr::col(Settings::Key).eq(key))
        .build_sqlite();
    sqlx::query_scalar_with(sql, values).fetch_one(db).await
}
