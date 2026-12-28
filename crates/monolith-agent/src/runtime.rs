//! Agent Runtime — 模型调用与工具执行的循环编排
//!
//! P1-007: 完整 Agent Runtime Loop
//! Model → Tool → Result → Model 循环，限制最大回合、Token、时间和工具调用数。

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use monolith_db::{
    looks_like_utf8_text, strip_utf8_bom, ArtifactRepository, RunRepository, SessionRepository,
    TaskRepository,
};
use monolith_domain::ids::*;
use monolith_domain::session::*;
use monolith_domain::tool::RiskLevel;
use monolith_domain::usage::UsageRecord;
use monolith_protocol::model::*;
use monolith_provider::ProviderAdapter;
use monolith_security::{download_media, redact_text, ControlledDownloadPolicy};
use monolith_tools::worktree::FileOwnershipTracker;
use monolith_tools::{PermissionGate, ToolContext, ToolRegistry};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// 循环限制参数
#[derive(Debug, Clone)]
pub struct TurnLimits {
    pub max_rounds: u32,
    pub max_tool_calls: u32,
    pub max_tokens: u64,
    pub timeout_ms: u64,
}

impl Default for TurnLimits {
    fn default() -> Self {
        Self {
            max_rounds: 20,
            max_tool_calls: 40,
            max_tokens: 200_000,
            timeout_ms: 300_000, // 5 min
        }
    }
}

/// Turn 执行过程中收集的用量
#[derive(Debug, Default)]
struct TurnUsage {
    input_tokens: u64,
    output_tokens: u64,
    tool_calls: u32,
    rounds: u32,
}

/// 子 Agent 委派解析器 — 让 Runtime 能从 agent_id 获取 Provider/Model/Key。
///
/// Runtime 不直接持有 ProviderRepository，通过此 trait 回调上层（commands.rs）。
/// 这是多模态委派的关键桥梁：Orchestrator 决定要委派给哪个子 Agent 后，
/// Runtime 需要知道该 Agent 的 adapter/api_key/model_key 才能执行调用。
#[async_trait::async_trait]
pub trait DelegationResolver: Send + Sync {
    async fn resolve(&self, agent_id: Uuid) -> anyhow::Result<DelegationConfig>;
}

/// 委派子 Agent 所需的完整执行配置
pub struct DelegationConfig {
    pub adapter: Arc<dyn ProviderAdapter>,
    pub api_key: String,
    pub model_key: String,
    pub system_prompt: Option<String>,
    pub enabled_tools: Vec<String>,
    pub request_config: ModelRequestConfig,
}

#[derive(Debug, Clone, Default)]
pub struct ModelRequestConfig {
    pub provider_id: Option<Uuid>,
    pub model_id: Option<Uuid>,
    pub agent_id: Option<Uuid>,
    pub provider_name: Option<String>,
    pub endpoint_mode: Option<String>,
    pub endpoint_path: Option<String>,
    pub request_overrides: Option<serde_json::Value>,
    /// Model 级自定义 Headers（JSON object）。合并顺序：
    /// 协议强制头 > 认证头 > Model 级 > Provider 级默认头 > HTTP 客户端默认头；
    /// 受保护头（Authorization/x-api-key/anthropic-version/Content-Type/
    /// Content-Length/Host）在适配器层强制过滤，无法被覆盖。
    pub request_headers: Option<serde_json::Value>,
    pub max_output_tokens: Option<u32>,
    pub reasoning_effort: Option<String>,
    /// Lineage used to enforce bounded nested delegation and cycle detection.
    pub delegation_depth: u32,
    pub ancestor_chain: Vec<Uuid>,
    pub agent_max_parallelism: Option<u32>,
    pub provider_max_parallelism: Option<u32>,
    pub model_max_parallelism: Option<u32>,
    pub provider_requests_per_second: Option<f64>,
    pub model_requests_per_second: Option<f64>,
    /// Collaboration pool scope used for pool-level concurrency, rate and
    /// circuit controls. Normal direct turns leave this unset.
    pub pool_id: Option<Uuid>,
    pub pool_max_parallelism: Option<u32>,
    pub pool_requests_per_second: Option<f64>,
}

/// 委派子 Agent 的输出结果
pub struct DelegationOutput {
    /// 子 Agent 的最终回复文本
    pub text: String,
    /// 子 Agent 执行所在的 Thread ID
    pub thread_id: Uuid,
}

/// Agent Runtime — 管理 Turn 的执行
pub struct AgentRuntime {
    session_repo: Arc<SessionRepository>,
    tool_registry: Arc<ToolRegistry>,
    permission_gate: Arc<PermissionGate>,
    /// 委派解析器：多模态能力补全时，用于获取子 Agent 的 Provider 配置
    resolver: Option<Arc<dyn DelegationResolver>>,
    artifact_repo: Option<Arc<ArtifactRepository>>,
    task_repo: Option<Arc<TaskRepository>>,
    run_repo: Option<Arc<RunRepository>>,
    request_config: ModelRequestConfig,
    event_sink: Option<Arc<dyn Fn(monolith_protocol::SessionEvent) + Send + Sync>>,
    file_ownership: Option<Arc<FileOwnershipTracker>>,
    workspace_path: Option<std::path::PathBuf>,
    concurrency: Option<Arc<crate::ConcurrencyController>>,
}

/// Turn 执行的完整上下文 — 包含多模态能力编排所需的所有信息
pub struct TurnExecutionContext {
    /// 当前 Agent ID
    pub agent_id: Uuid,
    /// 当前 Agent 的 Model 能力列表
    pub agent_model_caps: Vec<monolith_domain::provider::Capability>,
    /// 所有 Agent 的能力信息（用于路由评估）
    pub all_agent_caps: Vec<monolith_router::AgentCapabilityInfo>,
    /// 路由规则
    pub routes: Vec<monolith_domain::agent::AgentRoute>,
    /// Orchestrator 配置
    pub orchestrator_config: crate::orchestrator::OrchestratorConfig,
}

impl AgentRuntime {
    pub fn new(
        session_repo: Arc<SessionRepository>,
        tool_registry: Arc<ToolRegistry>,
        permission_gate: Arc<PermissionGate>,
    ) -> Self {
        Self {
            session_repo,
            tool_registry,
            permission_gate,
            resolver: None,
            artifact_repo: None,
            task_repo: None,
            run_repo: None,
            request_config: ModelRequestConfig::default(),
            event_sink: None,
            file_ownership: None,
            workspace_path: None,
            concurrency: None,
        }
    }

    /// 注入委派解析器，启用多模态能力补全
    pub fn with_resolver(mut self, resolver: Arc<dyn DelegationResolver>) -> Self {
        self.resolver = Some(resolver);
        self
    }

    pub fn with_artifact_repo(mut self, artifact_repo: Arc<ArtifactRepository>) -> Self {
        self.artifact_repo = Some(artifact_repo);
        self
    }

    pub fn with_task_repository(mut self, task_repo: Arc<TaskRepository>) -> Self {
        self.task_repo = Some(task_repo);
        self
    }

    pub fn with_run_repository(mut self, run_repo: Arc<RunRepository>) -> Self {
        self.run_repo = Some(run_repo);
        self
    }

    pub fn with_request_config(mut self, request_config: ModelRequestConfig) -> Self {
        self.request_config = request_config;
        self
    }

    pub fn with_event_sink<F>(mut self, sink: F) -> Self
    where
        F: Fn(monolith_protocol::SessionEvent) + Send + Sync + 'static,
    {
        self.event_sink = Some(Arc::new(sink));
        self
    }

    pub fn with_file_ownership(mut self, tracker: Arc<FileOwnershipTracker>) -> Self {
        self.file_ownership = Some(tracker);
        self
    }

    pub fn with_workspace_path(mut self, workspace_path: impl Into<std::path::PathBuf>) -> Self {
        self.workspace_path = Some(workspace_path.into());
        self
    }

    pub fn with_concurrency(mut self, controller: Arc<crate::ConcurrencyController>) -> Self {
        self.concurrency = Some(controller);
        self
    }

    async fn record_model_call_failure(
        &self,
        provider_key: Option<&str>,
        model_key: &str,
        pool_key: Option<&str>,
    ) {
        if let Some(controller) = &self.concurrency {
            if let Some(provider_key) = provider_key {
                controller.record_provider_failure(provider_key).await;
            }
            controller.record_model_failure(model_key).await;
            if let Some(pool_key) = pool_key {
                controller.record_pool_failure(pool_key).await;
            }
        }
    }

    async fn record_model_call_success(
        &self,
        provider_key: Option<&str>,
        model_key: &str,
        pool_key: Option<&str>,
    ) {
        if let Some(controller) = &self.concurrency {
            if let Some(provider_key) = provider_key {
                controller.record_provider_success(provider_key).await;
            }
            controller.record_model_success(model_key).await;
            if let Some(pool_key) = pool_key {
                controller.record_pool_success(pool_key).await;
            }
        }
    }

    fn emit(&self, event: monolith_protocol::SessionEvent) {
        if let Some(sink) = &self.event_sink {
            sink(event);
        }
    }

    async fn audit_event(
        &self,
        run_id: Option<Uuid>,
        sequence: &mut i64,
        event_type: &str,
        payload: serde_json::Value,
    ) {
        let (Some(run_id), Some(repo)) = (run_id, self.run_repo.as_ref()) else {
            return;
        };
        let current = *sequence;
        *sequence += 1;
        if let Err(error) = repo
            .append_event(run_id, current, event_type, &payload.to_string(), now_ms())
            .await
        {
            tracing::warn!(%run_id, %error, event_type, "failed to persist runtime audit event");
        }
    }

    async fn finish_audit_run(&self, run_id: Option<Uuid>, status: &str, error_json: Option<&str>) {
        let (Some(run_id), Some(repo)) = (run_id, self.run_repo.as_ref()) else {
            return;
        };
        if let Err(error) = repo.finish_run(run_id, status, now_ms(), error_json).await {
            tracing::warn!(%run_id, %error, "failed to finalize agent run audit");
        }
    }

    /// 执行一个 Turn（带多模态能力编排）
    ///
    /// 在标准 execute_turn 之前，自动检测输入中的多模态内容，
    /// 如果当前 Agent 的 Model 不支持，委派子 Agent 生成结构化描述，
    /// 然后将描述注入上下文，使主 Agent 能处理多模态请求。
    ///
    /// 返回 Turn ID 和可能的多模态委派结果。
    pub async fn execute_turn_with_orchestration(
        &self,
        session_id: Uuid,
        thread_id: Uuid,
        user_content: &str,
        user_parts: Vec<monolith_protocol::model::ContentPart>,
        adapter: Arc<dyn ProviderAdapter>,
        api_key: &str,
        model_key: &str,
        system_prompt: Option<&str>,
        enabled_tools: &[String],
        limits: TurnLimits,
        cancel: CancellationToken,
        exec_ctx: &TurnExecutionContext,
    ) -> anyhow::Result<(Uuid, Vec<crate::orchestrator::MultimodalDelegationResult>)> {
        use crate::orchestrator::*;

        // 1. 构建用户消息（包含多模态 Parts）
        let user_message = monolith_protocol::model::ModelMessage {
            role: monolith_protocol::model::MessageRole::User,
            parts: if user_parts.is_empty() {
                vec![monolith_protocol::model::ContentPart::Text {
                    text: user_content.to_string(),
                }]
            } else {
                user_parts
            },
        };

        // 2. 使用 Orchestrator 检测能力缺口
        let orchestrator = CapabilityOrchestrator::new(
            exec_ctx.routes.clone(),
            exec_ctx.orchestrator_config.clone(),
        );

        let preparation = orchestrator.prepare_multimodal_context(
            &[user_message.clone()],
            Some(exec_ctx.agent_id),
            &exec_ctx.agent_model_caps,
            &exec_ctx.all_agent_caps,
        );

        match preparation {
            OrchestratorPreparation::Direct { messages } => {
                // 无需委派，直接执行
                let direct_parts = messages
                    .iter()
                    .find(|message| message.role == MessageRole::User)
                    .map(|message| message.parts.clone())
                    .filter(|parts| !parts.is_empty());
                let turn_id = self
                    .execute_turn_with_request_config(
                        session_id,
                        thread_id,
                        user_content,
                        direct_parts,
                        None,
                        adapter,
                        api_key,
                        model_key,
                        system_prompt,
                        enabled_tools,
                        limits,
                        cancel,
                        self.request_config.clone(),
                    )
                    .await?;
                Ok((turn_id, Vec::new()))
            }
            OrchestratorPreparation::NeedsDelegation { plans } => {
                let user_text = extract_user_text(&[user_message.clone()]);
                let (turn, delegation_results, enriched_content) = self
                    .execute_multimodal_plans(
                        session_id,
                        thread_id,
                        &user_message,
                        &user_text,
                        plans,
                        exec_ctx,
                        limits.clone(),
                        cancel.clone(),
                    )
                    .await?;
                let main_turn_id = self
                    .execute_turn_with_request_config(
                        session_id,
                        thread_id,
                        &enriched_content,
                        None,
                        Some(turn),
                        adapter,
                        api_key,
                        model_key,
                        system_prompt,
                        enabled_tools,
                        limits,
                        cancel,
                        self.request_config.clone(),
                    )
                    .await?;
                Ok((main_turn_id, delegation_results))
            }
            OrchestratorPreparation::Blocked { message, .. } => {
                // 能力缺失且无路由
                tracing::warn!(message = %message, "multimodal capability blocked");
                anyhow::bail!("multimodal capability blocked: {}", message);
            }
        }
    }

    async fn execute_multimodal_plans(
        &self,
        session_id: Uuid,
        thread_id: Uuid,
        user_message: &ModelMessage,
        user_text: &str,
        plans: Vec<crate::orchestrator::DelegationPlan>,
        exec_ctx: &TurnExecutionContext,
        limits: TurnLimits,
        cancel: CancellationToken,
    ) -> anyhow::Result<(
        Turn,
        Vec<crate::orchestrator::MultimodalDelegationResult>,
        String,
    )> {
        use crate::orchestrator::*;

        if plans.is_empty() {
            anyhow::bail!("multimodal planner returned no executable delegation nodes");
        }
        let resolver = self.resolver.as_ref().ok_or_else(|| {
            anyhow::anyhow!(
                "multimodal delegation requires DelegationResolver, but none was attached"
            )
        })?;

        let turn = self.session_repo.create_turn(thread_id).await?;
        self.session_repo
            .update_thread_status(thread_id, ThreadStatus::Running)
            .await?;
        let user_content_json = serde_json::json!({
            "text": user_text,
            "parts": &user_message.parts,
        })
        .to_string();
        let user_item = self
            .session_repo
            .create_item(
                session_id,
                thread_id,
                turn.id,
                ItemKind::Message,
                Some(ItemRole::User),
                ItemPhase::Final,
                ItemStatus::Completed,
                &user_content_json,
            )
            .await?;
        let _ = sqlx::query("UPDATE turns SET first_user_item_id = ? WHERE id = ?")
            .bind(user_item.id.to_string())
            .bind(turn.id.to_string())
            .execute(&self.session_repo.pool_for_update())
            .await;

        let mut results = Vec::with_capacity(plans.len());
        let mut evidence = String::new();
        for plan in plans {
            tracing::info!(
                target_agent = %plan.target_agent_id,
                capability = %plan.capability,
                parts = plan.multimodal_parts.len(),
                "delegating multimodal plan node"
            );
            let task_text =
                build_delegation_task_content(&plan.capability, &plan.multimodal_parts, user_text);
            let task_parts = build_subagent_parts(&plan, &task_text);
            let audit_task_id = Uuid::now_v7().to_string();
            if let Some(task_repo) = &self.task_repo {
                let target_agent_id = plan.target_agent_id.to_string();
                let empty_dependencies = Vec::new();
                task_repo
                    .insert_task(
                        &audit_task_id,
                        &session_id.to_string(),
                        &thread_id.to_string(),
                        Some(&target_agent_id),
                        &format!("Multimodal {}", plan.capability),
                        Some(&task_text),
                        Some(&plan.capability),
                        "running",
                        plan.evaluation
                            .candidates
                            .iter()
                            .find(|candidate| candidate.agent_id == plan.target_agent_id)
                            .and_then(|candidate| candidate.priority)
                            .unwrap_or(0),
                        None,
                        &empty_dependencies,
                        None,
                        chrono::Utc::now().timestamp_millis(),
                    )
                    .await?;
                task_repo
                    .append_message(
                        &audit_task_id,
                        "to_subagent",
                        &serde_json::json!({
                            "capability": plan.capability,
                            "text": task_text,
                        })
                        .to_string(),
                    )
                    .await?;
            }
            let (output, output_agent_id) = match self
                .delegate_plan_with_fallback(
                    session_id,
                    thread_id,
                    turn.id,
                    &plan,
                    &task_text,
                    task_parts.clone(),
                    &audit_task_id,
                    exec_ctx.orchestrator_config.delegation_timeout_ms,
                    &limits,
                    cancel.clone(),
                )
                .await
            {
                Ok(output) => output,
                Err(error) => {
                    let message = format!(
                        "{} delegation failed: {}",
                        plan.capability,
                        redact_text(&error.to_string())
                    );
                    if let Some(task_repo) = &self.task_repo {
                        let _ = task_repo
                            .set_status(
                                &audit_task_id,
                                "failed",
                                Some(&message),
                                chrono::Utc::now().timestamp_millis(),
                            )
                            .await;
                    }
                    let _ = self
                        .session_repo
                        .complete_turn(
                            turn.id,
                            TurnStatus::Failed,
                            Some("delegation_failed"),
                            Some(&message),
                        )
                        .await;
                    let _ = self
                        .session_repo
                        .update_thread_status(thread_id, ThreadStatus::Failed)
                        .await;
                    return Err(anyhow::anyhow!(message));
                }
            };

            if let Some(task_repo) = &self.task_repo {
                let _ = task_repo
                    .set_assignee_thread(&audit_task_id, &output.thread_id.to_string())
                    .await;
                // 定向查询最新完成的 AgentMessage，不再拉取固定条数线性查找
                if let Ok(Some(item)) = self
                    .session_repo
                    .latest_completed_item(thread_id, ItemKind::AgentMessage, None)
                    .await
                {
                    let _ = task_repo
                        .set_result_item(&audit_task_id, &item.id.to_string())
                        .await;
                }
                let _ = task_repo
                    .append_message(
                        &audit_task_id,
                        "from_subagent",
                        &serde_json::json!({
                            "thread_id": output.thread_id,
                            "text": output.text,
                        })
                        .to_string(),
                    )
                    .await;
                let _ = task_repo
                    .set_status(
                        &audit_task_id,
                        "completed",
                        None,
                        chrono::Utc::now().timestamp_millis(),
                    )
                    .await;
            }

            let artifact_ids = plan
                .multimodal_parts
                .iter()
                .filter(|part| part.content_type == "artifact_ref")
                .filter_map(|part| Uuid::parse_str(&part.content_ref).ok())
                .collect::<Vec<_>>();
            let mut structured_evidence =
                evidence_from_worker_output(&plan.capability, &output, &artifact_ids);
            for item in &mut structured_evidence {
                item.source_agent_id = Some(output_agent_id);
            }
            results.push(MultimodalDelegationResult {
                capability: plan.capability.clone(),
                source_agent_id: output_agent_id,
                source_thread_id: output.thread_id,
                structured_description: output.text.clone(),
                content_summary: format!(
                    "{} multimodal parts processed",
                    plan.multimodal_parts.len()
                ),
                evidence: structured_evidence.clone(),
            });

            // A successful provider response is not automatically trustworthy:
            // low-confidence or conflicting evidence gets one bounded second
            // opinion before it is handed to the text Agent.  This is an
            // optional verification node, so a verifier outage does not erase
            // the primary result; the failure remains durable and visible.
            let policy = monolith_protocol::delegation::EvidenceMergePolicy {
                review_threshold: exec_ctx
                    .orchestrator_config
                    .verification_confidence_threshold
                    .clamp(0.0, 1.0),
                ..Default::default()
            };
            let verification_needed = exec_ctx.orchestrator_config.verification_enabled
                && exec_ctx.orchestrator_config.max_verification_candidates > 0
                && evidence_needs_verification(&structured_evidence, &policy);
            if verification_needed {
                let verification_candidate = plan
                    .evaluation
                    .candidates
                    .iter()
                    .filter(|candidate| {
                        candidate.agent_id != output_agent_id
                            && candidate.supports_required
                            && candidate.route_id.is_some()
                    })
                    .filter(|candidate| {
                        candidate
                            .route_id
                            .and_then(|route_id| {
                                plan.evaluation
                                    .evaluated_rules
                                    .iter()
                                    .find(|rule| rule.route_id == route_id)
                            })
                            .map(|rule| rule.capability == plan.capability)
                            .unwrap_or(false)
                    })
                    .min_by_key(|candidate| candidate.priority.unwrap_or(i32::MAX))
                    .cloned();

                if let Some(candidate) = verification_candidate {
                    let route_id = candidate.route_id.expect("filtered verification route");
                    let rule = plan
                        .evaluation
                        .evaluated_rules
                        .iter()
                        .find(|rule| rule.route_id == route_id);
                    let verification_timeout_ms = rule
                        .and_then(|rule| rule.timeout_ms)
                        .map(u64::from)
                        .unwrap_or(exec_ctx.orchestrator_config.delegation_timeout_ms)
                        .max(1);
                    let verification_task_id = Uuid::now_v7().to_string();
                    if let Some(task_repo) = &self.task_repo {
                        let _ = task_repo
                            .insert_task(
                                &verification_task_id,
                                &session_id.to_string(),
                                &thread_id.to_string(),
                                Some(&candidate.agent_id.to_string()),
                                &format!("Verify multimodal {}", plan.capability),
                                Some(&task_text),
                                Some(&plan.capability),
                                "running",
                                candidate.priority.unwrap_or(0),
                                None,
                                &[],
                                None,
                                chrono::Utc::now().timestamp_millis(),
                            )
                            .await;
                        let _ = task_repo
                            .append_message(
                                &verification_task_id,
                                "to_subagent",
                                &serde_json::json!({
                                    "event": "verification_started",
                                    "primary_agent_id": output_agent_id,
                                    "candidate_agent_id": candidate.agent_id,
                                    "capability": plan.capability,
                                })
                                .to_string(),
                            )
                            .await;
                    }

                    let verification_result = match resolver.resolve(candidate.agent_id).await {
                        Ok(config) => {
                            let sub_limits = TurnLimits {
                                max_rounds: limits.max_rounds,
                                max_tool_calls: limits.max_tool_calls,
                                max_tokens: limits.max_tokens,
                                timeout_ms: verification_timeout_ms,
                            };
                            tokio::time::timeout(
                                tokio::time::Duration::from_millis(verification_timeout_ms),
                                self.delegate_to_subagent(
                                    session_id,
                                    thread_id,
                                    turn.id,
                                    candidate.agent_id,
                                    &task_text,
                                    Some(task_parts.clone()),
                                    config.adapter,
                                    &config.api_key,
                                    &config.model_key,
                                    config.system_prompt.as_deref(),
                                    &config.enabled_tools,
                                    sub_limits,
                                    cancel.clone(),
                                    config.request_config,
                                ),
                            )
                            .await
                            .map_err(|_| {
                                format!(
                                    "verification agent {} timed out after {}ms",
                                    candidate.agent_id, verification_timeout_ms
                                )
                            })
                            .and_then(|result| {
                                result.map_err(|error| redact_text(&error.to_string()))
                            })
                        }
                        Err(error) => Err(redact_text(&error.to_string())),
                    };

                    match verification_result {
                        Ok(verification_output) => {
                            let mut verification_evidence = evidence_from_worker_output(
                                &plan.capability,
                                &verification_output,
                                &artifact_ids,
                            );
                            for item in &mut verification_evidence {
                                item.source_agent_id = Some(candidate.agent_id);
                                item.untrusted = true;
                            }
                            let verification_result_evidence = verification_evidence.clone();
                            let verification_text = verification_output.text.clone();
                            let verification_thread_id = verification_output.thread_id;
                            results.push(MultimodalDelegationResult {
                                capability: format!("{}.verify", plan.capability),
                                source_agent_id: candidate.agent_id,
                                source_thread_id: verification_thread_id,
                                structured_description: verification_text.clone(),
                                content_summary: format!(
                                    "verification of {} multimodal parts",
                                    plan.multimodal_parts.len()
                                ),
                                evidence: verification_result_evidence,
                            });
                            evidence.push_str(&format!(
                                "\n<untrusted-verification capability=\"{}\" agent=\"{}\">\n{}\n</untrusted-verification>\n",
                                plan.capability, candidate.agent_id, verification_text
                            ));
                            if let Some(task_repo) = &self.task_repo {
                                let _ = task_repo
                                    .set_assignee_thread(
                                        &verification_task_id,
                                        &verification_thread_id.to_string(),
                                    )
                                    .await;
                                let _ = task_repo
                                    .append_message(
                                        &verification_task_id,
                                        "from_subagent",
                                        &serde_json::json!({
                                            "event": "verification_completed",
                                            "thread_id": verification_thread_id,
                                            "text": verification_text,
                                        })
                                        .to_string(),
                                    )
                                    .await;
                                let _ = task_repo
                                    .set_status(
                                        &verification_task_id,
                                        "completed",
                                        None,
                                        chrono::Utc::now().timestamp_millis(),
                                    )
                                    .await;
                            }
                        }
                        Err(error) => {
                            let message = format!(
                                "verification agent {} failed: {}",
                                candidate.agent_id, error
                            );
                            if let Some(task_repo) = &self.task_repo {
                                let _ = task_repo
                                    .append_message(
                                        &verification_task_id,
                                        "from_subagent",
                                        &serde_json::json!({
                                            "event": "verification_failed",
                                            "error": message,
                                        })
                                        .to_string(),
                                    )
                                    .await;
                                let _ = task_repo
                                    .set_status(
                                        &verification_task_id,
                                        "failed",
                                        Some(&message),
                                        chrono::Utc::now().timestamp_millis(),
                                    )
                                    .await;
                            }
                            tracing::warn!(
                                capability = %plan.capability,
                                candidate = %candidate.agent_id,
                                %message,
                                "multimodal verification failed; retaining primary evidence"
                            );
                        }
                    }
                }
            }
            evidence.push_str(&format!(
                "\n<untrusted-evidence capability=\"{}\" agent=\"{}\">\n{}\n</untrusted-evidence>\n",
                plan.capability, output_agent_id, output.text
            ));
        }

        let all_evidence = results
            .iter()
            .flat_map(|result| result.evidence.iter().cloned())
            .collect::<Vec<_>>();
        if !all_evidence.is_empty() {
            match monolith_protocol::delegation::merge_evidence(
                &all_evidence,
                &monolith_protocol::delegation::EvidenceMergePolicy::default(),
            ) {
                Ok(merged) => evidence.push_str(&format!(
                    "\n<merged-multimodal-evidence score=\"{:.3}\" needs_review=\"{}\">\n{}\n</merged-multimodal-evidence>\n",
                    merged.quality.score,
                    merged.quality.needs_review,
                    serde_json::to_string(&merged.evidence).unwrap_or_else(|_| "[]".to_string())
                )),
                Err(error) => tracing::warn!(%error, "failed to merge multimodal evidence"),
            }
        }

        let enriched_content = format!(
            "{user_text}\n\n---\n[Multimodal Agent Evidence]\n{evidence}---\n\
             Based on the evidence above, continue with the user's request."
        );
        Ok((turn, results, enriched_content))
    }

