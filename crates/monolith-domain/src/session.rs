//! Session / Thread / Turn / Item 领域模型
//!
//! 使用可恢复的 Thread/Turn/Item 层次结构。

use crate::ids::*;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

// ── Session ───────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    Active,
    Idle,
    Completed,
    Failed,
}

impl SessionStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Idle => "idle",
            Self::Completed => "completed",
            Self::Failed => "failed",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "active" => Some(Self::Active),
            "idle" => Some(Self::Idle),
            "completed" => Some(Self::Completed),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub id: Uuid,
    pub workspace_id: Option<Uuid>,
    pub root_thread_id: Option<Uuid>,
    pub title: String,
    pub preview: Option<String>,
    pub status: SessionStatus,
    /// 会话空间："daily"（Chat）或 "dev"（Code），与前端 agentMode 对齐。
    pub mode: String,
    pub default_agent_id: Option<Uuid>,
    pub is_pinned: bool,
    pub is_archived: bool,
    pub is_deleted: bool,
    #[serde(flatten)]
    pub timestamps: Timestamps,
    pub recency_at_ms: i64,
    pub archived_at_ms: Option<i64>,
}

// ── Thread ────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadKind {
    Root,
    Subagent,
    Fork,
    Review,
}

impl ThreadKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Root => "root",
            Self::Subagent => "subagent",
            Self::Fork => "fork",
            Self::Review => "review",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "root" => Some(Self::Root),
            "subagent" => Some(Self::Subagent),
            "fork" => Some(Self::Fork),
            "review" => Some(Self::Review),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadStatus {
    Queued,
    Running,
    WaitingApproval,
    WaitingInput,
    Completed,
    Failed,
    Cancelled,
    Interrupted,
}

impl ThreadStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::WaitingApproval => "waiting_approval",
            Self::WaitingInput => "waiting_input",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Interrupted => "interrupted",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "queued" => Some(Self::Queued),
            "running" => Some(Self::Running),
            "waiting_approval" => Some(Self::WaitingApproval),
            "waiting_input" => Some(Self::WaitingInput),
            "completed" => Some(Self::Completed),
            "failed" => Some(Self::Failed),
            "cancelled" => Some(Self::Cancelled),
            "interrupted" => Some(Self::Interrupted),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Thread {
    pub id: Uuid,
    pub session_id: Uuid,
    pub parent_thread_id: Option<Uuid>,
    pub forked_from_thread_id: Option<Uuid>,
    pub forked_from_item_id: Option<Uuid>,
    pub agent_id: Option<Uuid>,
    pub kind: ThreadKind,
    pub status: ThreadStatus,
    pub cwd: Option<String>,
    pub worktree_path: Option<String>,
    pub git_branch: Option<String>,
    pub git_sha: Option<String>,
    pub history_mode: String,
    #[serde(flatten)]
    pub timestamps: Timestamps,
    pub recency_at_ms: i64,
}

// ── Turn ──────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnStatus {
    Running,
    Completed,
    Failed,
    Cancelled,
    Interrupted,
}

impl TurnStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Interrupted => "interrupted",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "running" => Some(Self::Running),
            "completed" => Some(Self::Completed),
            "failed" => Some(Self::Failed),
            "cancelled" => Some(Self::Cancelled),
            "interrupted" => Some(Self::Interrupted),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Turn {
    pub id: Uuid,
    pub thread_id: Uuid,
    pub ordinal: u32,
    pub status: TurnStatus,
    pub error_code: Option<String>,
    pub error_json: Option<String>,
    pub started_at_ms: i64,
    pub completed_at_ms: Option<i64>,
    pub duration_ms: Option<u64>,
    pub first_user_item_id: Option<Uuid>,
    pub final_agent_item_id: Option<Uuid>,
}

// ── Item ──────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    Message,
    /// 思考摘要 Item。
    ///
    /// content_json schema:
    /// ```json
    /// {"text": "...", "duration_ms": 8000, "model_call_id": "...", "truncated": false}
    /// ```
    /// 其中 text 为供应商明确返回、允许展示的 reasoning/thinking 内容；
    /// duration_ms 为思考持续时间；model_call_id 关联产生该思考的模型调用；
    /// truncated 表示思考因达到 token 上限被截断。
    ReasoningSummary,
    ToolCall,
    ToolResult,
    Approval,
    FileChange,
    AgentTask,
    AgentMessage,
    Error,
    Checkpoint,
}

