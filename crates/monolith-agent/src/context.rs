//! Session Context Builder — 组装发送给 Model 的上下文
//!
//! P1-012: 从 DB 加载最近历史、Summary、文件引用、Agent 结果
//! P1-013: Context Compaction — 超过 Token Budget 时压缩旧历史
//!
//! Workspace rules (AGENTS.md / CLAUDE.md / `.monolith/rules` / `.cursor/rules`)
//! are loaded from disk by [`crate::workspace_rules`] and injected into the
//! system prompt by `send_message` (next to skills) and `AgentRuntime`.
//! Files remain the source of truth; the `workspace_rules` table is unused.

use monolith_db::SessionRepository;
use monolith_domain::session::*;
use monolith_protocol::model::*;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use uuid::Uuid;

/// Token 估算：粗略按 1 token ≈ 4 chars
const CHARS_PER_TOKEN: f64 = 4.0;

/// Context Build 配置
#[derive(Debug, Clone)]
pub struct ContextConfig {
    /// 最大 token 预算（context window 的 ~70%）
    pub max_tokens: u64,
    /// 最多加载多少条最近 Items
    pub max_recent_items: u32,
    /// 触发 compaction 的阈值（已用 token / max_tokens）
    pub compact_threshold: f64,
}

impl Default for ContextConfig {
    fn default() -> Self {
        Self {
            max_tokens: 100_000,
            max_recent_items: 100,
            compact_threshold: 0.7,
        }
    }
}

/// Context Build 结果
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuiltContext {
    /// 组装好的 messages（不含 system prompt）
    pub messages: Vec<ModelMessage>,
    /// 是否使用了 summary
    pub used_summary: bool,
    /// summary 覆盖的 ordinal 范围
    pub summary_range: Option<(u32, u32)>,
    /// 实际包含的 items 数量
    pub included_items: u32,
    /// 被截断的 items 数量
    pub truncated_items: u32,
    /// 估算 token 数
    pub estimated_tokens: u64,
}

/// Context Builder — 从 DB 加载并组装上下文
pub struct ContextBuilder {
    session_repo: Arc<SessionRepository>,
    config: ContextConfig,
}

impl ContextBuilder {
    pub fn new(session_repo: Arc<SessionRepository>, config: ContextConfig) -> Self {
        Self {
            session_repo,
            config,
        }
    }

    /// 为指定 thread 构建上下文
    ///
    /// 优先使用已有的 summary 替代旧历史，然后追加最近 items，
    /// 最后根据 token budget 截断。
    pub async fn build(&self, thread_id: Uuid) -> anyhow::Result<BuiltContext> {
        // 1. 加载已有 summary
        let summary = self.session_repo.get_latest_summary(thread_id).await?;

        // 2. 加载最近 items（list_latest_items 已按 ordinal 升序返回，
        //    与 items_to_messages 的时间正序假设一致，不再二次反转）
        let items = self
            .session_repo
            .list_latest_items(thread_id, self.config.max_recent_items)
            .await?;

        // 3. 从 items 构建 messages，跳过被 summary 覆盖的部分
        let mut messages = Vec::new();

        // 如果有 summary，先作为 system-like message 插入
        let mut summary_range = None;
        if let Some(ref s) = summary {
            summary_range = Some((s.covered_from_ordinal, s.covered_to_ordinal));
            messages.push(ModelMessage {
                role: MessageRole::User,
                parts: vec![ContentPart::Text {
                    text: format!("[Conversation Summary]\n{}", s.summary_text),
                }],
            });
            messages.push(ModelMessage {
                role: MessageRole::Assistant,
                parts: vec![ContentPart::Text {
                    text:
                        "Understood. I have the conversation summary and will continue from here."
                            .to_string(),
                }],
            });
        }

        // 4. 将 items 转为 messages，跳过 summary 已覆盖的
        let item_messages =
            items_to_messages(&items, summary.as_ref().map(|s| s.covered_to_ordinal));

        // 5. 从后向前截断，保留最近的 messages
        let mut token_budget = self.config.max_tokens as f64;
        // summary 消耗的 tokens
        let summary_tokens = if summary.is_some() {
            estimate_messages_tokens(&messages)
        } else {
            0.0
        };
        token_budget -= summary_tokens;

        // 从后向前保留 item_messages
        let mut kept_messages = Vec::new();
        for msg in item_messages.iter().rev() {
            let msg_tokens = estimate_message_tokens(msg);
            if token_budget - msg_tokens < 0.0 && !kept_messages.is_empty() {
                break;
            }
            token_budget -= msg_tokens;
            kept_messages.push(msg.clone());
        }
        kept_messages.reverse();

        let included_items = kept_messages.len() as u32;
        let truncated_items = item_messages.len() as u32 - included_items;

        messages.extend(kept_messages);

        let estimated_tokens = estimate_messages_tokens(&messages) as u64;

        Ok(BuiltContext {
            messages,
            used_summary: summary.is_some(),
            summary_range,
            included_items,
            truncated_items,
            estimated_tokens,
        })
    }

