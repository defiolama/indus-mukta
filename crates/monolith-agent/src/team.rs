//! Agent Team — 多 Agent 并行协作 (P3)
//!
//! P3-001: Agent Activity / Team 视图
//! P3-002: Agent Task 依赖 DAG
//! P3-003: 并发调度器与公平队列
//! P3-004: 子 Agent 消息与父 Agent 汇总协议
//! P3-005: Agent 取消、暂停、继续、重试和接管
//! P3-008: Planner → Worker → Reviewer 模板
//! P3-009: 多候选交叉验证工作流
//! P3-010: Agent 级成本、Token、时间预算
//! P3-012: Agent 路由 Fallback 和熔断

use monolith_db::{AgentTaskRecord, TaskRepository};
use monolith_domain::session::Thread;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

// ── Task DAG (P3-002) ────────────────────────────────

/// Agent Task 状态
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Pending,
    Queued,
    Running,
    WaitingDeps,
    Completed,
    Failed,
    Cancelled,
    /// Durable pause marker. SQLite stores this as `cancelled` plus metadata
    /// so existing databases keep their original status CHECK constraint.
    Paused,
    Skipped,
}

impl Default for TaskStatus {
    fn default() -> Self {
        Self::Pending
    }
}

/// Agent Task — DAG 中的一个节点
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentTask {
    pub id: String,
    pub session_id: String,
    pub creator_thread_id: String,
    pub assignee_agent_id: String,
    /// Durable collaboration pool scope for runtime rate/circuit controls.
    #[serde(default)]
    pub pool_id: Option<String>,
    pub assignee_thread_id: Option<String>,
    pub title: String,
    pub description: String,
    pub required_capability: String,
    pub status: TaskStatus,
    pub priority: i32,
    pub dependencies: Vec<String>,
    pub result_item_id: Option<String>,
    pub error: Option<String>,
    pub created_at_ms: i64,
    pub started_at_ms: Option<i64>,
    pub completed_at_ms: Option<i64>,
    /// 预算
    pub budget: TaskBudget,
    /// 实际用量
    pub usage: TaskUsage,
}

/// Task 预算 (P3-010)
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TaskBudget {
    pub max_tokens: Option<u64>,
    pub max_cost_micros: Option<u64>,
    pub timeout_ms: Option<u64>,
}

/// Task 实际用量 (P3-010)
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TaskUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_micros: u64,
    pub elapsed_ms: u64,
    /// Provider/model key used by the hierarchical budget ledger.
    #[serde(default)]
    pub provider_key: Option<String>,
    #[serde(default)]
    pub model_key: Option<String>,
    #[serde(default)]
    pub pool_key: Option<String>,
}

