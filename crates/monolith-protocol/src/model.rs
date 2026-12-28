//! 统一 Model 请求与流式事件
//!
//! Agent Runtime 只依赖这些类型，不引用任何 Provider 原始事件。

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

// ── ModelRequest ─────────────────────────────────────

/// 向 Provider 发出的统一请求
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelRequest {
    pub schema_version: u32,
    pub model_key: String,
    pub messages: Vec<ModelMessage>,
    pub system_prompt: Option<String>,
    pub tools: Vec<ToolDefinition>,
    pub temperature: Option<f32>,
    pub max_output_tokens: Option<u32>,
    pub reasoning_effort: Option<String>,
    pub stream: bool,
    pub extra_params: serde_json::Value,
}

impl Default for ModelRequest {
    fn default() -> Self {
        Self {
            schema_version: 1,
            model_key: String::new(),
            messages: Vec::new(),
            system_prompt: None,
            tools: Vec::new(),
            temperature: None,
            max_output_tokens: None,
            reasoning_effort: None,
            stream: true,
            extra_params: serde_json::Value::Null,
        }
    }
}

/// 对话消息
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelMessage {
    pub role: MessageRole,
    pub parts: Vec<ContentPart>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageRole {
    User,
    Assistant,
    Tool,
}

/// 多模态内容块
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentPart {
    Text {
        text: String,
    },
    ImageUrl {
        url: String,
        detail: Option<String>,
    },
    ImageBase64 {
        mime_type: String,
        data: String,
    },
    AudioUrl {
        url: String,
        mime_type: Option<String>,
    },
    AudioBase64 {
        mime_type: String,
        data: String,
    },
    ArtifactRef {
        artifact_id: uuid::Uuid,
        mime_type: Option<String>,
        filename: Option<String>,
    },
    ToolCall {
        id: String,
        name: String,
        arguments: serde_json::Value,
    },
    ToolResult {
        tool_call_id: String,
        content: String,
        is_error: bool,
    },
    /// 供应商明确返回、允许展示的 reasoning/thinking 内容。
    ///
    /// `signature` 为 Anthropic thinking 校验签名：请求开启 thinking 时，
    /// 历史 assistant 消息中的 thinking 块必须原样回传（含签名），否则 API 报错。
    Reasoning {
        text: String,
        signature: Option<String>,
    },
}

/// 工具定义
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: serde_json::Value,
}

// ── ModelEvent（流式事件）────────────────────────────

/// Provider 流式响应转换为统一事件
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ModelEvent {
    /// 流开始
    Start {
        model_call_id: Uuid,
        started_at: DateTime<Utc>,
    },
    /// 文本增量
    TextDelta { text: String },
    /// Thinking / 推理摘要增量
    ///
    /// 该增量代表供应商明确返回、允许向用户展示的 reasoning/thinking 内容；
    /// runtime 不得伪造或生成隐藏推理链，也不得把非展示用途的中间推理当作
    /// ThinkingDelta 转发给前端。
    ///
    /// `signature` 仅随第一条增量携带（Anthropic thinking 校验签名），后续增量为 None。
    ThinkingDelta {
        text: String,
        signature: Option<String>,
    },
    /// 工具调用增量
    ToolCallDelta {
        tool_call_id: String,
        name: Option<String>,
        arguments_delta: Option<String>,
    },
    /// 工具调用完成
    ToolCallComplete {
        tool_call_id: String,
        name: String,
        arguments: serde_json::Value,
    },
    /// 用量信息
    Usage {
        input_tokens: u32,
        output_tokens: u32,
        cache_read_tokens: Option<u32>,
        cache_write_tokens: Option<u32>,
    },
    /// 流结束
    Finish {
        finish_reason: FinishReason,
        completed_at: DateTime<Utc>,
    },
    /// Non-streaming response containing the complete text and usage.
    /// `ProviderAdapter::complete` returns this single event so callers such
    /// as model diagnostics do not have to reconstruct a stream.
    Completed {
        text: String,
        finish_reason: FinishReason,
        input_tokens: Option<u32>,
        output_tokens: Option<u32>,
        completed_at: DateTime<Utc>,
    },
    /// 错误
    Error { error: ProviderError },
}

/// 结束原因
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinishReason {
    Stop,
    Length,
    ToolCalls,
    ContentFilter,
    Error,
}

/// Provider 错误
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderError {
    pub kind: ProviderErrorKind,
    pub message: String,
    pub status_code: Option<u16>,
    pub retry_after_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderErrorKind {
    Network,
    Authentication,
    RateLimit,
    ServerError,
    ClientError,
    Parse,
    Timeout,
    Cancelled,
    Unknown,
}
