// 应用全局状态

use crate::pty::PtyManager;
use crate::user_config::UserConfig;
use monolith_agent::team::TaskScheduler;
use monolith_agent::{ConcurrencyController, ConcurrencyLimits};
use monolith_db::{
    ArtifactRepository, CollaborationRepository, DbPool, PlannerRepository, ProviderRepository,
    RunRepository, SessionRepository, TaskRepository, UsageRepository,
};
use monolith_tools::mcp::McpClient;
use monolith_tools::worktree::{FileOwnershipTracker, WorktreeManager};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{Mutex, RwLock};
use tokio_util::sync::CancellationToken;

/// 本次启动实际生效的存储路径快照。config.json 的 storage.* 覆盖只影响
/// 启动时解析（文档《用户配置文件》§三：重启生效、不迁移数据），运行期间
/// 保持不变；get_user_config 用它向前端展示实际生效值。
#[derive(Debug, Clone)]
pub struct EffectiveStoragePaths {
    /// 用户主目录：config.json 固定锚点（<home>/.Monolith/config.json，
    /// 不随 data_root 覆盖挪动）
    pub home_dir: std::path::PathBuf,
    /// 数据库根目录（data_root 覆盖后的实际值；默认 ~/.Monolith）
    pub data_root: std::path::PathBuf,
    pub artifacts_dir: std::path::PathBuf,
    pub local_models_dir: std::path::PathBuf,
}

#[derive(Clone)]
pub struct ModelTestBatchState {
    pub operation_id: uuid::Uuid,
    pub status: String,
    pub total: usize,
    pub completed: usize,
    pub results: Vec<serde_json::Value>,
    pub updated_at_ms: i64,
}

pub struct AppState {
    pub pool: DbPool,
    pub provider_repo: ProviderRepository,
    pub collaboration_repo: CollaborationRepository,
    pub session_repo: SessionRepository,
    pub usage_repo: UsageRepository,
    pub run_repo: RunRepository,
    pub artifact_repo: ArtifactRepository,
    pub planner_repo: PlannerRepository,
    pub pty_manager: PtyManager,
    pub mcp_client: McpClient,
    pub worktree_manager: WorktreeManager,
    pub file_ownership: Arc<FileOwnershipTracker>,
    pub concurrency: Arc<ConcurrencyController>,
    pub task_scheduler: Arc<Mutex<TaskScheduler>>,
    pub active_cancellations: Arc<Mutex<HashMap<uuid::Uuid, CancellationToken>>>,
    pub model_test_operations: Arc<Mutex<HashMap<uuid::Uuid, ModelTestBatchState>>>,
    /// 系统托盘是否初始化成功；失败时关闭行为回退普通确认，绝不静默隐藏窗口
    pub tray_available: std::sync::atomic::AtomicBool,
    /// 上一次运行是否未正常退出（running.marker 残留检测，startup_health.rs）。
    /// lib.rs setup 在 data_root 解析后写入；get_startup_health 暴露给前端
    /// 做一次性的诚实恢复提示。
    pub unclean_shutdown: std::sync::atomic::AtomicBool,
    /// 启动恢复扫描发现的中断会话 (session_id, thread_id, turn_id)（§17.2 第 2 条）。
    /// 启动扫描早于前端事件监听就绪，先暂存于此；前端调用
    /// frontend_listeners_ready 后一次性 drain 并补发 InterruptedSessionDetected。
    pub pending_interrupted: std::sync::Mutex<Vec<(uuid::Uuid, uuid::Uuid, uuid::Uuid)>>,
    /// 用户本地配置内存快照（~/.Monolith/config.json）。update_user_config
    /// 保存成功后同步刷新；defaults.workspace_fallback 由 send_message 每次
    /// 读取，即时生效；storage.* 只在下次启动参与路径解析。
    pub user_config: Arc<RwLock<UserConfig>>,
    /// 本次启动实际生效的存储路径（config storage.* 覆盖的解析结果，重启前不变）
    pub effective_paths: EffectiveStoragePaths,
}

impl AppState {
    pub fn new(
        pool: DbPool,
        artifact_root: impl Into<std::path::PathBuf>,
        local_model_root: impl Into<std::path::PathBuf>,
    ) -> Self {
        use monolith_agent::team::{TaskDag, TaskScheduler};
        let artifact_root: std::path::PathBuf = artifact_root.into();
        let local_model_root: std::path::PathBuf = local_model_root.into();
        // 未注入配置的构造场景（测试等）：user_config 取内置默认，生效路径按
        // 「home 锚点 + 传入的两个目录」推导；lib.rs 启动路径随后用
        // with_user_config 覆盖为真实解析结果。
        let home_dir = dirs::home_dir().unwrap_or_else(std::env::temp_dir);
        let default_data_root = crate::monolith_data_root_from(&home_dir);
        let dag = Arc::new(Mutex::new(TaskDag::new()));
        Self {
            provider_repo: ProviderRepository::new(pool.clone()),
            collaboration_repo: CollaborationRepository::new(pool.clone()),
            session_repo: SessionRepository::new(pool.clone()),
            usage_repo: UsageRepository::new(pool.clone()),
            run_repo: RunRepository::new(pool.clone()),
            artifact_repo: ArtifactRepository::new(pool.clone(), artifact_root.clone()),
            planner_repo: PlannerRepository::new(pool.clone()),
            pty_manager: PtyManager::new(),
            mcp_client: McpClient::new(),
            worktree_manager: WorktreeManager::new(),
            file_ownership: Arc::new(FileOwnershipTracker::new()),
            concurrency: Arc::new(ConcurrencyController::new(ConcurrencyLimits {
                max_tool_concurrency: 8,
                max_provider_concurrency: 5,
                max_agent_concurrency: 5,
                max_model_concurrency: 3,
            })),
            task_scheduler: Arc::new(Mutex::new(
                TaskScheduler::new(dag, 5).with_repository(TaskRepository::new(pool.clone())),
            )),
            active_cancellations: Arc::new(Mutex::new(HashMap::new())),
            model_test_operations: Arc::new(Mutex::new(HashMap::new())),
            tray_available: std::sync::atomic::AtomicBool::new(false),
            unclean_shutdown: std::sync::atomic::AtomicBool::new(false),
            pending_interrupted: std::sync::Mutex::new(Vec::new()),
            user_config: Arc::new(RwLock::new(UserConfig::default())),
            effective_paths: EffectiveStoragePaths {
                home_dir,
                data_root: default_data_root,
                artifacts_dir: artifact_root,
                local_models_dir: local_model_root,
            },
            pool,
        }
    }

    /// 注入启动加载的用户配置与实际生效路径（lib.rs setup 专用；测试可不
    /// 调用，保持内置默认，避免改动既有构造点签名）。
    pub fn with_user_config(mut self, config: UserConfig, paths: EffectiveStoragePaths) -> Self {
        self.user_config = Arc::new(RwLock::new(config));
        self.effective_paths = paths;
        self
    }

    pub async fn restore_tasks(&self) -> anyhow::Result<usize> {
        self.task_scheduler
            .lock()
            .await
            .restore_from_repository()
            .await
    }
}