impl TaskUsage {
    fn budget_error(&self, budget: &TaskBudget) -> Option<String> {
        if let Some(max_tokens) = budget.max_tokens {
            let used_tokens = self.input_tokens.saturating_add(self.output_tokens);
            if used_tokens > max_tokens {
                return Some(format!(
                    "task token budget exceeded: {} > {}",
                    used_tokens, max_tokens
                ));
            }
        }
        if let Some(max_cost_micros) = budget.max_cost_micros {
            if self.cost_micros > max_cost_micros {
                return Some(format!(
                    "task cost budget exceeded: {} > {} micros",
                    self.cost_micros, max_cost_micros
                ));
            }
        }
        if let Some(timeout_ms) = budget.timeout_ms {
            if self.elapsed_ms > timeout_ms {
                return Some(format!(
                    "task time budget exceeded: {} > {} ms",
                    self.elapsed_ms, timeout_ms
                ));
            }
        }
        None
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BudgetLimits {
    pub max_tokens: Option<u64>,
    pub max_cost_micros: Option<u64>,
    /// Optional early-warning threshold. When absent, 80% is used.
    #[serde(default)]
    pub warning_ratio: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BudgetTotals {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_micros: u64,
}

impl BudgetTotals {
    fn add(&mut self, usage: &TaskUsage) {
        self.input_tokens = self.input_tokens.saturating_add(usage.input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(usage.output_tokens);
        self.cost_micros = self.cost_micros.saturating_add(usage.cost_micros);
    }

    fn tokens(&self) -> u64 {
        self.input_tokens.saturating_add(self.output_tokens)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BudgetAlert {
    pub scope: String,
    pub metric: String,
    pub projected: u64,
    pub limit: u64,
    pub ratio: f32,
}

/// Runtime budget ledger. Team, Agent and Provider limits are checked before
/// any counter is mutated, so a rejected call cannot partially consume budget.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BudgetLedger {
    pub team_limits: BudgetLimits,
    pub agent_limits: HashMap<String, BudgetLimits>,
    pub provider_limits: HashMap<String, BudgetLimits>,
    #[serde(default)]
    pub model_limits: HashMap<String, BudgetLimits>,
    #[serde(default)]
    pub pool_limits: HashMap<String, BudgetLimits>,
    pub team_usage: BudgetTotals,
    pub agent_usage: HashMap<String, BudgetTotals>,
    pub provider_usage: HashMap<String, BudgetTotals>,
    #[serde(default)]
    pub model_usage: HashMap<String, BudgetTotals>,
    #[serde(default)]
    pub pool_usage: HashMap<String, BudgetTotals>,
    pub task_usage: HashMap<String, BudgetTotals>,
    #[serde(default)]
    pub alerts: Vec<BudgetAlert>,
}

impl BudgetLedger {
    pub fn record(
        &mut self,
        task_id: &str,
        agent_id: &str,
        provider_key: Option<&str>,
        usage: &TaskUsage,
    ) -> Result<(), String> {
        check_budget("team", &self.team_limits, &self.team_usage, usage)?;
        if let Some(limits) = self.agent_limits.get(agent_id) {
            let current = self.agent_usage.get(agent_id).cloned().unwrap_or_default();
            check_budget(&format!("agent {agent_id}"), limits, &current, usage)?;
        }
        if let Some(provider_key) = provider_key {
            if let Some(limits) = self.provider_limits.get(provider_key) {
                let current = self
                    .provider_usage
                    .get(provider_key)
                    .cloned()
                    .unwrap_or_default();
                check_budget(&format!("provider {provider_key}"), limits, &current, usage)?;
            }
        }
        if let Some(model_key) = usage.model_key.as_deref() {
            if let Some(limits) = self.model_limits.get(model_key) {
                let current = self.model_usage.get(model_key).cloned().unwrap_or_default();
                check_budget(&format!("model {model_key}"), limits, &current, usage)?;
            }
        }
        if let Some(pool_key) = usage.pool_key.as_deref() {
            if let Some(limits) = self.pool_limits.get(pool_key) {
                let current = self.pool_usage.get(pool_key).cloned().unwrap_or_default();
                check_budget(&format!("pool {pool_key}"), limits, &current, usage)?;
            }
        }
        push_budget_alerts(
            &mut self.alerts,
            "team",
            &self.team_limits,
            &self.team_usage,
            usage,
        );
        if let Some(limits) = self.agent_limits.get(agent_id) {
            let current = self.agent_usage.get(agent_id).cloned().unwrap_or_default();
            push_budget_alerts(
                &mut self.alerts,
                &format!("agent {agent_id}"),
                limits,
                &current,
                usage,
            );
        }
        if let Some(provider_key) = provider_key {
            if let Some(limits) = self.provider_limits.get(provider_key) {
                let current = self
                    .provider_usage
                    .get(provider_key)
                    .cloned()
                    .unwrap_or_default();
                push_budget_alerts(
                    &mut self.alerts,
                    &format!("provider {provider_key}"),
                    limits,
                    &current,
                    usage,
                );
            }
        }
        if let Some(model_key) = usage.model_key.as_deref() {
            if let Some(limits) = self.model_limits.get(model_key) {
                let current = self.model_usage.get(model_key).cloned().unwrap_or_default();
                push_budget_alerts(
                    &mut self.alerts,
                    &format!("model {model_key}"),
                    limits,
                    &current,
                    usage,
                );
            }
        }
        if let Some(pool_key) = usage.pool_key.as_deref() {
            if let Some(limits) = self.pool_limits.get(pool_key) {
                let current = self.pool_usage.get(pool_key).cloned().unwrap_or_default();
                push_budget_alerts(
                    &mut self.alerts,
                    &format!("pool {pool_key}"),
                    limits,
                    &current,
                    usage,
                );
            }
        }
        self.team_usage.add(usage);
        self.agent_usage
            .entry(agent_id.to_string())
            .or_default()
            .add(usage);
        if let Some(provider_key) = provider_key {
            self.provider_usage
                .entry(provider_key.to_string())
                .or_default()
                .add(usage);
        }
        if let Some(model_key) = usage.model_key.as_deref() {
            self.model_usage
                .entry(model_key.to_string())
                .or_default()
                .add(usage);
        }
        if let Some(pool_key) = usage.pool_key.as_deref() {
            self.pool_usage
                .entry(pool_key.to_string())
                .or_default()
                .add(usage);
        }
        self.task_usage
            .entry(task_id.to_string())
            .or_default()
            .add(usage);
        Ok(())
    }
}

fn push_budget_alerts(
    alerts: &mut Vec<BudgetAlert>,
    scope: &str,
    limits: &BudgetLimits,
    current: &BudgetTotals,
    usage: &TaskUsage,
) {
    let ratio = limits.warning_ratio.unwrap_or(0.8).clamp(0.01, 1.0);
    let projected_tokens = current
        .tokens()
        .saturating_add(usage.input_tokens.saturating_add(usage.output_tokens));
    if let Some(limit) = limits.max_tokens {
        if (projected_tokens as f64) >= (limit as f64 * ratio as f64) {
            alerts.push(BudgetAlert {
                scope: scope.to_string(),
                metric: "tokens".to_string(),
                projected: projected_tokens,
                limit,
                ratio,
            });
        }
    }
    let projected_cost = current.cost_micros.saturating_add(usage.cost_micros);
    if let Some(limit) = limits.max_cost_micros {
        if (projected_cost as f64) >= (limit as f64 * ratio as f64) {
            alerts.push(BudgetAlert {
                scope: scope.to_string(),
                metric: "cost_micros".to_string(),
                projected: projected_cost,
                limit,
                ratio,
            });
        }
    }
}

fn check_budget(
    scope: &str,
    limits: &BudgetLimits,
    current: &BudgetTotals,
    usage: &TaskUsage,
) -> Result<(), String> {
    let projected_tokens = current
        .tokens()
        .saturating_add(usage.input_tokens.saturating_add(usage.output_tokens));
    if let Some(max_tokens) = limits.max_tokens {
        if projected_tokens > max_tokens {
            return Err(format!(
                "{scope} token budget exceeded: {projected_tokens} > {max_tokens}"
            ));
        }
    }
    let projected_cost = current.cost_micros.saturating_add(usage.cost_micros);
    if let Some(max_cost_micros) = limits.max_cost_micros {
        if projected_cost > max_cost_micros {
            return Err(format!(
                "{scope} cost budget exceeded: {projected_cost} > {max_cost_micros} micros"
            ));
        }
    }
    Ok(())
}

/// Task DAG — 管理依赖关系和拓扑排序
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskDag {
    pub tasks: HashMap<String, AgentTask>,
    /// 邻接表: task_id → 依赖此 task 的 task_ids
    pub dependents: HashMap<String, Vec<String>>,
}

impl TaskDag {
    pub fn new() -> Self {
        Self {
            tasks: HashMap::new(),
            dependents: HashMap::new(),
        }
    }

    pub fn add_task(&mut self, task: AgentTask) {
        for dep in &task.dependencies {
            self.dependents
                .entry(dep.clone())
                .or_default()
                .push(task.id.clone());
        }
        self.tasks.insert(task.id.clone(), task);
    }

    pub fn remove_task(&mut self, task_id: &str) {
        if let Some(task) = self.tasks.remove(task_id) {
            for dep in &task.dependencies {
                if let Some(deps) = self.dependents.get_mut(dep) {
                    deps.retain(|d| d != task_id);
                }
            }
        }
        self.dependents.remove(task_id);
    }

    /// 拓扑排序 — 返回可执行顺序
    pub fn topological_sort(&self) -> Vec<String> {
        let mut in_degree: HashMap<&String, usize> = HashMap::new();
        for id in self.tasks.keys() {
            in_degree.insert(id, 0);
        }
        for task in self.tasks.values() {
            for dep in &task.dependencies {
                if self.tasks.contains_key(dep) {
                    *in_degree.entry(&task.id).or_insert(0) += 1;
                }
            }
        }

        let mut queue: VecDeque<&String> = in_degree
            .iter()
            .filter(|(_, &d)| d == 0)
            .map(|(k, _)| *k)
            .collect();

        let mut result = Vec::new();
        while let Some(id) = queue.pop_front() {
            result.push(id.clone());
            if let Some(deps) = self.dependents.get(id) {
                for dep in deps {
                    if let Some(d) = in_degree.get_mut(dep) {
                        *d -= 1;
                        if *d == 0 {
                            queue.push_back(dep);
                        }
                    }
                }
            }
        }
        result
    }

    /// 获取所有可执行的 task（依赖已满足 + 状态为 Pending/Queued）
    pub fn ready_tasks(&self) -> Vec<&AgentTask> {
        self.tasks
            .values()
            .filter(|t| {
                matches!(t.status, TaskStatus::Pending | TaskStatus::Queued)
                    && t.dependencies.iter().all(|dep| {
                        self.tasks
                            .get(dep)
                            .map(|d| matches!(d.status, TaskStatus::Completed))
                            .unwrap_or(true)
                    })
            })
            .collect()
    }

    /// 检测循环依赖
    pub fn has_cycle(&self) -> bool {
        let sorted = self.topological_sort();
        sorted.len() != self.tasks.len()
    }

    /// 获取直接依赖
    pub fn dependencies_of(&self, task_id: &str) -> Vec<&AgentTask> {
        self.tasks
            .get(task_id)
            .map(|t| {
                t.dependencies
                    .iter()
                    .filter_map(|dep| self.tasks.get(dep))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// 获取直接依赖者
    pub fn dependents_of(&self, task_id: &str) -> Vec<&AgentTask> {
        self.dependents
            .get(task_id)
            .map(|deps| deps.iter().filter_map(|d| self.tasks.get(d)).collect())
            .unwrap_or_default()
    }
}

impl Default for TaskDag {
    fn default() -> Self {
        Self::new()
    }
}

// ── Scheduler (P3-003) ───────────────────────────────

/// 公平队列调度器 — 按 priority 排序，同 priority 轮转
pub struct TaskScheduler {
    pub dag: Arc<Mutex<TaskDag>>,
    /// 正在运行的 task IDs
    running: Arc<Mutex<HashSet<String>>>,
    /// 最大并发数
    max_concurrency: usize,
    /// 取消令牌
    cancel_tokens: Arc<Mutex<HashMap<String, CancellationToken>>>,
    repository: Option<TaskRepository>,
    budget_ledger: Arc<Mutex<BudgetLedger>>,
}

impl TaskScheduler {
    pub fn new(dag: Arc<Mutex<TaskDag>>, max_concurrency: usize) -> Self {
        Self {
            dag,
            running: Arc::new(Mutex::new(HashSet::new())),
            max_concurrency,
            cancel_tokens: Arc::new(Mutex::new(HashMap::new())),
            repository: None,
            budget_ledger: Arc::new(Mutex::new(BudgetLedger::default())),
        }
    }

    pub fn with_repository(mut self, repository: TaskRepository) -> Self {
        self.repository = Some(repository);
        self
    }

    pub async fn set_budget_ledger(&self, ledger: BudgetLedger) {
        *self.budget_ledger.lock().await = ledger;
    }

    pub async fn budget_snapshot(&self) -> BudgetLedger {
        self.budget_ledger.lock().await.clone()
    }

    pub async fn record_usage(&self, task_id: &str, usage: &TaskUsage) -> anyhow::Result<()> {
        let task = self
            .task(task_id)
            .await
            .ok_or_else(|| anyhow::anyhow!("task {task_id} not found"))?;
        let agent_id = task.assignee_agent_id.clone();
        self.budget_ledger
            .lock()
            .await
            .record(task_id, &agent_id, usage.provider_key.as_deref(), usage)
            .map_err(anyhow::Error::msg)
    }

    /// Refresh the scheduling index from SQLite. SQLite is the durable source
    /// of truth; the in-memory DAG is only an acceleration/index for cycle and
    /// dependency calculations inside one process.
    async fn refresh_from_repository(&self) -> anyhow::Result<()> {
        let Some(repository) = &self.repository else {
            return Ok(());
        };
        let records = repository.list_tasks(None).await?;
        let mut refreshed = TaskDag::new();
        for record in records {
            if let Some(task) = task_from_record(record) {
                refreshed.add_task(task);
            }
        }
        if refreshed.has_cycle() {
            anyhow::bail!("durable agent task graph contains a dependency cycle");
        }
        *self.dag.lock().await = refreshed;
        Ok(())
    }

    /// Restore the durable DAG after a process restart. Running tasks are
    /// re-queued before loading so no task is left permanently stuck.
    pub async fn restore_from_repository(&self) -> anyhow::Result<usize> {
        let Some(repository) = &self.repository else {
            return Ok(0);
        };
        let recovered = repository.recover_running_tasks().await?;
        if recovered > 0 {
            tracing::warn!(count = recovered, "re-queued interrupted agent tasks");
        }
        let records = repository.list_tasks(None).await?;
        let mut dag = self.dag.lock().await;
        let mut restored = 0;
        for record in records {
            if dag.tasks.contains_key(&record.id) {
                continue;
            }
            if let Some(task) = task_from_record(record) {
                dag.add_task(task);
                restored += 1;
            }
        }
        Ok(restored)
    }

    /// Enqueue a task in both the in-memory scheduling index and SQLite.
    pub async fn enqueue_task(&self, task: AgentTask) -> anyhow::Result<()> {
        {
            let mut dag = self.dag.lock().await;
            if dag.tasks.contains_key(&task.id) {
                anyhow::bail!("agent task {} already exists", task.id);
            }
            dag.add_task(task.clone());
            if dag.has_cycle() {
                dag.remove_task(&task.id);
                anyhow::bail!(
                    "adding agent task {} would create a dependency cycle",
                    task.id
                );
            }
        }

        if let Some(repository) = &self.repository {
            if let Err(error) = repository
                .insert_task(
                    &task.id,
                    &task.session_id,
                    &task.creator_thread_id,
                    non_empty(&task.assignee_agent_id),
                    &task.title,
                    Some(&task.description),
                    non_empty(&task.required_capability),
                    task_status_str(&task.status),
                    task.priority,
                    task.result_item_id.as_deref(),
                    &task.dependencies,
                    Some(&task_metadata(&task)),
                    task.created_at_ms,
                )
                .await
            {
                self.dag.lock().await.remove_task(&task.id);
                return Err(error);
            }
        }
        Ok(())
    }

    pub async fn task(&self, task_id: &str) -> Option<AgentTask> {
        let _ = self.refresh_from_repository().await;
        self.dag.lock().await.tasks.get(task_id).cloned()
    }

    /// 获取下一批可调度的 task
    pub async fn next_batch(&self) -> Vec<String> {
        let _ = self.refresh_from_repository().await;
        let dag = self.dag.lock().await;
        let running = self.running.lock().await;

        let available_slots = self.max_concurrency.saturating_sub(running.len());
        if available_slots == 0 {
            return Vec::new();
        }

        let mut ready: Vec<&AgentTask> = dag
            .ready_tasks()
            .into_iter()
            .filter(|t| !running.contains(&t.id))
            .collect();

        // 按 priority 排序（数值越小优先级越高）
        ready.sort_by_key(|t| t.priority);

        ready
            .into_iter()
            .take(available_slots)
            .map(|t| t.id.clone())
            .collect()
    }

    /// 标记 task 开始运行
    pub async fn try_start_task(&self, task_id: &str) -> anyhow::Result<Option<CancellationToken>> {
        if let Some(repository) = &self.repository {
            let claimed = repository
                .claim_task(task_id, chrono::Utc::now().timestamp_millis())
                .await?;
            if !claimed {
                return Ok(None);
            }
        }
        let mut cancel_tokens = self.cancel_tokens.lock().await;
        let mut running = self.running.lock().await;
        if running.len() >= self.max_concurrency {
            // A durable claim may have succeeded just before another worker
            // filled the last slot. Return it to the queue so the dispatcher
            // can pick it up on the next poll instead of losing the task.
            if let Some(repository) = &self.repository {
                drop(running);
                drop(cancel_tokens);
                repository
                    .set_status(
                        task_id,
                        "queued",
                        None,
                        chrono::Utc::now().timestamp_millis(),
                    )
                    .await?;
            }
            return Ok(None);
        }
        let token = CancellationToken::new();
        cancel_tokens.insert(task_id.to_string(), token.clone());
        running.insert(task_id.to_string());
        drop(running);
        drop(cancel_tokens);
        let mut dag = self.dag.lock().await;
        if let Some(task) = dag.tasks.get_mut(task_id) {
            task.status = TaskStatus::Running;
            task.started_at_ms = Some(chrono::Utc::now().timestamp_millis());
        }
        Ok(Some(token))
    }

    pub async fn start_task(&self, task_id: &str) -> CancellationToken {
        self.try_start_task(task_id)
            .await
            .ok()
            .flatten()
            .unwrap_or_else(CancellationToken::new)
    }

    /// 标记 task 完成
    pub async fn complete_task(&self, task_id: &str, usage: TaskUsage) {
        self.cancel_tokens.lock().await.remove(task_id);
        self.running.lock().await.remove(task_id);
        let mut dag = self.dag.lock().await;
        let task_snapshot = if let Some(task) = dag.tasks.get_mut(task_id) {
            task.completed_at_ms = Some(chrono::Utc::now().timestamp_millis());
            task.usage = usage;
            task.error = task.usage.budget_error(&task.budget);
            task.status = if task.error.is_some() {
                TaskStatus::Failed
            } else {
                TaskStatus::Completed
            };
            Some(task.clone())
        } else {
            None
        };
        drop(dag);
        if let Some(repository) = &self.repository {
            if let Some(task) = task_snapshot.as_ref() {
                let _ = repository
                    .set_metadata(
                        task_id,
                        &task_metadata(&task),
                        chrono::Utc::now().timestamp_millis(),
                    )
                    .await;
            }
            let _ = repository
                .set_status(
                    task_id,
                    if task_snapshot
                        .as_ref()
                        .map(|task| matches!(task.status, TaskStatus::Completed))
                        .unwrap_or(false)
                    {
                        "completed"
                    } else {
                        "failed"
                    },
                    task_snapshot
                        .as_ref()
                        .and_then(|task| task.error.as_deref()),
                    chrono::Utc::now().timestamp_millis(),
                )
                .await;
        }
    }

    /// 标记 task 失败
    pub async fn fail_task(&self, task_id: &str, error: String) {
        self.cancel_tokens.lock().await.remove(task_id);
        self.running.lock().await.remove(task_id);
        let mut dag = self.dag.lock().await;
        if let Some(task) = dag.tasks.get_mut(task_id) {
            task.status = TaskStatus::Failed;
            task.error = Some(error.clone());
            task.completed_at_ms = Some(chrono::Utc::now().timestamp_millis());
        }
        drop(dag);
        if let Some(repository) = &self.repository {
            let _ = repository
                .set_status(
                    task_id,
                    "failed",
                    Some(&error),
                    chrono::Utc::now().timestamp_millis(),
                )
                .await;
        }
    }

    /// 取消 task (P3-005)
    pub async fn cancel_task(&self, task_id: &str) {
        if let Some(token) = self.cancel_tokens.lock().await.remove(task_id) {
            token.cancel();
        }
        self.running.lock().await.remove(task_id);
        let mut dag = self.dag.lock().await;
        if let Some(task) = dag.tasks.get_mut(task_id) {
            task.status = TaskStatus::Cancelled;
            task.completed_at_ms = Some(chrono::Utc::now().timestamp_millis());
        }
        drop(dag);
        if let Some(repository) = &self.repository {
            let _ = repository
                .set_status(
                    task_id,
                    "cancelled",
                    None,
                    chrono::Utc::now().timestamp_millis(),
                )
                .await;
        }
    }

    /// 暂停 task (P3-005) — 通过取消令牌实现
    pub async fn pause_task(&self, task_id: &str) {
        if let Some(token) = self.cancel_tokens.lock().await.remove(task_id) {
            token.cancel();
        }
        self.running.lock().await.remove(task_id);
        let mut dag = self.dag.lock().await;
        let snapshot = if let Some(task) = dag.tasks.get_mut(task_id) {
            task.status = TaskStatus::Paused;
            task.error = Some("paused by user".to_string());
            Some(task.clone())
        } else {
            None
        };
        drop(dag);
        if let Some(repository) = &self.repository {
            if let Some(task) = snapshot.as_ref() {
                let _ = repository
                    .set_status(
                        task_id,
                        "cancelled",
                        task.error.as_deref(),
                        chrono::Utc::now().timestamp_millis(),
                    )
                    .await;
                let _ = repository
                    .set_metadata(
                        task_id,
                        &task_metadata(task),
                        chrono::Utc::now().timestamp_millis(),
                    )
                    .await;
            }
        }
    }

    /// Resume a paused task through the normal durable queue.
    pub async fn resume_task(&self, task_id: &str) -> anyhow::Result<()> {
        let mut dag = self.dag.lock().await;
        let task = dag
            .tasks
            .get_mut(task_id)
            .ok_or_else(|| anyhow::anyhow!("task not found"))?;
        if !matches!(task.status, TaskStatus::Paused | TaskStatus::Cancelled) {
            anyhow::bail!("task is not paused or cancelled");
        }
        task.status = TaskStatus::Queued;
        task.error = None;
        let snapshot = task.clone();
        drop(dag);
        if let Some(repository) = &self.repository {
            repository
                .set_status(
                    task_id,
                    "queued",
                    None,
                    chrono::Utc::now().timestamp_millis(),
                )
                .await?;
            repository
                .set_metadata(
                    task_id,
                    &task_metadata(&snapshot),
                    chrono::Utc::now().timestamp_millis(),
                )
                .await?;
        }
        Ok(())
    }

    /// Hand a task to another configured agent and put it back in the queue.
    pub async fn takeover_task(&self, task_id: &str, agent_id: String) -> anyhow::Result<()> {
        if agent_id.trim().is_empty() {
            anyhow::bail!("takeover agent id cannot be empty");
        }
        if let Some(token) = self.cancel_tokens.lock().await.remove(task_id) {
            token.cancel();
        }
        self.running.lock().await.remove(task_id);
        let mut dag = self.dag.lock().await;
        let task = dag
            .tasks
            .get_mut(task_id)
            .ok_or_else(|| anyhow::anyhow!("task not found"))?;
        if matches!(
            task.status,
            TaskStatus::Completed | TaskStatus::Failed | TaskStatus::Skipped
        ) {
            anyhow::bail!("terminal task cannot be taken over");
        }
        task.status = TaskStatus::Queued;
        task.assignee_agent_id = agent_id.clone();
        task.assignee_thread_id = None;
        task.started_at_ms = None;
        task.completed_at_ms = None;
        task.error = Some(format!("taken over by agent {agent_id}"));
        let snapshot = task.clone();
        drop(dag);
        if let Some(repository) = &self.repository {
            repository.set_assignee_agent(task_id, &agent_id).await?;
            repository
                .set_status(
                    task_id,
                    "queued",
                    snapshot.error.as_deref(),
                    chrono::Utc::now().timestamp_millis(),
                )
                .await?;
            repository
                .set_metadata(
                    task_id,
                    &task_metadata(&snapshot),
                    chrono::Utc::now().timestamp_millis(),
                )
                .await?;
            repository
                .append_message(
                    task_id,
                    "from_subagent",
                    &serde_json::json!({ "event": "task_taken_over", "agent_id": agent_id })
                        .to_string(),
                )
                .await?;
        }
        Ok(())
    }

    /// 重试 task (P3-005)
    pub async fn retry_task(&self, task_id: &str) -> CancellationToken {
        let mut dag = self.dag.lock().await;
        if let Some(task) = dag.tasks.get_mut(task_id) {
            task.status = TaskStatus::Queued;
            task.error = None;
            task.started_at_ms = None;
            task.completed_at_ms = None;
            task.usage = TaskUsage::default();
        }
        drop(dag);
        if let Some(repository) = &self.repository {
            let _ = repository
                .set_status(
                    task_id,
                    "queued",
                    None,
                    chrono::Utc::now().timestamp_millis(),
                )
                .await;
        }
        self.start_task(task_id).await
    }

    /// Reviewer rejection creates an auditable rework edge. The same durable
    /// task is re-queued, optionally assigned to a second candidate, and the
    /// reviewer feedback is retained as the task error until the next run.
    pub async fn rework_task(
        &self,
        task_id: &str,
        feedback: String,
        alternative_agent_id: Option<String>,
    ) -> anyhow::Result<()> {
        if let Some(token) = self.cancel_tokens.lock().await.remove(task_id) {
            token.cancel();
        }
        self.running.lock().await.remove(task_id);
        let mut dag = self.dag.lock().await;
        let task = dag
            .tasks
            .get_mut(task_id)
            .ok_or_else(|| anyhow::anyhow!("task not found"))?;
        task.status = TaskStatus::Queued;
        task.error = Some(feedback.clone());
        task.started_at_ms = None;
        task.completed_at_ms = None;
        task.assignee_thread_id = None;
        if let Some(agent_id) = &alternative_agent_id {
            task.assignee_agent_id = agent_id.clone();
        }
        let snapshot = task.clone();
        drop(dag);
        if let Some(repository) = &self.repository {
            if let Some(agent_id) = alternative_agent_id {
                repository.set_assignee_agent(task_id, &agent_id).await?;
            }
            repository
                .set_status(
                    task_id,
                    "queued",
                    Some(&feedback),
                    chrono::Utc::now().timestamp_millis(),
                )
                .await?;
            repository
                .set_metadata(
                    task_id,
                    &task_metadata(&snapshot),
                    chrono::Utc::now().timestamp_millis(),
                )
                .await?;
            // `agent_messages.direction` is intentionally kept within the
            // original durable contract (`to_subagent`/`from_subagent`).
            // The review event kind lives in the payload so existing SQLite
            // databases do not reject the audit row through the CHECK clause.
            repository
                .append_message(
                    task_id,
                    "from_subagent",
                    &serde_json::json!({
                        "event": "review_rejected",
                        "feedback": feedback,
                        "alternative_agent_id": snapshot.assignee_agent_id,
                    })
                    .to_string(),
                )
                .await?;
        }
        Ok(())
    }

    /// Record an approval decision without changing the durable task state.
    /// The reviewer result remains queryable even when the task was already
    /// completed before the review command arrived.
    pub async fn approve_task(&self, task_id: &str) -> anyhow::Result<()> {
        if !self.dag.lock().await.tasks.contains_key(task_id) {
            anyhow::bail!("task not found");
        }
        if let Some(repository) = &self.repository {
            repository
                .append_message(
                    task_id,
                    "from_subagent",
                    &serde_json::json!({
                        "event": "review_approved",
                        "approved": true,
                    })
                    .to_string(),
                )
                .await?;
        }
        Ok(())
    }

    /// 获取所有 task 状态快照
    pub async fn snapshot(&self) -> Vec<AgentTask> {
        let _ = self.refresh_from_repository().await;
        let dag = self.dag.lock().await;
        let mut tasks: Vec<AgentTask> = dag.tasks.values().cloned().collect();
        tasks.sort_by_key(|t| (t.priority, t.created_at_ms));
        tasks
    }
}

/// Runtime boundary used by the durable dispatcher.  The desktop process
/// supplies an implementation backed by `AgentRuntime`; tests can provide a
/// deterministic executor without constructing a Tauri window.
#[async_trait::async_trait]
pub trait TeamTaskExecutor: Send + Sync {
    async fn execute(
        &self,
        task: AgentTask,
        cancel: CancellationToken,
    ) -> Result<TaskUsage, String>;
}

#[derive(Debug, Clone)]
pub enum TeamTaskEvent {
    Started { task: AgentTask },
    Completed { task: AgentTask, usage: TaskUsage },
    Failed { task: AgentTask, error: String },
}

/// Durable Team dispatcher.  SQLite claiming remains the source of truth;
/// this type only owns the process-local execution fan-out and terminal
/// status transition.  A new process can construct it after
/// `restore_from_repository` and safely resume queued work.
pub struct DurableTaskDispatcher<E> {
    scheduler: Arc<Mutex<TaskScheduler>>,
    executor: Arc<E>,
    event_sink: Option<Arc<dyn Fn(TeamTaskEvent) + Send + Sync>>,
}

impl<E> DurableTaskDispatcher<E>
where
    E: TeamTaskExecutor + 'static,
{
    pub fn new(scheduler: Arc<Mutex<TaskScheduler>>, executor: Arc<E>) -> Self {
        Self {
            scheduler,
            executor,
            event_sink: None,
        }
    }

    pub fn with_event_sink<F>(mut self, sink: F) -> Self
    where
        F: Fn(TeamTaskEvent) + Send + Sync + 'static,
    {
        self.event_sink = Some(Arc::new(sink));
        self
    }

    /// Claim and start one batch.  Each returned handle owns exactly one
    /// claimed task; callers must await the handles before polling again if
    /// they need a deterministic drain.
    pub async fn dispatch_once(&self) -> Vec<tokio::task::JoinHandle<()>> {
        let task_ids = self.scheduler.lock().await.next_batch().await;
        let mut handles = Vec::with_capacity(task_ids.len());
        for task_id in task_ids {
            let claimed = {
                let scheduler = self.scheduler.lock().await;
                let Some(task) = scheduler.task(&task_id).await else {
                    continue;
                };
                match scheduler.try_start_task(&task_id).await {
                    Ok(Some(cancel)) => Some((task, cancel)),
                    Ok(None) => None,
                    Err(error) => {
                        tracing::warn!(%task_id, %error, "failed to claim durable team task");
                        None
                    }
                }
            };
            let Some((task, cancel)) = claimed else {
                continue;
            };
            if let Some(sink) = &self.event_sink {
                sink(TeamTaskEvent::Started { task: task.clone() });
            }
            let scheduler = self.scheduler.clone();
            let executor = self.executor.clone();
            let event_sink = self.event_sink.clone();
            handles.push(tokio::spawn(async move {
                let task_id = task.id.clone();
                let task_for_event = task.clone();
                match executor.execute(task, cancel).await {
                    Ok(usage) => {
                        scheduler
                            .lock()
                            .await
                            .complete_task(&task_id, usage.clone())
                            .await;
                        if let Some(sink) = event_sink {
                            let snapshot = scheduler
                                .lock()
                                .await
                                .task(&task_id)
                                .await
                                .unwrap_or(task_for_event);
                            if matches!(snapshot.status, TaskStatus::Failed) {
                                sink(TeamTaskEvent::Failed {
                                    error: snapshot
                                        .error
                                        .clone()
                                        .unwrap_or_else(|| "team task budget exceeded".to_string()),
                                    task: snapshot,
                                });
                            } else {
                                sink(TeamTaskEvent::Completed {
                                    task: snapshot,
                                    usage,
                                });
                            }
                        }
                    }
                    Err(error) => {
                        scheduler
                            .lock()
                            .await
                            .fail_task(&task_id, error.clone())
                            .await;
                        if let Some(sink) = event_sink {
                            if let Some(snapshot) = scheduler.lock().await.task(&task_id).await {
                                sink(TeamTaskEvent::Failed {
                                    task: snapshot,
                                    error,
                                });
                            }
                        }
                    }
                }
            }));
        }
        handles
    }

    /// Drain all currently queued work until the durable graph is terminal.
    /// `max_polls` is a hard bound so a malformed dependency graph cannot
    /// create an infinite background test or shutdown wait.
    pub async fn run_until_idle(
        &self,
        max_polls: usize,
        poll_interval: std::time::Duration,
    ) -> anyhow::Result<()> {
        for _ in 0..max_polls.max(1) {
            let handles = self.dispatch_once().await;
            for handle in handles {
                handle
                    .await
                    .map_err(|error| anyhow::anyhow!("team task worker panicked: {error}"))?;
            }
            let snapshot = self.scheduler.lock().await.snapshot().await;
            let unfinished = snapshot.iter().any(|task| {
                matches!(
                    task.status,
                    TaskStatus::Pending
                        | TaskStatus::Queued
                        | TaskStatus::WaitingDeps
                        | TaskStatus::Running
                )
            });
            if !unfinished {
                return Ok(());
            }
            tokio::time::sleep(poll_interval).await;
        }
        anyhow::bail!("durable team dispatcher did not become idle within poll budget")
    }
}

fn non_empty(value: &str) -> Option<&str> {
    (!value.trim().is_empty()).then_some(value)
}

fn task_status_str(status: &TaskStatus) -> &'static str {
    match status {
        // SQLite's durable task contract starts at queued; Pending is the
        // in-memory authoring state used before the task is persisted.
        TaskStatus::Pending => "queued",
        TaskStatus::Queued => "queued",
        TaskStatus::Running => "running",
        TaskStatus::WaitingDeps => "queued",
        TaskStatus::Completed => "completed",
        TaskStatus::Failed => "failed",
        TaskStatus::Cancelled => "cancelled",
        TaskStatus::Paused => "cancelled",
        TaskStatus::Skipped => "cancelled",
    }
}

fn task_metadata(task: &AgentTask) -> String {
    serde_json::json!({
        "error": task.error,
        "paused": matches!(task.status, TaskStatus::Paused),
        "pool_id": task.pool_id,
        "budget": task.budget,
        "usage": task.usage,
    })
    .to_string()
}

fn task_from_record(record: AgentTaskRecord) -> Option<AgentTask> {
    let metadata = record
        .metadata_json
        .as_deref()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    let status = if record.status == "cancelled"
        && metadata.get("paused").and_then(|value| value.as_bool()) == Some(true)
    {
        TaskStatus::Paused
    } else {
        match record.status.as_str() {
            "pending" => TaskStatus::Pending,
            "queued" => TaskStatus::Queued,
            "running" => TaskStatus::Running,
            "completed" => TaskStatus::Completed,
            "failed" => TaskStatus::Failed,
            "cancelled" => TaskStatus::Cancelled,
            _ => TaskStatus::Pending,
        }
    };
    Some(AgentTask {
        id: record.id,
        session_id: record.session_id,
        creator_thread_id: record.creator_thread_id,
        assignee_agent_id: record.assignee_agent_id.unwrap_or_default(),
        pool_id: metadata
            .get("pool_id")
            .and_then(|value| value.as_str())
            .map(str::to_string),
        assignee_thread_id: record.assignee_thread_id,
        title: record.title,
        description: record.description.unwrap_or_default(),
        required_capability: record.required_capability.unwrap_or_default(),
        status,
        priority: record.priority,
        dependencies: record.dependencies,
        result_item_id: record.result_item_id,
        error: metadata
            .get("error")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        created_at_ms: record.created_at_ms,
        started_at_ms: record.started_at_ms,
        completed_at_ms: record.completed_at_ms,
        budget: metadata
            .get("budget")
            .cloned()
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default(),
        usage: metadata
            .get("usage")
            .cloned()
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default(),
    })
}

// ── Workflow Templates (P3-008, P3-009) ─────────────

pub const TASK_DECOMPOSITION_SCHEMA_VERSION: u32 = 1;

/// Versioned, machine-checkable output contract for Planner tasks.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskDecompositionPlan {
    pub schema_version: u32,
    pub plan_id: String,
    pub session_id: String,
    pub creator_thread_id: String,
    pub merge_strategy: String,
    pub tasks: Vec<TaskDecompositionNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskDecompositionNode {
    pub task_id: String,
    pub title: String,
    pub description: String,
    pub assignee_agent_id: String,
    pub required_capability: String,
    pub dependencies: Vec<String>,
    pub budget: TaskBudget,
}

impl TaskDecompositionPlan {
    pub fn from_dag(dag: &TaskDag, session_id: &str, creator_thread_id: &str) -> Self {
        let mut tasks: Vec<_> = dag
            .tasks
            .values()
            .map(|task| TaskDecompositionNode {
                task_id: task.id.clone(),
                title: task.title.clone(),
                description: task.description.clone(),
                assignee_agent_id: task.assignee_agent_id.clone(),
                required_capability: task.required_capability.clone(),
                dependencies: task.dependencies.clone(),
                budget: task.budget.clone(),
            })
            .collect();
        tasks.sort_by(|left, right| left.task_id.cmp(&right.task_id));
        Self {
            schema_version: TASK_DECOMPOSITION_SCHEMA_VERSION,
            plan_id: Uuid::now_v7().to_string(),
            session_id: session_id.to_string(),
            creator_thread_id: creator_thread_id.to_string(),
            merge_strategy: "ordered_dependencies".to_string(),
            tasks,
        }
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        if self.schema_version != TASK_DECOMPOSITION_SCHEMA_VERSION {
            anyhow::bail!(
                "unsupported task decomposition schema version: {}",
                self.schema_version
            );
        }
        for (name, value) in [
            ("plan_id", self.plan_id.as_str()),
            ("session_id", self.session_id.as_str()),
            ("creator_thread_id", self.creator_thread_id.as_str()),
            ("merge_strategy", self.merge_strategy.as_str()),
        ] {
            if value.trim().is_empty() {
                anyhow::bail!("task decomposition {} must not be empty", name);
            }
        }
        if self.tasks.is_empty() {
            anyhow::bail!("task decomposition must contain at least one task");
        }
        let ids: HashSet<&str> = self
            .tasks
            .iter()
            .map(|task| task.task_id.as_str())
            .collect();
        if ids.len() != self.tasks.len() {
            anyhow::bail!("task decomposition contains duplicate task_id");
        }
        for task in &self.tasks {
            for (name, value) in [
                ("title", task.title.as_str()),
                ("description", task.description.as_str()),
                ("assignee_agent_id", task.assignee_agent_id.as_str()),
                ("required_capability", task.required_capability.as_str()),
            ] {
                if value.trim().is_empty() {
                    anyhow::bail!("task {} {} must not be empty", task.task_id, name);
                }
            }
            if task
                .dependencies
                .iter()
                .any(|dependency| dependency == &task.task_id)
            {
                anyhow::bail!("task {} cannot depend on itself", task.task_id);
            }
            if task
                .dependencies
                .iter()
                .any(|dependency| !ids.contains(dependency.as_str()))
            {
                anyhow::bail!("task {} has an unknown dependency", task.task_id);
            }
        }

        let mut indegree: HashMap<&str, usize> = self
            .tasks
            .iter()
            .map(|task| (task.task_id.as_str(), task.dependencies.len()))
            .collect();
        let mut queue: VecDeque<&str> = indegree
            .iter()
            .filter(|(_, degree)| **degree == 0)
            .map(|(id, _)| *id)
            .collect();
        let mut sorted = 0usize;
        while let Some(id) = queue.pop_front() {
            sorted += 1;
            for task in &self.tasks {
                if task.dependencies.iter().any(|dependency| dependency == id) {
                    let degree = indegree
                        .get_mut(task.task_id.as_str())
                        .expect("task id exists");
                    *degree -= 1;
                    if *degree == 0 {
                        queue.push_back(task.task_id.as_str());
                    }
                }
            }
        }
        if sorted != self.tasks.len() {
            anyhow::bail!("task decomposition contains a dependency cycle");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidateEvidence {
    pub candidate_id: String,
    pub answer: String,
    pub confidence: Option<f32>,
    #[serde(default)]
    pub evidence_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrossValidationResult {
    pub selected_candidate_id: Option<String>,
    pub merged_answer: String,
    pub support_count: usize,
    pub total_candidates: usize,
    pub confidence: f32,
    pub disagreements: Vec<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ReviewerDecisionStatus {
    Approve,
    Rework,
    AskUser,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewerDecision {
    pub status: ReviewerDecisionStatus,
    pub feedback: Option<String>,
    pub confidence: Option<f32>,
}

/// Parse the bounded Reviewer contract. Free-form Reviewer text is not
/// treated as an approval/rejection command; it remains an auditable answer.
pub fn parse_reviewer_decision(raw: &str) -> Option<ReviewerDecision> {
    let trimmed = raw.trim();
    let payload = serde_json::from_str::<serde_json::Value>(trimmed)
        .ok()
        .or_else(|| {
            let start = trimmed.find('{')?;
            let end = trimmed.rfind('}')?;
            serde_json::from_str(&trimmed[start..=end]).ok()
        })?;
    let object = payload.as_object()?;
    let status = match object
        .get("status")
        .or_else(|| object.get("decision"))
        .and_then(|value| value.as_str())?
        .to_ascii_lowercase()
        .as_str()
    {
        "approve" | "approved" | "accept" => ReviewerDecisionStatus::Approve,
        "rework" | "reject" | "rejected" | "revise" => ReviewerDecisionStatus::Rework,
        "ask_user" | "askuser" | "uncertain" => ReviewerDecisionStatus::AskUser,
        _ => return None,
    };
    let confidence = object
        .get("confidence")
        .and_then(|value| value.as_f64())
        .map(|value| value as f32)
        .filter(|value| value.is_finite() && (0.0..=1.0).contains(value));
    Some(ReviewerDecision {
        status,
        feedback: object
            .get("feedback")
            .or_else(|| object.get("reason"))
            .and_then(|value| value.as_str())
            .map(str::to_string),
        confidence,
    })
}

/// Deterministic majority/weighted-confidence merger used before Reviewer
/// synthesis. Exact normalized answers form a consensus group; confidence
/// breaks ties and is included in the final score.
pub fn merge_candidate_evidence(candidates: &[CandidateEvidence]) -> CrossValidationResult {
    if candidates.is_empty() {
        return CrossValidationResult {
            selected_candidate_id: None,
            merged_answer: String::new(),
            support_count: 0,
            total_candidates: 0,
            confidence: 0.0,
            disagreements: Vec::new(),
        };
    }
    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, candidate) in candidates.iter().enumerate() {
        let normalized = candidate
            .answer
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        groups.entry(normalized).or_default().push(index);
    }
    let winner = groups
        .values()
        .max_by(|left, right| {
            left.len().cmp(&right.len()).then_with(|| {
                let left_confidence = left
                    .iter()
                    .filter_map(|index| candidates[*index].confidence)
                    .sum::<f32>();
                let right_confidence = right
                    .iter()
                    .filter_map(|index| candidates[*index].confidence)
                    .sum::<f32>();
                left_confidence
                    .partial_cmp(&right_confidence)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        })
        .expect("candidates is not empty");
    let selected = &candidates[winner[0]];
    let support_ratio = winner.len() as f32 / candidates.len() as f32;
    let confidence_average = winner
        .iter()
        .filter_map(|index| candidates[*index].confidence)
        .next()
        .map(|_| {
            winner
                .iter()
                .filter_map(|index| candidates[*index].confidence)
                .sum::<f32>()
                / winner
                    .iter()
                    .filter(|index| candidates[**index].confidence.is_some())
                    .count()
                    .max(1) as f32
        })
        .unwrap_or(support_ratio);
    let disagreements = candidates
        .iter()
        .enumerate()
        .filter(|(index, _)| !winner.contains(index))
        .map(|(_, candidate)| candidate.candidate_id.clone())
        .collect();
    CrossValidationResult {
        selected_candidate_id: Some(selected.candidate_id.clone()),
        merged_answer: selected.answer.clone(),
        support_count: winner.len(),
        total_candidates: candidates.len(),
        confidence: (support_ratio * 0.7 + confidence_average * 0.3).clamp(0.0, 1.0),
        disagreements,
    }
}

/// Planner → Worker → Reviewer 工作流模板
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlannerWorkerReviewerTemplate {
    pub planner_agent_id: String,
    pub worker_agent_ids: Vec<String>,
    pub reviewer_agent_id: String,
    pub task_description: String,
}

impl PlannerWorkerReviewerTemplate {
    /// 生成 DAG
    pub fn build_dag(&self, session_id: &str, creator_thread_id: &str) -> TaskDag {
        let now = chrono::Utc::now().timestamp_millis();
        let mut dag = TaskDag::new();

        let planner_task = AgentTask {
            id: format!("task-planner-{}", Uuid::now_v7()),
            session_id: session_id.to_string(),
            creator_thread_id: creator_thread_id.to_string(),
            assignee_agent_id: self.planner_agent_id.clone(),
            pool_id: None,
            assignee_thread_id: None,
            title: "Plan task".to_string(),
            description: self.task_description.clone(),
            required_capability: "text.generate".to_string(),
            status: TaskStatus::Pending,
            priority: 0,
            dependencies: vec![],
            result_item_id: None,
            error: None,
            created_at_ms: now,
            started_at_ms: None,
            completed_at_ms: None,
            budget: TaskBudget::default(),
            usage: TaskUsage::default(),
        };
        let planner_id = planner_task.id.clone();
        dag.add_task(planner_task);

        for (i, worker_id) in self.worker_agent_ids.iter().enumerate() {
            let worker_task = AgentTask {
                id: format!("task-worker-{}-{}", i, Uuid::now_v7()),
                session_id: session_id.to_string(),
                creator_thread_id: creator_thread_id.to_string(),
                assignee_agent_id: worker_id.clone(),
                pool_id: None,
                assignee_thread_id: None,
                title: format!("Execute subtask {}", i + 1),
                description: self.task_description.clone(),
                required_capability: "text.generate".to_string(),
                status: TaskStatus::Pending,
                priority: 1,
                dependencies: vec![planner_id.clone()],
                result_item_id: None,
                error: None,
                created_at_ms: now,
                started_at_ms: None,
                completed_at_ms: None,
                budget: TaskBudget::default(),
                usage: TaskUsage::default(),
            };
            dag.add_task(worker_task);
        }

        // Reviewer 依赖所有 worker
        let worker_ids: Vec<String> = dag
            .tasks
            .values()
            .filter(|t| t.priority == 1)
            .map(|t| t.id.clone())
            .collect();

        let reviewer_task = AgentTask {
            id: format!("task-reviewer-{}", Uuid::now_v7()),
            session_id: session_id.to_string(),
            creator_thread_id: creator_thread_id.to_string(),
            assignee_agent_id: self.reviewer_agent_id.clone(),
            pool_id: None,
            assignee_thread_id: None,
            title: "Review results".to_string(),
            description: "Review and synthesize worker outputs".to_string(),
            required_capability: "text.generate".to_string(),
            status: TaskStatus::Pending,
            priority: 2,
            dependencies: worker_ids,
            result_item_id: None,
            error: None,
            created_at_ms: now,
            started_at_ms: None,
            completed_at_ms: None,
            budget: TaskBudget::default(),
            usage: TaskUsage::default(),
        };
        dag.add_task(reviewer_task);

        dag
    }
}

/// 多候选交叉验证工作流 (P3-009)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrossValidationTemplate {
    pub candidate_agent_ids: Vec<String>,
    pub reviewer_agent_id: String,
    pub task_description: String,
}

impl CrossValidationTemplate {
    pub fn build_dag(&self, session_id: &str, creator_thread_id: &str) -> TaskDag {
        let now = chrono::Utc::now().timestamp_millis();
        let mut dag = TaskDag::new();
        let mut candidate_ids = Vec::new();

        for (i, agent_id) in self.candidate_agent_ids.iter().enumerate() {
            let task = AgentTask {
                id: format!("task-candidate-{}-{}", i, Uuid::now_v7()),
                session_id: session_id.to_string(),
                creator_thread_id: creator_thread_id.to_string(),
                assignee_agent_id: agent_id.clone(),
                pool_id: None,
                assignee_thread_id: None,
                title: format!("Candidate {}", i + 1),
                description: self.task_description.clone(),
                required_capability: "text.generate".to_string(),
                status: TaskStatus::Pending,
                priority: 0,
                dependencies: vec![],
                result_item_id: None,
                error: None,
                created_at_ms: now,
                started_at_ms: None,
                completed_at_ms: None,
                budget: TaskBudget::default(),
                usage: TaskUsage::default(),
            };
            candidate_ids.push(task.id.clone());
            dag.add_task(task);
        }

        let review_task = AgentTask {
            id: format!("task-crossval-review-{}", Uuid::now_v7()),
            session_id: session_id.to_string(),
            creator_thread_id: creator_thread_id.to_string(),
            assignee_agent_id: self.reviewer_agent_id.clone(),
            pool_id: None,
            assignee_thread_id: None,
            title: "Cross-validate candidates".to_string(),
            description: "Compare candidates and select best answer".to_string(),
            required_capability: "text.generate".to_string(),
            status: TaskStatus::Pending,
            priority: 1,
            dependencies: candidate_ids,
            result_item_id: None,
            error: None,
            created_at_ms: now,
            started_at_ms: None,
            completed_at_ms: None,
            budget: TaskBudget::default(),
            usage: TaskUsage::default(),
        };
        dag.add_task(review_task);

        dag
    }
}

// ── Route Fallback (P3-012) ──────────────────────────

/// 路由 Fallback 策略
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteFallbackConfig {
    /// 最大重试次数
    pub max_retries: u32,
    /// 429 重试延迟（毫秒）
    pub retry_after_429_ms: u64,
    /// 5xx 重试延迟（毫秒）
    pub retry_after_5xx_ms: u64,
    /// 超时重试延迟（毫秒）
    pub retry_after_timeout_ms: u64,
    /// 能力不匹配时的行为
    pub on_capability_mismatch: FallbackAction,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FallbackAction {
    /// 切换到下一个候选 Agent
    NextCandidate,
    /// 询问用户
    AskUser,
    /// 直接失败
    Fail,
}

impl Default for RouteFallbackConfig {
    fn default() -> Self {
        Self {
            max_retries: 3,
            retry_after_429_ms: 5000,
            retry_after_5xx_ms: 2000,
            retry_after_timeout_ms: 10000,
            on_capability_mismatch: FallbackAction::NextCandidate,
        }
    }
}

/// 分类错误并决定 Fallback 行为
pub fn classify_error_and_decide(
    error: &str,
    config: &RouteFallbackConfig,
    current_retry: u32,
) -> FallbackDecision {
    if current_retry >= config.max_retries {
        return FallbackDecision::GiveUp;
    }

    let error_lower = error.to_lowercase();

    if error_lower.contains("429") || error_lower.contains("rate limit") {
        FallbackDecision::RetryAfter(config.retry_after_429_ms)
    } else if error_lower.contains("500")
        || error_lower.contains("502")
        || error_lower.contains("503")
    {
        FallbackDecision::RetryAfter(config.retry_after_5xx_ms)
    } else if error_lower.contains("timeout") || error_lower.contains("timed out") {
        FallbackDecision::RetryAfter(config.retry_after_timeout_ms)
    } else if error_lower.contains("capability") || error_lower.contains("not supported") {
        match config.on_capability_mismatch {
            FallbackAction::NextCandidate => FallbackDecision::NextCandidate,
            FallbackAction::AskUser => FallbackDecision::AskUser,
            FallbackAction::Fail => FallbackDecision::GiveUp,
        }
    } else {
        FallbackDecision::RetryAfter(config.retry_after_5xx_ms)
    }
}

#[derive(Debug, Clone)]
pub enum FallbackDecision {
    RetryAfter(u64),
    NextCandidate,
    AskUser,
    GiveUp,
}

#[cfg(test)]
mod route_fallback_tests {
    use super::*;

    #[test]
    fn route_fallback_classifies_retry_switch_ask_and_fail() {
        let retry_config = RouteFallbackConfig {
            max_retries: 2,
            ..Default::default()
        };
        assert!(matches!(
            classify_error_and_decide("HTTP 503", &retry_config, 0),
            FallbackDecision::RetryAfter(_)
        ));
        assert!(matches!(
            classify_error_and_decide("HTTP 503", &retry_config, 2),
            FallbackDecision::GiveUp
        ));

        let next_config = RouteFallbackConfig {
            on_capability_mismatch: FallbackAction::NextCandidate,
            ..Default::default()
        };
        assert!(matches!(
            classify_error_and_decide("capability not supported", &next_config, 0),
            FallbackDecision::NextCandidate
        ));

        let ask_config = RouteFallbackConfig {
            on_capability_mismatch: FallbackAction::AskUser,
            ..Default::default()
        };
        assert!(matches!(
            classify_error_and_decide("capability not supported", &ask_config, 0),
            FallbackDecision::AskUser
        ));

        let fail_config = RouteFallbackConfig {
            on_capability_mismatch: FallbackAction::Fail,
            ..Default::default()
        };
        assert!(matches!(
            classify_error_and_decide("capability not supported", &fail_config, 0),
            FallbackDecision::GiveUp
        ));
    }

    #[test]
    fn planner_schema_rejects_cycles_and_accepts_valid_dag() {
        let mut plan = TaskDecompositionPlan {
            schema_version: TASK_DECOMPOSITION_SCHEMA_VERSION,
            plan_id: "plan-1".to_string(),
            session_id: "session-1".to_string(),
            creator_thread_id: "thread-1".to_string(),
            merge_strategy: "ordered_dependencies".to_string(),
            tasks: vec![
                TaskDecompositionNode {
                    task_id: "a".to_string(),
                    title: "A".to_string(),
                    description: "do A".to_string(),
                    assignee_agent_id: "agent-a".to_string(),
                    required_capability: "text.generate".to_string(),
                    dependencies: vec![],
                    budget: TaskBudget::default(),
                },
                TaskDecompositionNode {
                    task_id: "b".to_string(),
                    title: "B".to_string(),
                    description: "do B".to_string(),
                    assignee_agent_id: "agent-b".to_string(),
                    required_capability: "text.generate".to_string(),
                    dependencies: vec!["a".to_string()],
                    budget: TaskBudget::default(),
                },
            ],
        };
        assert!(plan.validate().is_ok());
        plan.tasks[0].dependencies = vec!["b".to_string()];
        assert!(plan.validate().is_err());
    }

    #[test]
    fn cross_validation_uses_majority_and_reports_disagreement() {
        let result = merge_candidate_evidence(&[
            CandidateEvidence {
                candidate_id: "a".to_string(),
                answer: "The answer is 42".to_string(),
                confidence: Some(0.7),
                evidence_ids: vec![],
            },
            CandidateEvidence {
                candidate_id: "b".to_string(),
                answer: "the answer is 42".to_string(),
                confidence: Some(0.9),
                evidence_ids: vec![],
            },
            CandidateEvidence {
                candidate_id: "c".to_string(),
                answer: "The answer is 41".to_string(),
                confidence: Some(0.95),
                evidence_ids: vec![],
            },
        ]);
        assert_eq!(result.selected_candidate_id.as_deref(), Some("a"));
        assert_eq!(result.support_count, 2);
        assert_eq!(result.disagreements, vec!["c".to_string()]);
        assert!(result.confidence > 0.6);
    }

    #[test]
    fn reviewer_contract_accepts_rework_and_rejects_free_form_text() {
        let decision = parse_reviewer_decision(
            "Reviewer result:\n{\"decision\":\"rework\",\"feedback\":\"missing citation\",\"confidence\":0.4}",
        )
        .unwrap();
        assert_eq!(decision.status, ReviewerDecisionStatus::Rework);
        assert_eq!(decision.feedback.as_deref(), Some("missing citation"));
        assert!(parse_reviewer_decision("looks good").is_none());
    }
}

// ── Session Tree (P3-011) ────────────────────────────

/// Session Tree 节点
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionTreeNode {
    pub thread_id: String,
    pub session_id: String,
    pub kind: String,
    pub status: String,
    pub agent_id: Option<String>,
    pub agent_name: Option<String>,
    pub parent_thread_id: Option<String>,
    pub forked_from_thread_id: Option<String>,
    pub forked_from_item_id: Option<String>,
    pub children: Vec<SessionTreeNode>,
    pub item_count: usize,
    pub created_at_ms: i64,
}

/// 构建 Session Tree
pub fn build_session_tree(
    threads: &[Thread],
    agent_names: &HashMap<Uuid, String>,
    item_counts: &HashMap<Uuid, usize>,
) -> Vec<SessionTreeNode> {
    let mut nodes: HashMap<Uuid, SessionTreeNode> = HashMap::new();

    for t in threads {
        let node = SessionTreeNode {
            thread_id: t.id.to_string(),
            session_id: t.session_id.to_string(),
            kind: format!("{:?}", t.kind).to_lowercase(),
            status: format!("{:?}", t.status).to_lowercase(),
            agent_id: t.agent_id.map(|id| id.to_string()),
            agent_name: t.agent_id.and_then(|id| agent_names.get(&id).cloned()),
            parent_thread_id: t.parent_thread_id.map(|id| id.to_string()),
            forked_from_thread_id: t.forked_from_thread_id.map(|id| id.to_string()),
            forked_from_item_id: t.forked_from_item_id.map(|id| id.to_string()),
            children: Vec::new(),
            item_count: item_counts.get(&t.id).copied().unwrap_or(0),
            created_at_ms: t.timestamps.created_at_ms,
        };
        nodes.insert(t.id, node);
    }

    // 构建父子关系
    let mut roots = Vec::new();
    for t in threads {
        if let Some(parent_id) = t.parent_thread_id {
            // 先 clone child，避免 borrow 冲突
            if let Some(child) = nodes.get(&t.id).cloned() {
                if let Some(parent) = nodes.get_mut(&parent_id) {
                    parent.children.push(child);
                }
            }
        } else {
            if let Some(node) = nodes.get(&t.id).cloned() {
                roots.push(node);
            }
        }
    }

    roots
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DelegationResolver;
    use monolith_db::{migration::MIGRATOR, SessionRepository, TaskRepository};
    use monolith_protocol::model::{FinishReason, ModelEvent, ModelRequest};
    use monolith_provider::{ProviderAdapter, ProviderError, ProviderResult};
    use monolith_tools::{PermissionGate, ToolRegistry};
    use sqlx::{sqlite::SqlitePoolOptions, Row, SqlitePool};
    use tokio::sync::mpsc;

    fn task(
        id: &str,
        session_id: &str,
        creator_thread_id: &str,
        assignee_agent_id: &str,
        dependencies: Vec<String>,
    ) -> AgentTask {
        AgentTask {
            id: id.to_string(),
            session_id: session_id.to_string(),
            creator_thread_id: creator_thread_id.to_string(),
            assignee_agent_id: assignee_agent_id.to_string(),
            pool_id: None,
            assignee_thread_id: None,
            title: id.to_string(),
            description: format!("run {id}"),
            required_capability: "text.generate".to_string(),
            status: TaskStatus::Queued,
            priority: 0,
            dependencies,
            result_item_id: None,
            error: None,
            created_at_ms: chrono::Utc::now().timestamp_millis(),
            started_at_ms: None,
            completed_at_ms: None,
            budget: TaskBudget::default(),
            usage: TaskUsage::default(),
        }
    }

    async fn insert_test_agent(pool: &SqlitePool, name: &str) -> String {
        let id = Uuid::now_v7();
        sqlx::query(
            r#"INSERT INTO agents
               (id, name, role, is_orchestrator, max_parallelism, max_turns, enabled,
                created_at_ms, updated_at_ms)
               VALUES (?, ?, 'custom', 0, 2, 5, 1, 1, 1)"#,
        )
        .bind(id.to_string())
        .bind(name)
        .execute(pool)
        .await
        .unwrap();
        id.to_string()
    }

    struct RecordingExecutor {
        active: Arc<std::sync::atomic::AtomicUsize>,
        max_active: Arc<std::sync::atomic::AtomicUsize>,
        order: Arc<std::sync::Mutex<Vec<String>>>,
    }

    struct RuntimeTeamAdapter {
        response: String,
        delay: std::time::Duration,
        active: Arc<std::sync::atomic::AtomicUsize>,
        max_active: Arc<std::sync::atomic::AtomicUsize>,
    }

    struct RuntimeTeamResolver {
        agents: HashMap<Uuid, String>,
        active: Arc<std::sync::atomic::AtomicUsize>,
        max_active: Arc<std::sync::atomic::AtomicUsize>,
    }

    struct RuntimeTeamExecutor {
        runtime: Arc<crate::AgentRuntime>,
        resolver: Arc<RuntimeTeamResolver>,
        sessions: Arc<SessionRepository>,
        tasks: TaskRepository,
        order: Arc<std::sync::Mutex<Vec<String>>>,
        dependency_checks: Arc<std::sync::atomic::AtomicUsize>,
    }

    #[async_trait::async_trait]
    impl ProviderAdapter for RuntimeTeamAdapter {
        fn protocol(&self) -> &'static str {
            "runtime-team-mock"
        }

        async fn stream(
            &self,
            _request: &ModelRequest,
            _api_key: &str,
            cancel: CancellationToken,
        ) -> ProviderResult<mpsc::Receiver<ModelEvent>> {
            let active = self
                .active
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                + 1;
            self.max_active
                .fetch_max(active, std::sync::atomic::Ordering::SeqCst);
            let (tx, rx) = mpsc::channel(4);
            let response = self.response.clone();
            let delay = self.delay;
            let active_counter = self.active.clone();
            tokio::spawn(async move {
                tokio::time::sleep(delay).await;
                if !cancel.is_cancelled() {
                    let _ = tx.send(ModelEvent::TextDelta { text: response }).await;
                    let _ = tx
                        .send(ModelEvent::Finish {
                            finish_reason: FinishReason::Stop,
                            completed_at: chrono::Utc::now(),
                        })
                        .await;
                }
                active_counter.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            });
            Ok(rx)
        }

        async fn complete(
            &self,
            _request: &ModelRequest,
            _api_key: &str,
        ) -> ProviderResult<ModelEvent> {
            Err(ProviderError::Other(
                "runtime team complete is not used".to_string(),
            ))
        }
    }

    #[async_trait::async_trait]
    impl crate::DelegationResolver for RuntimeTeamResolver {
        async fn resolve(&self, agent_id: Uuid) -> anyhow::Result<crate::DelegationConfig> {
            let response = self
                .agents
                .get(&agent_id)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("test team agent {agent_id} not found"))?;
            Ok(crate::DelegationConfig {
                adapter: Arc::new(RuntimeTeamAdapter {
                    response,
                    delay: std::time::Duration::from_millis(25),
                    active: self.active.clone(),
                    max_active: self.max_active.clone(),
                }),
                api_key: "test-key".to_string(),
                model_key: format!("runtime-team-{agent_id}"),
                system_prompt: None,
                enabled_tools: Vec::new(),
                request_config: crate::ModelRequestConfig {
                    agent_id: Some(agent_id),
                    ..Default::default()
                },
            })
        }
    }

    #[async_trait::async_trait]
    impl TeamTaskExecutor for RuntimeTeamExecutor {
        async fn execute(
            &self,
            task: AgentTask,
            cancel: CancellationToken,
        ) -> Result<TaskUsage, String> {
            self.order
                .lock()
                .unwrap()
                .push(format!("start:{}", task.id));
            if !task.dependencies.is_empty() {
                for dependency in &task.dependencies {
                    let status = self
                        .tasks
                        .get_task(dependency)
                        .await
                        .map_err(|error| error.to_string())?
                        .map(|record| record.status);
                    if status.as_deref() != Some("completed") {
                        return Err(format!(
                            "reviewer started before dependency {dependency} completed"
                        ));
                    }
                }
                self.dependency_checks
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
            let session_id =
                Uuid::parse_str(&task.session_id).map_err(|error| error.to_string())?;
            let parent_thread_id =
                Uuid::parse_str(&task.creator_thread_id).map_err(|error| error.to_string())?;
            let agent_id =
                Uuid::parse_str(&task.assignee_agent_id).map_err(|error| error.to_string())?;
            let parent_turn = self
                .sessions
                .create_turn(parent_thread_id)
                .await
                .map_err(|error| error.to_string())?;
            let config = self
                .resolver
                .resolve(agent_id)
                .await
                .map_err(|error| error.to_string())?;
            let output = self
                .runtime
                .delegate_to_subagent(
                    session_id,
                    parent_thread_id,
                    parent_turn.id,
                    agent_id,
                    &task.description,
                    None,
                    config.adapter,
                    &config.api_key,
                    &config.model_key,
                    config.system_prompt.as_deref(),
                    &config.enabled_tools,
                    crate::TurnLimits {
                        timeout_ms: 2_000,
                        ..Default::default()
                    },
                    cancel,
                    config.request_config,
                )
                .await
                .map_err(|error| error.to_string())?;
            self.tasks
                .set_assignee_thread(&task.id, &output.thread_id.to_string())
                .await
                .map_err(|error| error.to_string())?;
            self.tasks
                .append_message(
                    &task.id,
                    "from_subagent",
                    &serde_json::json!({
                        "thread_id": output.thread_id,
                        "text": output.text,
                    })
                    .to_string(),
                )
                .await
                .map_err(|error| error.to_string())?;
            self.order
                .lock()
                .unwrap()
                .push(format!("finish:{}", task.id));
            Ok(TaskUsage {
                input_tokens: 3,
                output_tokens: 5,
                ..Default::default()
            })
        }
    }

    #[async_trait::async_trait]
    impl TeamTaskExecutor for RecordingExecutor {
        async fn execute(
            &self,
            task: AgentTask,
            cancel: CancellationToken,
        ) -> Result<TaskUsage, String> {
            use std::sync::atomic::Ordering;
            let active = self.active.fetch_add(1, Ordering::SeqCst) + 1;
            self.max_active.fetch_max(active, Ordering::SeqCst);
            self.order
                .lock()
                .unwrap()
                .push(format!("start:{}", task.id));
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
            self.order
                .lock()
                .unwrap()
                .push(format!("finish:{}", task.id));
            self.active.fetch_sub(1, Ordering::SeqCst);
            if cancel.is_cancelled() {
                return Err("cancelled".to_string());
            }
            Ok(TaskUsage {
                input_tokens: 2,
                output_tokens: 3,
                ..Default::default()
            })
        }
    }

    #[tokio::test]
    async fn durable_scheduler_respects_dependencies_parallel_slots_and_retry() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        let session = SessionRepository::new(pool.clone())
            .create_session(None, "team scheduler test", None)
            .await
            .unwrap();
        let session_id = session.id.to_string();
        let creator_thread_id = session.root_thread_id.unwrap().to_string();
        let assignee_agent_id = Uuid::now_v7();
        sqlx::query(
            r#"INSERT INTO agents
               (id, name, role, is_orchestrator, max_parallelism, max_turns, enabled,
                created_at_ms, updated_at_ms)
               VALUES (?, 'scheduler test agent', 'custom', 0, 2, 5, 1, 1, 1)"#,
        )
        .bind(assignee_agent_id.to_string())
        .execute(&pool)
        .await
        .unwrap();
        let assignee_agent_id = assignee_agent_id.to_string();
        let repo = TaskRepository::new(pool.clone());
        let scheduler = TaskScheduler::new(Arc::new(Mutex::new(TaskDag::new())), 2)
            .with_repository(repo.clone());

        scheduler
            .enqueue_task(task(
                "worker-a",
                &session_id,
                &creator_thread_id,
                &assignee_agent_id,
                vec![],
            ))
            .await
            .unwrap();
        scheduler
            .enqueue_task(task(
                "worker-b",
                &session_id,
                &creator_thread_id,
                &assignee_agent_id,
                vec![],
            ))
            .await
            .unwrap();
        scheduler
            .enqueue_task(task(
                "reviewer",
                &session_id,
                &creator_thread_id,
                &assignee_agent_id,
                vec!["worker-a".to_string(), "worker-b".to_string()],
            ))
            .await
            .unwrap();

        let batch = scheduler.next_batch().await;
        assert_eq!(batch.len(), 2);
        assert!(batch.contains(&"worker-a".to_string()));
        assert!(batch.contains(&"worker-b".to_string()));
        assert!(scheduler
            .try_start_task("worker-a")
            .await
            .unwrap()
            .is_some());
        assert!(scheduler
            .try_start_task("worker-b")
            .await
            .unwrap()
            .is_some());
        assert!(scheduler
            .try_start_task("reviewer")
            .await
            .unwrap()
            .is_none());

        scheduler
            .complete_task("worker-a", TaskUsage::default())
            .await;
        scheduler
            .complete_task("worker-b", TaskUsage::default())
            .await;
        assert_eq!(scheduler.next_batch().await, vec!["reviewer".to_string()]);
        assert!(scheduler
            .try_start_task("reviewer")
            .await
            .unwrap()
            .is_some());
        scheduler
            .fail_task("reviewer", "temporary provider failure".to_string())
            .await;
        assert!(repo.get_task("reviewer").await.unwrap().unwrap().status == "failed");

        let _retry_token = scheduler.retry_task("reviewer").await;
        assert_eq!(
            repo.get_task("reviewer").await.unwrap().unwrap().status,
            "running"
        );
        scheduler.cancel_task("reviewer").await;
        assert_eq!(
            repo.get_task("reviewer").await.unwrap().unwrap().status,
            "cancelled"
        );
    }

    #[tokio::test]
    async fn three_agents_in_one_session_run_in_parallel_then_join_reviewer() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        let session = SessionRepository::new(pool.clone())
            .create_session(None, "three agent team test", None)
            .await
            .unwrap();
        let session_id = session.id.to_string();
        let creator_thread_id = session.root_thread_id.unwrap().to_string();
        let repo = TaskRepository::new(pool.clone());
        let scheduler = TaskScheduler::new(Arc::new(Mutex::new(TaskDag::new())), 3)
            .with_repository(repo.clone());

        let mut worker_ids = Vec::new();
        let mut agent_ids = Vec::new();
        for (index, agent_name) in ["vision-worker", "ocr-worker", "asr-worker"]
            .iter()
            .enumerate()
        {
            let agent_id = insert_test_agent(&pool, agent_name).await;
            let task_id = format!("worker-{index}");
            scheduler
                .enqueue_task(task(
                    &task_id,
                    &session_id,
                    &creator_thread_id,
                    &agent_id,
                    vec![],
                ))
                .await
                .unwrap();
            worker_ids.push(task_id);
            agent_ids.push(agent_id);
        }
        scheduler
            .enqueue_task(task(
                "reviewer-join",
                &session_id,
                &creator_thread_id,
                &agent_ids[0],
                worker_ids.clone(),
            ))
            .await
            .unwrap();

        let batch = scheduler.next_batch().await;
        assert_eq!(batch.len(), 3);
        for worker_id in &worker_ids {
            assert!(scheduler.try_start_task(worker_id).await.unwrap().is_some());
        }
        assert!(scheduler
            .try_start_task("reviewer-join")
            .await
            .unwrap()
            .is_none());
        for worker_id in &worker_ids {
            scheduler
                .complete_task(worker_id, TaskUsage::default())
                .await;
        }
        assert_eq!(
            scheduler.next_batch().await,
            vec!["reviewer-join".to_string()]
        );
        assert!(scheduler
            .try_start_task("reviewer-join")
            .await
            .unwrap()
            .is_some());
        scheduler
            .complete_task("reviewer-join", TaskUsage::default())
            .await;
        assert_eq!(
            repo.get_task("reviewer-join")
                .await
                .unwrap()
                .unwrap()
                .status,
            "completed"
        );
    }

    #[tokio::test]
    async fn durable_dispatcher_runs_three_workers_in_parallel_before_reviewer() {
        use std::sync::atomic::AtomicUsize;

        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        let session = SessionRepository::new(pool.clone())
            .create_session(None, "durable dispatcher test", None)
            .await
            .unwrap();
        let session_id = session.id.to_string();
        let creator_thread_id = session.root_thread_id.unwrap().to_string();
        let scheduler = Arc::new(Mutex::new(
            TaskScheduler::new(Arc::new(Mutex::new(TaskDag::new())), 3)
                .with_repository(TaskRepository::new(pool.clone())),
        ));
        let mut worker_ids = Vec::new();
        for (index, name) in ["worker-a", "worker-b", "worker-c"].iter().enumerate() {
            let agent_id = insert_test_agent(&pool, name).await;
            let task_id = format!("dispatch-worker-{index}");
            scheduler
                .lock()
                .await
                .enqueue_task(task(
                    &task_id,
                    &session_id,
                    &creator_thread_id,
                    &agent_id,
                    vec![],
                ))
                .await
                .unwrap();
            worker_ids.push(task_id);
        }
        let reviewer_agent = insert_test_agent(&pool, "dispatcher-reviewer").await;
        scheduler
            .lock()
            .await
            .enqueue_task(task(
                "dispatch-reviewer",
                &session_id,
                &creator_thread_id,
                &reviewer_agent,
                worker_ids.clone(),
            ))
            .await
            .unwrap();

        let order = Arc::new(std::sync::Mutex::new(Vec::new()));
        let executor = Arc::new(RecordingExecutor {
            active: Arc::new(AtomicUsize::new(0)),
            max_active: Arc::new(AtomicUsize::new(0)),
            order: order.clone(),
        });
        let max_active = executor.max_active.clone();
        let dispatcher = DurableTaskDispatcher::new(scheduler.clone(), executor);
        dispatcher
            .run_until_idle(30, std::time::Duration::from_millis(1))
            .await
            .unwrap();

        assert!(max_active.load(std::sync::atomic::Ordering::SeqCst) >= 3);
        let order = order.lock().unwrap().clone();
        let reviewer_start = order
            .iter()
            .position(|event| event == "start:dispatch-reviewer")
            .unwrap();
        for worker_id in &worker_ids {
            let worker_finish = order
                .iter()
                .position(|event| event == &format!("finish:{worker_id}"))
                .unwrap();
            assert!(worker_finish < reviewer_start);
        }
        let snapshot = scheduler.lock().await.snapshot().await;
        assert_eq!(
            snapshot
                .iter()
                .filter(|task| matches!(task.status, TaskStatus::Completed))
                .count(),
            4
        );
        for task in snapshot {
            assert_eq!(task.usage.input_tokens, 2);
            assert_eq!(task.usage.output_tokens, 3);
        }
    }

    #[tokio::test]
    async fn durable_dispatcher_runs_real_runtime_workers_and_reviewer_in_one_session() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        let session = SessionRepository::new(pool.clone())
            .create_session(None, "runtime team integration test", None)
            .await
            .unwrap();
        let session_id = session.id.to_string();
        let creator_thread_id = session.root_thread_id.unwrap().to_string();
        let task_repository = TaskRepository::new(pool.clone());
        let scheduler = Arc::new(Mutex::new(
            TaskScheduler::new(Arc::new(Mutex::new(TaskDag::new())), 3)
                .with_repository(task_repository.clone()),
        ));

        let mut worker_ids = Vec::new();
        let mut resolver_agents = HashMap::new();
        for (index, name) in ["runtime-vision", "runtime-ocr", "runtime-asr"]
            .iter()
            .enumerate()
        {
            let agent_id = insert_test_agent(&pool, name).await;
            let task_id = format!("runtime-worker-{index}");
            scheduler
                .lock()
                .await
                .enqueue_task(task(
                    &task_id,
                    &session_id,
                    &creator_thread_id,
                    &agent_id,
                    vec![],
                ))
                .await
                .unwrap();
            worker_ids.push(task_id);
            resolver_agents.insert(
                Uuid::parse_str(&agent_id).unwrap(),
                format!("runtime result from {name}"),
            );
        }
        let reviewer_agent = insert_test_agent(&pool, "runtime-reviewer").await;
        resolver_agents.insert(
            Uuid::parse_str(&reviewer_agent).unwrap(),
            "runtime reviewer result".to_string(),
        );
        scheduler
            .lock()
            .await
            .enqueue_task(task(
                "runtime-reviewer-task",
                &session_id,
                &creator_thread_id,
                &reviewer_agent,
                worker_ids.clone(),
            ))
            .await
            .unwrap();

        let runtime = Arc::new(crate::AgentRuntime::new(
            Arc::new(SessionRepository::new(pool.clone())),
            Arc::new(ToolRegistry::new()),
            Arc::new(PermissionGate::new()),
        ));
        let active = Arc::new(AtomicUsize::new(0));
        let max_active = Arc::new(AtomicUsize::new(0));
        let resolver = Arc::new(RuntimeTeamResolver {
            agents: resolver_agents,
            active,
            max_active: max_active.clone(),
        });
        let order = Arc::new(std::sync::Mutex::new(Vec::new()));
        let dependency_checks = Arc::new(AtomicUsize::new(0));
        let executor = Arc::new(RuntimeTeamExecutor {
            runtime,
            resolver,
            sessions: Arc::new(SessionRepository::new(pool.clone())),
            tasks: task_repository.clone(),
            order: order.clone(),
            dependency_checks: dependency_checks.clone(),
        });
        let dispatcher = DurableTaskDispatcher::new(scheduler.clone(), executor);
        dispatcher
            .run_until_idle(40, std::time::Duration::from_millis(1))
            .await
            .unwrap();

        assert!(max_active.load(Ordering::SeqCst) >= 3);
        assert_eq!(dependency_checks.load(Ordering::SeqCst), 1);
        let order = order.lock().unwrap().clone();
        let reviewer_start = order
            .iter()
            .position(|event| event == "start:runtime-reviewer-task")
            .unwrap();
        for worker_id in &worker_ids {
            let worker_finish = order
                .iter()
                .position(|event| event == &format!("finish:{worker_id}"))
                .unwrap();
            assert!(worker_finish < reviewer_start);
        }

        let snapshot = scheduler.lock().await.snapshot().await;
        assert_eq!(
            snapshot
                .iter()
                .filter(|task| matches!(task.status, TaskStatus::Completed))
                .count(),
            4
        );
        let subagent_threads: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM threads WHERE parent_thread_id = ? AND kind = 'subagent'",
        )
        .bind(creator_thread_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(subagent_threads, 4);
        let durable_messages: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM agent_messages WHERE direction = 'from_subagent'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(durable_messages, 4);
        assert!(task_repository
            .get_task("runtime-reviewer-task")
            .await
            .unwrap()
            .unwrap()
            .assignee_thread_id
            .is_some());
    }

    #[tokio::test]
    async fn reviewer_rework_requeues_task_persists_feedback_and_switches_candidate() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        let session = SessionRepository::new(pool.clone())
            .create_session(None, "review rework test", None)
            .await
            .unwrap();
        let session_id = session.id.to_string();
        let creator_thread_id = session.root_thread_id.unwrap().to_string();
        let repo = TaskRepository::new(pool.clone());
        let scheduler = TaskScheduler::new(Arc::new(Mutex::new(TaskDag::new())), 1)
            .with_repository(repo.clone());
        let primary_agent_id = insert_test_agent(&pool, "primary-agent").await;
        let second_agent_id = insert_test_agent(&pool, "second-candidate").await;

        scheduler
            .enqueue_task(task(
                "reviewed-task",
                &session_id,
                &creator_thread_id,
                &primary_agent_id,
                vec![],
            ))
            .await
            .unwrap();
        scheduler
            .rework_task(
                "reviewed-task",
                "missing citation and screenshot evidence".to_string(),
                Some(second_agent_id.clone()),
            )
            .await
            .unwrap();

        let in_memory = scheduler.task("reviewed-task").await.unwrap();
        assert_eq!(in_memory.status, TaskStatus::Queued);
        assert_eq!(in_memory.assignee_agent_id, second_agent_id);
        assert_eq!(
            in_memory.error.as_deref(),
            Some("missing citation and screenshot evidence")
        );

        let durable = repo.get_task("reviewed-task").await.unwrap().unwrap();
        assert_eq!(durable.status, "queued");
        assert_eq!(
            durable.assignee_agent_id.as_deref(),
            Some(second_agent_id.as_str())
        );
        let metadata: serde_json::Value =
            serde_json::from_str(durable.metadata_json.as_deref().unwrap()).unwrap();
        assert_eq!(
            metadata["error"],
            "missing citation and screenshot evidence"
        );
        let message = sqlx::query(
            "SELECT direction, content_json FROM agent_messages WHERE task_id = ? ORDER BY created_at_ms DESC LIMIT 1",
        )
        .bind("reviewed-task")
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(
            message.try_get::<String, _>("direction").unwrap(),
            "from_subagent"
        );
        let content: serde_json::Value =
            serde_json::from_str(&message.try_get::<String, _>("content_json").unwrap()).unwrap();
        assert_eq!(content["event"], "review_rejected");
        assert_eq!(content["alternative_agent_id"], second_agent_id);
        assert_eq!(
            content["feedback"],
            "missing citation and screenshot evidence"
        );

        assert!(scheduler
            .try_start_task("reviewed-task")
            .await
            .unwrap()
            .is_some());
        scheduler
            .complete_task("reviewed-task", TaskUsage::default())
            .await;
        let completed = repo.get_task("reviewed-task").await.unwrap().unwrap();
        let completed_metadata: serde_json::Value =
            serde_json::from_str(completed.metadata_json.as_deref().unwrap()).unwrap();
        assert_eq!(completed.status, "completed");
        assert!(completed_metadata.get("error").is_none());
    }

    #[tokio::test]
    async fn reviewer_approval_keeps_auditable_message_for_completed_task() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        let session = SessionRepository::new(pool.clone())
            .create_session(None, "review approval test", None)
            .await
            .unwrap();
        let repo = TaskRepository::new(pool.clone());
        let scheduler = TaskScheduler::new(Arc::new(Mutex::new(TaskDag::new())), 1)
            .with_repository(repo.clone());
        let review_agent_id = insert_test_agent(&pool, "review-agent").await;
        scheduler
            .enqueue_task(task(
                "approved-task",
                &session.id.to_string(),
                &session.root_thread_id.unwrap().to_string(),
                &review_agent_id,
                vec![],
            ))
            .await
            .unwrap();
        scheduler
            .complete_task("approved-task", TaskUsage::default())
            .await;
        scheduler.approve_task("approved-task").await.unwrap();

        let durable = repo.get_task("approved-task").await.unwrap().unwrap();
        assert_eq!(durable.status, "completed");
        let message = sqlx::query(
            "SELECT direction, content_json FROM agent_messages WHERE task_id = ? ORDER BY created_at_ms DESC LIMIT 1",
        )
        .bind("approved-task")
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(
            message.try_get::<String, _>("direction").unwrap(),
            "from_subagent"
        );
        let content: serde_json::Value =
            serde_json::from_str(&message.try_get::<String, _>("content_json").unwrap()).unwrap();
        assert_eq!(content["event"], "review_approved");
        assert_eq!(content["approved"], true);
    }

    #[tokio::test]
    async fn scheduler_marks_task_failed_when_usage_exceeds_budget() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        let session = SessionRepository::new(pool.clone())
            .create_session(None, "budget test", None)
            .await
            .unwrap();
        let agent_id = insert_test_agent(&pool, "budget-agent").await;
        let repo = TaskRepository::new(pool.clone());
        let scheduler = TaskScheduler::new(Arc::new(Mutex::new(TaskDag::new())), 1)
            .with_repository(repo.clone());
        let mut budgeted = task(
            "budgeted-task",
            &session.id.to_string(),
            &session.root_thread_id.unwrap().to_string(),
            &agent_id,
            vec![],
        );
        budgeted.budget.max_tokens = Some(3);
        scheduler.enqueue_task(budgeted).await.unwrap();
        assert!(scheduler
            .try_start_task("budgeted-task")
            .await
            .unwrap()
            .is_some());
        scheduler
            .complete_task(
                "budgeted-task",
                TaskUsage {
                    input_tokens: 2,
                    output_tokens: 2,
                    ..Default::default()
                },
            )
            .await;

        let durable = repo.get_task("budgeted-task").await.unwrap().unwrap();
        assert_eq!(durable.status, "failed");
        assert!(durable
            .metadata_json
            .as_deref()
            .unwrap()
            .contains("token budget exceeded"));
    }

    #[test]
    fn hierarchical_budget_rejects_provider_without_partial_charge() {
        let mut ledger = BudgetLedger {
            team_limits: BudgetLimits {
                max_tokens: Some(20),
                max_cost_micros: Some(100),
                ..Default::default()
            },
            agent_limits: HashMap::from([(
                "agent-a".to_string(),
                BudgetLimits {
                    max_tokens: Some(10),
                    max_cost_micros: Some(100),
                    ..Default::default()
                },
            )]),
            provider_limits: HashMap::from([(
                "provider-a".to_string(),
                BudgetLimits {
                    max_tokens: Some(5),
                    max_cost_micros: Some(100),
                    ..Default::default()
                },
            )]),
            ..Default::default()
        };
        let first = TaskUsage {
            input_tokens: 2,
            output_tokens: 2,
            cost_micros: 10,
            provider_key: Some("provider-a".to_string()),
            ..Default::default()
        };
        ledger
            .record("task-1", "agent-a", first.provider_key.as_deref(), &first)
            .unwrap();

        let second = TaskUsage {
            input_tokens: 1,
            output_tokens: 1,
            cost_micros: 10,
            provider_key: Some("provider-a".to_string()),
            ..Default::default()
        };
        let error = ledger
            .record("task-2", "agent-a", second.provider_key.as_deref(), &second)
            .unwrap_err();
        assert!(error.contains("provider provider-a token budget exceeded"));
        assert_eq!(ledger.team_usage.tokens(), 4);
        assert_eq!(ledger.agent_usage["agent-a"].tokens(), 4);
        assert_eq!(ledger.provider_usage["provider-a"].tokens(), 4);
        assert!(!ledger.task_usage.contains_key("task-2"));
    }

    #[test]
    fn hierarchical_budget_rejects_team_cost_before_any_counter_mutates() {
        let mut ledger = BudgetLedger {
            team_limits: BudgetLimits {
                max_tokens: None,
                max_cost_micros: Some(25),
                ..Default::default()
            },
            ..Default::default()
        };
        let usage = TaskUsage {
            cost_micros: 26,
            provider_key: Some("provider-a".to_string()),
            ..Default::default()
        };
        let error = ledger
            .record("task-1", "agent-a", usage.provider_key.as_deref(), &usage)
            .unwrap_err();
        assert!(error.contains("team cost budget exceeded"));
        assert!(ledger.team_usage.input_tokens == 0);
        assert!(ledger.team_usage.output_tokens == 0);
        assert_eq!(ledger.team_usage.cost_micros, 0);
        assert!(ledger.agent_usage.is_empty());
        assert!(ledger.provider_usage.is_empty());
        assert!(ledger.task_usage.is_empty());
    }

    #[test]
    fn hierarchical_budget_records_warning_alerts_without_charging_rejected_usage() {
        let mut ledger = BudgetLedger {
            team_limits: BudgetLimits {
                max_tokens: Some(10),
                warning_ratio: Some(0.5),
                ..Default::default()
            },
            agent_limits: HashMap::from([(
                "agent-a".to_string(),
                BudgetLimits {
                    max_cost_micros: Some(100),
                    warning_ratio: Some(0.5),
                    ..Default::default()
                },
            )]),
            provider_limits: HashMap::from([(
                "provider-a".to_string(),
                BudgetLimits {
                    max_tokens: Some(8),
                    warning_ratio: Some(0.5),
                    ..Default::default()
                },
            )]),
            model_limits: HashMap::from([(
                "model-a".to_string(),
                BudgetLimits {
                    max_cost_micros: Some(100),
                    warning_ratio: Some(0.5),
                    ..Default::default()
                },
            )]),
            pool_limits: HashMap::from([(
                "pool-a".to_string(),
                BudgetLimits {
                    max_tokens: Some(12),
                    warning_ratio: Some(0.5),
                    ..Default::default()
                },
            )]),
            ..Default::default()
        };
        let usage = TaskUsage {
            input_tokens: 2,
            output_tokens: 4,
            cost_micros: 60,
            provider_key: Some("provider-a".to_string()),
            model_key: Some("model-a".to_string()),
            pool_key: Some("pool-a".to_string()),
            ..Default::default()
        };

        ledger
            .record("task-1", "agent-a", usage.provider_key.as_deref(), &usage)
            .unwrap();

        assert_eq!(ledger.alerts.len(), 5);
        assert!(ledger
            .alerts
            .iter()
            .any(|alert| alert.scope == "team" && alert.metric == "tokens"));
        assert!(ledger
            .alerts
            .iter()
            .any(|alert| alert.scope == "agent agent-a" && alert.metric == "cost_micros"));
        assert!(ledger
            .alerts
            .iter()
            .any(|alert| alert.scope == "provider provider-a" && alert.metric == "tokens"));
        assert!(ledger
            .alerts
            .iter()
            .any(|alert| alert.scope == "model model-a" && alert.metric == "cost_micros"));
        assert!(ledger
            .alerts
            .iter()
            .any(|alert| alert.scope == "pool pool-a" && alert.metric == "tokens"));

        let rejected = TaskUsage {
            input_tokens: 3,
            output_tokens: 2,
            provider_key: Some("provider-a".to_string()),
            model_key: Some("model-a".to_string()),
            pool_key: Some("pool-a".to_string()),
            ..Default::default()
        };
        let error = ledger
            .record(
                "task-2",
                "agent-a",
                rejected.provider_key.as_deref(),
                &rejected,
            )
            .unwrap_err();
        assert!(error.contains("team token budget exceeded"));
        assert_eq!(ledger.team_usage.tokens(), 6);
        assert_eq!(ledger.alerts.len(), 5);
        assert!(!ledger.task_usage.contains_key("task-2"));
    }
}
