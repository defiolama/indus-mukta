//! SQLite 连接池与初始化
//!
//! 配置：WAL、Foreign Key、Busy Timeout、增量 Vacuum

use anyhow::{Context, Result};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use std::path::Path;
use std::str::FromStr;
use tracing::info;

/// 应用数据库连接池
pub type DbPool = sqlx::SqlitePool;

/// 初始化数据库
///
/// - 如果数据库文件不存在则创建
/// - 配置 WAL、Foreign Key、Busy Timeout
/// - 执行 Migration
/// - 执行快速完整性检查
pub async fn init_database(db_path: &Path) -> Result<DbPool> {
    // 确保父目录存在
    if let Some(parent) = db_path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create db directory: {}", parent.display()))?;
    }

    let db_url = format!("sqlite://{}?mode=rwc", db_path.display());

    let options = SqliteConnectOptions::from_str(&db_url)?
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .foreign_keys(true)
        .busy_timeout(std::time::Duration::from_secs(5))
        .pragma("auto_vacuum", "INCREMENTAL")
        .create_if_missing(true);

    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(options)
        .await
        .context("failed to connect to SQLite")?;

    info!("SQLite connected: {}", db_path.display());

    // 快速完整性检查
    let integrity: (String,) = sqlx::query_as("PRAGMA quick_check")
        .fetch_one(&pool)
        .await
        .context("integrity check failed")?;

    if integrity.0 != "ok" {
        anyhow::bail!("database integrity check failed: {}", integrity.0);
    }

    info!("SQLite integrity check passed");

    // 执行 Migration
    crate::migration::run_migrations(&pool).await?;

    Ok(pool)
}

/// 关闭数据库（WAL checkpoint）
pub async fn shutdown_database(pool: &DbPool) -> Result<()> {
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(pool)
        .await?;
    pool.close().await;
    info!("SQLite shutdown complete");
    Ok(())
}
