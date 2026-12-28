//! MCP server configuration repository（精修 §5.3）
//!
//! mcp_servers 表的 CRUD：MCP 服务器配置以 SQLite 为真相源，
//! 进程重启后配置不丢；enabled 的服务器由启动流程自动连接。

use monolith_domain::now_ms;
use sqlx::{sqlite::SqlitePool, Row};

/// mcp_servers 行记录。args_json / env_json / headers_json 为 JSON 文本，
/// 与 monolith-tools 的 McpServerConfig 之间的转换由命令层完成
/// （db 层不依赖 tools crate）。
#[derive(Debug, Clone)]
pub struct McpServerRecord {
    pub id: String,
    pub name: String,
    /// 'stdio' | 'http'
    pub transport: String,
    pub command: Option<String>,
    pub args_json: Option<String>,
    pub env_json: Option<String>,
    pub url: Option<String>,
    pub headers_json: Option<String>,
    pub enabled: bool,
    pub timeout_ms: Option<i64>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Clone)]
pub struct McpRepository {
    pool: SqlitePool,
}

impl McpRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    /// 新增或按 id 更新（created_at_ms 保留首次插入值）
    pub async fn upsert(&self, record: &McpServerRecord) -> anyhow::Result<()> {
        let now = now_ms();
        sqlx::query(
            r#"INSERT INTO mcp_servers
               (id, name, transport, command, args_json, env_json, url, headers_json,
                enabled, timeout_ms, created_at_ms, updated_at_ms)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
               ON CONFLICT(id) DO UPDATE SET
                   name = excluded.name,
                   transport = excluded.transport,
                   command = excluded.command,
                   args_json = excluded.args_json,
                   env_json = excluded.env_json,
                   url = excluded.url,
                   headers_json = excluded.headers_json,
                   enabled = excluded.enabled,
                   timeout_ms = excluded.timeout_ms,
                   updated_at_ms = excluded.updated_at_ms"#,
        )
        .bind(&record.id)
        .bind(&record.name)
        .bind(&record.transport)
        .bind(&record.command)
        .bind(&record.args_json)
        .bind(&record.env_json)
        .bind(&record.url)
        .bind(&record.headers_json)
        .bind(record.enabled as i64)
        .bind(record.timeout_ms)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// 列出全部服务器（按名称排序）
    pub async fn list(&self) -> anyhow::Result<Vec<McpServerRecord>> {
        let rows = sqlx::query(
            r#"SELECT id, name, transport, command, args_json, env_json, url, headers_json,
                      enabled, timeout_ms, created_at_ms, updated_at_ms
               FROM mcp_servers ORDER BY name COLLATE NOCASE"#,
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(row_to_record).collect()
    }

    /// 按 id 查询
    pub async fn get(&self, id: &str) -> anyhow::Result<Option<McpServerRecord>> {
        let row = sqlx::query(
            r#"SELECT id, name, transport, command, args_json, env_json, url, headers_json,
                      enabled, timeout_ms, created_at_ms, updated_at_ms
               FROM mcp_servers WHERE id = ?"#,
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(row_to_record).transpose()
    }

    /// 删除配置
    pub async fn delete(&self, id: &str) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM mcp_servers WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// 启用/停用（决定进程启动时是否自动连接）
    pub async fn set_enabled(&self, id: &str, enabled: bool) -> anyhow::Result<()> {
        sqlx::query("UPDATE mcp_servers SET enabled = ?, updated_at_ms = ? WHERE id = ?")
            .bind(enabled as i64)
            .bind(now_ms())
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

fn row_to_record(row: &sqlx::sqlite::SqliteRow) -> anyhow::Result<McpServerRecord> {
    Ok(McpServerRecord {
        id: row.try_get("id")?,
        name: row.try_get("name")?,
        transport: row.try_get("transport")?,
        command: row.try_get("command")?,
        args_json: row.try_get("args_json")?,
        env_json: row.try_get("env_json")?,
        url: row.try_get("url")?,
        headers_json: row.try_get("headers_json")?,
        enabled: row.try_get::<i64, _>("enabled")? != 0,
        timeout_ms: row.try_get("timeout_ms")?,
        created_at_ms: row.try_get("created_at_ms")?,
        updated_at_ms: row.try_get("updated_at_ms")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::migration::MIGRATOR;
    use sqlx::sqlite::SqlitePoolOptions;

    async fn test_repo() -> McpRepository {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        McpRepository::new(pool)
    }

    fn sample(id: &str, name: &str) -> McpServerRecord {
        McpServerRecord {
            id: id.to_string(),
            name: name.to_string(),
            transport: "stdio".to_string(),
            command: Some("npx".to_string()),
            args_json: Some(r#"["-y","@modelcontextprotocol/server-everything"]"#.to_string()),
            env_json: Some("{}".to_string()),
            url: None,
            headers_json: None,
            enabled: true,
            timeout_ms: Some(30_000),
            created_at_ms: 0,
            updated_at_ms: 0,
        }
    }

    #[tokio::test]
    async fn upsert_list_get_delete_roundtrip() {
        let repo = test_repo().await;
        repo.upsert(&sample("srv-1", "everything")).await.unwrap();

        let listed = repo.list().await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "everything");
        assert!(listed[0].enabled);
        assert!(listed[0].created_at_ms > 0);

        // upsert 更新保留行
        let mut updated = sample("srv-1", "everything-renamed");
        updated.enabled = false;
        repo.upsert(&updated).await.unwrap();
        let got = repo.get("srv-1").await.unwrap().unwrap();
        assert_eq!(got.name, "everything-renamed");
        assert!(!got.enabled);

        repo.set_enabled("srv-1", true).await.unwrap();
        assert!(repo.get("srv-1").await.unwrap().unwrap().enabled);

        repo.delete("srv-1").await.unwrap();
        assert!(repo.get("srv-1").await.unwrap().is_none());
        assert!(repo.list().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn name_is_unique() {
        let repo = test_repo().await;
        repo.upsert(&sample("srv-1", "dup")).await.unwrap();
        let result = repo.upsert(&sample("srv-2", "dup")).await;
        assert!(result.is_err(), "duplicate name must be rejected");
    }
}