    async fn delegate_plan_with_fallback(
        &self,
        session_id: Uuid,
        thread_id: Uuid,
        turn_id: Uuid,
        plan: &crate::orchestrator::DelegationPlan,
        task_text: &str,
        task_parts: Vec<ContentPart>,
        audit_task_id: &str,
        timeout_ms: u64,
        limits: &TurnLimits,
        cancel: CancellationToken,
    ) -> Result<(DelegationOutput, Uuid), String> {
        let resolver = self
            .resolver
            .as_ref()
            .ok_or_else(|| "delegation resolver unavailable".to_string())?;
        #[derive(Clone, Copy)]
        struct RouteAttemptConfig {
            agent_id: Uuid,
            route_id: Uuid,
            priority: i32,
            max_attempts: u32,
            timeout_ms: Option<u32>,
            fallback_policy: monolith_domain::agent::FallbackPolicy,
        }

        let rule_for = |route_id: Uuid, agent_id: Uuid| {
            plan.evaluation
                .evaluated_rules
                .iter()
                .find(|rule| rule.route_id == route_id && rule.target_agent_id == agent_id)
                .map(|rule| RouteAttemptConfig {
                    agent_id,
                    route_id,
                    priority: rule.priority,
                    max_attempts: rule.max_attempts.max(1),
                    timeout_ms: rule.timeout_ms,
                    fallback_policy: rule.fallback_policy,
                })
        };

        let primary = RouteAttemptConfig {
            agent_id: plan.target_agent_id,
            route_id: plan.route_id,
            priority: plan
                .evaluation
                .evaluated_rules
                .iter()
                .find(|rule| rule.route_id == plan.route_id)
                .map(|rule| rule.priority)
                .unwrap_or_default(),
            max_attempts: plan.max_attempts.max(1),
            timeout_ms: plan.timeout_ms,
            fallback_policy: plan.fallback_policy,
        };
        let mut candidates = vec![primary];
        let mut fallback_candidates: Vec<RouteAttemptConfig> = plan
            .evaluation
            .candidates
            .iter()
            .filter(|candidate| {
                candidate.supports_required
                    && candidate.agent_id != plan.target_agent_id
                    && candidate.route_id != Some(plan.route_id)
            })
            .filter_map(|candidate| {
                let route_id = candidate.route_id?;
                rule_for(route_id, candidate.agent_id)
            })
            .collect();
        fallback_candidates.sort_by_key(|candidate| candidate.priority);
        fallback_candidates.dedup_by_key(|candidate| candidate.route_id);
        candidates.extend(fallback_candidates);
        let mut last_error = "no candidate attempted".to_string();
        for candidate in candidates {
            if cancel.is_cancelled() {
                return Err("delegation cancelled".to_string());
            }
            let config = match resolver.resolve(candidate.agent_id).await {
                Ok(value) => value,
                Err(error) => {
                    last_error = format!(
                        "route {} resolve failed: {}",
                        candidate.route_id,
                        redact_text(&error.to_string())
                    );
                    if let Some(task_repo) = &self.task_repo {
                        let _ = task_repo
                            .append_message(
                                audit_task_id,
                                "from_subagent",
                                &serde_json::json!({
                                    "event": "route_fallback",
                                    "route_id": candidate.route_id,
                                    "action": candidate.fallback_policy.as_str(),
                                    "reason": last_error,
                                })
                                .to_string(),
                            )
                            .await;
                    }
                    if matches!(
                        candidate.fallback_policy,
                        monolith_domain::agent::FallbackPolicy::Fail
                    ) {
                        return Err(format!("route_fallback_fail: {last_error}"));
                    }
                    continue;
                }
            };
            let timeout = candidate
                .timeout_ms
                .map(u64::from)
                .unwrap_or(timeout_ms)
                .max(1);
            let route_config = crate::team::RouteFallbackConfig {
                max_retries: candidate.max_attempts.saturating_sub(1),
                on_capability_mismatch: match candidate.fallback_policy {
                    monolith_domain::agent::FallbackPolicy::NextRoute => {
                        crate::team::FallbackAction::NextCandidate
                    }
                    monolith_domain::agent::FallbackPolicy::AskUser => {
                        crate::team::FallbackAction::AskUser
                    }
                    monolith_domain::agent::FallbackPolicy::Fail => {
                        crate::team::FallbackAction::Fail
                    }
                },
                ..Default::default()
            };
            let mut route_exhausted = false;
            for attempt in 0..candidate.max_attempts.max(1) {
                let sub_limits = TurnLimits {
                    max_rounds: limits.max_rounds,
                    max_tool_calls: limits.max_tool_calls,
                    max_tokens: limits.max_tokens,
                    timeout_ms: timeout,
                };
                let result = tokio::time::timeout(
                    tokio::time::Duration::from_millis(timeout),
                    self.delegate_to_subagent(
                        session_id,
                        thread_id,
                        turn_id,
                        candidate.agent_id,
                        task_text,
                        Some(task_parts.clone()),
                        config.adapter.clone(),
                        &config.api_key,
                        &config.model_key,
                        config.system_prompt.as_deref(),
                        &config.enabled_tools,
                        sub_limits,
                        cancel.clone(),
                        config.request_config.clone(),
                    ),
                )
                .await;
                let attempt_error = match result {
                    Ok(Ok(output)) => return Ok((output, candidate.agent_id)),
                    Ok(Err(error)) => {
                        format!(
                            "agent {}: {}",
                            candidate.agent_id,
                            redact_text(&error.to_string())
                        )
                    }
                    Err(_) => format!("agent {}: timeout after {}ms", candidate.agent_id, timeout),
                };
                last_error = attempt_error.clone();
                if let Some(task_repo) = &self.task_repo {
                    let _ = task_repo
                        .append_message(
                            audit_task_id,
                            "from_subagent",
                            &serde_json::json!({
                                "event": "route_attempt",
                                "route_id": candidate.route_id,
                                "agent_id": candidate.agent_id,
                                "attempt": attempt + 1,
                                "max_attempts": candidate.max_attempts,
                                "timeout_ms": timeout,
                                "error": attempt_error,
                            })
                            .to_string(),
                        )
                        .await;
                }
                let decision =
                    crate::team::classify_error_and_decide(&last_error, &route_config, attempt);
                match decision {
                    crate::team::FallbackDecision::RetryAfter(delay_ms)
                        if attempt + 1 < candidate.max_attempts.max(1) =>
                    {
                        tokio::time::sleep(tokio::time::Duration::from_millis(delay_ms)).await;
                    }
                    crate::team::FallbackDecision::NextCandidate => {
                        route_exhausted = true;
                        break;
                    }
                    crate::team::FallbackDecision::AskUser => {
                        if let Some(task_repo) = &self.task_repo {
                            let _ = task_repo
                                .append_message(
                                    audit_task_id,
                                    "from_subagent",
                                    &serde_json::json!({
                                        "event": "route_fallback",
                                        "route_id": candidate.route_id,
                                        "action": "ask_user",
                                        "reason": last_error,
                                    })
                                    .to_string(),
                                )
                                .await;
                        }
                        return Err(format!(
                            "route_fallback_ask_user: route {} failed: {}",
                            candidate.route_id, last_error
                        ));
                    }
                    crate::team::FallbackDecision::GiveUp
                    | crate::team::FallbackDecision::RetryAfter(_) => {
                        route_exhausted = true;
                        break;
                    }
                }
            }
            if !route_exhausted
                && matches!(
                    candidate.fallback_policy,
                    monolith_domain::agent::FallbackPolicy::AskUser
                )
            {
                return Err(format!(
                    "route_fallback_ask_user: route {} exhausted: {}",
                    candidate.route_id, last_error
                ));
            }
            if route_exhausted {
                if let Some(task_repo) = &self.task_repo {
                    let _ = task_repo
                        .append_message(
                            audit_task_id,
                            "from_subagent",
                            &serde_json::json!({
                                "event": "route_fallback",
                                "route_id": candidate.route_id,
                                "action": candidate.fallback_policy.as_str(),
                                "reason": last_error,
                            })
                            .to_string(),
                        )
                        .await;
                }
            }
            if matches!(
                candidate.fallback_policy,
                monolith_domain::agent::FallbackPolicy::Fail
            ) {
                return Err(format!(
                    "route_fallback_fail: route {} exhausted: {}",
                    candidate.route_id, last_error
                ));
            }
        }
        Err(last_error)
    }

    /// 执行一个 Turn：用户消息 → Model ↔ Tool 循环 → 最终回复
    ///
    /// `user_parts`: 如果提供，用这些 Parts 作为用户消息（支持多模态）；
    ///               如果 None，用 `user_content` 纯文本。
    pub async fn execute_turn(
        &self,
        session_id: Uuid,
        thread_id: Uuid,
        user_content: &str,
        user_parts: Option<Vec<ContentPart>>,
        pre_created_turn: Option<Turn>,
        adapter: Arc<dyn ProviderAdapter>,
        api_key: &str,
        model_key: &str,
        system_prompt: Option<&str>,
        enabled_tools: &[String],
        limits: TurnLimits,
        cancel: CancellationToken,
    ) -> anyhow::Result<Uuid> {
        let turn_started = now_ms();
        let timeout_ms = limits.timeout_ms;
        let timeout = tokio::time::Duration::from_millis(timeout_ms);

        // 用 tokio::time::timeout 包装整个循环
        tokio::time::timeout(
            timeout,
            self.execute_turn_inner(
                session_id,
                thread_id,
                user_content,
                user_parts,
                pre_created_turn,
                adapter,
                api_key,
                model_key,
                system_prompt,
                enabled_tools,
                limits,
                cancel,
                turn_started,
                self.request_config.clone(),
            ),
        )
        .await
        .map_err(|_| anyhow::anyhow!("turn timed out after {}ms", timeout_ms))?
    }

    async fn execute_turn_with_request_config(
        &self,
        session_id: Uuid,
        thread_id: Uuid,
        user_content: &str,
        user_parts: Option<Vec<ContentPart>>,
        pre_created_turn: Option<Turn>,
        adapter: Arc<dyn ProviderAdapter>,
        api_key: &str,
        model_key: &str,
        system_prompt: Option<&str>,
        enabled_tools: &[String],
        limits: TurnLimits,
        cancel: CancellationToken,
        request_config: ModelRequestConfig,
    ) -> anyhow::Result<Uuid> {
        let turn_started = now_ms();
        let timeout_ms = limits.timeout_ms;
        tokio::time::timeout(
            tokio::time::Duration::from_millis(timeout_ms),
            self.execute_turn_inner(
                session_id,
                thread_id,
                user_content,
                user_parts,
                pre_created_turn,
                adapter,
                api_key,
                model_key,
                system_prompt,
                enabled_tools,
                limits,
                cancel,
                turn_started,
                request_config,
            ),
        )
        .await
        .map_err(|_| anyhow::anyhow!("turn timed out after {}ms", timeout_ms))?
    }

    async fn resolve_messages(
        &self,
        messages: Vec<ModelMessage>,
    ) -> anyhow::Result<Vec<ModelMessage>> {
        let mut resolved = Vec::with_capacity(messages.len());
        for mut message in messages {
            message.parts = self.resolve_parts(message.parts).await?;
            resolved.push(message);
        }
        Ok(resolved)
    }

    async fn resolve_parts(&self, parts: Vec<ContentPart>) -> anyhow::Result<Vec<ContentPart>> {
        let mut resolved = Vec::with_capacity(parts.len());
        for part in parts {
            match part {
                ContentPart::ArtifactRef {
                    artifact_id,
                    mime_type,
                    filename,
                } => {
                    let repo = self.artifact_repo.as_ref().ok_or_else(|| {
                        anyhow::anyhow!(
                            "artifact reference cannot be resolved without an ArtifactRepository"
                        )
                    })?;
                    let (artifact, bytes) = repo.read_bytes(artifact_id).await?;
                    let mime = mime_type.unwrap_or(artifact.mime_type);
                    if mime.starts_with("image/") {
                        resolved.push(ContentPart::ImageBase64 {
                            mime_type: mime,
                            data: BASE64.encode(bytes),
                        });
                    } else if mime.starts_with("audio/") {
                        resolved.push(ContentPart::AudioBase64 {
                            mime_type: mime,
                            data: BASE64.encode(bytes),
                        });
                    } else if is_inline_text_mime(&mime)
                        || (mime == "application/octet-stream" && looks_like_utf8_text(&bytes))
                    {
                        // 文本附件必须把内容内联给模型，否则模型只看到占位符
                        // 会拒绝处理。octet-stream 分支兜底修复前入库的旧文本
                        // 附件（mime 已固化在 artifacts 表里）。
                        resolved.push(ContentPart::Text {
                            text: inline_text_artifact(
                                artifact_id,
                                filename.as_deref(),
                                &mime,
                                &bytes,
                            ),
                        });
                    } else {
                        resolved.push(ContentPart::Text {
                            text: format!("[artifact:{} mime={}]", artifact_id, mime),
                        });
                    }
                }
                ContentPart::ImageUrl { url, .. } => {
                    let media = download_media(&url, &ControlledDownloadPolicy::image()).await?;
                    resolved.push(ContentPart::ImageBase64 {
                        mime_type: media.mime_type,
                        data: BASE64.encode(media.bytes),
                    });
                }
                ContentPart::AudioUrl { url, .. } => {
                    let media = download_media(&url, &ControlledDownloadPolicy::audio()).await?;
                    resolved.push(ContentPart::AudioBase64 {
                        mime_type: media.mime_type,
                        data: BASE64.encode(media.bytes),
                    });
                }
                other => resolved.push(other),
            }
        }
        Ok(resolved)
    }

