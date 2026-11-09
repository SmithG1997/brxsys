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

/// This system's id, a random UUID generated on first start. Docker objects the system creates
/// are labelled with it, so it can tell its own containers apart from other systems' on the host.
pub async fn system_id(db: &SqlitePool) -> Result<String, sqlx::Error> {
    let id = get_or_init(db, "system_id", || new_uuid().into_bytes()).await?;
    Ok(String::from_utf8_lossy(&id).into_owned())
}

/// A random (version 4) UUID.
fn new_uuid() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("failed to read OS randomness");
    bytes[6] = (bytes[6] & 0x0f) | 0x40; // version 4
    bytes[8] = (bytes[8] & 0x3f) | 0x80; // RFC 4122 variant
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}
