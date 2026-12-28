//! 数据库 Migration
//!
//! 所有 Schema 变更只能通过 SQLx Migration

use anyhow::{Context, Result};
use sqlx::SqlitePool;
use tracing::info;

pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// 执行所有待处理的 Migration
pub async fn run_migrations(pool: &SqlitePool) -> Result<()> {
    MIGRATOR.run(pool).await.context("migration failed")?;
    info!("SQLite migrations complete");
    Ok(())
}