    /// 检查是否需要 compaction
    pub fn should_compact(&self, ctx: &BuiltContext) -> bool {
        let ratio = ctx.estimated_tokens as f64 / self.config.max_tokens as f64;
        ratio > self.config.compact_threshold
    }

    /// 选择需要被压缩的 items（旧的部分）和需要保留的 items（最近的部分）
    ///
    /// 策略：
    /// - 保留最近 N 条 items（确保有足够上下文）
    /// - 保留所有未完成的 tool_call / agent_task
    /// - 其余旧 items 进入压缩范围
    pub fn select_compaction_range<'a>(
        &self,
        items: &'a [Item],
        keep_recent: usize,
    ) -> (Vec<&'a Item>, Vec<&'a Item>) {
        if items.len() <= keep_recent {
            return (vec![], items.iter().collect());
        }

        let split_point = items.len() - keep_recent;
        let mut to_summarize: Vec<&Item> = items[..split_point].iter().collect();
        let mut to_keep: Vec<&Item> = items[split_point..].iter().collect();

        // 将 to_summarize 中未完成的 task 移到 to_keep
        let mut moved = Vec::new();
        to_summarize.retain(|item| {
            let should_keep = match item.kind {
                ItemKind::ToolCall => item.status == ItemStatus::Streaming,
                ItemKind::AgentTask => item.status == ItemStatus::Streaming,
                _ => false,
            };
            if should_keep {
                moved.push(*item);
                false
            } else {
                true
            }
        });
        to_keep.extend(moved);

        (to_summarize, to_keep)
    }
}

