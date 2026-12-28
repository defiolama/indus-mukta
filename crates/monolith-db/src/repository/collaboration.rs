//! Collaboration pool persistence.

use monolith_domain::collaboration::{
    CollaborationMember, CollaborationMode, CollaborationPolicy, CollaborationPool,
    CollaborationRole,
};
use sqlx::{sqlite::SqlitePool, Row};
use uuid::Uuid;

#[derive(Clone)]
pub struct CollaborationRepository {
    pool: SqlitePool,
}

impl CollaborationRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    pub async fn create_pool(
        &self,
        name: &str,
        description: Option<&str>,
        mode: CollaborationMode,
    ) -> anyhow::Result<CollaborationPool> {
        let id = Uuid::now_v7();
        let now = chrono::Utc::now().timestamp_millis();
        sqlx::query(
            "INSERT INTO collaboration_pools (id,name,description,mode,enabled,created_at_ms,updated_at_ms) VALUES (?,?,?,?,1,?,?)",
        )
        .bind(id.to_string())
        .bind(name)
        .bind(description)
        .bind(mode.as_str())
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok(CollaborationPool {
            id,
            name: name.to_string(),
            description: description.map(str::to_string),
            mode,
            enabled: true,
            created_at_ms: now,
            updated_at_ms: now,
        })
    }

    pub async fn list_pools(&self) -> anyhow::Result<Vec<CollaborationPool>> {
        let rows = sqlx::query("SELECT * FROM collaboration_pools ORDER BY name")
            .fetch_all(&self.pool)
            .await?;
        rows.into_iter().map(pool_from_row).collect()
    }

    pub async fn get_pool(&self, pool_id: Uuid) -> anyhow::Result<Option<CollaborationPool>> {
        let row = sqlx::query("SELECT * FROM collaboration_pools WHERE id = ?")
            .bind(pool_id.to_string())
            .fetch_optional(&self.pool)
            .await?;
        row.map(pool_from_row).transpose()
    }

    pub async fn set_member(&self, member: &CollaborationMember) -> anyhow::Result<()> {
        sqlx::query(
            r#"INSERT INTO collaboration_pool_members
               (pool_id,agent_id,role,capability,priority,cost_weight,enabled)
               VALUES (?,?,?,?,?,?,?)
               ON CONFLICT(pool_id,agent_id,role) DO UPDATE SET
                 capability=excluded.capability, priority=excluded.priority,
                 cost_weight=excluded.cost_weight, enabled=excluded.enabled"#,
        )
        .bind(member.pool_id.to_string())
        .bind(member.agent_id.to_string())
        .bind(member.role.as_str())
        .bind(&member.capability)
        .bind(member.priority)
        .bind(member.cost_weight)
        .bind(member.enabled as i64)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_members(&self, pool_id: Uuid) -> anyhow::Result<Vec<CollaborationMember>> {
        let rows = sqlx::query(
            "SELECT * FROM collaboration_pool_members WHERE pool_id = ? ORDER BY priority, role",
        )
        .bind(pool_id.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(member_from_row).collect()
    }

    pub async fn set_policy(&self, policy: &CollaborationPolicy) -> anyhow::Result<()> {
        sqlx::query(
            r#"INSERT INTO collaboration_policies
               (pool_id,max_depth,max_parallel_tasks,max_input_tokens,max_output_tokens,
               max_cost_micros,timeout_ms,requests_per_second,review_threshold,fallback_policy)
               VALUES (?,?,?,?,?,?,?,?,?,?)
               ON CONFLICT(pool_id) DO UPDATE SET max_depth=excluded.max_depth,
                 max_parallel_tasks=excluded.max_parallel_tasks,
                 max_input_tokens=excluded.max_input_tokens,
                 max_output_tokens=excluded.max_output_tokens,
                 max_cost_micros=excluded.max_cost_micros,
                 timeout_ms=excluded.timeout_ms,
                 requests_per_second=excluded.requests_per_second,
                 review_threshold=excluded.review_threshold,
                 fallback_policy=excluded.fallback_policy"#,
        )
        .bind(policy.pool_id.to_string())
        .bind(policy.max_depth as i64)
        .bind(policy.max_parallel_tasks as i64)
        .bind(policy.max_input_tokens.map(i64::from))
        .bind(policy.max_output_tokens.map(i64::from))
        .bind(policy.max_cost_micros.map(|v| v as i64))
        .bind(policy.timeout_ms.map(|v| v as i64))
        .bind(policy.requests_per_second.max(0.1))
        .bind(policy.review_threshold)
        .bind(&policy.fallback_policy)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get_policy(&self, pool_id: Uuid) -> anyhow::Result<Option<CollaborationPolicy>> {
        let row = sqlx::query("SELECT * FROM collaboration_policies WHERE pool_id = ?")
            .bind(pool_id.to_string())
            .fetch_optional(&self.pool)
            .await?;
        row.map(policy_from_row).transpose()
    }

    pub async fn insert_execution_plan(
        &self,
        plan: &monolith_domain::collaboration::DurableExecutionPlan,
    ) -> anyhow::Result<()> {
        let required = serde_json::to_string(&plan.required_capabilities)?;
        let nodes = serde_json::to_string(&plan.nodes)?;
        sqlx::query(
            r#"INSERT INTO execution_plans
               (id,pool_id,session_id,creator_thread_id,required_capabilities_json,nodes_json,
                merge_strategy,mode,status,error,created_at_ms,updated_at_ms)
               VALUES (?,?,?,?,?,?,?,?,?,?,?,?)"#,
        )
        .bind(plan.id.to_string())
        .bind(plan.pool_id.map(|v| v.to_string()))
        .bind(plan.session_id.map(|v| v.to_string()))
        .bind(plan.creator_thread_id.map(|v| v.to_string()))
        .bind(required)
        .bind(nodes)
        .bind(&plan.merge_strategy)
        .bind(plan.mode.as_str())
        .bind(&plan.status)
        .bind(&plan.error)
        .bind(plan.created_at_ms)
        .bind(plan.updated_at_ms)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get_execution_plan(
        &self,
        plan_id: Uuid,
    ) -> anyhow::Result<Option<monolith_domain::collaboration::DurableExecutionPlan>> {
        let row = sqlx::query("SELECT * FROM execution_plans WHERE id = ?")
            .bind(plan_id.to_string())
            .fetch_optional(&self.pool)
            .await?;
        row.map(execution_plan_from_row).transpose()
    }

    pub async fn set_execution_plan_status(
        &self,
        plan_id: Uuid,
        status: &str,
        error: Option<&str>,
    ) -> anyhow::Result<()> {
        sqlx::query("UPDATE execution_plans SET status=?, error=?, updated_at_ms=? WHERE id=?")
            .bind(status)
            .bind(error)
            .bind(chrono::Utc::now().timestamp_millis())
            .bind(plan_id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_execution_plan_context(
        &self,
        plan_id: Uuid,
        session_id: Uuid,
        creator_thread_id: Uuid,
    ) -> anyhow::Result<()> {
        sqlx::query(
            "UPDATE execution_plans SET session_id=?, creator_thread_id=?, updated_at_ms=? WHERE id=?",
        )
        .bind(session_id.to_string())
        .bind(creator_thread_id.to_string())
        .bind(chrono::Utc::now().timestamp_millis())
        .bind(plan_id.to_string())
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

fn pool_from_row(row: sqlx::sqlite::SqliteRow) -> anyhow::Result<CollaborationPool> {
    Ok(CollaborationPool {
        id: Uuid::parse_str(row.try_get::<String, _>("id")?.as_str())?,
        name: row.try_get("name")?,
        description: row.try_get("description")?,
        mode: CollaborationMode::from_str(row.try_get::<String, _>("mode")?.as_str())
            .ok_or_else(|| anyhow::anyhow!("invalid collaboration mode"))?,
        enabled: row.try_get::<i64, _>("enabled")? != 0,
        created_at_ms: row.try_get("created_at_ms")?,
        updated_at_ms: row.try_get("updated_at_ms")?,
    })
}

fn member_from_row(row: sqlx::sqlite::SqliteRow) -> anyhow::Result<CollaborationMember> {
    Ok(CollaborationMember {
        pool_id: Uuid::parse_str(row.try_get::<String, _>("pool_id")?.as_str())?,
        agent_id: Uuid::parse_str(row.try_get::<String, _>("agent_id")?.as_str())?,
        role: match row.try_get::<String, _>("role")?.as_str() {
            "planner" => CollaborationRole::Planner,
            "worker" => CollaborationRole::Worker,
            "reviewer" => CollaborationRole::Reviewer,
            "merger" => CollaborationRole::Merger,
            _ => CollaborationRole::Custom,
        },
        capability: row.try_get("capability")?,
        priority: row.try_get("priority")?,
        cost_weight: row.try_get("cost_weight")?,
        enabled: row.try_get::<i64, _>("enabled")? != 0,
    })
}

fn policy_from_row(row: sqlx::sqlite::SqliteRow) -> anyhow::Result<CollaborationPolicy> {
    Ok(CollaborationPolicy {
        pool_id: Uuid::parse_str(row.try_get::<String, _>("pool_id")?.as_str())?,
        max_depth: row.try_get::<i64, _>("max_depth")? as u32,
        max_parallel_tasks: row.try_get::<i64, _>("max_parallel_tasks")? as u32,
        max_input_tokens: row
            .try_get::<Option<i64>, _>("max_input_tokens")?
            .map(|v| v as u32),
        max_output_tokens: row
            .try_get::<Option<i64>, _>("max_output_tokens")?
            .map(|v| v as u32),
        max_cost_micros: row
            .try_get::<Option<i64>, _>("max_cost_micros")?
            .map(|v| v as u64),
        timeout_ms: row
            .try_get::<Option<i64>, _>("timeout_ms")?
            .map(|v| v as u64),
        requests_per_second: row.try_get("requests_per_second").unwrap_or(10.0),
        review_threshold: row.try_get("review_threshold")?,
        fallback_policy: row.try_get("fallback_policy")?,
    })
}

fn execution_plan_from_row(
    row: sqlx::sqlite::SqliteRow,
) -> anyhow::Result<monolith_domain::collaboration::DurableExecutionPlan> {
    use monolith_domain::collaboration::{
        CollaborationMode, DurableExecutionPlan, DurablePlanNode,
    };
    let parse_uuid = |column: &str| -> anyhow::Result<Option<Uuid>> {
        row.try_get::<Option<String>, _>(column)?
            .map(|value| Uuid::parse_str(&value))
            .transpose()
            .map_err(Into::into)
    };
    let required_capabilities: Vec<String> =
        serde_json::from_str(&row.try_get::<String, _>("required_capabilities_json")?)?;
    let nodes: Vec<DurablePlanNode> =
        serde_json::from_str(&row.try_get::<String, _>("nodes_json")?)?;
    Ok(DurableExecutionPlan {
        id: Uuid::parse_str(&row.try_get::<String, _>("id")?)?,
        pool_id: parse_uuid("pool_id")?,
        session_id: parse_uuid("session_id")?,
        creator_thread_id: parse_uuid("creator_thread_id")?,
        required_capabilities,
        nodes,
        merge_strategy: row.try_get("merge_strategy")?,
        mode: CollaborationMode::from_str(row.try_get::<String, _>("mode")?.as_str())
            .ok_or_else(|| anyhow::anyhow!("invalid execution plan mode"))?,
        status: row.try_get("status")?,
        error: row.try_get("error")?,
        created_at_ms: row.try_get("created_at_ms")?,
        updated_at_ms: row.try_get("updated_at_ms")?,
    })
}
