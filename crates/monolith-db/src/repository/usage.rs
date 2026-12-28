//! Usage Repository

use monolith_domain::usage::UsageRecord;
use sqlx::{sqlite::SqlitePool, Row};
use uuid::Uuid;

pub struct UsageRepository {
    pool: SqlitePool,
}

impl UsageRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    pub async fn record_usage(&self, record: &UsageRecord) -> anyhow::Result<()> {
        sqlx::query(
            r#"INSERT INTO usage_records (id, session_id, thread_id, run_id, model_call_id, provider_id, model_id, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens, estimated_cost_micros, latency_ms, recorded_at_ms)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"#,
        )
        .bind(record.id.to_string())
        .bind(record.session_id.map(|s| s.to_string()))
        .bind(record.thread_id.map(|t| t.to_string()))
        .bind(record.run_id.map(|r| r.to_string()))
        .bind(record.model_call_id.map(|m| m.to_string()))
        .bind(record.provider_id.to_string())
        .bind(record.model_id.to_string())
        .bind(record.input_tokens)
        .bind(record.output_tokens)
        .bind(record.cache_read_tokens)
        .bind(record.cache_write_tokens)
        .bind(record.estimated_cost_micros)
        .bind(record.latency_ms.map(|l| l as i64))
        .bind(record.recorded_at_ms)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn session_usage_summary(
        &self,
        session_id: Uuid,
    ) -> anyhow::Result<SessionUsageSummary> {
        let row = sqlx::query(
            r#"SELECT
                COALESCE(SUM(input_tokens), 0) as total_input,
                COALESCE(SUM(output_tokens), 0) as total_output,
                COUNT(*) as call_count
               FROM usage_records WHERE session_id = ?"#,
        )
        .bind(session_id.to_string())
        .fetch_one(&self.pool)
        .await?;

        Ok(SessionUsageSummary {
            total_input_tokens: row.try_get::<i64, _>("total_input")? as u32,
            total_output_tokens: row.try_get::<i64, _>("total_output")? as u32,
            total_calls: row.try_get::<i64, _>("call_count")? as u32,
        })
    }

    pub async fn overview(&self, start_at_ms: Option<i64>) -> anyhow::Result<UsageOverview> {
        let total = sqlx::query(
            r#"SELECT
                COALESCE(SUM(input_tokens), 0) AS total_input,
                COALESCE(SUM(output_tokens), 0) AS total_output,
                COUNT(*) AS call_count
               FROM usage_records
               WHERE (? IS NULL OR recorded_at_ms >= ?)"#,
        )
        .bind(start_at_ms)
        .bind(start_at_ms)
        .fetch_one(&self.pool)
        .await?;

        let model_rows = sqlx::query(
            r#"SELECT
                ur.model_id AS model_id,
                COALESCE(MAX(m.display_name), MAX(m.model_key), ur.model_id) AS model_name,
                COALESCE(SUM(ur.input_tokens), 0) AS input_tokens,
                COALESCE(SUM(ur.output_tokens), 0) AS output_tokens,
                COUNT(*) AS call_count
               FROM usage_records ur
               LEFT JOIN models m ON m.id = ur.model_id
               WHERE (? IS NULL OR ur.recorded_at_ms >= ?)
               GROUP BY ur.model_id
               ORDER BY (SUM(ur.input_tokens) + SUM(ur.output_tokens)) DESC"#,
        )
        .bind(start_at_ms)
        .bind(start_at_ms)
        .fetch_all(&self.pool)
        .await?;

        let daily_rows = sqlx::query(
            r#"SELECT
                strftime('%Y-%m-%d', recorded_at_ms / 1000, 'unixepoch', 'localtime') AS day,
                COALESCE(SUM(input_tokens), 0) AS input_tokens,
                COALESCE(SUM(output_tokens), 0) AS output_tokens
               FROM usage_records
               WHERE (? IS NULL OR recorded_at_ms >= ?)
               GROUP BY day
               ORDER BY day ASC"#,
        )
        .bind(start_at_ms)
        .bind(start_at_ms)
        .fetch_all(&self.pool)
        .await?;

        Ok(UsageOverview {
            total_input_tokens: total.try_get::<i64, _>("total_input")?.max(0) as u64,
            total_output_tokens: total.try_get::<i64, _>("total_output")?.max(0) as u64,
            total_calls: total.try_get::<i64, _>("call_count")?.max(0) as u64,
            models: model_rows
                .into_iter()
                .map(|row| ModelUsageSummary {
                    model_id: row.get("model_id"),
                    model_name: row.get("model_name"),
                    input_tokens: row.get::<i64, _>("input_tokens").max(0) as u64,
                    output_tokens: row.get::<i64, _>("output_tokens").max(0) as u64,
                    call_count: row.get::<i64, _>("call_count").max(0) as u64,
                })
                .collect(),
            daily: daily_rows
                .into_iter()
                .map(|row| DailyUsageSummary {
                    day: row.get("day"),
                    input_tokens: row.get::<i64, _>("input_tokens").max(0) as u64,
                    output_tokens: row.get::<i64, _>("output_tokens").max(0) as u64,
                })
                .collect(),
        })
    }