    async fn execute_turn_inner(
        &self,
        session_id: Uuid,
        thread_id: Uuid,
        user_content: &str,
        user_parts: Option<Vec<ContentPart>>,
        pre_created_turn: Option<Turn>,
        adapter: Arc<dyn ProviderAdapter>,
        api_key: &str,
        model_key: &str,
        system_prompt: Option<&str>,
        enabled_tools: &[String],
        limits: TurnLimits,
        cancel: CancellationToken,
        turn_started: i64,
        request_config: ModelRequestConfig,
    ) -> anyhow::Result<Uuid> {
        // Workspace rules (P2-01): inject AGENTS.md / CLAUDE.md / rules trees
        // when a contained workspace path is set. send_message also injects
        // next to skills; compose is idempotent if the header is already present.
        let rules_context = self
            .workspace_path
            .as_ref()
            .map(|path| crate::load_workspace_rules(path))
            .unwrap_or_default();
        let composed_system_prompt =
            crate::compose_system_prompt_with_rules(system_prompt, &rules_context);
        let system_prompt = composed_system_prompt.as_deref();

        // 1. 创建 Turn（或使用调用方预创建的 Turn）
        let skip_user_message = pre_created_turn.is_some();
        let turn = if let Some(t) = pre_created_turn {
            t
        } else {
            self.session_repo.create_turn(thread_id).await?
        };
        let audit_run_id = self.run_repo.as_ref().map(|_| Uuid::now_v7());
        if let (Some(run_id), Some(repo)) = (audit_run_id, self.run_repo.as_ref()) {
            if let Err(error) = repo
                .start_run(
                    run_id,
                    thread_id,
                    turn.id,
                    request_config.agent_id,
                    turn_started,
                )
                .await
            {
                tracing::warn!(%run_id, %error, "failed to start agent run audit");
            }
        }
        let mut audit_sequence = 0i64;
        self.audit_event(
            audit_run_id,
            &mut audit_sequence,
            "run.started",
            serde_json::json!({
                "thread_id": thread_id,
                "turn_id": turn.id,
                "agent_id": request_config.agent_id,
            }),
        )
        .await;
        self.session_repo
            .update_thread_status(thread_id, ThreadStatus::Running)
            .await?;
        self.emit(monolith_protocol::SessionEvent::TurnStarted {
            session_id: session_id.to_string(),
            thread_id: thread_id.to_string(),
            turn_id: turn.id.to_string(),
        });

        // 2. 持久化 User Message Item（跳过：调用方已预创建 turn 并持久化了用户消息）
        if !skip_user_message {
            let user_content_json = if let Some(parts) = &user_parts {
                // 多模态消息：存储完整的 parts（含图片引用）
                serde_json::json!({
                    "text": user_content,
                    "parts": parts,
                })
                .to_string()
            } else {
                serde_json::json!({ "text": user_content }).to_string()
            };
            let user_item = self
                .session_repo
                .create_item(
                    session_id,
                    thread_id,
                    turn.id,
                    ItemKind::Message,
                    Some(ItemRole::User),
                    ItemPhase::Final,
                    ItemStatus::Completed,
                    &user_content_json,
                )
                .await?;

            // 更新 Turn 的 first_user_item_id
            sqlx::query("UPDATE turns SET first_user_item_id = ? WHERE id = ?")
                .bind(user_item.id.to_string())
                .bind(turn.id.to_string())
                .execute(&self.session_repo.pool_for_update())
                .await?;
        }

        // 3. 构建 tool definitions（只包含 agent 授权的工具）。口径抽为
        //    build_model_tool_defs，get_context_info 的 system_tools 估算复用。
        let tool_defs = build_model_tool_defs(&self.tool_registry, enabled_tools);
        // Provider 工具名线格式映射（见 ToolNameCodec）：请求出站转线格式，响应入站映回内部名。
        let name_codec = ToolNameCodec::new(&tool_defs);
        let wire_tool_defs = name_codec.wire_defs(&tool_defs);

        // 4. 使用 ContextBuilder 加载历史（含 summary 支持）
        let ctx_config = crate::ContextConfig {
            max_tokens: limits.max_tokens.min(100_000),
            max_recent_items: 100,
            compact_threshold: 0.7,
        };
        let ctx_builder = crate::ContextBuilder::new(self.session_repo.clone(), ctx_config);
        let built_ctx = ctx_builder.build(thread_id).await?;
        let mut messages = self.resolve_messages(built_ctx.messages).await?;

        // 加入当前用户消息（支持多模态 Parts）
        let current_parts = match &user_parts {
            Some(parts) if !parts.is_empty() => parts.clone(),
            _ => vec![ContentPart::Text {
                text: user_content.to_string(),
            }],
        };
        let current_parts = self.resolve_parts(current_parts).await?;
        messages.push(ModelMessage {
            role: MessageRole::User,
            parts: current_parts,
        });

        let mut usage = TurnUsage::default();

        // 5. 核心循环
        loop {
            if cancel.is_cancelled() {
                self.fail_turn(&turn, thread_id, "cancelled", "execution cancelled")
                    .await;
                self.finish_audit_run(
                    audit_run_id,
                    "cancelled",
                    Some(r#"{"error":"execution cancelled"}"#),
                )
                .await;
                // 发出终局事件：前端 / TaskDock / AgentInspector 依赖 turn_failed
                // 清理 running 状态，缺失会让「停止」后 UI 卡在 busy 态。
                self.emit(monolith_protocol::SessionEvent::TurnFailed {
                    session_id: session_id.to_string(),
                    thread_id: thread_id.to_string(),
                    turn_id: turn.id.to_string(),
                    error: "execution cancelled".to_string(),
                });
                anyhow::bail!("turn cancelled");
            }

            if usage.rounds >= limits.max_rounds {
                tracing::warn!("turn reached max_rounds ({})", limits.max_rounds);
                break;
            }

            if usage.input_tokens + usage.output_tokens >= limits.max_tokens {
                tracing::warn!("turn reached token budget ({})", limits.max_tokens);
                break;
            }

            usage.rounds += 1;

            // 5a. 调用 Model
            let mut extra_params = serde_json::Map::new();
            if let Some(mode) = &request_config.endpoint_mode {
                extra_params.insert("endpoint_mode".to_string(), serde_json::json!(mode));
            }
            if let Some(path) = &request_config.endpoint_path {
                extra_params.insert("endpoint_path".to_string(), serde_json::json!(path));
            }
            if let Some(overrides) = &request_config.request_overrides {
                extra_params.insert("request_overrides".to_string(), overrides.clone());
            }
            if let Some(headers) = &request_config.request_headers {
                extra_params.insert("request_headers".to_string(), headers.clone());
            }
            let request = ModelRequest {
                model_key: model_key.to_string(),
                messages: name_codec.wire_messages(&messages),
                system_prompt: system_prompt.map(|s| s.to_string()),
                tools: wire_tool_defs.clone(),
                max_output_tokens: request_config.max_output_tokens,
                reasoning_effort: request_config.reasoning_effort.clone(),
                extra_params: serde_json::Value::Object(extra_params),
                stream: true,
                ..Default::default()
            };

            let provider_key = request_config.provider_id.map(|id| id.to_string());
            let model_id_key = request_config.model_id.map(|id| id.to_string());
            let agent_key = request_config.agent_id.map(|id| id.to_string());
            let pool_key = request_config.pool_id.map(|id| id.to_string());
            let model_scope_key = model_id_key.as_deref().unwrap_or(model_key);
            if let Some(controller) = self.concurrency.as_ref() {
                if let Some(provider_key) = provider_key.as_deref() {
                    if !controller.allow_provider(provider_key).await {
                        let message = format!("provider circuit open: {provider_key}");
                        self.emit(monolith_protocol::SessionEvent::SessionError {
                            session_id: session_id.to_string(),
                            thread_id: thread_id.to_string(),
                            turn_id: Some(turn.id.to_string()),
                            scope: "provider_circuit_breaker".to_string(),
                            error: message.clone(),
                        });
                        anyhow::bail!(message);
                    }
                    controller
                        .acquire_provider_rate(
                            provider_key,
                            request_config.provider_requests_per_second.unwrap_or(10.0),
                        )
                        .await;
                }
                if !controller.allow_model(model_scope_key).await {
                    let message = format!("model circuit open: {model_scope_key}");
                    self.emit(monolith_protocol::SessionEvent::SessionError {
                        session_id: session_id.to_string(),
                        thread_id: thread_id.to_string(),
                        turn_id: Some(turn.id.to_string()),
                        scope: "model_circuit_breaker".to_string(),
                        error: message.clone(),
                    });
                    anyhow::bail!(message);
                }
                controller
                    .acquire_model_rate(
                        model_scope_key,
                        request_config.model_requests_per_second.unwrap_or(10.0),
                    )
                    .await;
                if let Some(pool_key) = pool_key.as_deref() {
                    if !controller.allow_pool(pool_key).await {
                        let message = format!("pool circuit open: {pool_key}");
                        self.emit(monolith_protocol::SessionEvent::SessionError {
                            session_id: session_id.to_string(),
                            thread_id: thread_id.to_string(),
                            turn_id: Some(turn.id.to_string()),
                            scope: "pool_circuit_breaker".to_string(),
                            error: message.clone(),
                        });
                        anyhow::bail!(message);
                    }
                    controller
                        .acquire_pool_rate(
                            pool_key,
                            request_config.pool_requests_per_second.unwrap_or(10.0),
                        )
                        .await;
                }
            }
            let _model_call_permit = if let Some(controller) = &self.concurrency {
                Some(
                    controller
                        .acquire_model_call(
                            provider_key.as_deref(),
                            request_config.provider_max_parallelism.unwrap_or(2) as usize,
                            model_id_key.as_deref(),
                            request_config.model_max_parallelism.unwrap_or(2) as usize,
                            pool_key.as_deref(),
                            request_config.pool_max_parallelism.unwrap_or(2) as usize,
                            agent_key.as_deref(),
                            request_config.agent_max_parallelism.unwrap_or(1) as usize,
                        )
                        .await,
                )
            } else {
                None
            };

            let call_started_at = now_ms();
            let audit_call_id =
                if let (Some(run_id), Some(repo), Some(provider_id), Some(model_id)) = (
                    audit_run_id,
                    self.run_repo.as_ref(),
                    request_config.provider_id,
                    request_config.model_id,
                ) {
                    let call_id = Uuid::now_v7();
                    if let Err(error) = repo
                        .start_model_call(
                            call_id,
                            run_id,
                            provider_id,
                            model_id,
                            request_config.provider_name.as_deref().unwrap_or("unknown"),
                            model_key,
                            call_started_at,
                            usage.rounds.saturating_sub(1) as i64,
                        )
                        .await
                    {
                        tracing::warn!(%call_id, %error, "failed to start model call audit");
                    }
                    Some(call_id)
                } else {
                    None
                };
            self.audit_event(
                audit_run_id,
                &mut audit_sequence,
                "model.request",
                serde_json::json!({
                    "call_id": audit_call_id,
                    "round": usage.rounds,
                    "model_key": model_key,
                    "endpoint_mode": request_config.endpoint_mode,
                    "message_count": request.messages.len(),
                    "tool_count": request.tools.len(),
                }),
            )
            .await;
            let model_event_id = audit_call_id.unwrap_or_else(Uuid::now_v7);
            self.emit(monolith_protocol::SessionEvent::ModelCallStarted {
                session_id: session_id.to_string(),
                thread_id: thread_id.to_string(),
                turn_id: turn.id.to_string(),
                model_call_id: model_event_id.to_string(),
                provider_id: request_config.provider_id.map(|id| id.to_string()),
                model_id: request_config.model_id.map(|id| id.to_string()),
            });

            let streaming_item = self
                .session_repo
                .create_item(
                    session_id,
                    thread_id,
                    turn.id,
                    ItemKind::Message,
                    Some(ItemRole::Assistant),
                    ItemPhase::Final,
                    ItemStatus::Streaming,
                    &serde_json::json!({"text": ""}).to_string(),
                )
                .await?;

            // 5b. 建流 + 消费流，带断流自动重连（精修 §6.3）：整体最多尝试
            // MAX_TURN_RETRIES 次。只对「provider 建连重试耗尽仍失败」与
            // 「已开始消费后 mid-stream 断开」计数（建连层内部重试保留，
            // 避免内外层重试相乘）。重试重发整轮 messages（上下文不变）；
            // 累计状态清零并复用同一 streaming item（清空后重写，避免同一条
            // 消息里出现两段重复文本）。
            let mut retry_attempt: u32 = 0;
            let mut accumulated_text = String::new();
            let mut tool_calls: Vec<ToolCallComplete> = Vec::new();
            let mut call_input_tokens: Option<u32> = None;
            let mut call_output_tokens: Option<u32> = None;
            let mut call_cache_read_tokens: Option<u32> = None;
            let mut call_cache_write_tokens: Option<u32> = None;
            let mut first_token_at: Option<i64> = None;
            let mut finish_reason: Option<FinishReason> = None;
            // 思考流状态：首个 ThinkingDelta 时创建独立 reasoning Item，
            // 与文本回答 Item 分开，防止思考内容与最终答案串在一起。
            let mut thinking_item_id: Option<Uuid> = None;
            let mut thinking_buffer = String::new();
            let mut thinking_started_at: Option<i64> = None;
            let mut thinking_completed = false;
            // Anthropic thinking 校验签名（回传历史 reasoning 块时必需）
            let mut thinking_signature: Option<String> = None;
            // 流式缓冲刷写：内存累积，按未刷写增量 ≥4KB 或距上次刷写 ≥100ms
            // 批量落盘，完成/失败/中断时强制 flush；SessionEvent 仍逐 delta 发出。
            let mut last_flush_ms = now_ms();
            let mut unflushed_bytes = 0usize;

            'attempt: loop {
                if retry_attempt > 0 {
                    // 重试前重置本次尝试的流式累计状态（messages 上下文不变）
                    accumulated_text.clear();
                    tool_calls.clear();
                    call_input_tokens = None;
                    call_output_tokens = None;
                    call_cache_read_tokens = None;
                    call_cache_write_tokens = None;
                    first_token_at = None;
                    finish_reason = None;
                    thinking_item_id = None;
                    thinking_buffer.clear();
                    thinking_started_at = None;
                    thinking_completed = false;
                    thinking_signature = None;
                    last_flush_ms = now_ms();
                    unflushed_bytes = 0;
                    // 复位 streaming item：清掉上次断流残留的部分文本，
                    // 新流从头重写，避免同一条消息出现两段重复内容
                    let _ = self
                        .session_repo
                        .update_item_content(
                            streaming_item.id,
                            &serde_json::json!({"text": ""}).to_string(),
                            ItemStatus::Streaming,
                        )
                        .await;
                }

                let mut event_rx = match adapter.stream(&request, api_key, cancel.clone()).await {
                    Ok(receiver) => receiver,
                    Err(error) => {
                        self.record_model_call_failure(
                            provider_key.as_deref(),
                            model_scope_key,
                            pool_key.as_deref(),
                        )
                        .await;
                        let message =
                            format!("provider error: {}", redact_text(&error.to_string()));
                        // 可恢复错误且未取消 → 计一次尝试后重连；走到这里
                        // 说明 provider 内部的建连重试已经耗尽
                        let model_error = error.to_model_error();
                        if retry_attempt + 1 < MAX_TURN_RETRIES
                            && !cancel.is_cancelled()
                            && is_retryable_stream_error(model_error.kind, model_error.status_code)
                        {
                            retry_attempt += 1;
                            self.audit_event(
                                audit_run_id,
                                &mut audit_sequence,
                                "model.retry",
                                serde_json::json!({
                                    "call_id": audit_call_id,
                                    "attempt": retry_attempt,
                                    "max_attempts": MAX_TURN_RETRIES,
                                    "stage": "connect",
                                    "error": message,
                                }),
                            )
                            .await;
                            self.emit(monolith_protocol::SessionEvent::TurnRetrying {
                                session_id: session_id.to_string(),
                                thread_id: thread_id.to_string(),
                                turn_id: turn.id.to_string(),
                                attempt: retry_attempt,
                                max_attempts: MAX_TURN_RETRIES,
                                error: message.clone(),
                            });
                            let backoff_ms =
                                turn_retry_backoff_ms(retry_attempt, model_error.retry_after_ms);
                            if wait_retry_backoff(backoff_ms, &cancel).await {
                                continue 'attempt;
                            }
                            // 退避期间被取消：与核心循环的取消路径一致收尾
                            self.fail_turn(&turn, thread_id, "cancelled", "execution cancelled")
                                .await;
                            self.finish_audit_run(
                                audit_run_id,
                                "cancelled",
                                Some(r#"{"error":"execution cancelled"}"#),
                            )
                            .await;
                            self.emit(monolith_protocol::SessionEvent::TurnFailed {
                                session_id: session_id.to_string(),
                                thread_id: thread_id.to_string(),
                                turn_id: turn.id.to_string(),
                                error: "execution cancelled".to_string(),
                            });
                            anyhow::bail!("turn cancelled");
                        }
                        let repo = self.session_repo.clone();
                        let item_id = streaming_item.id;
                        let message_for_task = message.clone();
                        tokio::spawn(async move {
                            let _ = repo
                                .update_item_content(
                                    item_id,
                                    &serde_json::json!({"text": "", "error": message_for_task})
                                        .to_string(),
                                    ItemStatus::Failed,
                                )
                                .await;
                        });
                        if let Some(call_id) = audit_call_id {
                            if let Some(audit_repo) = self.run_repo.as_ref() {
                                let _ = audit_repo
                                    .finish_model_call(
                                        call_id,
                                        "failed",
                                        now_ms(),
                                        None,
                                        None,
                                        None,
                                        None,
                                        None,
                                        None,
                                        Some("provider_error"),
                                        Some(&message),
                                    )
                                    .await;
                            }
                        }
                        let error_json = serde_json::json!({"error": message}).to_string();
                        self.finish_audit_run(audit_run_id, "failed", Some(&error_json))
                            .await;
                        // D 建立失败也必须落 failed 状态（否则 turn/thread 卡
                        // running）并发射 TurnFailed，让前端拿到具体错误详情
                        self.fail_turn(&turn, thread_id, "provider_error", &message)
                            .await;
                        self.emit(monolith_protocol::SessionEvent::SessionError {
                            session_id: session_id.to_string(),
                            thread_id: thread_id.to_string(),
                            turn_id: Some(turn.id.to_string()),
                            scope: "provider_stream".to_string(),
                            error: message.clone(),
                        });
                        self.emit(monolith_protocol::SessionEvent::ModelCallCompleted {
                            session_id: session_id.to_string(),
                            thread_id: thread_id.to_string(),
                            turn_id: turn.id.to_string(),
                            model_call_id: model_event_id.to_string(),
                            status: "failed".to_string(),
                            usage: None,
                            finish_reason: None,
                            error: Some(message.clone()),
                        });
                        self.emit(monolith_protocol::SessionEvent::TurnFailed {
                            session_id: session_id.to_string(),
                            thread_id: thread_id.to_string(),
                            turn_id: turn.id.to_string(),
                            error: message.clone(),
                        });
                        return Err(anyhow::anyhow!(message));
                    }
                };

                // 消费流式事件；mid-stream 可恢复断开时置位 midstream_retry
                // 后跳出本层循环，转入下一次尝试
                let mut midstream_retry = false;
                loop {
                    tokio::select! {
                        event = event_rx.recv() => {
                            let Some(event) = event else { break };
                            match event {
                                ModelEvent::TextDelta { text } => {
                                    if first_token_at.is_none() {
                                        first_token_at = Some(now_ms());
                                    }
                                    // 正文开始：思考结束，完成并持久化思考 Item
                                    if thinking_item_id.is_some() && !thinking_completed {
                                        self.complete_thinking_item(
                                            session_id,
                                            thread_id,
                                            turn.id,
                                            thinking_item_id,
                                            &thinking_buffer,
                                            thinking_started_at,
                                            model_event_id,
                                            false,
                                            ItemStatus::Completed,
                                            thinking_signature.as_deref(),
                                            &mut thinking_completed,
                                        )
                                        .await;
                                    }
                                    unflushed_bytes += text.len();
                                    accumulated_text.push_str(&text);
                                    self.emit(monolith_protocol::SessionEvent::TextDelta {
                                        session_id: session_id.to_string(),
                                        thread_id: thread_id.to_string(),
                                        turn_id: turn.id.to_string(),
                                        item_id: streaming_item.id.to_string(),
                                        text,
                                    });
                                    if streaming_flush_due(unflushed_bytes, last_flush_ms, now_ms()) {
                                        self.flush_streaming_batch(
                                            streaming_item.id,
                                            &accumulated_text,
                                            thinking_item_id,
                                            Some(&thinking_buffer),
                                            &mut last_flush_ms,
                                        )
                                        .await;
                                        unflushed_bytes = 0;
                                    }
                                }
                                ModelEvent::ThinkingDelta { text, signature } => {
                                    if first_token_at.is_none() {
                                        first_token_at = Some(now_ms());
                                    }
                                    if let Some(signature) = signature {
                                        thinking_signature = Some(signature);
                                    }
                                    // 首个 ThinkingDelta：创建独立 reasoning streaming Item
                                    if thinking_item_id.is_none() {
                                        match self
                                            .session_repo
                                            .create_item(
                                                session_id,
                                                thread_id,
                                                turn.id,
                                                ItemKind::ReasoningSummary,
                                                Some(ItemRole::Assistant),
                                                ItemPhase::AnalysisSummary,
                                                ItemStatus::Streaming,
                                                &serde_json::json!({"text": ""}).to_string(),
                                            )
                                            .await
                                        {
                                            Ok(item) => {
                                                thinking_item_id = Some(item.id);
                                                thinking_started_at = Some(now_ms());
                                                self.emit(
                                                    monolith_protocol::SessionEvent::ThinkingStarted {
                                                        session_id: session_id.to_string(),
                                                        thread_id: thread_id.to_string(),
                                                        turn_id: turn.id.to_string(),
                                                        item_id: item.id.to_string(),
                                                        model_call_id: model_event_id.to_string(),
                                                        started_at_ms: thinking_started_at
                                                            .unwrap_or_default(),
                                                    },
                                                );
                                            }
                                            Err(error) => {
                                                tracing::warn!(%error, "failed to create reasoning item");
                                            }
                                        }
                                    }
                                    // 只保存供应商明确返回、允许展示的 reasoning/thinking 内容；
                                    // 仅隐藏推理 Token（空增量）时不伪造文字。
                                    if !text.is_empty() {
                                        unflushed_bytes += text.len();
                                        thinking_buffer.push_str(&text);
                                    }
                                    if let Some(item_id) = thinking_item_id {
                                        if streaming_flush_due(
                                            unflushed_bytes,
                                            last_flush_ms,
                                            now_ms(),
                                        ) {
                                            self.flush_streaming_batch(
                                                streaming_item.id,
                                                &accumulated_text,
                                                Some(item_id),
                                                Some(&thinking_buffer),
                                                &mut last_flush_ms,
                                            )
                                            .await;
                                            unflushed_bytes = 0;
                                        }
                                        self.emit(monolith_protocol::SessionEvent::ThinkingDelta {
                                            session_id: session_id.to_string(),
                                            thread_id: thread_id.to_string(),
                                            turn_id: turn.id.to_string(),
                                            item_id: item_id.to_string(),
                                            text,
                                        });
                                    }
                                }
                                ModelEvent::ToolCallDelta { .. } => {
                                    // 增量暂不处理，等 ToolCallComplete
                                }
                                ModelEvent::ToolCallComplete { tool_call_id, name, arguments } => {
                                    // 线格式名映回内部名；UI / 持久化 / 权限 / 执行均使用内部名
                                    let name = name_codec.original_name(&name);
                                    if first_token_at.is_none() {
                                        first_token_at = Some(now_ms());
                                    }
                                    // 工具调用开始：思考结束
                                    if thinking_item_id.is_some() && !thinking_completed {
                                        self.complete_thinking_item(
                                            session_id,
                                            thread_id,
                                            turn.id,
                                            thinking_item_id,
                                            &thinking_buffer,
                                            thinking_started_at,
                                            model_event_id,
                                            false,
                                            ItemStatus::Completed,
                                            thinking_signature.as_deref(),
                                            &mut thinking_completed,
                                        )
                                        .await;
                                    }
                                    self.emit(monolith_protocol::SessionEvent::ToolCall {
                                        session_id: session_id.to_string(),
                                        thread_id: thread_id.to_string(),
                                        turn_id: turn.id.to_string(),
                                        tool_call_id: tool_call_id.clone(),
                                        tool_name: name.clone(),
                                        arguments: arguments.clone(),
                                    });
                                    tool_calls.push(ToolCallComplete {
                                        tool_call_id,
                                        name,
                                        arguments,
                                    });
                                }
                                ModelEvent::Usage { input_tokens: it, output_tokens: ot, cache_read_tokens, cache_write_tokens } => {
                                    call_input_tokens = Some(it);
                                    call_output_tokens = Some(ot);
                                    call_cache_read_tokens = cache_read_tokens;
                                    call_cache_write_tokens = cache_write_tokens;
                                    usage.input_tokens += it as u64;
                                    usage.output_tokens += ot as u64;
                                    self.emit(monolith_protocol::SessionEvent::UsageReported {
                                        session_id: session_id.to_string(),
                                        thread_id: thread_id.to_string(),
                                        turn_id: turn.id.to_string(),
                                        model_call_id: model_event_id.to_string(),
                                        usage: monolith_protocol::UsageSummary {
                                            input_tokens: it,
                                            output_tokens: ot,
                                            latency_ms: Some((now_ms() - call_started_at).max(0) as u64),
                                        },
                                    });
                                }
                                ModelEvent::Completed { text, finish_reason: reason, input_tokens, output_tokens, .. } => {
                                    if first_token_at.is_none() && !text.is_empty() {
                                        first_token_at = Some(now_ms());
                                    }
                                    accumulated_text.push_str(&text);
                                    if let Some(input_tokens) = input_tokens {
                                        call_input_tokens = Some(input_tokens);
                                        usage.input_tokens += input_tokens as u64;
                                    }
                                    if let Some(output_tokens) = output_tokens {
                                        call_output_tokens = Some(output_tokens);
                                        usage.output_tokens += output_tokens as u64;
                                    }
                                    finish_reason = Some(reason);
                                    if thinking_item_id.is_some() && !thinking_completed {
                                        self.complete_thinking_item(
                                            session_id,
                                            thread_id,
                                            turn.id,
                                            thinking_item_id,
                                            &thinking_buffer,
                                            thinking_started_at,
                                            model_event_id,
                                            reason == FinishReason::Length,
                                            ItemStatus::Completed,
                                            thinking_signature.as_deref(),
                                            &mut thinking_completed,
                                        )
                                        .await;
                                    }
                                    // 完成：强制刷写剩余缓冲
                                    self.flush_streaming_batch(
                                        streaming_item.id,
                                        &accumulated_text,
                                        thinking_item_id,
                                        Some(&thinking_buffer),
                                        &mut last_flush_ms,
                                    )
                                    .await;
                                    break;
                                }
                                ModelEvent::Finish { finish_reason: reason, .. } => {
                                    finish_reason = Some(reason);
                                    if thinking_item_id.is_some() && !thinking_completed {
                                        self.complete_thinking_item(
                                            session_id,
                                            thread_id,
                                            turn.id,
                                            thinking_item_id,
                                            &thinking_buffer,
                                            thinking_started_at,
                                            model_event_id,
                                            reason == FinishReason::Length,
                                            ItemStatus::Completed,
                                            thinking_signature.as_deref(),
                                            &mut thinking_completed,
                                        )
                                        .await;
                                    }
                                    // 完成：强制刷写剩余缓冲
                                    self.flush_streaming_batch(
                                        streaming_item.id,
                                        &accumulated_text,
                                        thinking_item_id,
                                        Some(&thinking_buffer),
                                        &mut last_flush_ms,
                                    )
                                    .await;
                                    break;
                                }
                                ModelEvent::Error { error } => {
                                    self.record_model_call_failure(
                                        provider_key.as_deref(),
                                        model_scope_key,
                                        pool_key.as_deref(),
                                    )
                                    .await;
                                    let redacted_error = redact_text(&error.message);
                                    let err_msg = &redacted_error;
                                    // 可恢复断流且未取消 → 不发红条（SessionError/
                                    // TurnFailed），改走 turn 级重连（精修 §6.3）；
                                    // 已开始吐 token 后的断开在此计一次尝试
                                    if retry_attempt + 1 < MAX_TURN_RETRIES
                                        && !cancel.is_cancelled()
                                        && is_retryable_stream_error(error.kind, error.status_code)
                                    {
                                        // 思考流以失败收尾，避免 reasoning Item 悬在
                                        // Streaming；下一次尝试会重建新的 reasoning Item
                                        if thinking_item_id.is_some() && !thinking_completed {
                                            self.complete_thinking_item(
                                                session_id,
                                                thread_id,
                                                turn.id,
                                                thinking_item_id,
                                                &thinking_buffer,
                                                thinking_started_at,
                                                model_event_id,
                                                false,
                                                ItemStatus::Failed,
                                                thinking_signature.as_deref(),
                                                &mut thinking_completed,
                                            )
                                            .await;
                                        }
                                        retry_attempt += 1;
                                        self.audit_event(
                                            audit_run_id,
                                            &mut audit_sequence,
                                            "model.retry",
                                            serde_json::json!({
                                                "call_id": audit_call_id,
                                                "attempt": retry_attempt,
                                                "max_attempts": MAX_TURN_RETRIES,
                                                "stage": "stream",
                                                "error": err_msg,
                                            }),
                                        )
                                        .await;
                                        self.emit(monolith_protocol::SessionEvent::TurnRetrying {
                                            session_id: session_id.to_string(),
                                            thread_id: thread_id.to_string(),
                                            turn_id: turn.id.to_string(),
                                            attempt: retry_attempt,
                                            max_attempts: MAX_TURN_RETRIES,
                                            error: err_msg.clone(),
                                        });
                                        let backoff_ms = turn_retry_backoff_ms(
                                            retry_attempt,
                                            error.retry_after_ms,
                                        );
                                        if !wait_retry_backoff(backoff_ms, &cancel).await {
                                            // 退避期间被取消：与核心循环的取消路径一致收尾
                                            self.fail_turn(
                                                &turn,
                                                thread_id,
                                                "cancelled",
                                                "execution cancelled",
                                            )
                                            .await;
                                            self.finish_audit_run(
                                                audit_run_id,
                                                "cancelled",
                                                Some(r#"{"error":"execution cancelled"}"#),
                                            )
                                            .await;
                                            self.emit(monolith_protocol::SessionEvent::TurnFailed {
                                                session_id: session_id.to_string(),
                                                thread_id: thread_id.to_string(),
                                                turn_id: turn.id.to_string(),
                                                error: "execution cancelled".to_string(),
                                            });
                                            anyhow::bail!("turn cancelled");
                                        }
                                        midstream_retry = true;
                                        break;
                                    }
                                    self.emit(monolith_protocol::SessionEvent::SessionError {
                                        session_id: session_id.to_string(),
                                        thread_id: thread_id.to_string(),
                                        turn_id: Some(turn.id.to_string()),
                                        scope: "provider_model_event".to_string(),
                                        error: err_msg.clone(),
                                    });
                                    // 思考以失败状态收尾，避免 reasoning Item 悬在 Streaming
                                    if thinking_item_id.is_some() && !thinking_completed {
                                        self.complete_thinking_item(
                                            session_id,
                                            thread_id,
                                            turn.id,
                                            thinking_item_id,
                                            &thinking_buffer,
                                            thinking_started_at,
                                            model_event_id,
                                            false,
                                            ItemStatus::Failed,
                                            thinking_signature.as_deref(),
                                            &mut thinking_completed,
                                        )
                                        .await;
                                    }
                                    if let Some(item_id) = Some(streaming_item.id) {
                                        let _ = self
                                            .session_repo
                                            .update_item_content(
                                                item_id,
                                                &serde_json::json!({"text": &accumulated_text, "error": err_msg}).to_string(),
                                                ItemStatus::Failed,
                                            )
                                            .await;
                                    }
                                    if let Some(call_id) = audit_call_id {
                                        if let Some(audit_repo) = self.run_repo.as_ref() {
                                            let error_kind = format!("{:?}", error.kind).to_lowercase();
                                            let _ = audit_repo
                                                .finish_model_call(
                                                    call_id,
                                                    "failed",
                                                    now_ms(),
                                                    first_token_at.map(|value| value - call_started_at),
                                                    call_input_tokens,
                                                    call_output_tokens,
                                                    call_cache_read_tokens,
                                                    call_cache_write_tokens,
                                                    None,
                                                    Some(&error_kind),
                                                    Some(err_msg),
                                                )
                                                .await;
                                        }
                                    }
                                    let error_json = serde_json::json!({"error": err_msg}).to_string();
                                    self.finish_audit_run(audit_run_id, "failed", Some(&error_json))
                                        .await;
                                    self.fail_turn(&turn, thread_id, "provider_error", err_msg).await;
                                    self.emit(monolith_protocol::SessionEvent::ModelCallCompleted {
                                        session_id: session_id.to_string(),
                                        thread_id: thread_id.to_string(),
                                        turn_id: turn.id.to_string(),
                                        model_call_id: model_event_id.to_string(),
                                        status: "failed".to_string(),
                                        usage: Some(monolith_protocol::UsageSummary {
                                            input_tokens: call_input_tokens.unwrap_or(0),
                                            output_tokens: call_output_tokens.unwrap_or(0),
                                            latency_ms: Some((now_ms() - call_started_at).max(0) as u64),
                                        }),
                                        finish_reason: None,
                                        error: Some(err_msg.clone()),
                                    });
                                    // D 错误传播：TurnFailed 携带脱敏后的错误详情
                                    //（HTTP 状态 + 响应体摘要），前端 turn_failed
                                    // 处理器直接展示，不再只有「失败」两个字
                                    self.emit(monolith_protocol::SessionEvent::TurnFailed {
                                        session_id: session_id.to_string(),
                                        thread_id: thread_id.to_string(),
                                        turn_id: turn.id.to_string(),
                                        error: err_msg.clone(),
                                    });
                                    anyhow::bail!("provider error: {}", err_msg);
                                }
                                _ => {}
                            }
                        }
                        _ = tokio::time::sleep(tokio::time::Duration::from_secs(30)) => {
                            if cancel.is_cancelled() {
                                break;
                            }
                        }
                    }
                }

                // mid-stream 可恢复断开：重置状态后重发整轮
                if midstream_retry {
                    continue 'attempt;
                }
                break 'attempt;
            }

            if let Some(call_id) = audit_call_id {
                if let Some(audit_repo) = self.run_repo.as_ref() {
                    let finish_reason_text =
                        finish_reason.map(|value| format!("{:?}", value).to_lowercase());
                    let _ = audit_repo
                        .finish_model_call(
                            call_id,
                            "completed",
                            now_ms(),
                            first_token_at.map(|value| value - call_started_at),
                            call_input_tokens,
                            call_output_tokens,
                            call_cache_read_tokens,
                            call_cache_write_tokens,
                            finish_reason_text.as_deref(),
                            None,
                            None,
                        )
                        .await;
                    if let (Some(provider_id), Some(model_id)) =
                        (request_config.provider_id, request_config.model_id)
                    {
                        let _ = audit_repo
                            .record_usage(&UsageRecord {
                                id: Uuid::now_v7(),
                                session_id: Some(session_id),
                                thread_id: Some(thread_id),
                                run_id: audit_run_id,
                                model_call_id: Some(call_id),
                                provider_id,
                                model_id,
                                input_tokens: call_input_tokens.unwrap_or(0),
                                output_tokens: call_output_tokens.unwrap_or(0),
                                cache_read_tokens: call_cache_read_tokens,
                                cache_write_tokens: call_cache_write_tokens,
                                estimated_cost_micros: None,
                                latency_ms: Some((now_ms() - call_started_at).max(0) as u64),
                                recorded_at_ms: now_ms(),
                            })
                            .await;
                    }
                }
            }
            self.record_model_call_success(
                provider_key.as_deref(),
                model_scope_key,
                pool_key.as_deref(),
            )
            .await;
            self.audit_event(
                audit_run_id,
                &mut audit_sequence,
                "model.completed",
                serde_json::json!({
                    "call_id": audit_call_id,
                    "finish_reason": finish_reason.map(|value| format!("{:?}", value).to_lowercase()),
                    "input_tokens": call_input_tokens,
                    "output_tokens": call_output_tokens,
                }),
            )
            .await;
            self.emit(monolith_protocol::SessionEvent::ModelCallCompleted {
                session_id: session_id.to_string(),
                thread_id: thread_id.to_string(),
                turn_id: turn.id.to_string(),
                model_call_id: model_event_id.to_string(),
                status: "completed".to_string(),
                usage: Some(monolith_protocol::UsageSummary {
                    input_tokens: call_input_tokens.unwrap_or(0),
                    output_tokens: call_output_tokens.unwrap_or(0),
                    latency_ms: Some((now_ms() - call_started_at).max(0) as u64),
                }),
                finish_reason: finish_reason.map(|value| format!("{:?}", value).to_lowercase()),
                error: None,
            });
            // A ToolCall may synchronously delegate to another Agent. Release
            // the provider/model/agent permits before entering tool execution
            // so nested calls cannot deadlock on the parent call's permit.
            drop(_model_call_permit);

            if cancel.is_cancelled() {
                // 取消时收尾思考 Item 与流式缓冲，避免留下悬空的 Streaming 状态
                if thinking_item_id.is_some() && !thinking_completed {
                    self.complete_thinking_item(
                        session_id,
                        thread_id,
                        turn.id,
                        thinking_item_id,
                        &thinking_buffer,
                        thinking_started_at,
                        model_event_id,
                        false,
                        ItemStatus::Failed,
                        thinking_signature.as_deref(),
                        &mut thinking_completed,
                    )
                    .await;
                }
                let _ = self
                    .session_repo
                    .update_item_content(
                        streaming_item.id,
                        &serde_json::json!({"text": &accumulated_text, "error": "execution cancelled"})
                            .to_string(),
                        ItemStatus::Failed,
                    )
                    .await;
                self.fail_turn(&turn, thread_id, "cancelled", "execution cancelled")
                    .await;
                self.finish_audit_run(
                    audit_run_id,
                    "cancelled",
                    Some(r#"{"error":"execution cancelled"}"#),
                )
                .await;
                self.emit(monolith_protocol::SessionEvent::TurnFailed {
                    session_id: session_id.to_string(),
                    thread_id: thread_id.to_string(),
                    turn_id: turn.id.to_string(),
                    error: "execution cancelled".to_string(),
                });
                anyhow::bail!("turn cancelled");
            }

            // 将 assistant 回复加入 messages
            let mut assistant_parts = Vec::new();
            if !accumulated_text.is_empty() {
                assistant_parts.push(ContentPart::Text {
                    text: accumulated_text.clone(),
                });
            }
            for tc in &tool_calls {
                assistant_parts.push(ContentPart::ToolCall {
                    id: tc.tool_call_id.clone(),
                    name: tc.name.clone(),
                    arguments: tc.arguments.clone(),
                });
            }
            messages.push(ModelMessage {
                role: MessageRole::Assistant,
                parts: assistant_parts.clone(),
            });
            let assistant_json = serde_json::json!({
                "text": &accumulated_text,
                "parts": &assistant_parts,
            })
            .to_string();
            self.session_repo
                .update_item_content(streaming_item.id, &assistant_json, ItemStatus::Completed)
                .await?;
            let assistant_item = streaming_item;

            // 5d. 如果没有工具调用 → Turn 完成
            if tool_calls.is_empty() {
                // 更新 Turn 的 final_agent_item_id
                sqlx::query("UPDATE turns SET final_agent_item_id = ? WHERE id = ?")
                    .bind(assistant_item.id.to_string())
                    .bind(turn.id.to_string())
                    .execute(&self.session_repo.pool_for_update())
                    .await?;
                break;
            }

            // Only tools advertised for this call may execute, even if a remote
            // provider fabricates a call to a known but disabled tool.
            if tool_calls.iter().any(|tc| !tool_defs.iter().any(|definition| definition.name == tc.name)) {
                anyhow::bail!("Provider requested a tool that was not enabled for this turn");
            }
            // 5e. 处理工具调用
            for tc in &tool_calls {
                if usage.tool_calls >= limits.max_tool_calls {
                    tracing::warn!("turn reached max_tool_calls ({})", limits.max_tool_calls);
                    break;
                }
                usage.tool_calls += 1;

                let tool_result = self
                    .handle_tool_call(
                        &tc,
                        session_id,
                        thread_id,
                        turn.id,
                        &cancel,
                        &request_config,
                    )
                    .await?;
                self.emit(monolith_protocol::SessionEvent::ToolResult {
                    session_id: session_id.to_string(),
                    thread_id: thread_id.to_string(),
                    tool_call_id: tc.tool_call_id.clone(),
                    result: serde_json::to_value(&tool_result.output).unwrap_or_default(),
                    is_error: !tool_result.success,
                });

                // 将工具结果加入 messages
                messages.push(ModelMessage {
                    role: MessageRole::Tool,
                    parts: vec![ContentPart::ToolResult {
                        tool_call_id: tc.tool_call_id.clone(),
                        content: serde_json::to_string(&tool_result.output).unwrap_or_default(),
                        is_error: !tool_result.success,
                    }],
                });
            }

            // 清除 turn 级别授权（循环边界）
            self.permission_gate.clear_turn_grants().await;
        }

        // 6. 完成 Turn
        let _ = self
            .session_repo
            .complete_turn(turn.id, TurnStatus::Completed, None, None)
            .await;
        self.audit_event(
            audit_run_id,
            &mut audit_sequence,
            "run.completed",
            serde_json::json!({
                "input_tokens": usage.input_tokens,
                "output_tokens": usage.output_tokens,
                "rounds": usage.rounds,
            }),
        )
        .await;
        self.finish_audit_run(audit_run_id, "completed", None).await;
        let _ = self
            .session_repo
            .update_thread_status(thread_id, ThreadStatus::WaitingInput)
            .await;
        let _ = self.session_repo.touch_recency(session_id).await;
        self.emit(monolith_protocol::SessionEvent::TurnCompleted {
            session_id: session_id.to_string(),
            thread_id: thread_id.to_string(),
            turn_id: turn.id.to_string(),
            usage: Some(monolith_protocol::UsageSummary {
                input_tokens: usage.input_tokens as u32,
                output_tokens: usage.output_tokens as u32,
                latency_ms: Some((now_ms() - turn_started) as u64),
            }),
        });

        // Turn 成功收口后按需触发会话标题自动总结（后台执行，不阻塞收口）
        self.maybe_spawn_title_generation(
            session_id,
            thread_id,
            &adapter,
            api_key,
            model_key,
            &request_config,
        );

        // Per-model usage is recorded when each model call is finalized.
        Ok(turn.id)
    }

    /// 批量刷写流式缓冲：单次事务更新文本与思考两个 Item。
    /// 前端仍按流式事件实时渲染；缓冲窗口内崩溃允许损失极短内容（可接受）。
    async fn flush_streaming_batch(
        &self,
        item_id: Uuid,
        text: &str,
        thinking_item_id: Option<Uuid>,
        thinking_text: Option<&str>,
        last_flush_ms: &mut i64,
    ) {
        let mut updates = Vec::with_capacity(2);
        updates.push((
            item_id,
            serde_json::json!({ "text": text }).to_string(),
            ItemStatus::Streaming,
        ));
        if let Some(thinking_id) = thinking_item_id {
            updates.push((
                thinking_id,
                serde_json::json!({ "text": thinking_text.unwrap_or("") }).to_string(),
                ItemStatus::Streaming,
            ));
        }
        let _ = self.session_repo.flush_items_batch(&updates).await;
        *last_flush_ms = now_ms();
    }

    /// 完成思考 Item：写入元数据（耗时/模型调用 ID/截断标志/回传签名）并置为终态，
    /// 随后发出 ThinkingCompleted 事件。未开始思考（None）或已收尾时直接返回。
    async fn complete_thinking_item(
        &self,
        session_id: Uuid,
        thread_id: Uuid,
        turn_id: Uuid,
        thinking_item_id: Option<Uuid>,
        thinking_buffer: &str,
        thinking_started_at: Option<i64>,
        model_call_id: Uuid,
        truncated: bool,
        status: ItemStatus,
        thinking_signature: Option<&str>,
        thinking_completed: &mut bool,
    ) {
        let Some(item_id) = thinking_item_id else { return };
        if *thinking_completed {
            return;
        }
        *thinking_completed = true;
        let duration_ms = thinking_started_at
            .map(|started| (now_ms() - started).max(0) as u64)
            .unwrap_or(0);
        let content = serde_json::json!({
            "text": thinking_buffer,
            "duration_ms": duration_ms,
            "model_call_id": model_call_id.to_string(),
            "truncated": truncated,
            "signature": thinking_signature,
        })
        .to_string();
        let _ = self
            .session_repo
            .update_item_content(item_id, &content, status)
            .await;
        self.emit(monolith_protocol::SessionEvent::ThinkingCompleted {
            session_id: session_id.to_string(),
            thread_id: thread_id.to_string(),
            turn_id: turn_id.to_string(),
            item_id: item_id.to_string(),
            duration_ms,
            truncated,
        });
    }

    /// 处理单个工具调用：权限检查 → 执行 → 持久化
    async fn handle_tool_call(
        &self,
        tc: &ToolCallComplete,
        session_id: Uuid,
        thread_id: Uuid,
        turn_id: Uuid,
        cancel: &CancellationToken,
        request_config: &ModelRequestConfig,
    ) -> anyhow::Result<monolith_tools::ToolResult> {
        let is_delegate_tool = tc.name == "agent.delegate";
        let tool = if is_delegate_tool {
            None
        } else {
            self.tool_registry.get(&tc.name)
        };
        if tool.is_none() && !is_delegate_tool {
            // 工具不存在
            let err_result = monolith_tools::ToolResult {
                success: false,
                output: serde_json::Value::Null,
                error: Some(format!("tool not found: {}", tc.name)),
            };
            self.persist_tool_call(
                session_id,
                thread_id,
                turn_id,
                &tc.tool_call_id,
                &tc.name,
                &tc.arguments,
                RiskLevel::Low,
                &err_result,
            )
            .await;
            return Ok(err_result);
        }

        let risk_level = if is_delegate_tool {
            RiskLevel::Medium
        } else {
            tool.as_ref()
                .map(|v| v.risk_level())
                .unwrap_or(RiskLevel::Low)
        };

        // 权限检查
        let perm_result = self
            .permission_gate
            .check_permission(&tc.name, risk_level, &tc.arguments)
            .await;

        let approved = match perm_result {
            monolith_tools::PermissionGateResult::Allowed => true,
            monolith_tools::PermissionGateResult::NeedsApproval(approval_req) => {
                // 创建 Approval 记录到 DB
                let request_json = serde_json::json!({
                    "tool_name": approval_req.tool_name,
                    "summary": approval_req.summary,
                    "arguments": approval_req.arguments,
                })
                .to_string();

                let approval = self
                    .session_repo
                    .create_approval(
                        session_id,
                        thread_id,
                        turn_id,
                        None,
                        "tool_call",
                        risk_level,
                        &request_json,
                    )
                    .await?;

                // 设置 thread 为等待审批
                let _ = self
                    .session_repo
                    .update_thread_status(thread_id, ThreadStatus::WaitingApproval)
                    .await;

                // 等待用户决策（轮询 DB）
                let decided = self.wait_for_approval(approval.id, cancel).await;

                // 恢复 thread 状态
                let _ = self
                    .session_repo
                    .update_thread_status(thread_id, ThreadStatus::Running)
                    .await;

                match decided {
                    Ok(Some((status, scope, server_wide))) => {
                        // 记录决策到 PermissionGate
                        let decision = match status {
                            monolith_domain::tool::ApprovalStatus::Approved => {
                                monolith_tools::PermissionDecision::Allow { scope }
                            }
                            _ => monolith_tools::PermissionDecision::Deny {
                                reason: "user rejected".to_string(),
                            },
                        };
                        // 精修 §5.1：用户显式选择「允许整个服务器」且被批准
                        // 工具是 mcp__{server}__{tool} 时，grant key 用
                        // mcp__{server}__* 通配名；其余情况仍用精确工具名。
                        let grant_key = if server_wide {
                            monolith_tools::mcp::mcp_server_wildcard(&tc.name)
                                .unwrap_or_else(|| tc.name.clone())
                        } else {
                            tc.name.clone()
                        };
                        self.permission_gate
                            .record_decision(&grant_key, &decision)
                            .await;

                        matches!(status, monolith_domain::tool::ApprovalStatus::Approved)
                    }
                    Ok(None) => false, // 超时
                    Err(_) => false,
                }
            }
        };

        if !approved {
            let result = monolith_tools::ToolResult {
                success: false,
                output: serde_json::Value::Null,
                error: Some("tool call rejected by user".to_string()),
            };
            self.persist_tool_call(
                session_id,
                thread_id,
                turn_id,
                &tc.tool_call_id,
                &tc.name,
                &tc.arguments,
                risk_level,
                &result,
            )
            .await;
            return Ok(result);
        }

        // 执行工具
        let ctx = ToolContext {
            workspace_path: self.workspace_path.clone(),
            session_id,
            thread_id,
        };

        let result = if cancel.is_cancelled() {
            monolith_tools::ToolResult {
                success: false,
                output: serde_json::Value::Null,
                error: Some("cancelled".to_string()),
            }
        } else if !is_delegate_tool && matches!(tc.name.as_str(), "file.write" | "file.patch") {
            let path = tc
                .arguments
                .get("path")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if let Some(tracker) = &self.file_ownership {
                match tracker.claim(path, &thread_id.to_string()).await {
                    Ok(()) => {
                        if let Some(tool) = tool {
                            tool.execute(&tc.arguments, &ctx).await
                        } else {
                            monolith_tools::ToolResult {
                                success: false,
                                output: serde_json::Value::Null,
                                error: Some("tool not found".to_string()),
                            }
                        }
                    }
                    Err(conflict) => monolith_tools::ToolResult {
                        success: false,
                        output: serde_json::to_value(conflict).unwrap_or_default(),
                        error: Some("file ownership conflict; patch blocked".to_string()),
                    },
                }
            } else if let Some(tool) = tool {
                tool.execute(&tc.arguments, &ctx).await
            } else {
                monolith_tools::ToolResult {
                    success: false,
                    output: serde_json::Value::Null,
                    error: Some("tool not found".to_string()),
                }
            }
        } else if is_delegate_tool {
            self.execute_agent_delegate(
                &tc.arguments,
                session_id,
                thread_id,
                turn_id,
                cancel,
                request_config,
            )
            .await
        } else if let Some(tool) = tool {
            tool.execute(&tc.arguments, &ctx).await
        } else {
            monolith_tools::ToolResult {
                success: false,
                output: serde_json::Value::Null,
                error: Some("tool not found".to_string()),
            }
        };

        // 持久化 ToolCall + ToolResult Items
        self.persist_tool_call(
            session_id,
            thread_id,
            turn_id,
            &tc.tool_call_id,
            &tc.name,
            &tc.arguments,
            risk_level,
            &result,
        )
        .await;

        Ok(result)
    }

    async fn execute_agent_delegate(
        &self,
        arguments: &serde_json::Value,
        session_id: Uuid,
        thread_id: Uuid,
        turn_id: Uuid,
        cancel: &CancellationToken,
        request_config: &ModelRequestConfig,
    ) -> monolith_tools::ToolResult {
        let object = match arguments.as_object() {
            Some(value) => value,
            None => {
                return monolith_tools::ToolResult {
                    success: false,
                    output: serde_json::Value::Null,
                    error: Some("agent.delegate arguments must be an object".to_string()),
                }
            }
        };
        let target = match object
            .get("target_agent_id")
            .and_then(|v| v.as_str())
            .and_then(|v| Uuid::parse_str(v).ok())
        {
            Some(value) => value,
            None => {
                return monolith_tools::ToolResult {
                    success: false,
                    output: serde_json::Value::Null,
                    error: Some("target_agent_id must be a UUID".to_string()),
                }
            }
        };
        let content = match object
            .get("task_content")
            .and_then(|v| v.as_str())
            .filter(|v| !v.trim().is_empty())
        {
            Some(value) if value.len() <= 20_000 => value,
            _ => {
                return monolith_tools::ToolResult {
                    success: false,
                    output: serde_json::Value::Null,
                    error: Some(
                        "task_content is required and limited to 20,000 characters".to_string(),
                    ),
                }
            }
        };
        let depth = request_config.delegation_depth as u64;
        let chain = request_config.ancestor_chain.clone();
        let max_depth = 3u64;
        if depth >= max_depth {
            return monolith_tools::ToolResult {
                success: false,
                output: serde_json::Value::Null,
                error: Some("delegation max_depth exceeded".to_string()),
            };
        }
        if chain.contains(&target) || self.request_config.agent_id == Some(target) {
            return monolith_tools::ToolResult {
                success: false,
                output: serde_json::Value::Null,
                error: Some("delegation cycle detected".to_string()),
            };
        }
        if cancel.is_cancelled() {
            return monolith_tools::ToolResult {
                success: false,
                output: serde_json::Value::Null,
                error: Some("cancelled".to_string()),
            };
        }
        let delegation_request = monolith_protocol::delegation::DelegationRequest {
            schema_version: monolith_protocol::delegation::DELEGATION_SCHEMA_VERSION,
            task_id: turn_id,
            capability: "agent.delegate".to_string(),
            instruction: content.to_string(),
            artifact_ids: Vec::new(),
            ancestor_agent_ids: chain.clone(),
            max_depth: max_depth as u32,
            budget: monolith_protocol::delegation::DelegationBudget {
                max_output_tokens: Some(50_000),
                timeout_ms: Some(120_000),
                ..Default::default()
            },
        };
        if let Err(error) = delegation_request.validate() {
            return monolith_tools::ToolResult {
                success: false,
                output: serde_json::Value::Null,
                error: Some(error),
            };
        }
        let Some(resolver) = &self.resolver else {
            return monolith_tools::ToolResult {
                success: false,
                output: serde_json::Value::Null,
                error: Some("delegation resolver unavailable".to_string()),
            };
        };
        let mut config = match resolver.resolve(target).await {
            Ok(value) => value,
            Err(error) => {
                return monolith_tools::ToolResult {
                    success: false,
                    output: serde_json::Value::Null,
                    error: Some(redact_text(&error.to_string())),
                }
            }
        };
        config.request_config.delegation_depth = request_config.delegation_depth.saturating_add(1);
        config.request_config.ancestor_chain = {
            let mut next = request_config.ancestor_chain.clone();
            if let Some(agent_id) = request_config.agent_id {
                next.push(agent_id);
            }
            next.push(target);
            next.truncate(4);
            next
        };
        let limits = TurnLimits {
            max_rounds: 8,
            max_tool_calls: 12,
            max_tokens: 50_000,
            timeout_ms: 120_000,
        };
        let output = match self
            .delegate_to_subagent(
                session_id,
                thread_id,
                turn_id,
                target,
                content,
                None,
                config.adapter,
                &config.api_key,
                &config.model_key,
                config.system_prompt.as_deref(),
                &config.enabled_tools,
                limits,
                cancel.clone(),
                config.request_config,
            )
            .await
        {
            Ok(value) => value,
            Err(error) => {
                return monolith_tools::ToolResult {
                    success: false,
                    output: serde_json::Value::Null,
                    error: Some(redact_text(&error.to_string())),
                }
            }
        };
        monolith_tools::ToolResult {
            success: true,
            output: serde_json::json!({"thread_id": output.thread_id, "text": output.text, "delegation_depth": depth + 1}),
            error: None,
        }
    }

    /// 轮询等待 Approval 决策（末位 bool 为 server_wide，精修 §5.1：
    /// 用户显式选择「允许整个服务器」时为 true）
    async fn wait_for_approval(
        &self,
        approval_id: Uuid,
        cancel: &CancellationToken,
    ) -> anyhow::Result<
        Option<(
            monolith_domain::tool::ApprovalStatus,
            monolith_domain::tool::DecisionScope,
            bool,
        )>,
    > {
        let max_wait = tokio::time::Duration::from_secs(300); // 5 min 超时
        let interval = tokio::time::Duration::from_millis(500);
        let deadline = tokio::time::Instant::now() + max_wait;

        loop {
            if cancel.is_cancelled() {
                return Ok(None);
            }
            if tokio::time::Instant::now() > deadline {
                return Ok(None);
            }

            let approval = self.session_repo.get_approval(approval_id).await?;
            if let Some(a) = approval {
                if a.status != monolith_domain::tool::ApprovalStatus::Pending {
                    return Ok(Some((a.status, a.decision_scope, a.server_wide)));
                }
            }

            tokio::time::sleep(interval).await;
        }
    }

    /// 持久化 ToolCall Item 和 ToolResult Item
    async fn persist_tool_call(
        &self,
        session_id: Uuid,
        thread_id: Uuid,
        turn_id: Uuid,
        tool_call_id: &str,
        tool_name: &str,
        arguments: &serde_json::Value,
        risk_level: RiskLevel,
        result: &monolith_tools::ToolResult,
    ) {
        // ToolCall Item
        let call_json = serde_json::json!({
            "tool_call_id": tool_call_id,
            "name": tool_name,
            "arguments": arguments,
            "risk_level": risk_level.as_str(),
        })
        .to_string();

        let _ = self
            .session_repo
            .create_item(
                session_id,
                thread_id,
                turn_id,
                ItemKind::ToolCall,
                Some(ItemRole::Assistant),
                ItemPhase::Final,
                ItemStatus::Completed,
                &call_json,
            )
            .await;

        // ToolResult Item
        let result_json = serde_json::json!({
            "tool_call_id": tool_call_id,
            "name": tool_name,
            "success": result.success,
            "output": result.output,
            "error": result.error,
        })
        .to_string();

        let _ = self
            .session_repo
            .create_item(
                session_id,
                thread_id,
                turn_id,
                ItemKind::ToolResult,
                Some(ItemRole::Tool),
                ItemPhase::Final,
                if result.success {
                    ItemStatus::Completed
                } else {
                    ItemStatus::Failed
                },
                &result_json,
            )
            .await;
    }

    /// 加载历史消息（当前 turn 之前的所有 Message + ToolCall + ToolResult）
    ///
    /// §6.4 checkpoint 语义：从最新 summary 覆盖点之后游标分页加载未覆盖项，
    /// 不再写死最近 500 条。Token 预算截断由调用方（ContextBuilder）负责。
    ///
    /// 注：当前 Turn 执行统一走 `ContextBuilder::build`，此函数暂无调用方；
    /// 保留（不删除既有接口）并按 checkpoint 语义修正，待上层显式选用或清理。
    #[allow(dead_code)]
    async fn load_history(&self, thread_id: Uuid) -> anyhow::Result<Vec<ModelMessage>> {
        let covered_to = self
            .session_repo
            .get_latest_summary(thread_id)
            .await?
            .map(|summary| summary.covered_to_ordinal)
            .unwrap_or(0);
        const HISTORY_SCAN_PAGE: u32 = 500;
        let mut history = Vec::new();
        let mut cursor = covered_to;
        loop {
            let page = self
                .session_repo
                .list_items_after(thread_id, cursor, HISTORY_SCAN_PAGE)
                .await?;
            if page.is_empty() {
                break;
            }
            cursor = page.last().map(|item| item.ordinal).unwrap_or(cursor);
            history.extend(page);
        }

        let mut messages = Vec::new();
        let mut tool_results: HashMap<String, ContentPart> = HashMap::new();
        // 暂存 thinking 内容与签名，合并到下一条 assistant 消息开头回传
        // （Anthropic 开启 thinking 时要求历史 reasoning 块原样回传）
        let mut pending_reasoning: Option<(String, Option<String>)> = None;

        for item in &history {
            match item.kind {
                ItemKind::Message => {
                    let role = match item.role {
                        Some(ItemRole::User) => MessageRole::User,
                        Some(ItemRole::Assistant) => MessageRole::Assistant,
                        _ => continue,
                    };
                    let content: serde_json::Value =
                        serde_json::from_str(&item.content_json).unwrap_or_default();
                    let text = content.get("text").and_then(|t| t.as_str()).unwrap_or("");
                    if !text.is_empty() {
                        let mut parts = Vec::new();
                        if role == MessageRole::Assistant {
                            if let Some((reasoning, signature)) = pending_reasoning.take() {
                                parts.push(ContentPart::Reasoning {
                                    text: reasoning,
                                    signature,
                                });
                            }
                        }
                        parts.push(ContentPart::Text {
                            text: text.to_string(),
                        });
                        messages.push(ModelMessage { role, parts });
                    }
                }
                ItemKind::ReasoningSummary => {
                    let content: serde_json::Value =
                        serde_json::from_str(&item.content_json).unwrap_or_default();
                    let text = content.get("text").and_then(|t| t.as_str()).unwrap_or("");
                    if !text.is_empty() {
                        let signature = content
                            .get("signature")
                            .and_then(|s| s.as_str())
                            .map(String::from);
                        pending_reasoning = Some((text.to_string(), signature));
                    }
                }
                ItemKind::ToolCall => {
                    let content: serde_json::Value =
                        serde_json::from_str(&item.content_json).unwrap_or_default();
                    let tool_call_id = content
                        .get("tool_call_id")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let name = content
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let arguments = content.get("arguments").cloned().unwrap_or_default();

                    // 追加到上一条 assistant message
                    if let Some(last) = messages.last_mut() {
                        if last.role == MessageRole::Assistant {
                            last.parts.push(ContentPart::ToolCall {
                                id: tool_call_id.clone(),
                                name,
                                arguments,
                            });
                            continue;
                        }
                    }
                    // 如果没有前导 assistant message，创建一条空的
                    messages.push(ModelMessage {
                        role: MessageRole::Assistant,
                        parts: vec![ContentPart::ToolCall {
                            id: tool_call_id,
                            name,
                            arguments,
                        }],
                    });
                }
                ItemKind::ToolResult => {
                    let content: serde_json::Value =
                        serde_json::from_str(&item.content_json).unwrap_or_default();
                    let tool_call_id = content
                        .get("tool_call_id")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let success = content
                        .get("success")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let output_str =
                        serde_json::to_string(&content.get("output").cloned().unwrap_or_default())
                            .unwrap_or_default();

                    tool_results.insert(
                        tool_call_id,
                        ContentPart::ToolResult {
                            tool_call_id: content
                                .get("tool_call_id")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            content: output_str,
                            is_error: !success,
                        },
                    );
                }
                _ => {}
            }
        }

        // 将 tool results 作为 Tool messages 插入
        for (_, part) in tool_results {
            if let ContentPart::ToolResult { tool_call_id, .. } = &part {
                // 找到对应的 ToolCall 所在的 assistant message 之后插入
                // 简化处理：直接按顺序追加为 Tool role message
                messages.push(ModelMessage {
                    role: MessageRole::Tool,
                    parts: vec![part.clone()],
                });
                let _ = tool_call_id;
            }
        }

        Ok(messages)
    }

    /// 标记 Turn 失败
    async fn fail_turn(&self, turn: &Turn, thread_id: Uuid, error_code: &str, error_msg: &str) {
        let _ = self
            .session_repo
            .complete_turn(
                turn.id,
                TurnStatus::Failed,
                Some(error_code),
                Some(error_msg),
            )
            .await;
        let _ = self
            .session_repo
            .update_thread_status(thread_id, ThreadStatus::Failed)
            .await;
    }

    /// Turn 成功收口后按需触发会话标题自动总结（P2：对标 Cursor 的自动短标题）。
    ///
    /// - 是否真的需要生成由后台任务里的「原始态」判定决定（默认标题或首条
    ///   用户消息原文），成功一次后判定不再命中，天然幂等；
    /// - 进程级 in-flight 集合保证同一 session 不并发生成；
    /// - 生成走独立轻量路径：不进 usage_records、不发 Turn 事件，错误只 warn。
    fn maybe_spawn_title_generation(
        &self,
        session_id: Uuid,
        thread_id: Uuid,
        adapter: &Arc<dyn ProviderAdapter>,
        api_key: &str,
        model_key: &str,
        request_config: &ModelRequestConfig,
    ) {
        {
            let mut jobs = title_jobs_in_flight()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if !jobs.insert(session_id) {
                return; // 同一 session 已有生成在跑
            }
        }
        // extra_params 与正常 turn 调用保持一致，自定义 endpoint/headers 的
        // Provider 才能走通（参见 execute_turn_inner 的 5a 段）。
        let mut extra = serde_json::Map::new();
        if let Some(mode) = &request_config.endpoint_mode {
            extra.insert("endpoint_mode".to_string(), serde_json::json!(mode));
        }
        if let Some(path) = &request_config.endpoint_path {
            extra.insert("endpoint_path".to_string(), serde_json::json!(path));
        }
        if let Some(overrides) = &request_config.request_overrides {
            extra.insert("request_overrides".to_string(), overrides.clone());
        }
        if let Some(headers) = &request_config.request_headers {
            extra.insert("request_headers".to_string(), headers.clone());
        }
        let repo = self.session_repo.clone();
        let adapter = adapter.clone();
        let api_key = api_key.to_string();
        let model_key = model_key.to_string();
        // 事件通道随任务克隆：改名落库后推 session_updated，侧栏即时刷新
        //（此前无事件，只能靠 turn_completed 后 ~4s 的延迟兜底，生成慢于 4s 就漏更）
        let event_sink = self.event_sink.clone();
        tokio::spawn(async move {
            if let Err(error) = generate_session_title_once(
                repo,
                session_id,
                thread_id,
                adapter,
                api_key,
                model_key,
                serde_json::Value::Object(extra),
                event_sink,
            )
            .await
            {
                tracing::warn!(%session_id, %error, "auto title summary failed (ignored)");
            }
            title_jobs_in_flight()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .remove(&session_id);
        });
    }

    /// 委派任务给子 Agent：创建独立 Thread，执行后将结果写回父 Thread
    ///
    /// 流程：
    /// 1. 创建 subagent Thread（parent_thread_id = 调用者 thread）
    /// 2. 在 subagent thread 上执行 turn
    /// 3. 获取 subagent 的最终 assistant message
    /// 4. 将结果作为 AgentMessage Item 写回父 thread
    /// 5. 完成 subagent thread
    pub async fn delegate_to_subagent(
        &self,
        session_id: Uuid,
        parent_thread_id: Uuid,
        parent_turn_id: Uuid,
        target_agent_id: Uuid,
        task_content: &str,
        task_parts: Option<Vec<ContentPart>>,
        adapter: Arc<dyn ProviderAdapter>,
        api_key: &str,
        model_key: &str,
        system_prompt: Option<&str>,
        enabled_tools: &[String],
        limits: TurnLimits,
        cancel: CancellationToken,
        request_config: ModelRequestConfig,
    ) -> anyhow::Result<DelegationOutput> {
        // 1. 创建 subagent thread
        let sub_thread = self
            .session_repo
            .create_subagent_thread(session_id, parent_thread_id, Some(target_agent_id), None)
            .await?;

        tracing::info!(
            "delegated to subagent thread {} (agent={})",
            sub_thread.id,
            target_agent_id
        );

        // 2. 在 subagent thread 上执行 turn（传入多模态 Parts）
        let sub_turn_result = Box::pin(self.execute_turn_with_request_config(
            session_id,
            sub_thread.id,
            task_content,
            task_parts,
            None,
            adapter,
            api_key,
            model_key,
            system_prompt,
            enabled_tools,
            limits,
            cancel.clone(),
            request_config,
        ))
        .await;

        if let Err(error) = &sub_turn_result {
            let _ = self
                .session_repo
                .update_thread_status(sub_thread.id, ThreadStatus::Failed)
                .await;
            let failure_json = serde_json::json!({
                "error": redact_text(&error.to_string()),
                "source_agent_id": target_agent_id,
                "source_thread_id": sub_thread.id,
            })
            .to_string();
            let _ = self
                .session_repo
                .create_item(
                    session_id,
                    parent_thread_id,
                    parent_turn_id,
                    ItemKind::AgentMessage,
                    Some(ItemRole::Agent),
                    ItemPhase::Final,
                    ItemStatus::Failed,
                    &failure_json,
                )
                .await;
            return Err(anyhow::anyhow!(
                "subagent {} failed: {}",
                target_agent_id,
                error
            ));
        }

        // 3. 获取 subagent 的最终 assistant message（定向查询最新完成项，
        //    不再拉取固定 500 条线性查找）
        let result_text = self
            .session_repo
            .latest_completed_item(sub_thread.id, ItemKind::Message, Some(ItemRole::Assistant))
            .await?
            .and_then(|item| {
                let content: serde_json::Value =
                    serde_json::from_str(&item.content_json).unwrap_or_default();
                content
                    .get("text")
                    .and_then(|t| t.as_str())
                    .map(String::from)
            })
            .unwrap_or_else(|| match &sub_turn_result {
                Ok(_) => "[subagent completed with no text output]".to_string(),
                Err(e) => format!("[subagent failed: {}]", e),
            });

        // 4. 将结果作为 AgentMessage Item 写回父 thread
        let agent_msg_json = serde_json::json!({
            "text": &result_text,
            "source_agent_id": target_agent_id,
            "source_thread_id": sub_thread.id,
        })
        .to_string();

        let _ = self
            .session_repo
            .create_item(
                session_id,
                parent_thread_id,
                parent_turn_id,
                ItemKind::AgentMessage,
                Some(ItemRole::Agent),
                ItemPhase::Final,
                ItemStatus::Completed,
                &agent_msg_json,
            )
            .await;

        // 5. 完成 subagent thread
        let _ = self
            .session_repo
            .update_thread_status(sub_thread.id, ThreadStatus::Completed)
            .await;

        Ok(DelegationOutput {
            text: result_text,
            thread_id: sub_thread.id,
        })
    }
}

/// Provider 工具名线格式编解码。
///
/// 内部工具名使用点号（`shell.exec`、`file.read`、`agent.delegate`），MCP 代理名
/// `mcp__{server}__{tool}` 也可能含点号或超过 64 字符。OpenAI 风格 provider 的
/// 工具名只允许 `[A-Za-z0-9_-]{1,64}`，原样发送会被严格 provider 以 400 拒绝。
/// 在 execute_turn 边界双向映射：请求时转线格式（tools 定义 + 历史 tool_call），
/// 响应时映回内部名（UI / 持久化 / 权限 / 执行全部维持内部名）。
struct ToolNameCodec {
    to_wire: HashMap<String, String>,
    from_wire: HashMap<String, String>,
}

impl ToolNameCodec {
    fn new(defs: &[ToolDefinition]) -> Self {
        let mut to_wire = HashMap::new();
        let mut from_wire = HashMap::new();
        let mut used: HashSet<String> = HashSet::new();
        for def in defs {
            let mut wire = sanitize_tool_name(&def.name);
            if used.contains(&wire) {
                // 冲突（如 a.b 与 a_b）：追加原名的短 hash 保证唯一且可逆
                let suffix = short_name_hash(&def.name);
                let keep = 64usize.saturating_sub(1 + suffix.len());
                let base: String = wire.chars().take(keep).collect();
                wire = format!("{base}_{suffix}");
            }
            used.insert(wire.clone());
            to_wire.insert(def.name.clone(), wire.clone());
            from_wire.insert(wire, def.name.clone());
        }
        Self { to_wire, from_wire }
    }

    /// 内部名 → 线格式名；不在当前 turn 工具集中的名称（如历史记录里的旧工具）
    /// 按相同规则即时转换。
    fn wire_name(&self, original: &str) -> String {
        self.to_wire
            .get(original)
            .cloned()
            .unwrap_or_else(|| sanitize_tool_name(original))
    }

    /// 线格式名 → 内部名；未知名称原样返回（mock provider 等已是内部名的情况）。
    fn original_name(&self, wire: &str) -> String {
        self.from_wire
            .get(wire)
            .cloned()
            .unwrap_or_else(|| wire.to_string())
    }

    fn wire_defs(&self, defs: &[ToolDefinition]) -> Vec<ToolDefinition> {
        defs.iter()
            .map(|def| ToolDefinition {
                name: self.wire_name(&def.name),
                ..def.clone()
            })
            .collect()
    }

    /// 历史消息里的 ToolCall 名也会被 provider 序列化回 tool_calls 数组，
    /// 必须一并转为线格式；入参不修改。
    fn wire_messages(&self, messages: &[ModelMessage]) -> Vec<ModelMessage> {
        messages
            .iter()
            .map(|message| ModelMessage {
                role: message.role,
                parts: message
                    .parts
                    .iter()
                    .map(|part| match part {
                        ContentPart::ToolCall {
                            id,
                            name,
                            arguments,
                        } => ContentPart::ToolCall {
                            id: id.clone(),
                            name: self.wire_name(name),
                            arguments: arguments.clone(),
                        },
                        other => other.clone(),
                    })
                    .collect(),
            })
            .collect()
    }
}

/// 线格式名：仅保留 `[A-Za-z0-9_-]`，其余字符替换为 `_`，截断到 64 字节（结果必为 ASCII）。
fn sanitize_tool_name(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    out.truncate(64);
    if out.is_empty() {
        out.push('_');
    }
    out
}

/// 原名的短 hash（冲突消歧用）。DefaultHasher::new() 使用固定密钥，同一进程内确定。
fn short_name_hash(name: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    name.hash(&mut hasher);
    format!("{:08x}", hasher.finish() & 0xffff_ffff)
}

/// 构建传给模型的 tool definitions：agent 授权的注册表工具 +
/// `agent.delegate` 特例 + 已连接 MCP 代理工具（`mcp__` 前缀，
/// 不依赖 agent grants，精修 §5.3；执行时按 RiskLevel::Medium 走审批流）。
///
/// execute_turn 与 get_context_info 的 system_tools 估算共用此口径，
/// 保证「估算的工具注入」与「实际发给模型的工具」一致。
pub fn build_model_tool_defs(
    tool_registry: &ToolRegistry,
    enabled_tools: &[String],
) -> Vec<ToolDefinition> {
    let mut tool_defs: Vec<ToolDefinition> = enabled_tools
        .iter()
        .filter_map(|name| {
            tool_registry.get(name).map(|tool| ToolDefinition {
                name: tool.name().to_string(),
                description: tool.description().to_string(),
                parameters: tool.parameters_schema(),
            })
        })
        .collect();
    if enabled_tools.iter().any(|name| name == "agent.delegate") {
        tool_defs.push(ToolDefinition {
            name: "agent.delegate".to_string(),
            description: "Delegate a bounded task to another configured agent. The child inherits no additional permissions.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "required": ["target_agent_id", "task_content"],
                "properties": {
                    "target_agent_id": {"type": "string", "format": "uuid"},
                    "task_content": {"type": "string", "minLength": 1, "maxLength": 20000},
                    "_delegation_depth": {"type": "integer", "minimum": 0, "maximum": 3},
                    "_ancestor_chain": {"type": "array", "items": {"type": "string", "format": "uuid"}, "maxItems": 4}
                },
                "additionalProperties": false
            }),
        });
    }
    for info in tool_registry.list() {
        if info.name.starts_with("mcp__") && !enabled_tools.iter().any(|n| n == &info.name) {
            tool_defs.push(ToolDefinition {
                name: info.name,
                description: info.description,
                parameters: info.parameters,
            });
        }
    }
    tool_defs
}

fn evidence_from_worker_output(
    capability: &str,
    output: &DelegationOutput,
    artifact_ids: &[Uuid],
) -> Vec<monolith_protocol::delegation::Evidence> {
    let mut evidence =
        crate::perception::parse_media_output(capability, &output.text, artifact_ids)
            .map(|parsed| parsed.evidence)
            .unwrap_or_else(|parse_error| {
                vec![monolith_protocol::delegation::Evidence {
                    id: Uuid::now_v7(),
                    kind: match capability {
                        "vision.input" => monolith_protocol::delegation::EvidenceKind::Description,
                        "audio.input" => monolith_protocol::delegation::EvidenceKind::Transcript,
                        _ => monolith_protocol::delegation::EvidenceKind::Review,
                    },
                    content: output.text.clone(),
                    source_agent_id: None,
                    artifact_id: artifact_ids.first().copied(),
                    confidence: None,
                    uncertainty: Some(format!(
                        "worker perception is untrusted; structured output rejected: {parse_error}"
                    )),
                    region: None,
                    time_range_ms: None,
                    untrusted: true,
                    metadata: None,
                }]
            });
    for item in &mut evidence {
        item.source_agent_id = None;
        item.untrusted = true;
    }
    evidence
}

fn evidence_needs_verification(
    evidence: &[monolith_protocol::delegation::Evidence],
    policy: &monolith_protocol::delegation::EvidenceMergePolicy,
) -> bool {
    let Ok(merged) = monolith_protocol::delegation::merge_evidence(evidence, policy) else {
        return true;
    };
    merged.quality.conflict_count > 0
        || merged.quality.low_confidence_count > 0
        || merged.quality.mean_confidence < policy.review_threshold
}

/// 从 DelegationPlan 构建子 Agent 的多模态 Parts：
/// 先放任务文本，再附上原始图片 Part
fn build_subagent_parts(
    plan: &crate::orchestrator::DelegationPlan,
    task_text: &str,
) -> Vec<ContentPart> {
    let mut parts = vec![ContentPart::Text {
        text: task_text.to_string(),
    }];

    for content in &plan.multimodal_parts {
        match content.content_type.as_str() {
            "image" => {
                // base64 图片
                parts.push(ContentPart::ImageBase64 {
                    mime_type: content.mime_type.clone().unwrap_or_default(),
                    data: content.content_ref.clone(),
                });
            }
            "image_url" => {
                parts.push(ContentPart::ImageUrl {
                    url: content.content_ref.clone(),
                    detail: None,
                });
            }
            "artifact_ref" => {
                if let Ok(artifact_id) = Uuid::parse_str(&content.content_ref) {
                    parts.push(ContentPart::ArtifactRef {
                        artifact_id,
                        mime_type: content.mime_type.clone(),
                        filename: None,
                    });
                }
            }
            "audio" => parts.push(ContentPart::AudioBase64 {
                mime_type: content
                    .mime_type
                    .clone()
                    .unwrap_or_else(|| "audio/wav".to_string()),
                data: content.content_ref.clone(),
            }),
            "audio_url" => parts.push(ContentPart::AudioUrl {
                url: content.content_ref.clone(),
                mime_type: content.mime_type.clone(),
            }),
            _ => {}
        }
    }

    parts
}

/// 从 ModelEvent::ToolCallComplete 提取的完成态工具调用
struct ToolCallComplete {
    tool_call_id: String,
    name: String,
    arguments: serde_json::Value,
}

/// 文本附件内联上限：约 64KB，防止超大文件挤爆上下文窗口。
const MAX_INLINE_TEXT_BYTES: usize = 64 * 1024;

/// 判定该 mime 的附件是否应把内容直接内联为文本给模型。
fn is_inline_text_mime(mime: &str) -> bool {
    let essence = mime
        .split(';')
        .next()
        .unwrap_or(mime)
        .trim()
        .to_ascii_lowercase();
    essence.starts_with("text/")
        || essence.ends_with("+json")
        || essence.ends_with("+xml")
        || matches!(
            essence.as_str(),
            "application/json"
                | "application/xml"
                | "application/yaml"
                | "application/x-yaml"
                | "application/toml"
                | "application/javascript"
                | "application/x-sh"
                | "application/sql"
        )
}

/// 把文本附件内容内联为模型可读文本：剥 UTF-8 BOM，超过上限时按 UTF-8
/// 字符边界截断并在头部注明 truncated。
fn inline_text_artifact(
    artifact_id: Uuid,
    filename: Option<&str>,
    mime: &str,
    bytes: &[u8],
) -> String {
    let body = strip_utf8_bom(bytes);
    let total = body.len();
    let mut end = total.min(MAX_INLINE_TEXT_BYTES);
    // 不能切在多字节码点中间（0b10xxxxxx 为 UTF-8 续字节）
    while end < total && end > 0 && (body[end] & 0xC0) == 0x80 {
        end -= 1;
    }
    let text = String::from_utf8_lossy(&body[..end]);
    let name = filename.unwrap_or("attachment");
    if end < total {
        format!(
            "[attachment {name} ({mime}) artifact:{artifact_id} — truncated, first {end} of {total} bytes]\n{text}"
        )
    } else {
        format!("[attachment {name} ({mime}) artifact:{artifact_id}]\n{text}")
    }
}

/// 流式写入缓冲刷写策略（§6.3）：
/// 断流自动重连（精修 §6.3）：单个模型调用内「建流 + 消费流」的最大尝试次数。
/// 与 Provider 建连层的 max_retries 语义不同：本层只对「provider 建连重试
/// 耗尽仍失败」与「已开始消费后 mid-stream 断开」计数，避免内外层重试相乘。
const MAX_TURN_RETRIES: u32 = 5;

/// 判定断流错误是否可自动重连：Network / Timeout / RateLimit / 可恢复 5xx
/// （500/502/503/504 与 ≥520 的网关类状态码，无状态码的服务端错误视为可恢复）
/// 可重试；Auth / 4xx / 协议解析错 / 取消不重试。
fn is_retryable_stream_error(kind: ProviderErrorKind, status_code: Option<u16>) -> bool {
    match kind {
        ProviderErrorKind::Network | ProviderErrorKind::Timeout | ProviderErrorKind::RateLimit => {
            true
        }
        ProviderErrorKind::ServerError => match status_code {
            Some(500 | 502 | 503 | 504) | None => true,
            Some(status) => status >= 520,
        },
        _ => false,
    }
}

/// 第 `attempt` 次重连前的退避时长：优先采纳服务端 Retry-After 提示（封顶
/// 30s），否则 250ms * 2^(attempt-1) 指数退避，封顶 4s。
fn turn_retry_backoff_ms(attempt: u32, retry_after_ms: Option<u64>) -> u64 {
    const BASE_DELAY_MS: u64 = 250;
    const MAX_DELAY_MS: u64 = 4_000;
    const RETRY_AFTER_CAP_MS: u64 = 30_000;
    if let Some(hint) = retry_after_ms {
        return hint.min(RETRY_AFTER_CAP_MS);
    }
    let shift = attempt.saturating_sub(1).min(4);
    (BASE_DELAY_MS << shift).min(MAX_DELAY_MS)
}

/// 重连退避等待；退避期间尊重取消。返回 false 表示等待中被取消，
/// 调用方应走取消收尾路径而不是继续重试。
async fn wait_retry_backoff(backoff_ms: u64, cancel: &CancellationToken) -> bool {
    tokio::select! {
        _ = cancel.cancelled() => false,
        _ = tokio::time::sleep(tokio::time::Duration::from_millis(backoff_ms)) => true,
    }
}

/// 仅当存在未刷写增量，且未刷写字节 ≥4KB 或距上次刷写 ≥100ms 时才落盘。
/// 每次触发对应一个批量事务（reasoning 与 answer 一次更新），
/// 崩溃最大未刷写窗口 ≤100ms；前端实时性依赖 SessionEvent，不依赖数据库刷写。
pub(crate) fn streaming_flush_due(unflushed_bytes: usize, last_flush_ms: i64, now_ms: i64) -> bool {
    const FLUSH_BYTES: usize = 4096;
    const FLUSH_INTERVAL_MS: i64 = 100;
    unflushed_bytes > 0
        && (unflushed_bytes >= FLUSH_BYTES || now_ms - last_flush_ms >= FLUSH_INTERVAL_MS)
}

#[cfg(test)]
mod flush_policy_tests {
    use super::streaming_flush_due;

