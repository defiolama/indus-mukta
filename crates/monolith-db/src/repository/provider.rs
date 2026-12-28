//! Provider / Model / Credential Repository

use monolith_domain::*;
use sqlx::{sqlite::SqlitePool, Row};
use uuid::Uuid;

#[derive(Clone)]
pub struct ProviderRepository {
    pool: SqlitePool,
}

impl ProviderRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    // ── Provider ─────────────────────────────────────

    pub async fn create_provider(
        &self,
        name: &str,
        protocol: Protocol,
        base_url: &str,
        credential_id: Option<Uuid>,
        default_headers_json: Option<&str>,
        brand_id: Option<&str>,
        timeout_ms: u32,
        max_retries: u32,
    ) -> anyhow::Result<Provider> {
        let id = new_id();
        let now = now_ms();

        sqlx::query(
            r#"INSERT INTO providers (id, name, protocol, base_url, credential_id, default_headers_json, brand_id, timeout_ms, max_retries, enabled, created_at_ms, updated_at_ms)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 1, ?, ?)"#,
        )
        .bind(id.to_string())
        .bind(name)
        .bind(protocol.as_str())
        .bind(base_url)
        .bind(credential_id.map(|c| c.to_string()))
        .bind(default_headers_json)
        .bind(brand_id)
        .bind(timeout_ms)
        .bind(max_retries)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        self.get_provider(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("provider not found after insert"))
    }

    pub async fn get_provider(&self, id: Uuid) -> anyhow::Result<Option<Provider>> {
        let row = sqlx::query("SELECT * FROM providers WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;

        row.map(|r| row_to_provider(&r)).transpose()
    }

    pub async fn list_providers(&self) -> anyhow::Result<Vec<Provider>> {
        let rows = sqlx::query("SELECT * FROM providers ORDER BY created_at_ms")
            .fetch_all(&self.pool)
            .await?;

        rows.iter().map(row_to_provider).collect()
    }

    pub async fn update_provider(&self, p: &Provider) -> anyhow::Result<()> {
        let now = now_ms();
        sqlx::query(
            r#"UPDATE providers SET name=?, base_url=?, credential_id=?, default_headers_json=?, brand_id=?, timeout_ms=?, max_retries=?, max_parallelism=?, requests_per_second=?, enabled=?, updated_at_ms=? WHERE id=?"#,
        )
        .bind(&p.name)
        .bind(&p.base_url)
        .bind(p.credential_id.map(|c| c.to_string()))
        .bind(&p.default_headers_json)
        .bind(&p.brand_id)
        .bind(p.timeout_ms)
        .bind(p.max_retries)
        .bind(p.max_parallelism)
        .bind(p.requests_per_second.max(0.1))
        .bind(p.enabled)
        .bind(now)
        .bind(p.id.to_string())
        .execute(&self.pool)
        .await?;
        sqlx::query("UPDATE provider_test_runs SET stale=1 WHERE provider_id=?")
            .bind(p.id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn delete_provider(&self, id: Uuid) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM providers WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_provider_max_parallelism(
        &self,
        id: Uuid,
        max_parallelism: u32,
    ) -> anyhow::Result<()> {
        sqlx::query("UPDATE providers SET max_parallelism=?, updated_at_ms=? WHERE id=?")
            .bind(max_parallelism.max(1))
            .bind(now_ms())
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_provider_rate_limit(
        &self,
        id: Uuid,
        requests_per_second: f64,
    ) -> anyhow::Result<()> {
        sqlx::query("UPDATE providers SET requests_per_second=?, updated_at_ms=? WHERE id=?")
            .bind(requests_per_second.max(0.1))
            .bind(now_ms())
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // ── Credential ───────────────────────────────────

    pub async fn create_credential(
        &self,
        label: &str,
        keychain_service: &str,
        keychain_account: &str,
        secret_last4: &str,
    ) -> anyhow::Result<ProviderCredential> {
        let id = new_id();
        let now = now_ms();

        sqlx::query(
            r#"INSERT INTO provider_credentials (id, label, keychain_service, keychain_account, secret_last4, created_at_ms, updated_at_ms)
               VALUES (?, ?, ?, ?, ?, ?, ?)"#,
        )
        .bind(id.to_string())
        .bind(label)
        .bind(keychain_service)
        .bind(keychain_account)
        .bind(secret_last4)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        self.get_credential(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("credential not found after insert"))
    }

    pub async fn get_credential(&self, id: Uuid) -> anyhow::Result<Option<ProviderCredential>> {
        let row = sqlx::query("SELECT * FROM provider_credentials WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;

        row.map(|r| row_to_credential(&r)).transpose()
    }

    /// 轮换密钥后同步更新掩码（末四位），保持 UI 展示与实际存储一致。
    pub async fn update_credential_secret_last4(
        &self,
        id: Uuid,
        secret_last4: &str,
    ) -> anyhow::Result<()> {
        sqlx::query("UPDATE provider_credentials SET secret_last4=?, updated_at_ms=? WHERE id=?")
            .bind(secret_last4)
            .bind(now_ms())
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn delete_credential(&self, id: Uuid) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM provider_credentials WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // ── Model ────────────────────────────────────────

    pub async fn create_model(
        &self,
        provider_id: Uuid,
        model_key: &str,
        display_name: &str,
        endpoint_mode: EndpointMode,
        endpoint_path: Option<&str>,
        context_window_tokens: Option<u32>,
        max_output_tokens: Option<u32>,
        reasoning_effort: Option<&str>,
        request_overrides_json: Option<&str>,
        request_headers_json: Option<&str>,
        notes: Option<&str>,
    ) -> anyhow::Result<Model> {
        let id = new_id();
        let now = now_ms();

        sqlx::query(
            r#"INSERT INTO models (id, provider_id, model_key, display_name, endpoint_mode, endpoint_path, context_window_tokens, max_output_tokens, reasoning_effort, request_overrides_json, request_headers_json, notes, enabled, created_at_ms, updated_at_ms)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 1, ?, ?)"#,
        )
        .bind(id.to_string())
        .bind(provider_id.to_string())
        .bind(model_key)
        .bind(display_name)
        .bind(endpoint_mode.as_str())
        .bind(endpoint_path)
        .bind(context_window_tokens.map(|v| v as i64))
        .bind(max_output_tokens.map(|v| v as i64))
        .bind(reasoning_effort)
        .bind(request_overrides_json)
        .bind(request_headers_json)
        .bind(notes)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        self.get_model(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("model not found after insert"))
    }

    pub async fn get_model(&self, id: Uuid) -> anyhow::Result<Option<Model>> {
        let row = sqlx::query("SELECT * FROM models WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;

        row.map(|r| row_to_model(&r)).transpose()
    }

    pub async fn list_models(&self, provider_id: Option<Uuid>) -> anyhow::Result<Vec<Model>> {
        let rows = if let Some(pid) = provider_id {
            sqlx::query("SELECT * FROM models WHERE provider_id = ? ORDER BY created_at_ms")
                .bind(pid.to_string())
                .fetch_all(&self.pool)
                .await?
        } else {
            sqlx::query("SELECT * FROM models ORDER BY created_at_ms")
                .fetch_all(&self.pool)
                .await?
        };

        rows.iter().map(row_to_model).collect()
    }

    pub async fn delete_model(&self, id: Uuid) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM models WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_model_max_parallelism(
        &self,
        id: Uuid,
        max_parallelism: u32,
    ) -> anyhow::Result<()> {
        sqlx::query("UPDATE models SET max_parallelism=?, updated_at_ms=? WHERE id=?")
            .bind(max_parallelism.max(1))
            .bind(now_ms())
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_model_rate_limit(
        &self,
        id: Uuid,
        requests_per_second: f64,
    ) -> anyhow::Result<()> {
        sqlx::query("UPDATE models SET requests_per_second=?, updated_at_ms=? WHERE id=?")
            .bind(requests_per_second.max(0.1))
            .bind(now_ms())
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn update_model(&self, model: &Model) -> anyhow::Result<()> {
        let now = now_ms();
        sqlx::query(
            r#"UPDATE models SET model_key=?, display_name=?, endpoint_mode=?, endpoint_path=?,
               context_window_tokens=?, max_output_tokens=?, reasoning_effort=?,
               request_overrides_json=?, request_headers_json=?, notes=?, max_parallelism=?, requests_per_second=?, enabled=?, updated_at_ms=? WHERE id=?"#,
        )
        .bind(&model.model_key)
        .bind(&model.display_name)
        .bind(model.endpoint_mode.as_str())
        .bind(&model.endpoint_path)
        .bind(model.context_window_tokens.map(|v| v as i64))
        .bind(model.max_output_tokens.map(|v| v as i64))
        .bind(&model.reasoning_effort)
        .bind(&model.request_overrides_json)
        .bind(&model.request_headers_json)
        .bind(&model.notes)
        .bind(model.max_parallelism)
        .bind(model.requests_per_second.max(0.1))
        .bind(model.enabled as i64)
        .bind(now)
        .bind(model.id.to_string())
        .execute(&self.pool)
        .await?;
        sqlx::query("UPDATE provider_test_runs SET stale=1 WHERE model_id=?")
            .bind(model.id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_model_enabled(&self, id: Uuid, enabled: bool) -> anyhow::Result<()> {
        sqlx::query("UPDATE models SET enabled=?, updated_at_ms=? WHERE id=?")
            .bind(enabled as i64)
            .bind(now_ms())
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_default_model(&self, model_id: Option<Uuid>) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO app_settings (key,value,updated_at_ms) VALUES ('default_model_id',?,?)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at_ms=excluded.updated_at_ms",
        )
        .bind(model_id.map(|id| id.to_string()).unwrap_or_default())
        .bind(now_ms())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get_default_model(&self) -> anyhow::Result<Option<Uuid>> {
        let value: Option<String> =
            sqlx::query_scalar("SELECT value FROM app_settings WHERE key='default_model_id'")
                .fetch_optional(&self.pool)
                .await?;
        value
            .filter(|v| !v.is_empty())
            .map(|v| Uuid::parse_str(&v))
            .transpose()
            .map_err(Into::into)
    }

    pub async fn clone_model(
        &self,
        source_id: Uuid,
        display_name: Option<&str>,
    ) -> anyhow::Result<Model> {
        let source = self
            .get_model(source_id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("model not found"))?;
        let base_display_name = display_name
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| format!("{} Copy", source.display_name));
        let mut cloned_display_name = base_display_name.clone();
        for suffix in 2..10_000_u32 {
            let exists: Option<i64> = sqlx::query_scalar(
                "SELECT 1 FROM models WHERE provider_id=? AND display_name=? LIMIT 1",
            )
            .bind(source.provider_id.to_string())
            .bind(&cloned_display_name)
            .fetch_optional(&self.pool)
            .await?;
            if exists.is_none() {
                break;
            }
            cloned_display_name = format!("{base_display_name} ({suffix})");
        }

        // SQLite's initial schema prevents two identical model identities under
        // one provider. Keep the copy immediately editable while preserving all
        // transport settings and capabilities from the source.
        let mut cloned_model_key = format!("{}-copy", source.model_key);
        for suffix in 2..10_000_u32 {
            let exists: Option<i64> = sqlx::query_scalar(
                "SELECT 1 FROM models WHERE provider_id=? AND model_key=? AND endpoint_mode=? AND (endpoint_path IS ? OR endpoint_path=?) LIMIT 1",
            )
            .bind(source.provider_id.to_string())
            .bind(&cloned_model_key)
            .bind(source.endpoint_mode.as_str())
            .bind(&source.endpoint_path)
            .bind(&source.endpoint_path)
            .fetch_optional(&self.pool)
            .await?;
            if exists.is_none() {
                break;
            }
            cloned_model_key = format!("{}-copy-{suffix}", source.model_key);
        }

        let cloned = self
            .create_model(
                source.provider_id,
                &cloned_model_key,
                &cloned_display_name,
                source.endpoint_mode,
                source.endpoint_path.as_deref(),
                source.context_window_tokens,
                source.max_output_tokens,
                source.reasoning_effort.as_deref(),
                source.request_overrides_json.as_deref(),
                source.request_headers_json.as_deref(),
                source.notes.as_deref(),
            )
            .await?;
        self.set_model_max_parallelism(cloned.id, source.max_parallelism)
            .await?;
        self.set_model_rate_limit(cloned.id, source.requests_per_second)
            .await?;
        for capability in self.list_capabilities(source.id).await? {
            self.set_capability(
                cloned.id,
                capability.capability,
                capability.support_level,
                capability.source,
                capability.confidence,
            )
            .await?;
        }
        self.get_model(cloned.id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("cloned model not found after insert"))
    }

    // ── Model Capabilities ───────────────────────────

    pub async fn set_capability(
        &self,
        model_id: Uuid,
        capability: Capability,
        support_level: SupportLevel,
        source: CapabilitySource,
        confidence: Option<f32>,
    ) -> anyhow::Result<()> {
        let now = now_ms();
        sqlx::query(
            r#"INSERT INTO model_capabilities (model_id, capability, support_level, source, confidence, checked_at_ms, revision, stale)
               VALUES (?, ?, ?, ?, ?, ?, 1, 0)
               ON CONFLICT(model_id, capability) DO UPDATE SET support_level=excluded.support_level,
                 source=excluded.source, confidence=excluded.confidence, checked_at_ms=excluded.checked_at_ms,
                 revision=model_capabilities.revision + 1, stale=0"#,
        )
        .bind(model_id.to_string())
        .bind(capability.as_str())
        .bind(support_level.as_str())
        .bind(source.as_str())
        .bind(confidence)
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_capabilities(&self, model_id: Uuid) -> anyhow::Result<Vec<ModelCapability>> {
        let rows = sqlx::query("SELECT * FROM model_capabilities WHERE model_id = ?")
            .bind(model_id.to_string())
            .fetch_all(&self.pool)
            .await?;

        rows.iter()
            .map(|r| {
                Ok(ModelCapability {
                    model_id,
                    capability: Capability::from_str(
                        r.try_get::<String, _>("capability")?.as_str(),
                    )
                    .ok_or_else(|| anyhow::anyhow!("invalid capability"))?,
                    support_level: SupportLevel::from_str(
                        r.try_get::<String, _>("support_level")?.as_str(),
                    )
                    .ok_or_else(|| anyhow::anyhow!("invalid support_level"))?,
                    source: CapabilitySource::from_str(r.try_get::<String, _>("source")?.as_str())
                        .ok_or_else(|| anyhow::anyhow!("invalid source"))?,
                    confidence: r.try_get("confidence")?,
                    checked_at_ms: r.try_get("checked_at_ms")?,
                    revision: r.try_get::<i64, _>("revision")? as u64,
                    stale: r.try_get::<i64, _>("stale")? != 0,
                })
            })
            .collect()
    }

    pub async fn list_model_capabilities_for_routing(
        &self,
        model_id: Uuid,
    ) -> anyhow::Result<Vec<ModelCapability>> {
        Ok(self
            .list_capabilities(model_id)
            .await?
            .into_iter()
            .filter(|c| !c.stale)
            .collect())
    }

    pub async fn set_model_health(&self, health: &ModelHealth) -> anyhow::Result<()> {
        sqlx::query(
            r#"INSERT INTO model_health(model_id,score,consecutive_failures,circuit_state,stale,last_error,updated_at_ms)
               VALUES(?,?,?,?,?,?,?) ON CONFLICT(model_id) DO UPDATE SET score=excluded.score,
               consecutive_failures=excluded.consecutive_failures,circuit_state=excluded.circuit_state,
               stale=excluded.stale,last_error=excluded.last_error,updated_at_ms=excluded.updated_at_ms"#,
        )
        .bind(health.model_id.to_string())
        .bind(health.score)
        .bind(health.consecutive_failures as i64)
        .bind(&health.circuit_state)
        .bind(health.stale as i64)
        .bind(&health.last_error)
        .bind(health.updated_at_ms)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get_model_health(&self, model_id: Uuid) -> anyhow::Result<Option<ModelHealth>> {
        let row = sqlx::query("SELECT * FROM model_health WHERE model_id=?")
            .bind(model_id.to_string())
            .fetch_optional(&self.pool)
            .await?;
        row.map(|r| {
            Ok(ModelHealth {
                model_id,
                score: r.try_get("score")?,
                consecutive_failures: r.try_get::<i64, _>("consecutive_failures")? as u32,
                circuit_state: r.try_get("circuit_state")?,
                stale: r.try_get::<i64, _>("stale")? != 0,
                last_error: r.try_get("last_error")?,
                updated_at_ms: r.try_get("updated_at_ms")?,
            })
        })
        .transpose()
    }

    pub async fn mark_test_runs_stale(
        &self,
        provider_id: Option<Uuid>,
        model_id: Option<Uuid>,
    ) -> anyhow::Result<u64> {
        let result = match (provider_id, model_id) {
            (_, Some(id)) => {
                sqlx::query("UPDATE provider_test_runs SET stale=1 WHERE model_id=?")
                    .bind(id.to_string())
                    .execute(&self.pool)
                    .await?
            }
            (Some(id), None) => {
                sqlx::query("UPDATE provider_test_runs SET stale=1 WHERE provider_id=?")
                    .bind(id.to_string())
                    .execute(&self.pool)
                    .await?
            }
            (None, None) => {
                sqlx::query("UPDATE provider_test_runs SET stale=1")
                    .execute(&self.pool)
                    .await?
            }
        };
        Ok(result.rows_affected())
    }

    pub async fn insert_test_run(&self, run: &ProviderTestRun) -> anyhow::Result<()> {
        sqlx::query(
            r#"INSERT INTO provider_test_runs
               (id,provider_id,model_id,status,first_token_ms,total_ms,tokens_per_second,input_tokens,output_tokens,
                output_sample,error_message,started_at_ms,completed_at_ms,test_kind,raw_response_json,error_kind,config_fingerprint,stale,cancel_requested)
               VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)"#,
        )
        .bind(run.id.to_string()).bind(run.provider_id.to_string()).bind(run.model_id.map(|v| v.to_string()))
        .bind(run.status.as_str()).bind(run.first_token_ms.map(|v| v as i64)).bind(run.total_ms.map(|v| v as i64))
        .bind(run.tokens_per_second).bind(run.input_tokens.map(|v| v as i64)).bind(run.output_tokens.map(|v| v as i64))
        .bind(&run.output_sample).bind(&run.error_message).bind(run.started_at_ms).bind(run.completed_at_ms)
        .bind(&run.test_kind).bind(&run.raw_response_json).bind(&run.error_kind).bind(&run.config_fingerprint)
        .bind(run.stale as i64).bind(run.cancel_requested as i64).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn list_test_runs(
        &self,
        provider_id: Option<Uuid>,
        model_id: Option<Uuid>,
        limit: u32,
    ) -> anyhow::Result<Vec<ProviderTestRun>> {
        let rows = match (provider_id, model_id) {
            (_, Some(id)) => sqlx::query("SELECT * FROM provider_test_runs WHERE model_id=? ORDER BY started_at_ms DESC LIMIT ?").bind(id.to_string()).bind(limit as i64).fetch_all(&self.pool).await?,
            (Some(id), None) => sqlx::query("SELECT * FROM provider_test_runs WHERE provider_id=? ORDER BY started_at_ms DESC LIMIT ?").bind(id.to_string()).bind(limit as i64).fetch_all(&self.pool).await?,
            (None, None) => sqlx::query("SELECT * FROM provider_test_runs ORDER BY started_at_ms DESC LIMIT ?").bind(limit as i64).fetch_all(&self.pool).await?,
        };
        rows.iter().map(row_to_test_run).collect()
    }

    // ── Agent ────────────────────────────────────────

    pub async fn create_agent(
        &self,
        name: &str,
        role: AgentRole,
        default_model_id: Option<Uuid>,
        system_prompt: Option<&str>,
    ) -> anyhow::Result<Agent> {
        let id = new_id();
        let now = now_ms();

        sqlx::query(
            r#"INSERT INTO agents (id, name, role, description, default_model_id, system_prompt, is_orchestrator, max_parallelism, max_turns, token_budget, enabled, config_json, created_at_ms, updated_at_ms)
               VALUES (?, ?, ?, NULL, ?, ?, 0, 1, 25, NULL, 1, NULL, ?, ?)"#,
        )
        .bind(id.to_string())
        .bind(name)
        .bind(role.as_str())
        .bind(default_model_id.map(|m| m.to_string()))
        .bind(system_prompt)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        self.get_agent(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("agent not found after insert"))
    }

    pub async fn get_agent(&self, id: Uuid) -> anyhow::Result<Option<Agent>> {
        let row = sqlx::query("SELECT * FROM agents WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;

        row.map(|r| row_to_agent(&r)).transpose()
    }

    pub async fn list_agents(&self) -> anyhow::Result<Vec<Agent>> {
        let rows = sqlx::query("SELECT * FROM agents ORDER BY created_at_ms")
            .fetch_all(&self.pool)
            .await?;

        rows.iter().map(row_to_agent).collect()
    }

    pub async fn delete_agent(&self, id: Uuid) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM agents WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn update_agent(&self, agent: &Agent) -> anyhow::Result<()> {
        let now = now_ms();
        sqlx::query(
            r#"UPDATE agents SET name=?, role=?, description=?, default_model_id=?, system_prompt=?,
               is_orchestrator=?, max_parallelism=?, max_turns=?, token_budget=?, enabled=?, config_json=?, updated_at_ms=?
               WHERE id=?"#,
        )
        .bind(&agent.name)
        .bind(agent.role.as_str())
        .bind(&agent.description)
        .bind(agent.default_model_id.map(|m| m.to_string()))
        .bind(&agent.system_prompt)
        .bind(agent.is_orchestrator as i64)
        .bind(agent.max_parallelism)
        .bind(agent.max_turns)
        .bind(agent.token_budget.map(|b| b as i64))
        .bind(agent.enabled)
        .bind(&agent.config_json)
        .bind(now)
        .bind(agent.id.to_string())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    // ── Agent Tool Grants ────────────────────────────

    pub async fn grant_tool(&self, agent_id: Uuid, tool_name: &str) -> anyhow::Result<()> {
        let now = now_ms();
        sqlx::query(
            "INSERT OR IGNORE INTO agent_tool_grants (agent_id, tool_name, granted_at_ms) VALUES (?, ?, ?)",
        )
        .bind(agent_id.to_string())
        .bind(tool_name)
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn revoke_tool(&self, agent_id: Uuid, tool_name: &str) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM agent_tool_grants WHERE agent_id = ? AND tool_name = ?")
            .bind(agent_id.to_string())
            .bind(tool_name)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn list_tool_grants(&self, agent_id: Uuid) -> anyhow::Result<Vec<String>> {
        let rows = sqlx::query(
            "SELECT tool_name FROM agent_tool_grants WHERE agent_id = ? ORDER BY tool_name",
        )
        .bind(agent_id.to_string())
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|r| Ok(r.try_get::<String, _>("tool_name")?))
            .collect()
    }

    // ── Agent Routes ─────────────────────────────────

    pub async fn create_route(
        &self,
        source_agent_id: Option<Uuid>,
        capability: &str,
        target_agent_id: Uuid,
        priority: i32,
        fallback_policy: FallbackPolicy,
        max_attempts: u32,
        timeout_ms: Option<u32>,
    ) -> anyhow::Result<AgentRoute> {
        let id = new_id();
        let now = now_ms();

        sqlx::query(
            r#"INSERT INTO agent_routes (id, source_agent_id, capability, target_agent_id, priority, condition_json, fallback_policy, max_attempts, timeout_ms, enabled, created_at_ms, updated_at_ms)
               VALUES (?, ?, ?, ?, ?, NULL, ?, ?, ?, 1, ?, ?)"#,
        )
        .bind(id.to_string())
        .bind(source_agent_id.map(|a| a.to_string()))
        .bind(capability)
        .bind(target_agent_id.to_string())
        .bind(priority)
        .bind(fallback_policy.as_str())
        .bind(max_attempts)
        .bind(timeout_ms.map(|t| t as i64))
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        let row = sqlx::query("SELECT * FROM agent_routes WHERE id = ?")
            .bind(id.to_string())
            .fetch_one(&self.pool)
            .await?;

        row_to_route(&row)
    }

    pub async fn list_routes(
        &self,
        source_agent_id: Option<Uuid>,
    ) -> anyhow::Result<Vec<AgentRoute>> {
        let rows = if let Some(aid) = source_agent_id {
            sqlx::query("SELECT * FROM agent_routes WHERE source_agent_id = ? OR source_agent_id IS NULL ORDER BY priority")
                .bind(aid.to_string())
                .fetch_all(&self.pool)
                .await?
        } else {
            sqlx::query("SELECT * FROM agent_routes ORDER BY priority")
                .fetch_all(&self.pool)
                .await?
        };

        rows.iter().map(row_to_route).collect()
    }

    pub async fn delete_route(&self, id: Uuid) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM agent_routes WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }
    // ── Provider Brand Registry ─────────────────────

    /// 品牌显示数据（供 list_providers 联表返回）
    pub async fn list_brands(&self) -> anyhow::Result<Vec<ProviderBrand>> {
        let rows = sqlx::query("SELECT * FROM provider_brands ORDER BY builtin DESC, display_name")
            .fetch_all(&self.pool)
            .await?;

        rows.iter().map(row_to_brand).collect()
    }

    pub async fn get_brand(&self, id: &str) -> anyhow::Result<Option<ProviderBrand>> {
        let row = sqlx::query("SELECT * FROM provider_brands WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;

        row.map(|r| row_to_brand(&r)).transpose()
    }

    pub async fn upsert_brand(&self, brand: &ProviderBrand) -> anyhow::Result<()> {
        sqlx::query(
            r#"INSERT OR REPLACE INTO provider_brands
               (id, display_name, default_protocol, icon_svg, icon_hash, builtin, enabled, created_at_ms, updated_at_ms)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)"#,
        )
        .bind(&brand.id)
        .bind(&brand.display_name)
        .bind(brand.default_protocol.as_str())
        .bind(&brand.icon_svg)
        .bind(&brand.icon_hash)
        .bind(brand.builtin as i64)
        .bind(brand.enabled as i64)
        .bind(brand.timestamps.created_at_ms)
        .bind(brand.timestamps.updated_at_ms)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn delete_brand(&self, id: &str) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM provider_brands WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_brand_enabled(&self, id: &str, enabled: bool) -> anyhow::Result<()> {
        sqlx::query("UPDATE provider_brands SET enabled=?, updated_at_ms=? WHERE id=?")
            .bind(enabled as i64)
            .bind(now_ms())
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// 启动时调用：内置品牌缺失则插入；已存在但图标与当前版本不一致则原位
    /// 刷新图标（保留用户的 enabled 开关与 created_at）。品牌没有任何用户
    /// 编辑图标的入口（命令面只读），因此 hash 不一致只可能来自应用版本升级，
    /// 直接刷新是安全的。SVG 用 sanitize_svg 清洗并计算 hash 后入库。
    /// 返回本次新增的品牌数量（刷新不计入）。
    pub async fn ensure_builtin_brands(&self) -> anyhow::Result<usize> {
        let mut inserted = 0;
        for (id, display_name, default_protocol, icon_svg) in
            monolith_domain::provider::builtin_brands()
        {
            let sanitized = monolith_security::svg::sanitize_svg(icon_svg)
                .map_err(|e| anyhow::anyhow!("sanitize builtin brand {id} failed: {e}"))?;
            let now = now_ms();
            match self.get_brand(id).await? {
                None => {
                    self.upsert_brand(&ProviderBrand {
                        id: id.to_string(),
                        display_name: display_name.to_string(),
                        default_protocol,
                        icon_svg: sanitized.svg,
                        icon_hash: sanitized.hash,
                        builtin: true,
                        enabled: true,
                        timestamps: Timestamps {
                            created_at_ms: now,
                            updated_at_ms: now,
                        },
                    })
                    .await?;
                    inserted += 1;
                }
                Some(existing) if existing.builtin && existing.icon_hash != sanitized.hash => {
                    tracing::info!(brand = id, "refreshing builtin brand icon");
                    self.upsert_brand(&ProviderBrand {
                        id: id.to_string(),
                        display_name: display_name.to_string(),
                        default_protocol,
                        icon_svg: sanitized.svg,
                        icon_hash: sanitized.hash,
                        builtin: true,
                        enabled: existing.enabled,
                        timestamps: Timestamps {
                            created_at_ms: existing.timestamps.created_at_ms,
                            updated_at_ms: now,
                        },
                    })
                    .await?;
                }
                Some(_) => {}
            }
        }
        Ok(inserted)
    }

    /// 存量 Provider 品牌一次性确定性回填（§10 保守迁移）。
    ///
    /// 仅处理 `brand_id IS NULL` 的 Provider：用名称 / Base URL 域名 / 该
    /// Provider 下的 model_key 与内置注册表做词边界精确匹配
    /// （`deterministic_brand_match`），命中且品牌启用才写回；匹配不到保持
    /// NULL。整个回填只执行一次（app_settings 标志），用户之后显式清空的
    /// 品牌不会在下次启动被重新填上。
    ///
    /// 返回本次回填的 `(provider_name, brand_id)` 列表供调用方记日志。
    pub async fn backfill_provider_brands(&self) -> anyhow::Result<Vec<(String, String)>> {
        const FLAG_KEY: &str = "provider_brand_backfill_v1";
        let already_done: Option<String> =
            sqlx::query_scalar("SELECT value FROM app_settings WHERE key = ?")
                .bind(FLAG_KEY)
                .fetch_optional(&self.pool)
                .await?;
        if already_done.is_some() {
            return Ok(Vec::new());
        }

        let providers = self.list_providers().await?;
        let mut applied = Vec::new();
        for provider in providers.iter().filter(|p| p.brand_id.is_none()) {
            let models = self.list_models(Some(provider.id)).await?;
            let model_keys: Vec<&str> = models.iter().map(|m| m.model_key.as_str()).collect();
            let Some(brand) = monolith_domain::provider::deterministic_brand_match(
                &provider.name,
                &provider.base_url,
                &model_keys,
            ) else {
                continue;
            };
            // 品牌须在注册表中且启用（内置 seed 已保证存在；用户禁用则跳过）
            match self.get_brand(brand).await? {
                Some(entry) if entry.enabled => {}
                _ => continue,
            }
            // 品牌只影响展示，直接更新该列；不触碰 provider_test_runs 的 stale 标记
            sqlx::query("UPDATE providers SET brand_id = ?, updated_at_ms = ? WHERE id = ?")
                .bind(brand)
                .bind(now_ms())
                .bind(provider.id.to_string())
                .execute(&self.pool)
                .await?;
            applied.push((provider.name.clone(), brand.to_string()));
        }

        sqlx::query(
            "INSERT OR REPLACE INTO app_settings (key, value, updated_at_ms) VALUES (?, ?, ?)",
        )
        .bind(FLAG_KEY)
        .bind(format!("applied={}", applied.len()))
        .bind(now_ms())
        .execute(&self.pool)
        .await?;
        Ok(applied)
    }
}

// ── Row 映射 ───────────────────────────────────────

fn row_to_provider(r: &sqlx::sqlite::SqliteRow) -> anyhow::Result<Provider> {
    use sqlx::Row;
    Ok(Provider {
        id: Uuid::parse_str(r.try_get::<String, _>("id")?.as_str())?,
        name: r.try_get("name")?,
        protocol: Protocol::from_str(r.try_get::<String, _>("protocol")?.as_str())
            .ok_or_else(|| anyhow::anyhow!("invalid protocol"))?,
        base_url: r.try_get("base_url")?,
        credential_id: r
            .try_get::<Option<String>, _>("credential_id")?
            .map(|s| Uuid::parse_str(&s))
            .transpose()?,
        default_headers_json: r.try_get("default_headers_json")?,
        brand_id: r.try_get::<Option<String>, _>("brand_id").ok().flatten(),
        timeout_ms: r.try_get("timeout_ms")?,
        max_retries: r.try_get("max_retries")?,
        max_parallelism: r.try_get("max_parallelism").unwrap_or(2),
        requests_per_second: r.try_get("requests_per_second").unwrap_or(10.0),
        enabled: r.try_get::<i64, _>("enabled")? != 0,
        timestamps: Timestamps {
            created_at_ms: r.try_get("created_at_ms")?,
            updated_at_ms: r.try_get("updated_at_ms")?,
        },
    })
}

fn row_to_brand(r: &sqlx::sqlite::SqliteRow) -> anyhow::Result<ProviderBrand> {
    use sqlx::Row;
    Ok(ProviderBrand {
        id: r.try_get("id")?,
        display_name: r.try_get("display_name")?,
        default_protocol: Protocol::from_str(r.try_get::<String, _>("default_protocol")?.as_str())
            .ok_or_else(|| anyhow::anyhow!("invalid default_protocol"))?,
        icon_svg: r.try_get("icon_svg")?,
        icon_hash: r.try_get("icon_hash")?,
        builtin: r.try_get::<i64, _>("builtin")? != 0,
        enabled: r.try_get::<i64, _>("enabled")? != 0,
        timestamps: Timestamps {
            created_at_ms: r.try_get("created_at_ms")?,
            updated_at_ms: r.try_get("updated_at_ms")?,
        },
    })
}

fn row_to_credential(r: &sqlx::sqlite::SqliteRow) -> anyhow::Result<ProviderCredential> {
    use sqlx::Row;
    Ok(ProviderCredential {
        id: Uuid::parse_str(r.try_get::<String, _>("id")?.as_str())?,
        label: r.try_get("label")?,
        keychain_service: r.try_get("keychain_service")?,
        keychain_account: r.try_get("keychain_account")?,
        secret_last4: r.try_get("secret_last4")?,
        timestamps: Timestamps {
            created_at_ms: r.try_get("created_at_ms")?,
            updated_at_ms: r.try_get("updated_at_ms")?,
        },
    })
}

fn row_to_model(r: &sqlx::sqlite::SqliteRow) -> anyhow::Result<Model> {
    use sqlx::Row;
    Ok(Model {
        id: Uuid::parse_str(r.try_get::<String, _>("id")?.as_str())?,
        provider_id: Uuid::parse_str(r.try_get::<String, _>("provider_id")?.as_str())?,
        model_key: r.try_get("model_key")?,
        display_name: r.try_get("display_name")?,
        endpoint_mode: EndpointMode::from_str(r.try_get::<String, _>("endpoint_mode")?.as_str())
            .ok_or_else(|| anyhow::anyhow!("invalid endpoint_mode"))?,
        endpoint_path: r.try_get("endpoint_path")?,
        context_window_tokens: r
            .try_get::<Option<i64>, _>("context_window_tokens")?
            .map(|v| v as u32),
        max_output_tokens: r
            .try_get::<Option<i64>, _>("max_output_tokens")?
            .map(|v| v as u32),
        reasoning_effort: r.try_get("reasoning_effort")?,
        request_overrides_json: r.try_get("request_overrides_json")?,
        request_headers_json: r
            .try_get::<Option<String>, _>("request_headers_json")
            .ok()
            .flatten(),
        notes: r.try_get::<Option<String>, _>("notes").ok().flatten(),
        max_parallelism: r.try_get("max_parallelism").unwrap_or(2),
        requests_per_second: r.try_get("requests_per_second").unwrap_or(10.0),
        enabled: r.try_get::<i64, _>("enabled")? != 0,
        timestamps: Timestamps {
            created_at_ms: r.try_get("created_at_ms")?,
            updated_at_ms: r.try_get("updated_at_ms")?,
        },
    })
}

fn row_to_test_run(r: &sqlx::sqlite::SqliteRow) -> anyhow::Result<ProviderTestRun> {
    use sqlx::Row;
    Ok(ProviderTestRun {
        id: Uuid::parse_str(r.try_get::<String, _>("id")?.as_str())?,
        provider_id: Uuid::parse_str(r.try_get::<String, _>("provider_id")?.as_str())?,
        model_id: r
            .try_get::<Option<String>, _>("model_id")?
            .map(|s| Uuid::parse_str(&s))
            .transpose()?,
        status: TestRunStatus::from_str(r.try_get::<String, _>("status")?.as_str())
            .ok_or_else(|| anyhow::anyhow!("invalid test status"))?,
        first_token_ms: r
            .try_get::<Option<i64>, _>("first_token_ms")?
            .map(|v| v as u64),
        total_ms: r.try_get::<Option<i64>, _>("total_ms")?.map(|v| v as u64),
        tokens_per_second: r.try_get("tokens_per_second")?,
        input_tokens: r
            .try_get::<Option<i64>, _>("input_tokens")?
            .map(|v| v as u32),
        output_tokens: r
            .try_get::<Option<i64>, _>("output_tokens")?
            .map(|v| v as u32),
        output_sample: r.try_get("output_sample")?,
        error_message: r.try_get("error_message")?,
        started_at_ms: r.try_get("started_at_ms")?,
        completed_at_ms: r.try_get("completed_at_ms")?,
        test_kind: r.try_get("test_kind")?,
        raw_response_json: r.try_get("raw_response_json")?,
        error_kind: r.try_get("error_kind")?,
        config_fingerprint: r.try_get("config_fingerprint")?,
        stale: r.try_get::<i64, _>("stale")? != 0,
        cancel_requested: r.try_get::<i64, _>("cancel_requested")? != 0,
    })
}

fn row_to_agent(r: &sqlx::sqlite::SqliteRow) -> anyhow::Result<Agent> {
    use sqlx::Row;
    Ok(Agent {
        id: Uuid::parse_str(r.try_get::<String, _>("id")?.as_str())?,
        name: r.try_get("name")?,
        role: AgentRole::from_str(r.try_get::<String, _>("role")?.as_str())
            .ok_or_else(|| anyhow::anyhow!("invalid role"))?,
        description: r.try_get("description")?,
        default_model_id: r
            .try_get::<Option<String>, _>("default_model_id")?
            .map(|s| Uuid::parse_str(&s))
            .transpose()?,
        system_prompt: r.try_get("system_prompt")?,
        is_orchestrator: r.try_get::<i64, _>("is_orchestrator")? != 0,
        max_parallelism: r.try_get("max_parallelism")?,
        max_turns: r.try_get("max_turns")?,
        token_budget: r
            .try_get::<Option<i64>, _>("token_budget")?
            .map(|v| v as u64),
        enabled: r.try_get::<i64, _>("enabled")? != 0,
        config_json: r.try_get("config_json")?,
        timestamps: Timestamps {
            created_at_ms: r.try_get("created_at_ms")?,
            updated_at_ms: r.try_get("updated_at_ms")?,
        },
    })
}

fn row_to_route(r: &sqlx::sqlite::SqliteRow) -> anyhow::Result<AgentRoute> {
    use sqlx::Row;
    Ok(AgentRoute {
        id: Uuid::parse_str(r.try_get::<String, _>("id")?.as_str())?,
        source_agent_id: r
            .try_get::<Option<String>, _>("source_agent_id")?
            .map(|s| Uuid::parse_str(&s))
            .transpose()?,
        capability: r.try_get("capability")?,
        target_agent_id: Uuid::parse_str(r.try_get::<String, _>("target_agent_id")?.as_str())?,
        priority: r.try_get("priority")?,
        condition_json: r.try_get("condition_json")?,
        fallback_policy: FallbackPolicy::from_str(
            r.try_get::<String, _>("fallback_policy")?.as_str(),
        )
        .ok_or_else(|| anyhow::anyhow!("invalid fallback_policy"))?,
        max_attempts: r.try_get("max_attempts")?,
        timeout_ms: r.try_get::<Option<i64>, _>("timeout_ms")?.map(|v| v as u32),
        enabled: r.try_get::<i64, _>("enabled")? != 0,
        timestamps: Timestamps {
            created_at_ms: r.try_get("created_at_ms")?,
            updated_at_ms: r.try_get("updated_at_ms")?,
        },
    })
}