impl ItemKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Message => "message",
            Self::ReasoningSummary => "reasoning_summary",
            Self::ToolCall => "tool_call",
            Self::ToolResult => "tool_result",
            Self::Approval => "approval",
            Self::FileChange => "file_change",
            Self::AgentTask => "agent_task",
            Self::AgentMessage => "agent_message",
            Self::Error => "error",
            Self::Checkpoint => "checkpoint",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "message" => Some(Self::Message),
            "reasoning_summary" => Some(Self::ReasoningSummary),
            "tool_call" => Some(Self::ToolCall),
            "tool_result" => Some(Self::ToolResult),
            "approval" => Some(Self::Approval),
            "file_change" => Some(Self::FileChange),
            "agent_task" => Some(Self::AgentTask),
            "agent_message" => Some(Self::AgentMessage),
            "error" => Some(Self::Error),
            "checkpoint" => Some(Self::Checkpoint),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemRole {
    User,
    Assistant,
    Tool,
    System,
    Agent,
}

impl ItemRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Assistant => "assistant",
            Self::Tool => "tool",
            Self::System => "system",
            Self::Agent => "agent",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "user" => Some(Self::User),
            "assistant" => Some(Self::Assistant),
            "tool" => Some(Self::Tool),
            "system" => Some(Self::System),
            "agent" => Some(Self::Agent),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemPhase {
    Commentary,
    Final,
    AnalysisSummary,
    None,
}

impl ItemPhase {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Commentary => "commentary",
            Self::Final => "final",
            Self::AnalysisSummary => "analysis_summary",
            Self::None => "none",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "commentary" => Some(Self::Commentary),
            "final" => Some(Self::Final),
            "analysis_summary" => Some(Self::AnalysisSummary),
            "none" => Some(Self::None),
            _ => None,
        }
    }
}

/// Item 状态。
///
/// `Streaming` 表示内容仍在生成、尚未完成；应用重启后
/// `recover_interrupted` 会将所有 streaming Item 置为 `failed`，
/// 前端据此显示"响应已中断"，不得伪造成功。
///
/// `Interrupted`（§6.5 / §17.3）表示执行被进程终止打断的真实中断态：
/// 恢复扫描把"工具调用已开始但无对应 tool_result"的孤儿 tool_call 直接
/// 标记为该状态，消除时间线"无结果记录"中性态；不伪造成功结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemStatus {
    Streaming,
    Completed,
    Failed,
    Cancelled,
    Interrupted,
}

impl ItemStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Streaming => "streaming",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Interrupted => "interrupted",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "streaming" => Some(Self::Streaming),
            "completed" => Some(Self::Completed),
            "failed" => Some(Self::Failed),
            "cancelled" => Some(Self::Cancelled),
            "interrupted" => Some(Self::Interrupted),
            _ => None,
        }
    }
}

/// Item — 历史最小展示单元
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Item {
    pub id: Uuid,
    pub session_id: Uuid,
    pub thread_id: Uuid,
    pub turn_id: Uuid,
    pub ordinal: u32,
    pub kind: ItemKind,
    pub role: Option<ItemRole>,
    pub phase: ItemPhase,
    pub status: ItemStatus,
    pub content_json: String,
    #[serde(flatten)]
    pub timestamps: Timestamps,
}

/// Workspace 实体
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Workspace {
    pub id: Uuid,
    pub name: String,
    pub root_path: String,
    pub trust_level: String,
    pub is_default: bool,
    #[serde(flatten)]
    pub timestamps: Timestamps,
}

/// Session Summary — Compaction 产生的上下文摘要
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSummary {
    pub id: Uuid,
    pub session_id: Uuid,
    pub thread_id: Uuid,
    pub summary_text: String,
    pub covered_from_ordinal: u32,
    pub covered_to_ordinal: u32,
    pub model_id: Option<Uuid>,
    pub created_at_ms: i64,
}