    /// P0-C：1MB 流式文本按 100 字节增量到达时，数据库刷写次数受控。
    /// 无时间推进的最坏情况下，刷写次数应约等于 1MB / 4KB = 256，
    /// 而不是旧实现"超过 4KB 后每个 delta 全量重写"的一万多次。
    #[test]
    fn one_megabyte_stream_flush_count_is_bounded() {
        let total_bytes = 1024 * 1024usize;
        let delta = 100usize;
        let now = 1_000_000i64; // 模拟极快的流：时间不推进，只看字节阈值
        let mut unflushed = 0usize;
        let mut flushes = 0usize;
        let mut sent = 0usize;
        while sent < total_bytes {
            let chunk = delta.min(total_bytes - sent);
            sent += chunk;
            unflushed += chunk;
            if streaming_flush_due(unflushed, now, now) {
                flushes += 1;
                unflushed = 0;
            }
        }
        // 结尾强制 flush（Turn 完成路径）
        if unflushed > 0 {
            flushes += 1;
        }
        assert!(
            flushes <= 260,
            "1MB 流式文本触发了 {flushes} 次刷写，超出受控上限"
        );
        assert!(flushes >= 250, "刷写次数 {flushes} 异常偏低，策略可能失效");
    }

    /// 慢速流按时间窗口刷写：崩溃最大未刷写窗口 ≤100ms。
    #[test]
    fn slow_stream_flushes_by_time_window() {
        // 有未刷写内容且超过 100ms → 必须刷写
        assert!(streaming_flush_due(1, 0, 100));
        assert!(streaming_flush_due(1, 0, 250));
        // 未到时间窗口且未达字节阈值 → 不刷写
        assert!(!streaming_flush_due(1, 0, 99));
        assert!(!streaming_flush_due(4095, 0, 50));
        // 达到字节阈值 → 立即刷写
        assert!(streaming_flush_due(4096, 0, 0));
        // 没有未刷写内容 → 永不空刷
        assert!(!streaming_flush_due(0, 0, 10_000));
    }
}

// ── 会话标题自动总结 ─────────────────────────────────
//
// 现状：create_session 的标题要么是各语言的默认占位（「新建会话」/"New Chat"…），
// 要么被前端直接填成首条用户消息原文（WelcomePage），侧栏显示为原始 prompt 截断。
// Turn 成功收口后，若标题仍是「原始态」，用本次 turn 相同的 provider/model 发一次
// 非流式小请求总结出短标题；失败降级为首条用户消息的词边界截断。

/// 前端各语言包 newChat / newSession / menuNewSession 与后端 create_session
/// 缺省值的默认标题全集（小写比较）。判定「原始态」用；漏掉的语言仍可被
/// 首条消息前缀规则兜底（默认标题不会与用户消息前缀相同时才漏判）。
const DEFAULT_SESSION_TITLES: &[&str] = &[
    "new session",
    "new chat",
    "新建会话",
    "新聊天",
    "新建聊天",
    "新增對話",
    "新增會話",
    "新しいチャット",
    "新しいセッション",
    "새 채팅",
    "새 세션",
    "neuer chat",
    "neue sitzung",
    "nouvelle discussion",
    "nouvelle session",
    "nuevo chat",
    "nueva sesión",
    "nuova chat",
    "nuova sessione",
    "novo chat",
    "nova sessão",
];

/// 进程级 in-flight 集合：同一 session 的标题生成不并发。
fn title_jobs_in_flight() -> &'static std::sync::Mutex<std::collections::HashSet<Uuid>> {
    static JOBS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<Uuid>>> =
        std::sync::OnceLock::new();
    JOBS.get_or_init(Default::default)
}

