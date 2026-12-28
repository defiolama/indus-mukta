//! Agent run / model call audit repository.
//!
//! Runtime and the durable Team dispatcher share this repository so a parent
//! turn, delegated task, model call, event stream and usage record can all be
//! correlated without making the database layer depend on `monolith-agent`.

use monolith_domain::usage::UsageRecord;
use sqlx::{sqlite::SqlitePool, Row};
use uuid::Uuid;

#[derive(Clone)]
pub struct RunRepository {
    pool: SqlitePool,
}

impl RunRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    pub async fn start_run(
        &self,
        run_id: Uuid,
        thread_id: Uuid,
        turn_id: Uuid,
        agent_id: Option<Uuid>,
        started_at_ms: i64,
    ) -> anyhow::Result<()> {
        sqlx::query(
            r#"INSERT INTO agent_runs
               (id, thread_id, turn_id, agent_id, status, started_at_ms)
               VALUES (?, ?, ?, ?, 'running', ?)"#,
        )
        .bind(run_id.to_string())
        .bind(thread_id.to_string())
        .bind(turn_id.to_string())
        .bind(agent_id.map(|id| id.to_string()))
        .bind(started_at_ms)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn append_event(
        &self,
        run_id: Uuid,
        sequence: i64,
        event_type: &str,
        payload_json: &str,
        created_at_ms: i64,
    ) -> anyhow::Result<()> {
        sqlx::query(
            r#"INSERT INTO run_events
               (id, run_id, sequence, event_type, payload_json, created_at_ms)
               VALUES (?, ?, ?, ?, ?, ?)"#,
        )
        .bind(Uuid::now_v7().to_string())
        .bind(run_id.to_string())
        .bind(sequence)
        .bind(event_type)
        .bind(payload_json)
        .bind(created_at_ms)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn start_model_call(
        &self,
        call_id: Uuid,
        run_id: Uuid,
        provider_id: Uuid,
        model_id: Uuid,
        provider_name: &str,
        model_key: &str,
        started_at_ms: i64,
        retry_seq: i64,
    ) -> anyhow::Result<()> {
        sqlx::query(
            r#"INSERT INTO model_calls
               (id, run_id, provider_id, model_id, provider_name, model_key,
                status, started_at_ms, retry_seq)
               VALUES (?, ?, ?, ?, ?, ?, 'running', ?, ?)"#,
        )
        .bind(call_id.to_string())
        .bind(run_id.to_string())
        .bind(provider_id.to_string())
        .bind(model_id.to_string())
        .bind(provider_name)
        .bind(model_key)
        .bind(started_at_ms)
        .bind(retry_seq)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn finish_model_call(
        &self,
        call_id: Uuid,
        status: &str,
        completed_at_ms: i64,
        first_token_ms: Option<i64>,
        input_tokens: Option<u32>,
        output_tokens: Option<u32>,
        cache_read_tokens: Option<u32>,
        cache_write_tokens: Option<u32>,
        finish_reason: Option<&str>,
        error_kind: Option<&str>,
        error_message: Option<&str>,
    ) -> anyhow::Result<()> {
        sqlx::query(
            r#"UPDATE model_calls
               SET status = ?, completed_at_ms = ?, first_token_ms = ?,
                   input_tokens = ?, output_tokens = ?, cache_read_tokens = ?,
                   cache_write_tokens = ?, finish_reason = ?, error_kind = ?,
                   error_message = ?
               WHERE id = ?"#,
        )
        .bind(status)
        .bind(completed_at_ms)
        .bind(first_token_ms)
        .bind(input_tokens.map(i64::from))
        .bind(output_tokens.map(i64::from))
        .bind(cache_read_tokens.map(i64::from))
        .bind(cache_write_tokens.map(i64::from))
        .bind(finish_reason)
        .bind(error_kind)
        .bind(error_message)
        .bind(call_id.to_string())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn finish_run(
        &self,
        run_id: Uuid,
        status: &str,
        completed_at_ms: i64,
        error_json: Option<&str>,
    ) -> anyhow::Result<()> {
        sqlx::query(
            "UPDATE agent_runs SET status = ?, completed_at_ms = ?, error_json = ? WHERE id = ?",
        )
        .bind(status)
        .bind(completed_at_ms)
        .bind(error_json)
        .bind(run_id.to_string())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn record_usage(&self, record: &UsageRecord) -> anyhow::Result<()> {
        sqlx::query(
            r#"INSERT INTO usage_records
               (id, session_id, thread_id, run_id, model_call_id, provider_id, model_id,
                input_tokens, output_tokens, cache_read_tokens, cache_write_tokens,
                estimated_cost_micros, latency_ms, recorded_at_ms)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"#,
        )
        .bind(record.id.to_string())
        .bind(record.session_id.map(|id| id.to_string()))
        .bind(record.thread_id.map(|id| id.to_string()))
        .bind(record.run_id.map(|id| id.to_string()))
        .bind(record.model_call_id.map(|id| id.to_string()))
        .bind(record.provider_id.to_string())
        .bind(record.model_id.to_string())
        .bind(i64::from(record.input_tokens))
        .bind(i64::from(record.output_tokens))
        .bind(record.cache_read_tokens.map(i64::from))
        .bind(record.cache_write_tokens.map(i64::from))
        .bind(record.estimated_cost_micros)
        .bind(record.latency_ms.map(|value| value as i64))
        .bind(record.recorded_at_ms)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn run_counts(&self, run_id: Uuid) -> anyhow::Result<(i64, i64)> {
        let event_count = sqlx::query("SELECT COUNT(*) AS count FROM run_events WHERE run_id = ?")
            .bind(run_id.to_string())
            .fetch_one(&self.pool)
            .await?
            .try_get::<i64, _>("count")?;
        let call_count = sqlx::query("SELECT COUNT(*) AS count FROM model_calls WHERE run_id = ?")
            .bind(run_id.to_string())
            .fetch_one(&self.pool)
            .await?
            .try_get::<i64, _>("count")?;
        Ok((event_count, call_count))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{migration::MIGRATOR, SessionRepository};
    use sqlx::sqlite::SqlitePoolOptions;

    #[tokio::test]
    async fn run_call_event_and_usage_share_trace_ids() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        let session = SessionRepository::new(pool.clone())
            .create_session(None, "audit test", None)
            .await
            .unwrap();
        let thread_id = session.root_thread_id.unwrap();
        let turn_id = SessionRepository::new(pool.clone())
            .create_turn(thread_id)
            .await
            .unwrap()
            .id;
        let run_id = Uuid::now_v7();
        let call_id = Uuid::now_v7();
        let provider_id = Uuid::now_v7();
        let model_id = Uuid::now_v7();
        let repo = RunRepository::new(pool);

        repo.start_run(run_id, thread_id, turn_id, None, 1)
            .await
            .unwrap();
        repo.start_model_call(
            call_id,
            run_id,
            provider_id,
            model_id,
            "mock",
            "vision",
            2,
            0,
        )
        .await
        .unwrap();
        repo.append_event(run_id, 0, "model.request", "{}", 2)
            .await
            .unwrap();
        repo.finish_model_call(
            call_id,
            "completed",
            3,
            Some(2),
            Some(4),
            Some(5),
            None,
            None,
            Some("stop"),
            None,
            None,
        )
        .await
        .unwrap();
        repo.finish_run(run_id, "completed", 3, None).await.unwrap();
        repo.record_usage(&UsageRecord {
            id: Uuid::now_v7(),
            session_id: Some(session.id),
            thread_id: Some(thread_id),
            run_id: Some(run_id),
            model_call_id: Some(call_id),
            provider_id,
            model_id,
            input_tokens: 4,
            output_tokens: 5,
            cache_read_tokens: None,
            cache_write_tokens: None,
            estimated_cost_micros: None,
            latency_ms: Some(1),
            recorded_at_ms: 3,
        })
        .await
        .unwrap();

        assert_eq!(repo.run_counts(run_id).await.unwrap(), (1, 1));
    }
}
