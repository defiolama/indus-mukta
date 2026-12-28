//! Durable planner plan repository.

use serde_json::Value;
use sqlx::{sqlite::SqlitePool, Row};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct PlannerPlanRecord {
    pub id: Uuid,
    pub session_id: Option<Uuid>,
    pub creator_thread_id: Option<Uuid>,
    pub request: Value,
    pub plan: Value,
    pub status: String,
    pub error: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Clone)]
pub struct PlannerRepository {
    pool: SqlitePool,
}

impl PlannerRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    pub async fn insert(
        &self,
        session_id: Option<Uuid>,
        creator_thread_id: Option<Uuid>,
        request: &Value,
        plan: &Value,
        status: &str,
    ) -> anyhow::Result<PlannerPlanRecord> {
        let id = Uuid::now_v7();
        let now = chrono::Utc::now().timestamp_millis();
        sqlx::query(
            "INSERT INTO planner_plans\n             (id,session_id,creator_thread_id,request_json,plan_json,status,error,created_at_ms,updated_at_ms)\n             VALUES (?,?,?,?,?, ?, NULL, ?, ?)",
        )
        .bind(id.to_string())
        .bind(session_id.map(|value| value.to_string()))
        .bind(creator_thread_id.map(|value| value.to_string()))
        .bind(serde_json::to_string(request)?)
        .bind(serde_json::to_string(plan)?)
        .bind(status)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;
        self.get(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("planner plan not found after insert"))
    }

    pub async fn get(&self, id: Uuid) -> anyhow::Result<Option<PlannerPlanRecord>> {
        let row = sqlx::query("SELECT * FROM planner_plans WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;
        row.map(row_to_record).transpose()
    }

    pub async fn list_for_session(
        &self,
        session_id: Uuid,
        limit: u32,
    ) -> anyhow::Result<Vec<PlannerPlanRecord>> {
        let rows = sqlx::query(
            "SELECT * FROM planner_plans WHERE session_id = ? ORDER BY created_at_ms DESC LIMIT ?",
        )
        .bind(session_id.to_string())
        .bind(limit.clamp(1, 1000) as i64)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(row_to_record).collect()
    }

    pub async fn set_status(
        &self,
        id: Uuid,
        status: &str,
        error: Option<&str>,
    ) -> anyhow::Result<()> {
        sqlx::query("UPDATE planner_plans SET status=?, error=?, updated_at_ms=? WHERE id=?")
            .bind(status)
            .bind(error)
            .bind(chrono::Utc::now().timestamp_millis())
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

fn row_to_record(row: sqlx::sqlite::SqliteRow) -> anyhow::Result<PlannerPlanRecord> {
    let parse_optional_uuid = |column: &str| -> anyhow::Result<Option<Uuid>> {
        row.try_get::<Option<String>, _>(column)?
            .map(|value| Uuid::parse_str(&value))
            .transpose()
            .map_err(Into::into)
    };
    Ok(PlannerPlanRecord {
        id: Uuid::parse_str(&row.try_get::<String, _>("id")?)?,
        session_id: parse_optional_uuid("session_id")?,
        creator_thread_id: parse_optional_uuid("creator_thread_id")?,
        request: serde_json::from_str(&row.try_get::<String, _>("request_json")?)?,
        plan: serde_json::from_str(&row.try_get::<String, _>("plan_json")?)?,
        status: row.try_get("status")?,
        error: row.try_get("error")?,
        created_at_ms: row.try_get("created_at_ms")?,
        updated_at_ms: row.try_get("updated_at_ms")?,
    })
}