/// 将 Items 转换为 ModelMessages，跳过 summary 已覆盖的 ordinal
fn items_to_messages(items: &[Item], summary_covered_to: Option<u32>) -> Vec<ModelMessage> {
    let mut messages = Vec::new();
    let mut tool_results: std::collections::HashMap<String, ContentPart> =
        std::collections::HashMap::new();
    // 暂存 thinking 内容与签名，合并到下一条 assistant 消息开头回传
    let mut pending_reasoning: Option<(String, Option<String>)> = None;

    for item in items {
        // 跳过被 summary 覆盖的
        if let Some(to) = summary_covered_to {
            if item.ordinal <= to {
                continue;
            }
        }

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
                let parts = content
                    .get("parts")
                    .and_then(|parts| {
                        serde_json::from_value::<Vec<ContentPart>>(parts.clone()).ok()
                    })
                    .filter(|parts| !parts.is_empty())
                    .unwrap_or_else(|| {
                        if text.is_empty() {
                            Vec::new()
                        } else {
                            vec![ContentPart::Text {
                                text: text.to_string(),
                            }]
                        }
                    });
                if !parts.is_empty() {
                    let mut parts = parts;
                    if role == MessageRole::Assistant {
                        if let Some((reasoning, signature)) = pending_reasoning.take() {
                            parts.insert(0, ContentPart::Reasoning { text: reasoning, signature });
                        }
                    }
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
            ItemKind::AgentMessage => {
                let content: serde_json::Value =
                    serde_json::from_str(&item.content_json).unwrap_or_default();
                let text = content.get("text").and_then(|t| t.as_str()).unwrap_or("");
                if !text.is_empty() {
                    messages.push(ModelMessage {
                        role: MessageRole::Assistant,
                        parts: vec![ContentPart::Text {
                            text: format!("[Subagent Result] {}", text),
                        }],
                    });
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

    // 将 tool results 作为 Tool messages 追加
    for (_, part) in tool_results {
        messages.push(ModelMessage {
            role: MessageRole::Tool,
            parts: vec![part],
        });
    }

    messages
}

/// 估算 messages 的 token 数
fn estimate_messages_tokens(messages: &[ModelMessage]) -> f64 {
    messages.iter().map(|m| estimate_message_tokens(m)).sum()
}

/// 估算一段纯文本的 token 数（1 token ≈ 4 chars，与消息估算同口径）。
///
/// 供 get_context_info 等调用方对 system prompt / skills / workspace rules /
/// 工具 schema JSON 等注入文本做轻量估算，不调用真实 tokenizer。
pub fn estimate_text_tokens(text: &str) -> u64 {
    (text.len() as f64 / CHARS_PER_TOKEN) as u64
}

/// 估算单条 message 的 token 数
fn estimate_message_tokens(msg: &ModelMessage) -> f64 {
    let mut chars = 0usize;
    for part in &msg.parts {
        match part {
            ContentPart::Text { text } => chars += text.len(),
            ContentPart::ToolCall {
                name, arguments, ..
            } => {
                chars += name.len();
                chars += arguments.to_string().len();
            }
            ContentPart::ToolResult { content, .. } => chars += content.len(),
            ContentPart::Reasoning { text, .. } => chars += text.len(),
            ContentPart::ImageUrl { url, .. } => chars += url.len() + 100, // 图片额外开销
            ContentPart::ImageBase64 { data, .. } => chars += data.len() / 4, // base64 压缩比
            ContentPart::AudioUrl { url, .. } => chars += url.len() + 100,
            ContentPart::AudioBase64 { data, .. } => chars += data.len() / 4,
            ContentPart::ArtifactRef { artifact_id, .. } => {
                chars += artifact_id.to_string().len() + 100
            }
        }
    }
    chars as f64 / CHARS_PER_TOKEN
}

/// Compactor — 执行上下文压缩
pub struct Compactor {
    session_repo: Arc<SessionRepository>,
}

impl Compactor {
    pub fn new(session_repo: Arc<SessionRepository>) -> Self {
        Self { session_repo }
    }

    /// 压缩指定 thread 的旧 items
    ///
    /// 1. 从最新有效 summary checkpoint 之后开始，游标分页加载全部未覆盖 items
    ///    （§6.4：不重复注入已覆盖范围；不写死项数上限）
    /// 2. 选择压缩范围（保留最近 N 条）
    /// 3. 将旧 items 的关键信息提取为摘要文本
    /// 4. 保存 summary 到 DB（原始消息不删除，仍可浏览/导出）
    pub async fn compact(
        &self,
        session_id: Uuid,
        thread_id: Uuid,
        keep_recent: usize,
    ) -> anyhow::Result<Option<SessionSummary>> {
        let covered_to = self
            .session_repo
            .get_latest_summary(thread_id)
            .await?
            .map(|summary| summary.covered_to_ordinal)
            .unwrap_or(0);

        const COMPACT_SCAN_PAGE: u32 = 500;
        let mut items = Vec::new();
        let mut cursor = covered_to;
        loop {
            let page = self
                .session_repo
                .list_items_after(thread_id, cursor, COMPACT_SCAN_PAGE)
                .await?;
            if page.is_empty() {
                break;
            }
            cursor = page.last().map(|item| item.ordinal).unwrap_or(cursor);
            items.extend(page);
        }

        let builder = ContextBuilder::new(self.session_repo.clone(), ContextConfig::default());
        let (to_summarize, _to_keep) = builder.select_compaction_range(&items, keep_recent);

        if to_summarize.is_empty() {
            return Ok(None);
        }

        // 提取摘要文本
        let summary_text = self.generate_summary_text(&to_summarize);

        let from_ordinal = to_summarize.first().map(|i| i.ordinal).unwrap_or(0);
        let to_ordinal = to_summarize.last().map(|i| i.ordinal).unwrap_or(0);

        self.session_repo
            .save_summary(
                session_id,
                thread_id,
                &summary_text,
                from_ordinal,
                to_ordinal,
                None,
            )
            .await?;

        // 返回刚保存的 summary
        self.session_repo.get_latest_summary(thread_id).await
    }

    /// 从 items 生成摘要文本
    ///
    /// 策略：提取每条 item 的关键信息，不做 AI 摘要（P1 阶段）
    /// P2 阶段可以调用 Model 做真正的摘要
    fn generate_summary_text(&self, items: &[&Item]) -> String {
        let mut sections = Vec::new();

        sections.push(format!(
            "Compacted {} items (ordinal {} to {}):\n",
            items.len(),
            items.first().map(|i| i.ordinal).unwrap_or(0),
            items.last().map(|i| i.ordinal).unwrap_or(0)
        ));

        for item in items {
            let content: serde_json::Value =
                serde_json::from_str(&item.content_json).unwrap_or_default();

            match item.kind {
                ItemKind::Message => {
                    let role = item.role.map(|r| r.as_str()).unwrap_or("unknown");
                    let text = content.get("text").and_then(|t| t.as_str()).unwrap_or("");
                    if !text.is_empty() {
                        let preview = if text.len() > 200 { &text[..200] } else { text };
                        sections.push(format!("- [{}] {}", role, preview));
                    }
                }
                ItemKind::ToolCall => {
                    let name = content.get("name").and_then(|v| v.as_str()).unwrap_or("?");
                    sections.push(format!("- [tool_call] {}", name));
                }
                ItemKind::ToolResult => {
                    let name = content.get("name").and_then(|v| v.as_str()).unwrap_or("?");
                    let success = content
                        .get("success")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    sections.push(format!(
                        "- [tool_result] {} — {}",
                        name,
                        if success { "success" } else { "failed" }
                    ));
                }
                ItemKind::AgentMessage => {
                    let text = content.get("text").and_then(|t| t.as_str()).unwrap_or("");
                    let preview = if text.len() > 200 { &text[..200] } else { text };
                    sections.push(format!("- [agent_message] {}", preview));
                }
                _ => {}
            }
        }

        sections.join("\n")
    }
}