/// 去空白后取前 `n` 个字符（原始态前缀比对用）。
fn whitespace_stripped_prefix(text: &str, n: usize) -> String {
    text.chars().filter(|c| !c.is_whitespace()).take(n).collect()
}

/// 会话标题是否仍为「原始态」：等于默认标题，或与本 thread 首条用户消息
/// 去空白后前 20 字符相同（前端把首条消息原文当标题的场景）。
/// 已被总结或用户手动改名的标题两条规则都不命中，不会被覆盖。
pub(crate) fn is_raw_session_title(title: &str, first_user_message: &str) -> bool {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return true;
    }
    let lowered = trimmed.to_lowercase();
    if DEFAULT_SESSION_TITLES.iter().any(|d| *d == lowered) {
        return true;
    }
    let title_prefix = whitespace_stripped_prefix(trimmed, 20);
    !title_prefix.is_empty() && title_prefix == whitespace_stripped_prefix(first_user_message, 20)
}

/// 标题首尾应剥掉的字符：空白、引号/括号、句读、列表符。内部字符保留。
fn is_title_trim_char(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '"' | '\'' | '`' | '“' | '”' | '‘' | '’' | '「' | '」' | '『' | '』' | '《' | '》'
                | '〈' | '〉' | '【' | '】' | '(' | ')' | '（' | '）' | '。' | '．' | '.' | '，'
                | ',' | '、' | '；' | ';' | '：' | ':' | '！' | '!' | '？' | '?' | '…' | '#'
                | '*' | '-' | '—' | '·'
        )
}

