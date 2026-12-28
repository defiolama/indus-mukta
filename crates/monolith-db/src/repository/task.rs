//! Durable Agent Task repository.
//!
//! This crate exposes a storage-neutral record instead of depending on
//! `monolith-agent`, keeping the database layer below the runtime layer.

use sqlx::{sqlite::SqlitePool, Row};
#[derive(Debug, Clone)]
pub struct AgentTaskRecord {
    pub id: String,
    pub session_id: String,
    pub creator_thread_id: String,
    pub assignee_agent_id: Option<String>,
    pub assignee_thread_id: Option<String>,
    pub title: String,
    pub description: Option<String>,
    pub required_capability: Option<String>,
    pub status: String,
    pub priority: i32,
    pub result_item_id: Option<String>,
    pub dependencies: Vec<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub started_at_ms: Option<i64>,
    pub completed_at_ms: Option<i64>,
    pub metadata_json: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AgentMessageRecord {
    pub id: String,
    pub task_id: String,
    pub direction: String,
    pub content_json: String,
    pub created_at_ms: i64,
}

#[derive(Clone)]
pub struct TaskRepository {
    pool: SqlitePool,
}

impl TaskRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    pub async fn insert_task(
        &self,
        id: &str,
        session_id: &str,
        creator_thread_id: &str,
        assignee_agent_id: Option<&str>,
        title: &str,
        description: Option<&str>,
        required_capability: Option<&str>,
        status: &str,
        priority: i32,
        result_item_id: Option<&str>,
        dependencies: &[String],
        metadata_json: Option<&str>,
        created_at_ms: i64,
    ) -> anyhow::Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            r#"INSERT INTO agent_tasks
               (id, session_id, creator_thread_id, assignee_agent_id, assignee_thread_id,
                title, description, required_capability, status, priority, result_item_id,
                created_at_ms, updated_at_ms, metadata_json, started_at_ms, completed_at_ms)
               VALUES (?, ?, ?, ?, NULL, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, NULL)
               ON CONFLICT(id) DO UPDATE SET
                 title=excluded.title,
                 description=excluded.description,
                 required_capability=excluded.required_capability,
                 priority=excluded.priority,
                 metadata_json=excluded.metadata_json,
                 updated_at_ms=excluded.updated_at_ms"#,
        )
        .bind(id)
        .bind(session_id)
        .bind(creator_thread_id)
        .bind(assignee_agent_id)
        .bind(title)
        .bind(description)
        .bind(required_capability)
        .bind(status)
        .bind(priority)
        .bind(result_item_id)
        .bind(created_at_ms)
        .bind(created_at_ms)
        .bind(metadata_json)
        .execute(&mut *tx)
        .await?;

        sqlx::query("DELETE FROM agent_task_dependencies WHERE task_id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        for dependency in dependencies {
            sqlx::query(
                "INSERT INTO agent_task_dependencies (task_id, depends_on_task_id) VALUES (?, ?)",
            )
            .bind(id)
            .bind(dependency)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn get_task(&self, id: &str) -> anyhow::Result<Option<AgentTaskRecord>> {
        let row = sqlx::query("SELECT * FROM agent_tasks WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        match row {
            Some(row) => Ok(Some(self.row_to_record(row).await?)),
            None => Ok(None),
        }
    }

    pub async fn list_tasks(
        &self,
        session_id: Option<&str>,
    ) -> anyhow::Result<Vec<AgentTaskRecord>> {
        let rows = if let Some(session_id) = session_id {
            sqlx::query(
                "SELECT * FROM agent_tasks WHERE session_id = ? ORDER BY priority, created_at_ms",
            )
            .bind(session_id)
            .fetch_all(&self.pool)
            .await?
        } else {
            sqlx::query("SELECT * FROM agent_tasks ORDER BY priority, created_at_ms")
                .fetch_all(&self.pool)
                .await?
        };

        let mut records = Vec::with_capacity(rows.len());
        for row in rows {
            records.push(self.row_to_record(row).await?);
        }
        Ok(records)
    }

    /// Atomically claim a task only when all of its dependencies are complete.
    pub async fn claim_task(&self, id: &str, now_ms: i64) -> anyhow::Result<bool> {
        let result = sqlx::query(
            r#"UPDATE agent_tasks
               SET status = 'running', started_at_ms = ?, completed_at_ms = NULL, updated_at_ms = ?
               WHERE id = ? AND status IN ('pending', 'queued')
                 AND NOT EXISTS (
                   SELECT 1
                   FROM agent_task_dependencies d
                   LEFT JOIN agent_tasks dep ON dep.id = d.depends_on_task_id
                   WHERE d.task_id = agent_tasks.id
                     AND (dep.id IS NULL OR dep.status <> 'completed')
                 )"#,
        )
        .bind(now_ms)
        .bind(now_ms)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub async fn set_status(
        &self,
        id: &str,
        status: &str,
        error: Option<&str>,
        now_ms: i64,
    ) -> anyhow::Result<()> {
        let mut metadata = self
            .get_task(id)
            .await?
            .and_then(|task| task.metadata_json)
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
            .unwrap_or_else(|| serde_json::json!({}));
        if let Some(error) = error {
            metadata["error"] = serde_json::Value::String(error.to_string());
        } else if let Some(object) = metadata.as_object_mut() {
            object.remove("error");
        }

        let completed_at = matches!(status, "completed" | "failed" | "cancelled").then_some(now_ms);
        sqlx::query(
            "UPDATE agent_tasks SET status = ?, metadata_json = ?, completed_at_ms = ?, updated_at_ms = ? WHERE id = ?",
        )
        .bind(status)
        .bind(metadata.to_string())
        .bind(completed_at)
        .bind(now_ms)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn set_metadata(
        &self,
        id: &str,
        metadata_json: &str,
        now_ms: i64,
    ) -> anyhow::Result<()> {
        sqlx::query("UPDATE agent_tasks SET metadata_json = ?, updated_at_ms = ? WHERE id = ?")
            .bind(metadata_json)
            .bind(now_ms)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_assignee_thread(&self, id: &str, thread_id: &str) -> anyhow::Result<()> {
        sqlx::query(
            "UPDATE agent_tasks SET assignee_thread_id = ?, updated_at_ms = ? WHERE id = ?",
        )
        .bind(thread_id)
        .bind(chrono::Utc::now().timestamp_millis())
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn set_assignee_agent(&self, id: &str, agent_id: &str) -> anyhow::Result<()> {
        sqlx::query("UPDATE agent_tasks SET assignee_agent_id = ?, updated_at_ms = ? WHERE id = ?")
            .bind(agent_id)
            .bind(chrono::Utc::now().timestamp_millis())
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_result_item(&self, id: &str, item_id: &str) -> anyhow::Result<()> {
        sqlx::query("UPDATE agent_tasks SET result_item_id = ?, updated_at_ms = ? WHERE id = ?")
            .bind(item_id)
            .bind(chrono::Utc::now().timestamp_millis())
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn append_message(
        &self,
        task_id: &str,
        direction: &str,
        content_json: &str,
    ) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO agent_messages (id, task_id, direction, content_json, created_at_ms) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(uuid::Uuid::now_v7().to_string())
        .bind(task_id)
        .bind(direction)
        .bind(content_json)
        .bind(chrono::Utc::now().timestamp_millis())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_messages(&self, task_id: &str) -> anyhow::Result<Vec<AgentMessageRecord>> {
        let rows = sqlx::query(
            "SELECT id, task_id, direction, content_json, created_at_ms FROM agent_messages WHERE task_id = ? ORDER BY created_at_ms, id",
        )
        .bind(task_id)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|row| {
                Ok(AgentMessageRecord {
                    id: row.try_get("id")?,
                    task_id: row.try_get("task_id")?,
                    direction: row.try_get("direction")?,
                    content_json: row.try_get("content_json")?,
                    created_at_ms: row.try_get("created_at_ms")?,
                })
            })
            .collect()
    }

    /// Running tasks are re-queued at process startup for crash recovery.
    pub async fn recover_running_tasks(&self) -> anyhow::Result<u64> {
        let now = chrono::Utc::now().timestamp_millis();
        let result = sqlx::query(
            "UPDATE agent_tasks SET status = 'queued', started_at_ms = NULL, updated_at_ms = ? WHERE status = 'running'",
        )
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected())
    }

    async fn row_to_record(&self, row: sqlx::sqlite::SqliteRow) -> anyhow::Result<AgentTaskRecord> {
        let id: String = row.try_get("id")?;
        let dependency_rows = sqlx::query(
            "SELECT depends_on_task_id FROM agent_task_dependencies WHERE task_id = ? ORDER BY depends_on_task_id",
        )
        .bind(&id)
        .fetch_all(&self.pool)
        .await?;
        let dependencies = dependency_rows
            .into_iter()
            .map(|row| row.try_get::<String, _>("depends_on_task_id"))
            .collect::<Result<Vec<_>, _>>()?;

        Ok(AgentTaskRecord {
            id,
            session_id: row.try_get("session_id")?,
            creator_thread_id: row.try_get("creator_thread_id")?,
            assignee_agent_id: row.try_get("assignee_agent_id")?,
            assignee_thread_id: row.try_get("assignee_thread_id")?,
            title: row.try_get("title")?,
            description: row.try_get("description")?,
            required_capability: row.try_get("required_capability")?,
            status: row.try_get("status")?,
            priority: row.try_get("priority")?,
            result_item_id: row.try_get("result_item_id")?,
            dependencies,
            created_at_ms: row.try_get("created_at_ms")?,
            updated_at_ms: row.try_get("updated_at_ms")?,
            started_at_ms: row.try_get("started_at_ms").unwrap_or(None),
            completed_at_ms: row.try_get("completed_at_ms").unwrap_or(None),
            metadata_json: row.try_get("metadata_json").unwrap_or(None),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{migration::MIGRATOR, SessionRepository};
    use sqlx::sqlite::SqlitePoolOptions;

    #[tokio::test]
    async fn durable_task_claim_and_recovery_are_cas_safe() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        let session = SessionRepository::new(pool.clone())
            .create_session(None, "task test", None)
            .await
            .unwrap();
        let thread = session.root_thread_id.unwrap();
        let repository = TaskRepository::new(pool);

        repository
            .insert_task(
                "task-1",
                &session.id.to_string(),
                &thread.to_string(),
                None,
                "test",
                Some("run"),
                Some("text.generate"),
                "queued",
                0,
                None,
                &[],
                Some(r#"{"budget":{}}"#),
                1,
            )
            .await
            .unwrap();

        assert!(repository.claim_task("task-1", 2).await.unwrap());
        assert!(!repository.claim_task("task-1", 3).await.unwrap());
        assert_eq!(
            repository.get_task("task-1").await.unwrap().unwrap().status,
            "running"
        );
        assert_eq!(repository.recover_running_tasks().await.unwrap(), 1);
        assert_eq!(
            repository.get_task("task-1").await.unwrap().unwrap().status,
            "queued"
        );
    }
}