    /// 按本地日期 + 模型聚合（用量页累计图数据源，usage_daily 命令）。
    /// day 用 date(recorded_at_ms/1000,'unixepoch','localtime')，与 overview
    /// 的 daily 聚合同一时区口径；model_name 取 models 显示名，缺省回退 model_id。
    pub async fn daily_breakdown(
        &self,
        start_at_ms: Option<i64>,
    ) -> anyhow::Result<Vec<DailyModelUsage>> {
        let rows = sqlx::query(
            r#"SELECT
                date(ur.recorded_at_ms / 1000, 'unixepoch', 'localtime') AS day,
                ur.model_id AS model_id,
                COALESCE(MAX(m.display_name), MAX(m.model_key), ur.model_id) AS model_name,
                COALESCE(SUM(ur.input_tokens), 0) AS input_tokens,
                COALESCE(SUM(ur.output_tokens), 0) AS output_tokens,
                COUNT(*) AS call_count
               FROM usage_records ur
               LEFT JOIN models m ON m.id = ur.model_id
               WHERE (? IS NULL OR ur.recorded_at_ms >= ?)
               GROUP BY day, ur.model_id
               ORDER BY day ASC, (SUM(ur.input_tokens) + SUM(ur.output_tokens)) DESC"#,
        )
        .bind(start_at_ms)
        .bind(start_at_ms)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|row| DailyModelUsage {
                day: row.get("day"),
                model_id: row.get("model_id"),
                model_name: row.get("model_name"),
                input_tokens: row.get::<i64, _>("input_tokens").max(0) as u64,
                output_tokens: row.get::<i64, _>("output_tokens").max(0) as u64,
                call_count: row.get::<i64, _>("call_count").max(0) as u64,
            })
            .collect())
    }

    /// 导出明细行（export_usage_csv 数据源）：逐条 usage_records 附模型显示名，
    /// 按记录时间升序；cache/latency 保留 NULL 语义（CSV 里输出空单元格）。
    pub async fn export_records(
        &self,
        start_at_ms: Option<i64>,
    ) -> anyhow::Result<Vec<UsageExportRow>> {
        let rows = sqlx::query(
            r#"SELECT
                ur.recorded_at_ms AS recorded_at_ms,
                COALESCE(m.display_name, m.model_key, ur.model_id) AS model_name,
                ur.input_tokens AS input_tokens,
                ur.output_tokens AS output_tokens,
                ur.cache_read_tokens AS cache_read_tokens,
                ur.cache_write_tokens AS cache_write_tokens,
                ur.latency_ms AS latency_ms
               FROM usage_records ur
               LEFT JOIN models m ON m.id = ur.model_id
               WHERE (? IS NULL OR ur.recorded_at_ms >= ?)
               ORDER BY ur.recorded_at_ms ASC"#,
        )
        .bind(start_at_ms)
        .bind(start_at_ms)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|row| UsageExportRow {
                recorded_at_ms: row.get("recorded_at_ms"),
                model_name: row.get("model_name"),
                input_tokens: row.get("input_tokens"),
                output_tokens: row.get("output_tokens"),
                cache_read_tokens: row.get("cache_read_tokens"),
                cache_write_tokens: row.get("cache_write_tokens"),
                latency_ms: row.get("latency_ms"),
            })
            .collect())
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct SessionUsageSummary {
    pub total_input_tokens: u32,
    pub total_output_tokens: u32,
    pub total_calls: u32,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct UsageOverview {
    pub total_input_tokens: u64,
    pub total_output_tokens: u64,
    pub total_calls: u64,
    pub models: Vec<ModelUsageSummary>,
    pub daily: Vec<DailyUsageSummary>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ModelUsageSummary {
    pub model_id: String,
    pub model_name: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub call_count: u64,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct DailyUsageSummary {
    pub day: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

/// daily_breakdown 行：本地日期 × 模型 的聚合。
#[derive(Debug, Clone, serde::Serialize)]
pub struct DailyModelUsage {
    pub day: String,
    pub model_id: String,
    pub model_name: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub call_count: u64,
}

/// export_records 行：CSV 导出用的逐条明细。
#[derive(Debug, Clone, serde::Serialize)]
pub struct UsageExportRow {
    pub recorded_at_ms: i64,
    pub model_name: String,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: Option<i64>,
    pub cache_write_tokens: Option<i64>,
    pub latency_ms: Option<i64>,
}

#[cfg(test)]
mod tests {
    use super::UsageRepository;
    use sqlx::sqlite::SqlitePoolOptions;

    #[tokio::test]
    async fn overview_aggregates_real_model_and_daily_usage() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::query("CREATE TABLE models (id TEXT PRIMARY KEY, model_key TEXT NOT NULL, display_name TEXT NOT NULL)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("CREATE TABLE usage_records (model_id TEXT NOT NULL, input_tokens INTEGER NOT NULL, output_tokens INTEGER NOT NULL, recorded_at_ms INTEGER NOT NULL)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO models (id, model_key, display_name) VALUES ('model-a', 'model-a-key', 'Model A'), ('model-b', 'model-b-key', 'Model B')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO usage_records (model_id, input_tokens, output_tokens, recorded_at_ms) VALUES ('model-a', 100, 300, 1000), ('model-a', 200, 400, 2000), ('model-b', 50, 50, 2000)")
            .execute(&pool)
            .await
            .unwrap();

        let result = UsageRepository::new(pool).overview(Some(1500)).await.unwrap();

        assert_eq!(result.total_input_tokens, 250);
        assert_eq!(result.total_output_tokens, 450);
        assert_eq!(result.total_calls, 2);
        assert_eq!(result.models.len(), 2);
        assert_eq!(result.models[0].model_name, "Model A");
        assert_eq!(result.models[0].input_tokens, 200);
        assert_eq!(result.models[0].output_tokens, 400);
        assert_eq!(result.daily.len(), 1);
        assert_eq!(result.daily[0].input_tokens, 250);
        assert_eq!(result.daily[0].output_tokens, 450);
    }

    /// 2026-01-15T00:00:00Z。真实时区偏移都是 15 分钟整倍数，该时刻的本地时间
    /// 永远落在整刻钟上，+1s 不可能跨越本地午夜 —— 断言可与机器时区解耦。
    const DAY_ANCHOR_MS: i64 = 1_768_435_200_000;
    /// 26h > 最长本地日（DST 25h），保证与锚点一定不同日。
    const PREV_DAY_MS: i64 = DAY_ANCHOR_MS - 26 * 3600 * 1000;

    #[tokio::test]
    async fn daily_breakdown_groups_by_local_day_and_model() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::query("CREATE TABLE models (id TEXT PRIMARY KEY, model_key TEXT NOT NULL, display_name TEXT NOT NULL)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("CREATE TABLE usage_records (model_id TEXT NOT NULL, input_tokens INTEGER NOT NULL, output_tokens INTEGER NOT NULL, recorded_at_ms INTEGER NOT NULL)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO models (id, model_key, display_name) VALUES ('model-a', 'model-a-key', 'Model A')")
            .execute(&pool)
            .await
            .unwrap();
        // model-a：前一日 1 条 + 锚点日 2 条；model-b（不在 models 表）：锚点日 1 条
        sqlx::query("INSERT INTO usage_records (model_id, input_tokens, output_tokens, recorded_at_ms) VALUES ('model-a', 10, 20, ?), ('model-a', 100, 300, ?), ('model-a', 200, 400, ?), ('model-b', 50, 50, ?)")
            .bind(PREV_DAY_MS)
            .bind(DAY_ANCHOR_MS)
            .bind(DAY_ANCHOR_MS + 1000)
            .bind(DAY_ANCHOR_MS + 1000)
            .execute(&pool)
            .await
            .unwrap();
        let repo = UsageRepository::new(pool);

        let rows = repo.daily_breakdown(None).await.unwrap();

        assert_eq!(rows.len(), 3);
        // 前一日：model-a 单条
        assert_eq!(rows[0].model_id, "model-a");
        assert_eq!(rows[0].call_count, 1);
        assert_eq!(rows[0].input_tokens, 10);
        // 锚点日：两模型同日，按 token 总量降序（model-a 1000 > model-b 100）
        assert_ne!(rows[1].day, rows[0].day);
        assert_eq!(rows[1].day, rows[2].day);
        assert_eq!(rows[1].model_id, "model-a");
        assert_eq!(rows[1].model_name, "Model A");
        assert_eq!(rows[1].input_tokens, 300);
        assert_eq!(rows[1].output_tokens, 700);
        assert_eq!(rows[1].call_count, 2);
        // JOIN 不到 models 行时 model_name 回退 model_id
        assert_eq!(rows[2].model_id, "model-b");
        assert_eq!(rows[2].model_name, "model-b");

        // start_at_ms 过滤只留锚点日
        let filtered = repo.daily_breakdown(Some(DAY_ANCHOR_MS)).await.unwrap();
        assert_eq!(filtered.len(), 2);
        assert!(filtered.iter().all(|row| row.day == rows[1].day));
    }

    #[tokio::test]
    async fn export_records_returns_details_in_time_order() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::query("CREATE TABLE models (id TEXT PRIMARY KEY, model_key TEXT NOT NULL, display_name TEXT NOT NULL)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("CREATE TABLE usage_records (model_id TEXT NOT NULL, input_tokens INTEGER NOT NULL, output_tokens INTEGER NOT NULL, cache_read_tokens INTEGER, cache_write_tokens INTEGER, latency_ms INTEGER, recorded_at_ms INTEGER NOT NULL)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO models (id, model_key, display_name) VALUES ('model-a', 'model-a-key', 'Model A')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO usage_records (model_id, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens, latency_ms, recorded_at_ms) VALUES ('model-b', 50, 60, NULL, NULL, NULL, 2000), ('model-a', 100, 200, 5, 7, 1234, 1000)")
            .execute(&pool)
            .await
            .unwrap();
        let repo = UsageRepository::new(pool);

        let rows = repo.export_records(None).await.unwrap();

        assert_eq!(rows.len(), 2);
        // 按 recorded_at_ms 升序：1000 在前
        assert_eq!(rows[0].recorded_at_ms, 1000);
        assert_eq!(rows[0].model_name, "Model A");
        assert_eq!(rows[0].input_tokens, 100);
        assert_eq!(rows[0].output_tokens, 200);
        assert_eq!(rows[0].cache_read_tokens, Some(5));
        assert_eq!(rows[0].cache_write_tokens, Some(7));
        assert_eq!(rows[0].latency_ms, Some(1234));
        // NULL 保留为 None；未知模型回退 model_id
        assert_eq!(rows[1].model_name, "model-b");
        assert_eq!(rows[1].cache_read_tokens, None);
        assert_eq!(rows[1].latency_ms, None);

        // start_at_ms 过滤
        let filtered = repo.export_records(Some(1500)).await.unwrap();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].recorded_at_ms, 2000);
    }
}
