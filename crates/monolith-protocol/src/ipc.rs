//! 前后端 IPC DTO 定义
//!
//! Tauri Command/Query/Event 的类型化接口

use serde::{Deserialize, Serialize};

// ── 通用响应包装 ─────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum IpcResult<T> {
    Ok { data: T },
    Err { code: String, message: String },
}

impl<T> IpcResult<T> {
    pub fn ok(data: T) -> Self {
        Self::Ok { data }
    }

    pub fn err(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Err {
            code: code.into(),
            message: message.into(),
        }
    }
}

// ── Provider DTO ─────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateProviderInput {
    pub name: String,
    pub protocol: String,
    pub base_url: String,
    pub api_key: Option<String>,
    pub default_headers_json: Option<String>,
    pub timeout_ms: u32,
    pub max_retries: u32,
    #[serde(default)]
    pub max_parallelism: Option<u32>,
    #[serde(default)]
    pub requests_per_second: Option<f64>,
    /// 受控品牌注册表 ID（provider_brands.id）；仅用于展示，不决定请求协议。
    #[serde(default)]
    pub brand_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateProviderInput {
    pub id: String,
    pub name: Option<String>,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub default_headers_json: Option<String>,
    pub timeout_ms: Option<u32>,
    pub max_retries: Option<u32>,
    pub enabled: Option<bool>,
    pub max_parallelism: Option<u32>,
    #[serde(default)]
    pub requests_per_second: Option<f64>,
    /// 缺省（None）保持不变；空字符串清空品牌；其余值须存在于品牌注册表。
    #[serde(default)]
    pub brand_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateModelInput {
    pub id: String,
    pub model_key: Option<String>,
    pub display_name: Option<String>,
    pub endpoint_mode: Option<String>,
    pub endpoint_path: Option<String>,
    pub context_window_tokens: Option<u32>,
    pub max_output_tokens: Option<u32>,
    pub reasoning_effort: Option<String>,
    pub request_overrides_json: Option<String>,
    pub enabled: Option<bool>,
    pub max_parallelism: Option<u32>,
    #[serde(default)]
    pub requests_per_second: Option<f64>,
    /// Model 级自定义 Headers（JSON object）；缺省保持不变，空字符串清空。
    /// 与 Provider 级 headers 相同的白名单/敏感头过滤与数量限制。
    #[serde(default)]
    pub request_headers_json: Option<String>,
    /// 备注；缺省（None）保持不变，空字符串清空（与 request_headers_json 同模式）。
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateModelInput {
    pub provider_id: String,
    pub model_key: String,
    pub display_name: String,
    pub endpoint_mode: String,
    pub endpoint_path: Option<String>,
    pub context_window_tokens: Option<u32>,
    pub max_output_tokens: Option<u32>,
    pub reasoning_effort: Option<String>,
    pub request_overrides_json: Option<String>,
    #[serde(default)]
    pub max_parallelism: Option<u32>,
    #[serde(default)]
    pub requests_per_second: Option<f64>,
    #[serde(default)]
    pub capabilities: Vec<ModelCapabilityInput>,
    /// Model 级自定义 Headers（JSON object 序列化字符串），向后兼容可省略。
    #[serde(default)]
    pub request_headers_json: Option<String>,
    /// 备注（可省略；trim 后空串视为未填写）。
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelCapabilityInput {
    pub capability: String,
    pub support_level: String,
    pub source: Option<String>,
    pub confidence: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestProviderInput {
    pub provider_id: String,
    pub model_id: Option<String>,
    pub prompt: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchTestProviderInput {
    pub provider_id: Option<String>,
    pub model_ids: Vec<String>,
    pub prompt: String,
}

/// Provider 测速结果
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestRunResult {
    pub status: String,
    pub first_token_ms: Option<u64>,
    pub total_ms: Option<u64>,
    pub tokens_per_second: Option<f64>,
    pub input_tokens: Option<u32>,
    pub output_tokens: Option<u32>,
    pub output_sample: Option<String>,
    pub error_message: Option<String>,
    /// 供应商返回的 HTTP 状态码（成功为 200，失败尽量从错误中提取）。
    #[serde(default)]
    pub http_status: Option<u16>,
    /// 失败分类："auth"|"rate_limit"|"timeout"|"network"|"protocol"|"server"|"unknown"
    #[serde(default)]
    pub failure_category: Option<String>,
    /// 经脱敏（移除/掩码 api key、Authorization、x-api-key、Cookie）并截断 ≤2048
    /// 字符的原始响应摘要；密钥任何情况下不出现在该字段。
    #[serde(default)]
    pub raw_response_summary: Option<String>,
}

// ── Session DTO ──────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateSessionInput {
    pub workspace_id: Option<String>,
    pub title: Option<String>,
    pub agent_id: Option<String>,
    /// 会话空间："daily"（Chat）或 "dev"（Code）；缺省按 "daily" 处理。
    #[serde(default)]
    pub mode: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendMessageInput {
    pub session_id: String,
    pub thread_id: String,
    pub content: String,
    pub model_id: Option<String>,
    /// Authorized workspace root for file/shell tools. The runtime still
    /// enforces containment; this is context, not a permission grant.
    #[serde(default)]
    pub workspace_path: Option<String>,
    /// 多模态附件（图片等）。content 仍为纯文本摘要，parts 包含完整多模态内容。
    /// 前端发送时可以只填 content（纯文本），也可以同时填 content + parts（多模态）。
    #[serde(default)]
    pub parts: Vec<crate::model::ContentPart>,
    /// Optional collaboration pool. When Some and the pool is enabled,
    /// send_message attaches pool-level concurrency/rate metadata.
    /// Absent, invalid, missing, or disabled pools keep the Single-agent path
    /// and do not fail the request.
    #[serde(default)]
    pub collaboration_pool_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IngestArtifactInput {
    pub path: String,
    pub session_id: Option<String>,
    /// Optional retention window. Omitted means retain until explicit deletion.
    #[serde(default)]
    pub retention_days: Option<u64>,
}

// ── 事件（后端 → 前端）──────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SessionEvent {
    /// Turn 开始
    TurnStarted {
        session_id: String,
        thread_id: String,
        turn_id: String,
    },
    /// 流式文本增量
    TextDelta {
        session_id: String,
        thread_id: String,
        turn_id: String,
        item_id: String,
        text: String,
    },
    /// 流式 Thinking 增量
    ThinkingDelta {
        session_id: String,
        thread_id: String,
        turn_id: String,
        item_id: String,
        text: String,
    },
    /// 思考流开始（第一个 ThinkingDelta 到达时发出）
    ThinkingStarted {
        session_id: String,
        thread_id: String,
        turn_id: String,
        item_id: String,
        model_call_id: String,
        started_at_ms: i64,
    },
    /// 思考流完成（切换到正文/工具调用/流结束时发出）
    ThinkingCompleted {
        session_id: String,
        thread_id: String,
        turn_id: String,
        item_id: String,
        duration_ms: u64,
        truncated: bool,
    },
    /// 工具调用
    ToolCall {
        session_id: String,
        thread_id: String,
        turn_id: String,
        tool_call_id: String,
        tool_name: String,
        arguments: serde_json::Value,
    },
    /// 工具结果
    ToolResult {
        session_id: String,
        thread_id: String,
        tool_call_id: String,
        result: serde_json::Value,
        is_error: bool,
    },
    /// Turn 完成
    TurnCompleted {
        session_id: String,
        thread_id: String,
        turn_id: String,
        usage: Option<UsageSummary>,
    },
    /// Turn 失败
    TurnFailed {
        session_id: String,
        thread_id: String,
        turn_id: String,
        error: String,
    },
    /// Turn 断流自动重连中（精修 §6.3：先重连再报错）。
    /// attempt 为当前重连序号（1 起），max_attempts 为总尝试次数上限；
    /// 前端展示「正在重新连接 attempt/max_attempts」，不清空已流出的正文。
    TurnRetrying {
        session_id: String,
        thread_id: String,
        turn_id: String,
        attempt: u32,
        max_attempts: u32,
        error: String,
    },
    /// 会话元数据已在后台更新（如标题自动总结写库完成）；
    /// 前端据此立即刷新会话列表，不再依赖 turn_completed 后的延迟兜底轮询
    SessionUpdated { session_id: String },
    /// Durable Team task 开始执行
    TaskStarted {
        session_id: String,
        thread_id: String,
        task_id: String,
        title: String,
        assignee_agent_id: String,
    },
    /// Durable Team task 完成
    TaskCompleted {
        session_id: String,
        thread_id: String,
        task_id: String,
        result_item_id: Option<String>,
        usage: Option<UsageSummary>,
    },
    /// Durable Team task 失败（包括预算超限）
    TaskFailed {
        session_id: String,
        thread_id: String,
        task_id: String,
        error: String,
    },
    /// Reviewer 对 Team task 作出决定
    TaskReview {
        session_id: String,
        thread_id: String,
        task_id: String,
        action: String,
        feedback: Option<String>,
        alternative_agent_id: Option<String>,
    },
    /// 单次模型调用开始
    ModelCallStarted {
        session_id: String,
        thread_id: String,
        turn_id: String,
        model_call_id: String,
        provider_id: Option<String>,
        model_id: Option<String>,
    },
    /// 单次模型调用完成
    ModelCallCompleted {
        session_id: String,
        thread_id: String,
        turn_id: String,
        model_call_id: String,
        status: String,
        usage: Option<UsageSummary>,
        finish_reason: Option<String>,
        error: Option<String>,
    },
    /// 用量实时上报
    UsageReported {
        session_id: String,
        thread_id: String,
        turn_id: String,
        model_call_id: String,
        usage: UsageSummary,
    },
    /// Durable AgentMessage 实时转发
    AgentMessage {
        session_id: String,
        thread_id: String,
        task_id: String,
        direction: String,
        content: serde_json::Value,
    },
    /// Runtime/Provider 错误实时转发
    SessionError {
        session_id: String,
        thread_id: String,
        turn_id: Option<String>,
        scope: String,
        error: String,
    },
    /// 需要审批
    ApprovalRequested {
        session_id: String,
        thread_id: String,
        approval_id: String,
        tool_name: String,
        risk_level: String,
        request_json: String,
    },
    /// 恢复 interrupted
    InterruptedSessionDetected {
        session_id: String,
        thread_id: String,
        turn_id: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageSummary {
    pub input_tokens: u32,
    pub output_tokens: u32,
    pub latency_ms: Option<u64>,
}

// ── 分页 ─────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageQuery {
    pub limit: u32,
    pub offset: u32,
}

impl Default for PageQuery {
    fn default() -> Self {
        Self {
            limit: 50,
            offset: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub total: u32,
    pub has_more: bool,
}