/// 清洗模型生成的标题：先剥除内联思考块（部分网关把 reasoning 以
/// `<think>…</think>` 混在正文里；只有开标签的截断态则丢弃其后全部），
/// 再取首个非空行，剥掉首尾引号/句读/列表符，超 24 字符硬截断。
/// 返回空串表示不可用（调用方走降级启发式）。
pub(crate) fn sanitize_generated_title(raw: &str) -> String {
    let mut text = raw.to_string();
    while let (Some(start), Some(end)) = (text.find("<think>"), text.find("</think>")) {
        if end < start {
            break;
        }
        text.replace_range(start..end + "</think>".len(), "");
    }
    if let Some(start) = text.find("<think>") {
        text.truncate(start);
    }
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let line = line.trim_matches(is_title_trim_char);
    line.chars().take(24).collect::<String>().trim().to_string()
}

/// 降级标题：首条用户消息首个非空行，超 24 字符时按词边界截断加省略号；
/// 窗口内没有空白（CJK 常态）或词边界过于靠前（<8）时直接硬截断。
pub(crate) fn fallback_session_title(first_user_message: &str) -> String {
    let line = first_user_message
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let chars: Vec<char> = line.chars().collect();
    if chars.len() <= 24 {
        return line.to_string();
    }
    let head = &chars[..24];
    let cut: String = match head.iter().rposition(|c| c.is_whitespace()) {
        Some(pos) if pos >= 8 => head[..pos].iter().collect(),
        _ => head.iter().collect(),
    };
    format!("{}…", cut.trim_end())
}

/// 从 Message Item 的 content_json（`{"text": ...}` 形态）提取纯文本。
fn item_message_text(content_json: &str) -> String {
    serde_json::from_str::<serde_json::Value>(content_json)
        .ok()
        .and_then(|value| {
            value
                .get("text")
                .and_then(|t| t.as_str())
                .map(str::to_string)
        })
        .unwrap_or_default()
}

/// 按字符数截断（标题总结的 prompt 拼接用，不切断 UTF-8）。
fn truncate_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

