//! Skills repository — 用户级 SKILL.md 的启用状态与元数据
//!
//! 正文以文件系统为准（`~/.Monolith/skills/<id>/SKILL.md`）；
//! 本表只保存 id / name / description / enabled / permission_risk。

use monolith_domain::now_ms;
use sqlx::{sqlite::SqlitePool, Row};

#[derive(Debug, Clone)]
pub struct SkillRecord {
    pub id: String,
    pub name: String,
    pub description: String,
    pub enabled: bool,
    pub permission_risk: bool,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Clone)]
pub struct SkillRepository {
    pool: SqlitePool,
}

impl SkillRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    pub async fn upsert(&self, record: &SkillRecord) -> anyhow::Result<()> {
        let now = now_ms();
        sqlx::query(
            r#"INSERT INTO skills
               (id, name, description, enabled, permission_risk, created_at_ms, updated_at_ms)
               VALUES (?, ?, ?, ?, ?, ?, ?)
               ON CONFLICT(id) DO UPDATE SET
                   name = excluded.name,
                   description = excluded.description,
                   permission_risk = excluded.permission_risk,
                   updated_at_ms = excluded.updated_at_ms"#,
        )
        .bind(&record.id)
        .bind(&record.name)
        .bind(&record.description)
        .bind(record.enabled as i64)
        .bind(record.permission_risk as i64)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list(&self) -> anyhow::Result<Vec<SkillRecord>> {
        let rows = sqlx::query(
            r#"SELECT id, name, description, enabled, permission_risk, created_at_ms, updated_at_ms
               FROM skills ORDER BY name COLLATE NOCASE"#,
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(row_to_record).collect()
    }

    pub async fn list_enabled(&self) -> anyhow::Result<Vec<SkillRecord>> {
        let rows = sqlx::query(
            r#"SELECT id, name, description, enabled, permission_risk, created_at_ms, updated_at_ms
               FROM skills WHERE enabled = 1 ORDER BY name COLLATE NOCASE"#,
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(row_to_record).collect()
    }

    pub async fn get(&self, id: &str) -> anyhow::Result<Option<SkillRecord>> {
        let row = sqlx::query(
            r#"SELECT id, name, description, enabled, permission_risk, created_at_ms, updated_at_ms
               FROM skills WHERE id = ?"#,
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(row_to_record).transpose()
    }

    pub async fn get_by_name(&self, name: &str) -> anyhow::Result<Option<SkillRecord>> {
        let row = sqlx::query(
            r#"SELECT id, name, description, enabled, permission_risk, created_at_ms, updated_at_ms
               FROM skills WHERE name = ? COLLATE NOCASE"#,
        )
        .bind(name)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(row_to_record).transpose()
    }

    pub async fn set_enabled(&self, id: &str, enabled: bool) -> anyhow::Result<bool> {
        let result = sqlx::query("UPDATE skills SET enabled = ?, updated_at_ms = ? WHERE id = ?")
            .bind(enabled as i64)
            .bind(now_ms())
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn delete(&self, id: &str) -> anyhow::Result<bool> {
        let result = sqlx::query("DELETE FROM skills WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected() > 0)
    }
}

fn row_to_record(row: &sqlx::sqlite::SqliteRow) -> anyhow::Result<SkillRecord> {
    Ok(SkillRecord {
        id: row.try_get("id")?,
        name: row.try_get("name")?,
        description: row.try_get("description")?,
        enabled: row.try_get::<i64, _>("enabled")? != 0,
        permission_risk: row.try_get::<i64, _>("permission_risk")? != 0,
        created_at_ms: row.try_get("created_at_ms")?,
        updated_at_ms: row.try_get("updated_at_ms")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::migration::MIGRATOR;
    use sqlx::sqlite::SqlitePoolOptions;

    async fn test_repo() -> SkillRepository {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        SkillRepository::new(pool)
    }

    fn sample(id: &str, name: &str) -> SkillRecord {
        SkillRecord {
            id: id.to_string(),
            name: name.to_string(),
            description: "Review diffs".to_string(),
            enabled: false,
            permission_risk: false,
            created_at_ms: 0,
            updated_at_ms: 0,
        }
    }

    #[tokio::test]
    async fn upsert_defaults_disabled_and_roundtrips() {
        let repo = test_repo().await;
        repo.upsert(&sample("code-review", "code-review"))
            .await
            .unwrap();

        let listed = repo.list().await.unwrap();
        assert_eq!(listed.len(), 1);
        assert!(!listed[0].enabled);
        assert!(listed[0].created_at_ms > 0);
        assert!(repo.list_enabled().await.unwrap().is_empty());

        assert!(repo.set_enabled("code-review", true).await.unwrap());
        assert!(repo.get("code-review").await.unwrap().unwrap().enabled);
        assert_eq!(repo.list_enabled().await.unwrap().len(), 1);

        // upsert 更新描述，但 ON CONFLICT 不覆盖 enabled
        let mut updated = sample("code-review", "code-review");
        updated.description = "Updated".to_string();
        updated.enabled = false;
        repo.upsert(&updated).await.unwrap();
        let got = repo.get("code-review").await.unwrap().unwrap();
        assert_eq!(got.description, "Updated");
        assert!(got.enabled, "re-install must keep the enabled flag");

        assert!(repo.delete("code-review").await.unwrap());
        assert!(repo.get("code-review").await.unwrap().is_none());
    }
}