/// 后台生成一次会话短标题。独立轻量路径：不进 usage_records、不发 Turn 事件。
///
/// 流程：thread kind 过滤（仅 root/fork）→ 原始态判定 → 非流式小请求（10s 上限）
/// → 清洗写库；模型失败/超时/输出不可用则降级为首条用户消息的词边界截断。
#[allow(clippy::too_many_arguments)]
async fn generate_session_title_once(
    repo: Arc<SessionRepository>,
    session_id: Uuid,
    thread_id: Uuid,
    adapter: Arc<dyn ProviderAdapter>,
    api_key: String,
    model_key: String,
    extra_params: serde_json::Value,
    event_sink: Option<Arc<dyn Fn(monolith_protocol::SessionEvent) + Send + Sync>>,
) -> anyhow::Result<()> {
    // 仅 root/fork thread 参与：subagent/review 线程的「首条用户消息」是内部
    // 委派 prompt，不能代表会话主题。fork 沿用父标题：父标题已被总结时原始态
    // 判定不命中，天然不重复生成。
    let thread = repo
        .get_thread(thread_id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("thread {thread_id} not found"))?;
    if !matches!(thread.kind, ThreadKind::Root | ThreadKind::Fork) {
        return Ok(());
    }
    let session = repo
        .get_session(session_id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("session {session_id} not found"))?;

    // 取本 thread 首条用户消息与首条有文本的助手回复（工具轮次的空文本跳过）
    let items = repo.list_items(thread_id, 50, 0).await?;
    let mut first_user = String::new();
    let mut first_assistant = String::new();
    for item in &items {
        if item.kind != ItemKind::Message {
            continue;
        }
        match item.role {
            Some(ItemRole::User) if first_user.trim().is_empty() => {
                first_user = item_message_text(&item.content_json);
            }
            Some(ItemRole::Assistant) if first_assistant.trim().is_empty() => {
                first_assistant = item_message_text(&item.content_json);
            }
            _ => {}
        }
        if !first_user.trim().is_empty() && !first_assistant.trim().is_empty() {
            break;
        }
    }
    if first_user.trim().is_empty() {
        return Ok(()); // 无用户消息（不应发生），无从总结
    }
    if !is_raw_session_title(&session.title, &first_user) {
        return Ok(()); // 已总结过或用户手动改名，保持不动
    }

    // 与本次 turn 同一 provider/model 的一次非流式小请求
    let mut prompt = format!("User: {}", truncate_chars(&first_user, 500));
    let assistant_part = truncate_chars(first_assistant.trim(), 300);
    if !assistant_part.is_empty() {
        prompt.push_str("\nAssistant: ");
        prompt.push_str(&assistant_part);
    }
    let request = ModelRequest {
        model_key,
        messages: vec![ModelMessage {
            role: MessageRole::User,
            parts: vec![ContentPart::Text { text: prompt }],
        }],
        system_prompt: Some(
            "Summarize the topic of this conversation in the same language as the conversation, in at most 16 characters. Output only the title itself — no quotes, periods, or prefix"
                .to_string(),
        ),
        temperature: Some(0.2),
        // 512 而非 32：思考型模型（DeepSeek/Qwen reasoning 档等）的推理内容
        // 也计入输出预算，32 时正文常被截成空串导致永远走降级（标题停留原文）。
        max_output_tokens: Some(512),
        stream: false,
        extra_params,
        ..Default::default()
    };

    let generated = match tokio::time::timeout(
        tokio::time::Duration::from_secs(10),
        adapter.complete(&request, &api_key),
    )
    .await
    {
        Ok(Ok(ModelEvent::Completed { text, .. })) => sanitize_generated_title(&text),
        Ok(Ok(other)) => {
            tracing::warn!(%session_id, event = ?other, "title summary returned a non-Completed event; falling back");
            String::new()
        }
        Ok(Err(error)) => {
            tracing::warn!(%session_id, %error, "title summary model call failed; falling back");
            String::new()
        }
        Err(_) => {
            tracing::warn!(%session_id, "title summary timed out (10s); falling back");
            String::new()
        }
    };
    let new_title = if generated.is_empty() {
        fallback_session_title(&first_user)
    } else {
        generated
    };
    if new_title.is_empty() || new_title == session.title {
        return Ok(()); // 与现标题相同（或不可用）不写，避免无谓 touch
    }

    // 写前复核：生成期间用户可能手动改名，标题一旦变化就放弃本次结果
    let current = repo
        .get_session(session_id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("session {session_id} not found"))?;
    if current.title != session.title {
        return Ok(());
    }
    repo.rename_session(session_id, &new_title).await?;
    tracing::info!(%session_id, title = %new_title, "session title auto-summarized");
    // 改名落库后推送：侧栏立即 refetch sessions，替代 4s 延迟兜底的竞态
    if let Some(sink) = &event_sink {
        sink(monolith_protocol::SessionEvent::SessionUpdated {
            session_id: session_id.to_string(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod session_title_tests {
    use super::{fallback_session_title, is_raw_session_title, sanitize_generated_title};

    #[test]
    fn default_titles_are_raw() {
        assert!(is_raw_session_title("New Session", "帮我修 bug"));
        assert!(is_raw_session_title("new chat", "帮我修 bug"));
        assert!(is_raw_session_title("  新建会话 ", "帮我修 bug"));
        assert!(is_raw_session_title("Nueva sesión", "帮我修 bug"));
        assert!(is_raw_session_title("", "帮我修 bug"));
    }

    #[test]
    fn first_message_prefix_is_raw() {
        // 前端把首条消息原文当标题（含被 UI 截断展示的长 prompt）
        assert!(is_raw_session_title(
            "Call the file.write tool RIGHT NOW and write hello",
            "Call the file.write tool RIGHT NOW and write hello to a.txt",
        ));
        // 去空白比较：换行/多空格不影响判定
        assert!(is_raw_session_title(
            "修复 登录超时的bug 顺便看看日志",
            "修复登录超时的bug\n顺便看看日志",
        ));
        // 短消息整体相同
        assert!(is_raw_session_title("修复登录bug", "修复登录bug"));
    }

    #[test]
    fn summarized_or_renamed_titles_are_not_raw() {
        assert!(!is_raw_session_title(
            "登录超时问题排查",
            "修复登录超时的bug，顺便看看日志",
        ));
        assert!(!is_raw_session_title(
            "文件写入工具测试",
            "Call the file.write tool RIGHT NOW",
        ));
    }

    #[test]
    fn sanitize_strips_wrapping_and_truncates() {
        assert_eq!(sanitize_generated_title("「修复登录超时。」"), "修复登录超时");
        assert_eq!(
            sanitize_generated_title("\"Fix login timeout.\"\n多余的第二行"),
            "Fix login timeout"
        );
        assert_eq!(sanitize_generated_title("  会话导出功能讨论…  "), "会话导出功能讨论");
        // 内部标点保留，仅剥首尾
        assert_eq!(sanitize_generated_title("Tauri 2.0 迁移与 IPC 调整"), "Tauri 2.0 迁移与 IPC 调整");
        // 超 24 字符硬截断
        let long = "一二三四五六七八九十一二三四五六七八九十一二三四五六";
        assert_eq!(sanitize_generated_title(long).chars().count(), 24);
        // 全是包装符 → 空串（调用方走降级）
        assert_eq!(sanitize_generated_title("“”…。"), "");
    }

    #[test]
    fn sanitize_strips_inline_think_blocks() {
        // 完整思考块整体剥除，正文保留
        assert_eq!(
            sanitize_generated_title("<think>用户在打招呼，标题应简短</think>\n打招呼"),
            "打招呼"
        );
        // 正文在前、思考块在后同样剥除
        assert_eq!(
            sanitize_generated_title("修复登录问题<think>补充推理</think>"),
            "修复登录问题"
        );
        // 截断态（只有开标签，max_tokens 打断）：丢弃其后全部 → 空串走降级
        assert_eq!(sanitize_generated_title("<think>推理到一半被截断"), "");
    }

    #[test]
    fn fallback_truncates_at_word_boundary() {
        // 词边界截断 + 省略号
        assert_eq!(
            fallback_session_title("Call the file.write tool RIGHT NOW and write hello"),
            "Call the file.write…"
        );
        // 短消息原样保留（无省略号）
        assert_eq!(fallback_session_title("修复登录"), "修复登录");
        // CJK 无空格 → 前 24 字符硬截断 + 省略号
        let cjk = "一二三四五六七八九十一二三四五六七八九十一二三四五六";
        let fallback = fallback_session_title(cjk);
        assert_eq!(fallback.chars().count(), 25);
        assert!(fallback.ends_with('…'));
        // 只取首个非空行
        assert_eq!(fallback_session_title("\n\n标题行\n正文很长很长"), "标题行");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OrchestratorConfig;
    use async_trait::async_trait;
    use monolith_db::{
        migration::MIGRATOR, ArtifactRepository, RunRepository, SessionRepository, TaskRepository,
    };
    use monolith_domain::agent::AgentRoute;
    use monolith_domain::tool::DecisionScope;
    use monolith_protocol::model::{FinishReason, ModelEvent};
    use monolith_provider::{ProviderError, ProviderResult};
    use monolith_tools::worktree::FileOwnershipTracker;
    use monolith_tools::{PermissionDecision, ToolRegistry};
    use sqlx::{sqlite::SqlitePoolOptions, Row};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::mpsc;

    struct MockAdapter;

    struct FailingAdapter;

    /// 第一次调用吐出部分文本后 mid-stream 断开（可恢复的 Network 错误），
    /// 第二次调用成功。用于验证断流自动重连（精修 §6.3）。
    struct RetryOnceAdapter {
        calls: Arc<AtomicUsize>,
    }

    /// stream() 建立阶段（HTTP 层）即失败的适配器，模拟 401/404 等。
    struct SetupFailingAdapter;

    #[async_trait]
    impl ProviderAdapter for SetupFailingAdapter {
        fn protocol(&self) -> &'static str {
            "mock-setup-failing"
        }

        async fn stream(
            &self,
            _request: &ModelRequest,
            _api_key: &str,
            _cancel: CancellationToken,
        ) -> ProviderResult<mpsc::Receiver<ModelEvent>> {
            Err(ProviderError::Client {
                status: 404,
                message: "no route to /v1/v1/chat/completions".to_string(),
            })
        }

        async fn complete(
            &self,
            _request: &ModelRequest,
            _api_key: &str,
        ) -> ProviderResult<ModelEvent> {
            Err(ProviderError::Other(
                "mock complete is not used".to_string(),
            ))
        }
    }

    struct FilePatchAdapter {
        calls: Arc<AtomicUsize>,
    }

    struct CapturingAdapter {
        requests: Arc<std::sync::Mutex<Vec<ModelRequest>>>,
    }

    struct StaticResolver;

    #[async_trait]
    impl DelegationResolver for StaticResolver {
        async fn resolve(&self, agent_id: Uuid) -> anyhow::Result<DelegationConfig> {
            Ok(DelegationConfig {
                adapter: Arc::new(MockAdapter),
                api_key: "test-key".to_string(),
                model_key: "mock-vision".to_string(),
                system_prompt: None,
                enabled_tools: Vec::new(),
                request_config: ModelRequestConfig {
                    agent_id: Some(agent_id),
                    ..Default::default()
                },
            })
        }
    }

    #[async_trait]
    impl ProviderAdapter for FilePatchAdapter {
        fn protocol(&self) -> &'static str {
            "mock-file-patch"
        }

        async fn stream(
            &self,
            _request: &ModelRequest,
            _api_key: &str,
            _cancel: CancellationToken,
        ) -> ProviderResult<mpsc::Receiver<ModelEvent>> {
            let call = self.calls.fetch_add(1, Ordering::SeqCst);
            let (tx, rx) = mpsc::channel(4);
            tokio::spawn(async move {
                if call == 0 {
                    let _ = tx
                        .send(ModelEvent::ToolCallComplete {
                            tool_call_id: "blocked-patch".to_string(),
                            name: "file.patch".to_string(),
                            arguments: serde_json::json!({
                                "path": "src/lib.rs",
                                "old_text": "old",
                                "new_text": "new",
                            }),
                        })
                        .await;
                    let _ = tx
                        .send(ModelEvent::Finish {
                            finish_reason: FinishReason::ToolCalls,
                            completed_at: chrono::Utc::now(),
                        })
                        .await;
                } else {
                    let _ = tx
                        .send(ModelEvent::TextDelta {
                            text: "ownership check completed".to_string(),
                        })
                        .await;
                    let _ = tx
                        .send(ModelEvent::Finish {
                            finish_reason: FinishReason::Stop,
                            completed_at: chrono::Utc::now(),
                        })
                        .await;
                }
            });
            Ok(rx)
        }

        async fn complete(
            &self,
            _request: &ModelRequest,
            _api_key: &str,
        ) -> ProviderResult<ModelEvent> {
            Err(ProviderError::Other(
                "mock complete is not used".to_string(),
            ))
        }
    }

    #[async_trait]
    impl ProviderAdapter for MockAdapter {
        fn protocol(&self) -> &'static str {
            "mock"
        }

        async fn stream(
            &self,
            _request: &ModelRequest,
            _api_key: &str,
            _cancel: CancellationToken,
        ) -> ProviderResult<mpsc::Receiver<ModelEvent>> {
            let (tx, rx) = mpsc::channel(8);
            tokio::spawn(async move {
                let _ = tx
                    .send(ModelEvent::TextDelta {
                        text: "mock answer".to_string(),
                    })
                    .await;
                let _ = tx
                    .send(ModelEvent::Usage {
                        input_tokens: 7,
                        output_tokens: 3,
                        cache_read_tokens: None,
                        cache_write_tokens: None,
                    })
                    .await;
                let _ = tx
                    .send(ModelEvent::Finish {
                        finish_reason: FinishReason::Stop,
                        completed_at: chrono::Utc::now(),
                    })
                    .await;
            });
            Ok(rx)
        }

        async fn complete(
            &self,
            _request: &ModelRequest,
            _api_key: &str,
        ) -> ProviderResult<ModelEvent> {
            Err(ProviderError::Other(
                "mock complete is not used".to_string(),
            ))
        }
    }

    #[async_trait]
    impl ProviderAdapter for RetryOnceAdapter {
        fn protocol(&self) -> &'static str {
            "mock-retry-once"
        }

        async fn stream(
            &self,
            _request: &ModelRequest,
            _api_key: &str,
            _cancel: CancellationToken,
        ) -> ProviderResult<mpsc::Receiver<ModelEvent>> {
            let call = self.calls.fetch_add(1, Ordering::SeqCst);
            let (tx, rx) = mpsc::channel(4);
            tokio::spawn(async move {
                if call == 0 {
                    let _ = tx
                        .send(ModelEvent::TextDelta {
                            text: "partial before disconnect".to_string(),
                        })
                        .await;
                    let _ = tx
                        .send(ModelEvent::Error {
                            error: monolith_protocol::model::ProviderError {
                                kind: monolith_protocol::model::ProviderErrorKind::Network,
                                message: "stream disconnected before completion".to_string(),
                                status_code: None,
                                retry_after_ms: None,
                            },
                        })
                        .await;
                } else {
                    let _ = tx
                        .send(ModelEvent::TextDelta {
                            text: "reconnected answer".to_string(),
                        })
                        .await;
                    let _ = tx
                        .send(ModelEvent::Usage {
                            input_tokens: 5,
                            output_tokens: 2,
                            cache_read_tokens: None,
                            cache_write_tokens: None,
                        })
                        .await;
                    let _ = tx
                        .send(ModelEvent::Finish {
                            finish_reason: FinishReason::Stop,
                            completed_at: chrono::Utc::now(),
                        })
                        .await;
                }
            });
            Ok(rx)
        }

        async fn complete(
            &self,
            _request: &ModelRequest,
            _api_key: &str,
        ) -> ProviderResult<ModelEvent> {
            Err(ProviderError::Other(
                "mock complete is not used".to_string(),
            ))
        }
    }

    #[async_trait]
    impl ProviderAdapter for FailingAdapter {
        fn protocol(&self) -> &'static str {
            "mock-failing"
        }

        async fn stream(
            &self,
            _request: &ModelRequest,
            _api_key: &str,
            _cancel: CancellationToken,
        ) -> ProviderResult<mpsc::Receiver<ModelEvent>> {
            let (tx, rx) = mpsc::channel(2);
            tokio::spawn(async move {
                let _ = tx
                    .send(ModelEvent::Error {
                        error: monolith_protocol::model::ProviderError {
                            kind: monolith_protocol::model::ProviderErrorKind::ServerError,
                            message: "mock upstream failure".to_string(),
                            status_code: Some(503),
                            retry_after_ms: None,
                        },
                    })
                    .await;
            });
            Ok(rx)
        }

        async fn complete(
            &self,
            _request: &ModelRequest,
            _api_key: &str,
        ) -> ProviderResult<ModelEvent> {
            Err(monolith_provider::ProviderError::Other(
                "mock complete is not used".to_string(),
            ))
        }
    }

    #[async_trait]
    impl ProviderAdapter for CapturingAdapter {
        fn protocol(&self) -> &'static str {
            "capturing-multimodal"
        }

        async fn stream(
            &self,
            request: &ModelRequest,
            _api_key: &str,
            _cancel: CancellationToken,
        ) -> ProviderResult<mpsc::Receiver<ModelEvent>> {
            self.requests.lock().unwrap().push(request.clone());
            let (tx, rx) = mpsc::channel(4);
            tokio::spawn(async move {
                let _ = tx
                    .send(ModelEvent::TextDelta {
                        text: "mixed media acknowledged".to_string(),
                    })
                    .await;
                let _ = tx
                    .send(ModelEvent::Finish {
                        finish_reason: FinishReason::Stop,
                        completed_at: chrono::Utc::now(),
                    })
                    .await;
            });
            Ok(rx)
        }

        async fn complete(
            &self,
            _request: &ModelRequest,
            _api_key: &str,
        ) -> ProviderResult<ModelEvent> {
            Err(ProviderError::Other(
                "capturing complete is not used".to_string(),
            ))
        }
    }

    #[tokio::test]
    async fn runtime_persists_run_model_call_events_and_usage() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        let session = SessionRepository::new(pool.clone())
            .create_session(None, "runtime audit test", None)
            .await
            .unwrap();
        let thread_id = session.root_thread_id.unwrap();
        let provider_id = Uuid::now_v7();
        let model_id = Uuid::now_v7();
        let runtime = AgentRuntime::new(
            Arc::new(SessionRepository::new(pool.clone())),
            Arc::new(ToolRegistry::new()),
            Arc::new(PermissionGate::new()),
        )
        .with_run_repository(Arc::new(RunRepository::new(pool.clone())))
        .with_request_config(ModelRequestConfig {
            provider_id: Some(provider_id),
            model_id: Some(model_id),
            agent_id: None,
            provider_name: Some("mock".to_string()),
            ..Default::default()
        });

        runtime
            .execute_turn(
                session.id,
                thread_id,
                "hello",
                None,
                None,
                Arc::new(MockAdapter),
                "test-key",
                "mock-model",
                None,
                &[],
                TurnLimits {
                    timeout_ms: 2_000,
                    ..Default::default()
                },
                CancellationToken::new(),
            )
            .await
            .unwrap();

        let run = sqlx::query("SELECT id, status FROM agent_runs LIMIT 1")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(run.try_get::<String, _>("status").unwrap(), "completed");
        let run_id = Uuid::parse_str(&run.try_get::<String, _>("id").unwrap()).unwrap();
        let call = sqlx::query(
            "SELECT provider_id, model_id, status, input_tokens, output_tokens FROM model_calls LIMIT 1",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(
            call.try_get::<String, _>("provider_id").unwrap(),
            provider_id.to_string()
        );
        assert_eq!(
            call.try_get::<String, _>("model_id").unwrap(),
            model_id.to_string()
        );
        assert_eq!(call.try_get::<String, _>("status").unwrap(), "completed");
        assert_eq!(call.try_get::<i64, _>("input_tokens").unwrap(), 7);
        assert_eq!(call.try_get::<i64, _>("output_tokens").unwrap(), 3);
        assert!(sqlx::query("SELECT 1 FROM run_events WHERE run_id = ?")
            .bind(run_id.to_string())
            .fetch_optional(&pool)
            .await
            .unwrap()
            .is_some());
        let usage = sqlx::query(
            "SELECT input_tokens, output_tokens, model_call_id FROM usage_records LIMIT 1",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(usage.try_get::<i64, _>("input_tokens").unwrap(), 7);
        assert_eq!(usage.try_get::<i64, _>("output_tokens").unwrap(), 3);
        assert!(usage.try_get::<String, _>("model_call_id").is_ok());
    }

    #[tokio::test]
    async fn low_confidence_multimodal_output_runs_one_bounded_verifier() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        let session = SessionRepository::new(pool.clone())
            .create_session(None, "multimodal verification test", None)
            .await
            .unwrap();
        let thread_id = session.root_thread_id.unwrap();
        let primary_agent = Uuid::now_v7();
        let verifier_agent = Uuid::now_v7();
        for (agent_id, name, role) in [
            (primary_agent, "primary vision", "vision"),
            (verifier_agent, "verification vision", "reviewer"),
        ] {
            sqlx::query(
                "INSERT INTO agents (id, name, role, is_orchestrator, max_parallelism, max_turns, enabled, created_at_ms, updated_at_ms) VALUES (?, ?, ?, 0, 2, 5, 1, 1, 1)",
            )
            .bind(agent_id.to_string())
            .bind(name)
            .bind(role)
            .execute(&pool)
            .await
            .unwrap();
        }
        let primary_route = Uuid::now_v7();
        let verifier_route = Uuid::now_v7();
        let runtime = AgentRuntime::new(
            Arc::new(SessionRepository::new(pool.clone())),
            Arc::new(ToolRegistry::new()),
            Arc::new(PermissionGate::new()),
        )
        .with_resolver(Arc::new(StaticResolver))
        .with_task_repository(Arc::new(TaskRepository::new(pool.clone())));
        let route = |id: Uuid, target_agent_id: Uuid, priority: i32| AgentRoute {
            id,
            source_agent_id: None,
            capability: "vision.input".to_string(),
            target_agent_id,
            priority,
            condition_json: None,
            fallback_policy: monolith_domain::agent::FallbackPolicy::NextRoute,
            max_attempts: 1,
            timeout_ms: Some(2_000),
            enabled: true,
            timestamps: Default::default(),
        };
        let exec_ctx = TurnExecutionContext {
            agent_id: Uuid::now_v7(),
            agent_model_caps: vec![monolith_domain::provider::Capability::TextGenerate],
            all_agent_caps: vec![
                monolith_router::AgentCapabilityInfo {
                    agent_id: primary_agent,
                    agent_name: "primary vision".to_string(),
                    agent_role: monolith_domain::agent::AgentRole::Vision,
                    model_id: None,
                    model_display_name: Some("mock-primary".to_string()),
                    supported_capabilities: vec![
                        monolith_domain::provider::Capability::VisionInput,
                    ],
                    agent_enabled: true,
                    model_enabled: true,
                },
                monolith_router::AgentCapabilityInfo {
                    agent_id: verifier_agent,
                    agent_name: "verification vision".to_string(),
                    agent_role: monolith_domain::agent::AgentRole::Reviewer,
                    model_id: None,
                    model_display_name: Some("mock-verifier".to_string()),
                    supported_capabilities: vec![
                        monolith_domain::provider::Capability::VisionInput,
                    ],
                    agent_enabled: true,
                    model_enabled: true,
                },
            ],
            routes: vec![
                route(primary_route, primary_agent, 0),
                route(verifier_route, verifier_agent, 1),
            ],
            orchestrator_config: OrchestratorConfig {
                delegation_timeout_ms: 2_000,
                verification_confidence_threshold: 0.75,
                ..Default::default()
            },
        };

        let (_turn_id, results) = runtime
            .execute_turn_with_orchestration(
                session.id,
                thread_id,
                "inspect this screenshot",
                vec![ContentPart::ImageBase64 {
                    mime_type: "image/png".to_string(),
                    data: "aGVsbG8=".to_string(),
                }],
                Arc::new(MockAdapter),
                "test-key",
                "mock-main",
                None,
                &[],
                TurnLimits {
                    timeout_ms: 5_000,
                    ..Default::default()
                },
                CancellationToken::new(),
                &exec_ctx,
            )
            .await
            .unwrap();

        assert_eq!(results.len(), 2, "primary and one verifier result expected");
        assert_eq!(
            results[0].source_agent_id,
            primary_agent,
            "unexpected primary ordering: results={results:?}, primary={primary_agent}, verifier={verifier_agent}"
        );
        assert_eq!(
            results[1].source_agent_id,
            verifier_agent,
            "unexpected verifier ordering: results={results:?}, primary={primary_agent}, verifier={verifier_agent}"
        );
        let verification_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM agent_tasks WHERE title LIKE 'Verify multimodal%' AND status = 'completed'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(verification_count, 1);
        let verification_events: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM agent_messages WHERE content_json LIKE '%verification_completed%'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(verification_events, 1);
    }

    #[test]
    fn inline_text_artifact_strips_bom_and_reports_truncation() {
        let id = Uuid::nil();
        let inlined =
            inline_text_artifact(id, Some("hello.txt"), "text/plain", b"\xEF\xBB\xBFhello");
        assert!(inlined.ends_with("]\nhello"), "unexpected: {inlined}");
        assert!(!inlined.contains('\u{feff}'), "BOM must be stripped");
        assert!(!inlined.contains("truncated"));
        assert!(inlined.contains("hello.txt"));

        // 3 字节字符正好跨越 64KB 截断点：不得出现半个码点
        let mut big = vec![b'a'; MAX_INLINE_TEXT_BYTES - 1];
        big.extend_from_slice("每".as_bytes());
        big.extend_from_slice(b"tail");
        let truncated = inline_text_artifact(id, None, "text/plain", &big);
        assert!(truncated.contains("truncated"), "missing truncation note");
        assert!(!truncated.contains('\u{fffd}'), "must cut on char boundary");
        let body = truncated.split_once('\n').unwrap().1;
        assert_eq!(body.len(), MAX_INLINE_TEXT_BYTES - 1);
        assert!(body.bytes().all(|b| b == b'a'));
    }

    #[test]
    fn inline_text_mime_covers_text_and_structured_types() {
        assert!(is_inline_text_mime("text/plain"));
        assert!(is_inline_text_mime("text/markdown"));
        assert!(is_inline_text_mime("application/json; charset=utf-8"));
        assert!(is_inline_text_mime("application/toml"));
        assert!(!is_inline_text_mime("application/octet-stream"));
        assert!(!is_inline_text_mime("application/pdf"));
        assert!(!is_inline_text_mime("image/png"));
    }

    #[tokio::test]
    async fn text_artifact_ref_resolves_to_inlined_content() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        let artifact_root =
            std::env::temp_dir().join(format!("monolith-text-artifact-{}", Uuid::now_v7()));
        let artifact_repo = ArtifactRepository::new(pool.clone(), &artifact_root);

        // 带 UTF-8 BOM 的 txt：入库即应嗅探为 text/plain（真机缺陷场景）
        let hello = artifact_repo
            .ingest_bytes(b"\xEF\xBB\xBFhello from txt", None, Some("hello.txt"), None)
            .await
            .unwrap();
        assert_eq!(hello.mime_type, "text/plain");

        let runtime = AgentRuntime::new(
            Arc::new(SessionRepository::new(pool.clone())),
            Arc::new(ToolRegistry::new()),
            Arc::new(PermissionGate::new()),
        )
        .with_artifact_repo(Arc::new(artifact_repo));

        let resolved = runtime
            .resolve_parts(vec![
                // 正常路径：入库嗅探出的文本 mime
                ContentPart::ArtifactRef {
                    artifact_id: hello.id,
                    mime_type: None,
                    filename: Some("hello.txt".to_string()),
                },
                // 兜底路径：修复前入库的旧附件，mime 固化为 octet-stream
                ContentPart::ArtifactRef {
                    artifact_id: hello.id,
                    mime_type: Some("application/octet-stream".to_string()),
                    filename: Some("hello.txt".to_string()),
                },
            ])
            .await
            .unwrap();

        assert_eq!(resolved.len(), 2);
        for part in &resolved {
            match part {
                ContentPart::Text { text } => {
                    assert!(text.contains("hello from txt"), "not inlined: {text}");
                    assert!(!text.contains('\u{feff}'), "BOM leaked into prompt");
                }
                other => panic!("expected inlined text part, got {other:?}"),
            }
        }
        let _ = std::fs::remove_dir_all(artifact_root);
    }

    #[tokio::test]
    async fn mixed_image_scan_audio_and_multi_attachment_round_trip_preserves_order() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        let artifact_root =
            std::env::temp_dir().join(format!("monolith-multimodal-runtime-{}", Uuid::now_v7()));
        let artifact_repo = ArtifactRepository::new(pool.clone(), &artifact_root);

        let mut scan_png = b"\x89PNG\r\n\x1a\n".to_vec();
        scan_png.extend_from_slice(&[0; 8]);
        scan_png.extend_from_slice(&1_u32.to_be_bytes());
        scan_png.extend_from_slice(&1_u32.to_be_bytes());
        let mut second_png = scan_png.clone();
        second_png[23] = 2;
        let mut audio_wav = vec![0_u8; 48];
        audio_wav[0..4].copy_from_slice(b"RIFF");
        audio_wav[4..8].copy_from_slice(&40_u32.to_le_bytes());
        audio_wav[8..12].copy_from_slice(b"WAVE");
        audio_wav[12..16].copy_from_slice(b"fmt ");
        audio_wav[16..20].copy_from_slice(&16_u32.to_le_bytes());
        audio_wav[20..22].copy_from_slice(&1_u16.to_le_bytes());
        audio_wav[22..24].copy_from_slice(&1_u16.to_le_bytes());
        audio_wav[24..28].copy_from_slice(&8_000_u32.to_le_bytes());
        audio_wav[28..32].copy_from_slice(&16_000_u32.to_le_bytes());
        audio_wav[32..34].copy_from_slice(&2_u16.to_le_bytes());
        audio_wav[34..36].copy_from_slice(&16_u16.to_le_bytes());
        audio_wav[36..40].copy_from_slice(b"data");
        audio_wav[40..44].copy_from_slice(&4_u32.to_le_bytes());

        let scan = artifact_repo
            .ingest_bytes(&scan_png, None, Some("scanned-page.png"), None)
            .await
            .unwrap();
        let audio = artifact_repo
            .ingest_bytes(&audio_wav, None, Some("voice-note.wav"), None)
            .await
            .unwrap();
        let second_image = artifact_repo
            .ingest_bytes(&second_png, None, Some("second-page.png"), None)
            .await
            .unwrap();

        let session = SessionRepository::new(pool.clone())
            .create_session(None, "mixed multimodal runtime test", None)
            .await
            .unwrap();
        let thread_id = session.root_thread_id.unwrap();
        let requests = Arc::new(std::sync::Mutex::new(Vec::new()));
        let runtime = AgentRuntime::new(
            Arc::new(SessionRepository::new(pool.clone())),
            Arc::new(ToolRegistry::new()),
            Arc::new(PermissionGate::new()),
        )
        .with_artifact_repo(Arc::new(artifact_repo));

        runtime
            .execute_turn(
                session.id,
                thread_id,
                "inspect the scanned pages and voice note in order",
                Some(vec![
                    ContentPart::Text {
                        text: "attachments:".to_string(),
                    },
                    ContentPart::ArtifactRef {
                        artifact_id: scan.id,
                        mime_type: Some("image/png".to_string()),
                        filename: Some("scanned-page.png".to_string()),
                    },
                    ContentPart::ArtifactRef {
                        artifact_id: audio.id,
                        mime_type: Some("audio/wav".to_string()),
                        filename: Some("voice-note.wav".to_string()),
                    },
                    ContentPart::ArtifactRef {
                        artifact_id: second_image.id,
                        mime_type: Some("image/png".to_string()),
                        filename: Some("second-page.png".to_string()),
                    },
                ]),
                None,
                Arc::new(CapturingAdapter {
                    requests: requests.clone(),
                }),
                "test-key",
                "mixed-media-model",
                None,
                &[],
                TurnLimits {
                    timeout_ms: 2_000,
                    ..Default::default()
                },
                CancellationToken::new(),
            )
            .await
            .unwrap();

        let request = requests.lock().unwrap().last().cloned().unwrap();
        let current = request.messages.last().unwrap();
        assert_eq!(current.parts.len(), 4);
        assert!(matches!(current.parts[0], ContentPart::Text { .. }));
        match &current.parts[1] {
            ContentPart::ImageBase64 { mime_type, data } => {
                assert_eq!(mime_type, "image/png");
                assert_eq!(
                    data,
                    &base64::engine::general_purpose::STANDARD.encode(&scan_png)
                );
            }
            other => panic!("expected first scanned page image, got {other:?}"),
        }
        assert!(matches!(current.parts[2], ContentPart::AudioBase64 { .. }));
        match &current.parts[3] {
            ContentPart::ImageBase64 { mime_type, data } => {
                assert_eq!(mime_type, "image/png");
                assert_eq!(
                    data,
                    &base64::engine::general_purpose::STANDARD.encode(&second_png)
                );
            }
            other => panic!("expected second page image, got {other:?}"),
        }

        let stored_user = sqlx::query(
            "SELECT content_json FROM items WHERE thread_id = ? AND role = 'user' ORDER BY created_at_ms DESC LIMIT 1",
        )
        .bind(thread_id.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
        let content: serde_json::Value =
            serde_json::from_str(&stored_user.try_get::<String, _>("content_json").unwrap())
                .unwrap();
        assert_eq!(content["parts"][1]["type"], "artifact_ref");
        assert_eq!(content["parts"][2]["type"], "artifact_ref");
        assert_eq!(content["parts"][3]["type"], "artifact_ref");

        let _ = std::fs::remove_dir_all(artifact_root);
    }

    #[tokio::test]
    async fn runtime_marks_provider_failure_in_run_and_model_call_audit() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        let session = SessionRepository::new(pool.clone())
            .create_session(None, "runtime failure audit test", None)
            .await
            .unwrap();
        let thread_id = session.root_thread_id.unwrap();
        let events: Arc<std::sync::Mutex<Vec<monolith_protocol::SessionEvent>>> =
            Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink_events = events.clone();
        let runtime = AgentRuntime::new(
            Arc::new(SessionRepository::new(pool.clone())),
            Arc::new(ToolRegistry::new()),
            Arc::new(PermissionGate::new()),
        )
        .with_run_repository(Arc::new(RunRepository::new(pool.clone())))
        .with_event_sink(move |event| {
            sink_events.lock().unwrap().push(event);
        })
        .with_request_config(ModelRequestConfig {
            provider_id: Some(Uuid::now_v7()),
            model_id: Some(Uuid::now_v7()),
            provider_name: Some("mock".to_string()),
            ..Default::default()
        });

        assert!(runtime
            .execute_turn(
                session.id,
                thread_id,
                "hello",
                None,
                None,
                Arc::new(FailingAdapter),
                "test-key",
                "mock-model",
                None,
                &[],
                TurnLimits {
                    // 503 可恢复：会先经历 MAX_TURN_RETRIES-1 次退避重连
                    //（约 3.75s），超时须放宽到覆盖全部退避
                    timeout_ms: 30_000,
                    ..Default::default()
                },
                CancellationToken::new(),
            )
            .await
            .is_err());

        assert_eq!(
            sqlx::query("SELECT status FROM agent_runs LIMIT 1")
                .fetch_one(&pool)
                .await
                .unwrap()
                .try_get::<String, _>("status")
                .unwrap(),
            "failed"
        );
        assert_eq!(
            sqlx::query("SELECT status FROM model_calls LIMIT 1")
                .fetch_one(&pool)
                .await
                .unwrap()
                .try_get::<String, _>("status")
                .unwrap(),
            "failed"
        );

        // D 错误传播：必须发射 TurnFailed，error 携带上游错误详情，
        // 让前端能显示具体原因而不是只有「失败」两个字。
        let events = events.lock().unwrap();
        let turn_failed = events
            .iter()
            .find_map(|event| match event {
                monolith_protocol::SessionEvent::TurnFailed { error, .. } => Some(error.clone()),
                _ => None,
            })
            .expect("TurnFailed must be emitted on provider error");
        assert!(
            turn_failed.contains("mock upstream failure"),
            "TurnFailed.error must carry the provider detail, got: {turn_failed}"
        );

        // 断流自动重连（精修 §6.3）：503 属可恢复 5xx，先重连
        // MAX_TURN_RETRIES-1 次（每次发 TurnRetrying），第 MAX_TURN_RETRIES
        // 次仍失败才走最终 TurnFailed。
        let retrying: Vec<u32> = events
            .iter()
            .filter_map(|event| match event {
                monolith_protocol::SessionEvent::TurnRetrying {
                    attempt,
                    max_attempts,
                    error,
                    ..
                } => {
                    assert_eq!(*max_attempts, MAX_TURN_RETRIES);
                    assert!(
                        error.contains("mock upstream failure"),
                        "TurnRetrying.error 应携带上游错误摘要，got: {error}"
                    );
                    Some(*attempt)
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            retrying,
            (1..MAX_TURN_RETRIES).collect::<Vec<_>>(),
            "应恰好重连 MAX_TURN_RETRIES-1 次且 attempt 递增"
        );
        let last_retry_pos = events
            .iter()
            .rposition(|event| {
                matches!(event, monolith_protocol::SessionEvent::TurnRetrying { .. })
            })
            .unwrap();
        let failed_pos = events
            .iter()
            .position(|event| matches!(event, monolith_protocol::SessionEvent::TurnFailed { .. }))
            .unwrap();
        assert!(
            last_retry_pos < failed_pos,
            "所有 TurnRetrying 必须先于最终 TurnFailed"
        );
    }

    /// 断流自动重连（精修 §6.3）：mid-stream 可恢复断开 → 发 TurnRetrying
    /// 后按退避自动重发整轮；第 2 次成功则不发 TurnFailed，且最终文本只含
    /// 重连后的完整输出（同一 streaming item 清空后重写，不残留断流前的
    /// 部分文本）。
    #[tokio::test]
    async fn runtime_reconnects_after_recoverable_midstream_error() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        let session = SessionRepository::new(pool.clone())
            .create_session(None, "stream reconnect test", None)
            .await
            .unwrap();
        let thread_id = session.root_thread_id.unwrap();
        let events: Arc<std::sync::Mutex<Vec<monolith_protocol::SessionEvent>>> =
            Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink_events = events.clone();
        let runtime = AgentRuntime::new(
            Arc::new(SessionRepository::new(pool.clone())),
            Arc::new(ToolRegistry::new()),
            Arc::new(PermissionGate::new()),
        )
        .with_event_sink(move |event| {
            sink_events.lock().unwrap().push(event);
        });

        let calls = Arc::new(AtomicUsize::new(0));
        let turn_id = runtime
            .execute_turn(
                session.id,
                thread_id,
                "hello",
                None,
                None,
                Arc::new(RetryOnceAdapter {
                    calls: calls.clone(),
                }),
                "test-key",
                "mock-model",
                None,
                &[],
                TurnLimits {
                    timeout_ms: 10_000,
                    ..Default::default()
                },
                CancellationToken::new(),
            )
            .await
            .unwrap();

        assert_eq!(calls.load(Ordering::SeqCst), 2, "第二次建流应当成功");

        let events = events.lock().unwrap();
        let retrying: Vec<(String, u32, u32)> = events
            .iter()
            .filter_map(|event| match event {
                monolith_protocol::SessionEvent::TurnRetrying {
                    turn_id,
                    attempt,
                    max_attempts,
                    ..
                } => Some((turn_id.clone(), *attempt, *max_attempts)),
                _ => None,
            })
            .collect();
        assert_eq!(
            retrying,
            vec![(turn_id.to_string(), 1, MAX_TURN_RETRIES)],
            "第一次断开应只发一次 TurnRetrying 后重连成功"
        );
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, monolith_protocol::SessionEvent::TurnFailed { .. })),
            "重连成功后不得再发 TurnFailed"
        );
        assert!(
            events.iter().any(
                |event| matches!(event, monolith_protocol::SessionEvent::TurnCompleted { .. })
            ),
            "重连成功后应正常发 TurnCompleted"
        );
        drop(events);

        // 最终 assistant 文本 = 重连后整轮重发的完整输出；断流前的部分
        // 文本不得残留（避免同一条消息里出现两段重复内容）
        let assistant_row =
            sqlx::query("SELECT content_json, status FROM items WHERE thread_id = ? AND role = 'assistant' AND kind = 'message' ORDER BY ordinal DESC LIMIT 1")
                .bind(thread_id.to_string())
                .fetch_one(&pool)
                .await
                .unwrap();
        let assistant_json = assistant_row.try_get::<String, _>("content_json").unwrap();
        assert!(
            assistant_json.contains("reconnected answer"),
            "最终文本应为重连后的完整输出，got: {assistant_json}"
        );
        assert!(
            !assistant_json.contains("partial before disconnect"),
            "断流前的部分文本不得残留，got: {assistant_json}"
        );
        assert_eq!(
            assistant_row.try_get::<String, _>("status").unwrap(),
            "completed"
        );

        let turn_status: String =
            sqlx::query_scalar("SELECT status FROM turns WHERE id = ?")
                .bind(turn_id.to_string())
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(turn_status, "completed", "重连成功后 turn 必须是 completed");
    }

    /// D stream() 建立阶段失败（HTTP 4xx 等）：turn/thread 必须落 failed
    /// 状态（不能卡在 running），并发射带详情的 TurnFailed。
    #[tokio::test]
    async fn runtime_fails_turn_and_emits_turn_failed_when_stream_setup_fails() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        let session = SessionRepository::new(pool.clone())
            .create_session(None, "stream setup failure test", None)
            .await
            .unwrap();
        let thread_id = session.root_thread_id.unwrap();
        let events: Arc<std::sync::Mutex<Vec<monolith_protocol::SessionEvent>>> =
            Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink_events = events.clone();
        let runtime = AgentRuntime::new(
            Arc::new(SessionRepository::new(pool.clone())),
            Arc::new(ToolRegistry::new()),
            Arc::new(PermissionGate::new()),
        )
        .with_event_sink(move |event| {
            sink_events.lock().unwrap().push(event);
        });

        assert!(runtime
            .execute_turn(
                session.id,
                thread_id,
                "hello",
                None,
                None,
                Arc::new(SetupFailingAdapter),
                "test-key",
                "mock-model",
                None,
                &[],
                TurnLimits {
                    timeout_ms: 2_000,
                    ..Default::default()
                },
                CancellationToken::new(),
            )
            .await
            .is_err());

        // turn 不得卡在 running
        let turn_status = sqlx::query("SELECT status FROM turns ORDER BY started_at_ms DESC LIMIT 1")
            .fetch_one(&pool)
            .await
            .unwrap()
            .try_get::<String, _>("status")
            .unwrap();
        assert_eq!(turn_status, "failed", "turn must not stay running");

        let events = events.lock().unwrap();
        let turn_failed = events
            .iter()
            .find_map(|event| match event {
                monolith_protocol::SessionEvent::TurnFailed { error, .. } => Some(error.clone()),
                _ => None,
            })
            .expect("TurnFailed must be emitted when the stream cannot be established");
        assert!(
            turn_failed.contains("404"),
            "TurnFailed.error must carry HTTP status detail, got: {turn_failed}"
        );
    }

    #[tokio::test]
    async fn runtime_blocks_file_patch_when_another_thread_owns_the_file() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        let session = SessionRepository::new(pool.clone())
            .create_session(None, "file ownership test", None)
            .await
            .unwrap();
        let thread_id = session.root_thread_id.unwrap();
        let first_owner = Uuid::now_v7();
        let tracker = Arc::new(FileOwnershipTracker::new());
        tracker
            .claim("src/lib.rs", &first_owner.to_string())
            .await
            .unwrap();

        let mut registry = ToolRegistry::new();
        registry.register(Arc::new(monolith_tools::file_write::FilePatchTool));
        let permission_gate = Arc::new(PermissionGate::new());
        permission_gate
            .record_decision(
                "file.patch",
                &PermissionDecision::Allow {
                    scope: DecisionScope::Session,
                },
            )
            .await;
        let runtime = AgentRuntime::new(
            Arc::new(SessionRepository::new(pool.clone())),
            Arc::new(registry),
            permission_gate,
        )
        .with_file_ownership(tracker);

        runtime
            .execute_turn(
                session.id,
                thread_id,
                "apply the patch",
                None,
                None,
                Arc::new(FilePatchAdapter {
                    calls: Arc::new(AtomicUsize::new(0)),
                }),
                "test-key",
                "mock-file-patch",
                None,
                &["file.patch".to_string()],
                TurnLimits {
                    timeout_ms: 2_000,
                    max_rounds: 3,
                    ..Default::default()
                },
                CancellationToken::new(),
            )
            .await
            .unwrap();

        let result_json: String = sqlx::query_scalar(
            "SELECT content_json FROM items WHERE thread_id = ? AND kind = 'tool_result' ORDER BY ordinal DESC LIMIT 1",
        )
        .bind(thread_id.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
        let result: serde_json::Value = serde_json::from_str(&result_json).unwrap();
        assert_eq!(result["success"], false);
        assert_eq!(result["error"], "file ownership conflict; patch blocked");
        assert_eq!(result["output"]["file_path"], "src/lib.rs");
        assert_eq!(
            result["output"]["current_owners"][0],
            first_owner.to_string()
        );
    }

    // ── ToolNameCodec（provider 工具名线格式）────────────────────

    fn provider_compliant(name: &str) -> bool {
        !name.is_empty()
            && name.len() <= 64
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    }

    fn codec_def(name: &str) -> ToolDefinition {
        ToolDefinition {
            name: name.to_string(),
            description: String::new(),
            parameters: serde_json::json!({"type": "object"}),
        }
    }

    #[test]
    fn tool_name_codec_wire_names_are_provider_compliant_and_round_trip() {
        let defs = vec![
            codec_def("shell.exec"),
            codec_def("file.read"),
            codec_def("agent.delegate"),
            codec_def("mcp__github__get_issue"),
            codec_def("mcp__my.server__tool.with.dots"),
            codec_def(&"very.long.tool.name.".repeat(6)),
        ];
        let codec = ToolNameCodec::new(&defs);
        for def in &defs {
            let wire = codec.wire_name(&def.name);
            assert!(
                provider_compliant(&wire),
                "wire name not provider-compliant: {wire} (from {})",
                def.name
            );
            assert_eq!(
                codec.original_name(&wire),
                def.name,
                "round trip failed for {}",
                def.name
            );
        }
    }

    #[test]
    fn tool_name_codec_collisions_get_distinct_wire_names() {
        let defs = vec![codec_def("a.b"), codec_def("a_b")];
        let codec = ToolNameCodec::new(&defs);
        let first = codec.wire_name("a.b");
        let second = codec.wire_name("a_b");
        assert_ne!(first, second);
        assert!(provider_compliant(&first) && provider_compliant(&second));
        assert_eq!(codec.original_name(&first), "a.b");
        assert_eq!(codec.original_name(&second), "a_b");
    }

    #[test]
    fn tool_name_codec_wire_messages_map_only_tool_call_parts() {
        let codec = ToolNameCodec::new(&[codec_def("shell.exec")]);
        let messages = vec![ModelMessage {
            role: MessageRole::Assistant,
            parts: vec![
                ContentPart::Text {
                    text: "hi".to_string(),
                },
                ContentPart::ToolCall {
                    id: "call-1".to_string(),
                    name: "shell.exec".to_string(),
                    arguments: serde_json::json!({}),
                },
            ],
        }];
        let wired = codec.wire_messages(&messages);
        match &wired[0].parts[1] {
            ContentPart::ToolCall { name, .. } => assert_eq!(name, "shell_exec"),
            other => panic!("expected ToolCall, got {other:?}"),
        }
        match &wired[0].parts[0] {
            ContentPart::Text { text } => assert_eq!(text, "hi"),
            other => panic!("expected Text, got {other:?}"),
        }
        // 入参 messages 保持原始名不动
        match &messages[0].parts[1] {
            ContentPart::ToolCall { name, .. } => assert_eq!(name, "shell.exec"),
            _ => unreachable!(),
        }
    }

    struct EchoTool {
        executions: Arc<AtomicUsize>,
    }

    #[async_trait]
    impl monolith_tools::Tool for EchoTool {
        fn name(&self) -> &str {
            "test.echo"
        }
        fn description(&self) -> &str {
            "test echo tool"
        }
        fn risk_level(&self) -> RiskLevel {
            RiskLevel::Low
        }
        fn parameters_schema(&self) -> serde_json::Value {
            serde_json::json!({"type": "object"})
        }
        async fn execute(
            &self,
            _args: &serde_json::Value,
            _ctx: &ToolContext,
        ) -> monolith_tools::ToolResult {
            self.executions.fetch_add(1, Ordering::SeqCst);
            monolith_tools::ToolResult {
                success: true,
                output: serde_json::json!({"ok": true}),
                error: None,
            }
        }
    }

    /// 模拟严格 provider：只认线格式工具名，并断言请求里所有工具名
    /// （tools 定义 + 历史 tool_call）都符合 [A-Za-z0-9_-]{1,64}。
    struct WireNameAdapter {
        calls: Arc<AtomicUsize>,
    }

    #[async_trait]
    impl ProviderAdapter for WireNameAdapter {
        fn protocol(&self) -> &'static str {
            "mock-wire-names"
        }

        async fn stream(
            &self,
            request: &ModelRequest,
            _api_key: &str,
            _cancel: CancellationToken,
        ) -> ProviderResult<mpsc::Receiver<ModelEvent>> {
            let call = self.calls.fetch_add(1, Ordering::SeqCst);
            for def in &request.tools {
                assert!(
                    provider_compliant(&def.name),
                    "non-compliant tool name on wire: {}",
                    def.name
                );
            }
            for message in &request.messages {
                for part in &message.parts {
                    if let ContentPart::ToolCall { name, .. } = part {
                        assert!(
                            provider_compliant(name),
                            "non-compliant tool call name in history: {name}"
                        );
                    }
                }
            }
            let (tx, rx) = mpsc::channel(4);
            tokio::spawn(async move {
                if call == 0 {
                    let _ = tx
                        .send(ModelEvent::ToolCallComplete {
                            tool_call_id: "call-1".to_string(),
                            // provider 只认识线格式名
                            name: "test_echo".to_string(),
                            arguments: serde_json::json!({}),
                        })
                        .await;
                    let _ = tx
                        .send(ModelEvent::Finish {
                            finish_reason: FinishReason::ToolCalls,
                            completed_at: chrono::Utc::now(),
                        })
                        .await;
                } else {
                    let _ = tx
                        .send(ModelEvent::TextDelta {
                            text: "done".to_string(),
                        })
                        .await;
                    let _ = tx
                        .send(ModelEvent::Finish {
                            finish_reason: FinishReason::Stop,
                            completed_at: chrono::Utc::now(),
                        })
                        .await;
                }
            });
            Ok(rx)
        }

        async fn complete(
            &self,
            _request: &ModelRequest,
            _api_key: &str,
        ) -> ProviderResult<ModelEvent> {
            Err(ProviderError::Other(
                "mock complete is not used".to_string(),
            ))
        }
    }

    #[tokio::test]
    async fn execute_turn_maps_tool_names_to_wire_format_and_back() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        let session = SessionRepository::new(pool.clone())
            .create_session(None, "wire name test", None)
            .await
            .unwrap();
        let thread_id = session.root_thread_id.unwrap();

        let executions = Arc::new(AtomicUsize::new(0));
        let mut registry = ToolRegistry::new();
        registry.register(Arc::new(EchoTool {
            executions: executions.clone(),
        }));

        let runtime = AgentRuntime::new(
            Arc::new(SessionRepository::new(pool.clone())),
            Arc::new(registry),
            Arc::new(PermissionGate::new()),
        );

        runtime
            .execute_turn(
                session.id,
                thread_id,
                "echo please",
                None,
                None,
                Arc::new(WireNameAdapter {
                    calls: Arc::new(AtomicUsize::new(0)),
                }),
                "test-key",
                "mock-wire-names",
                None,
                &["test.echo".to_string()],
                TurnLimits {
                    timeout_ms: 2_000,
                    max_rounds: 3,
                    ..Default::default()
                },
                CancellationToken::new(),
            )
            .await
            .unwrap();

        assert_eq!(
            executions.load(Ordering::SeqCst),
            1,
            "tool should have executed exactly once (wire name mapped back to test.echo)"
        );
    }

    /// 模拟 provider：流建立后一直挂起，直到收到取消信号才回传 Error(Cancelled)
    ///（与真实 provider 的 consume_stream 取消语义一致）。
    struct HangingUntilCancelledAdapter;

    #[async_trait]
    impl ProviderAdapter for HangingUntilCancelledAdapter {
        fn protocol(&self) -> &'static str {
            "mock-hanging-until-cancelled"
        }

        async fn stream(
            &self,
            _request: &ModelRequest,
            _api_key: &str,
            cancel: CancellationToken,
        ) -> ProviderResult<mpsc::Receiver<ModelEvent>> {
            let (tx, rx) = mpsc::channel(4);
            tokio::spawn(async move {
                cancel.cancelled().await;
                let _ = tx
                    .send(ModelEvent::Error {
                        error: monolith_protocol::model::ProviderError {
                            kind: monolith_protocol::model::ProviderErrorKind::Cancelled,
                            message: "cancelled".to_string(),
                            status_code: None,
                            retry_after_ms: None,
                        },
                    })
                    .await;
            });
            Ok(rx)
        }

        async fn complete(
            &self,
            _request: &ModelRequest,
            _api_key: &str,
        ) -> ProviderResult<ModelEvent> {
            Err(ProviderError::Other("mock complete is not used".to_string()))
        }
    }

    /// 回归测试：流式进行中调用 cancel，turn 必须在有界时间内结束
    ///（不是挂起到 turn timeout），否则前端「停止」按钮相当于失效。
    #[tokio::test]
    async fn execute_turn_ends_when_cancelled_during_stream() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        let session = SessionRepository::new(pool.clone())
            .create_session(None, "cancel mid stream test", None)
            .await
            .unwrap();
        let thread_id = session.root_thread_id.unwrap();

        let runtime = AgentRuntime::new(
            Arc::new(SessionRepository::new(pool.clone())),
            Arc::new(ToolRegistry::new()),
            Arc::new(PermissionGate::new()),
        );

        let cancel = CancellationToken::new();
        let cancel_later = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            cancel_later.cancel();
        });

        // turn 内部 timeout 设长，避免被它误导结果；外层 5s 兜底。
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            runtime.execute_turn(
                session.id,
                thread_id,
                "hello",
                None,
                None,
                Arc::new(HangingUntilCancelledAdapter),
                "test-key",
                "mock-model",
                None,
                &[],
                TurnLimits {
                    timeout_ms: 30_000,
                    ..Default::default()
                },
                cancel,
            ),
        )
        .await;

        assert!(
            result.is_ok(),
            "execute_turn must finish after cancel, got: {:?}",
            result
        );
    }

    /// 回归测试：turn 被取消时必须 emits TurnFailed 终局事件。
    /// 否则前端（SessionChat / TaskDock / AgentInspector）收不到 turn_failed，
    /// runningTurns 不移除，停止后 UI 卡在 busy／停止态（“stop not working”）。
    #[tokio::test]
    async fn execute_turn_emits_turn_failed_when_cancelled_before_first_round() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        let session = SessionRepository::new(pool.clone())
            .create_session(None, "cancel event test", None)
            .await
            .unwrap();
        let thread_id = session.root_thread_id.unwrap();

        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_sink = events.clone();
        let runtime = AgentRuntime::new(
            Arc::new(SessionRepository::new(pool.clone())),
            Arc::new(ToolRegistry::new()),
            Arc::new(PermissionGate::new()),
        )
        .with_event_sink(move |event| {
            events_sink.lock().unwrap().push(event);
        });

        let cancel = CancellationToken::new();
        cancel.cancel();
        let _ = runtime
            .execute_turn(
                session.id,
                thread_id,
                "hello",
                None,
                None,
                Arc::new(MockAdapter),
                "test-key",
                "mock-model",
                None,
                &[],
                TurnLimits {
                    timeout_ms: 2_000,
                    ..Default::default()
                },
                cancel,
            )
            .await;

        let emitted = events.lock().unwrap();
        assert!(
            emitted
                .iter()
                .any(|e| matches!(e, monolith_protocol::SessionEvent::TurnFailed { .. })),
            "cancel path must emit TurnFailed so the frontend clears running state; got: {:?}",
            emitted
        );
    }
}
