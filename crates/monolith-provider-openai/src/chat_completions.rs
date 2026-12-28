//! OpenAI Chat Completions API (/v1/chat/completions)

use chrono::Utc;
use monolith_protocol::model::{
    ContentPart, FinishReason, MessageRole, ModelEvent, ModelRequest,
};
use monolith_provider::sse::SseParser;
use monolith_provider::{parse_retry_after_ms, ProviderError as PErr, ProviderResult};
use reqwest::Client;
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{apply_overrides, endpoint_url, parse_request_headers};
use super::tool_wire::{self, WireFormat};

/// 非流式回退缓冲上限：仅当未解析出任何 SSE 事件时使用。
const RAW_TAIL_CAP_BYTES: usize = 512 * 1024;

/// D 建立流：HTTP 请求与状态检查在本调用内完成——失败以分类错误
/// 返回 Err，让上层重试循环真正生效（历史缺陷：先 spawn 后请求，
/// 4xx/5xx 全部绕过重试、并被压扁成 Network 事件）。
pub async fn stream(
    client: &Client,
    base_url: &str,
    request: &ModelRequest,
    api_key: &str,
    cancel: CancellationToken,
) -> ProviderResult<mpsc::Receiver<ModelEvent>> {
    let url = endpoint_url(base_url, request, "/v1/chat/completions");
    let body = build_request_body(request, true);
    let checked = tool_wire::validate(&body, WireFormat::Chat)?;
    let model_headers = request
        .extra_params
        .get("request_headers")
        .map(parse_request_headers)
        .unwrap_or_default();

    let http_request = client.post(&url);
    let http_request = if api_key.is_empty() { http_request } else { http_request.bearer_auth(api_key) };
    let response = tokio::select! {
        _ = cancel.cancelled() => return Err(PErr::Cancelled),
        response = http_request
            .header("Content-Type", "application/json")
            .headers(model_headers)
            .json(&body)
            .send() => response.map_err(|e| PErr::Network(e.to_string()))?,
    };

    let status = response.status();
    if !status.is_success() {
        let retry_after_ms = parse_retry_after_ms(response.headers());
        let text = response.text().await.unwrap_or_default();
        return Err(tool_wire::http_error(status.as_u16(), retry_after_ms, &text, &checked));
    }

    let (tx, rx) = mpsc::channel(128);
    let _ = tx
        .send(ModelEvent::Start {
            model_call_id: Uuid::now_v7(),
            started_at: Utc::now(),
        })
        .await;
    tokio::spawn(consume_stream(response, tx, cancel));
    Ok(rx)
}

/// 流内累积状态。
struct StreamState {
    input_tokens: u32,
    total_output: u32,
    pending_tools: HashMap<String, PendingToolCall>,
    /// 收到 finish_reason 后暂存；Usage 与 Finish 统一在 [DONE]/流结束时
    /// 发出（Usage 在前），既能捕获尾部 usage 分块，又保证 runtime 在
    /// break 于 Finish 前已经消费 Usage。
    finish_reason: Option<FinishReason>,
    parsed_any_event: bool,
    terminal_sent: bool,
}

async fn consume_stream(
    response: reqwest::Response,
    tx: mpsc::Sender<ModelEvent>,
    cancel: CancellationToken,
) {
    use futures_util::StreamExt;
    let mut stream = response.bytes_stream();
    let mut parser = SseParser::new();
    let mut state = StreamState {
        input_tokens: 0,
        total_output: 0,
        pending_tools: HashMap::new(),
        finish_reason: None,
        parsed_any_event: false,
        terminal_sent: false,
    };
    // 未解析出任何 SSE 事件时的非流式回退缓冲（网关可能无视 stream:true
    // 返回一整段 JSON），以及诊断摘要来源。
    let mut raw_tail = String::new();

    loop {
        let Some(chunk_result) = (tokio::select! {
            _ = cancel.cancelled() => {
                let _ = tx.send(ModelEvent::Error { error: PErr::Cancelled.to_model_error() }).await;
                return;
            }
            chunk = stream.next() => chunk,
        }) else {
            break;
        };
        match chunk_result {
            Ok(chunk) => {
                let text = String::from_utf8_lossy(&chunk);
                if raw_tail.len() < RAW_TAIL_CAP_BYTES {
                    raw_tail.push_str(&text);
                }
                for event in parser.push(&text) {
                    if handle_sse_data(&event.data, &tx, &mut state).await {
                        return;
                    }
                }
            }
            Err(e) => {
                let _ = tx
                    .send(ModelEvent::Error {
                        error: PErr::Network(e.to_string()).to_model_error(),
                    })
                    .await;
                return;
            }
        }
    }

    // 流关闭：处理未以空行终止的残留事件（部分网关缺最后的空行）
    if let Some(event) = parser.finish() {
        if handle_sse_data(&event.data, &tx, &mut state).await {
            return;
        }
    }

    if state.terminal_sent {
        return;
    }
    if state.parsed_any_event {
        // 网关未发 [DONE] 即关闭连接：按已知 finish_reason（或 Stop）收尾
        send_terminal(&tx, &mut state).await;
        return;
    }

    // 零 SSE 事件：非流式回退——尝试把整个响应体当作一次完整的
    // Chat Completion JSON 解析；仍失败则以 Parse 错误上报（携带摘要）。
    if let Ok(parsed) = serde_json::from_str::<ChatCompletionResponse>(&raw_tail) {
        let text = parsed
            .choices
            .first()
            .and_then(|c| c.message.content.clone())
            .unwrap_or_default();
        if !text.is_empty() {
            let _ = tx.send(ModelEvent::TextDelta { text }).await;
        }
        if let Some(choice) = parsed.choices.first() {
            for call in choice.message.tool_calls.iter().flatten() {
                let arguments = serde_json::from_str(&call.function.arguments)
                    .unwrap_or_else(|_| json!({"_raw_arguments": &call.function.arguments}));
                let _ = tx.send(ModelEvent::ToolCallComplete {
                    tool_call_id: call.id.clone(),
                    name: call.function.name.clone(),
                    arguments,
                }).await;
            }
        }
        let _ = tx
            .send(ModelEvent::Usage {
                input_tokens: parsed.usage.prompt_tokens,
                output_tokens: parsed.usage.completion_tokens,
                cache_read_tokens: None,
                cache_write_tokens: None,
            })
            .await;
        let _ = tx
            .send(ModelEvent::Finish {
                finish_reason: parsed
                    .choices
                    .first()
                    .map(|choice| map_finish_reason(&choice.finish_reason))
                    .unwrap_or(FinishReason::Stop),
                completed_at: Utc::now(),
            })
            .await;
        return;
    }
    let snippet: String = raw_tail.trim().chars().take(300).collect();
    let _ = tx
        .send(ModelEvent::Error {
            error: PErr::Parse(format!(
                "stream ended without any parseable SSE event; body starts with: {snippet}"
            ))
            .to_model_error(),
        })
        .await;
}

/// 处理一条 SSE data 载荷；返回 true 表示流已终结（已发终止事件）。
async fn handle_sse_data(
    data: &str,
    tx: &mpsc::Sender<ModelEvent>,
    state: &mut StreamState,
) -> bool {
    if data.trim() == "[DONE]" {
        state.parsed_any_event = true;
        send_terminal(tx, state).await;
        return true;
    }
    let Ok(chunk) = serde_json::from_str::<ChatStreamChunk>(data) else {
        return false;
    };
    state.parsed_any_event = true;

    if let Some(usage) = &chunk.usage {
        state.input_tokens = usage.prompt_tokens;
        state.total_output = usage.completion_tokens;
    }

    let Some(choices) = &chunk.choices else {
        return false;
    };
    for choice in choices {
        if let Some(delta) = &choice.delta {
            if let Some(content) = &delta.content {
                state.total_output += 1;
                let _ = tx
                    .send(ModelEvent::TextDelta {
                        text: content.clone(),
                    })
                    .await;
            }
            if let Some(reasoning) = &delta.reasoning {
                let _ = tx
                    .send(ModelEvent::ThinkingDelta {
                        text: reasoning.clone(),
                        signature: None,
                    })
                    .await;
            }
            if let Some(tool_calls) = &delta.tool_calls {
                for (index, tc) in tool_calls.iter().enumerate() {
                    // The first SSE chunk usually has an id, subsequent
                    // argument chunks only have the same index. Prefer index
                    // to avoid splitting one call into two unrelated entries.
                    let key = if let Some(index) = tc.index {
                        format!("index:{index}")
                    } else if let Some(id) = tc.id.as_ref().filter(|v| !v.is_empty()) {
                        state.pending_tools.iter()
                            .find(|(_, pending)| pending.id.as_str() == id.as_str())
                            .map(|(key, _)| key.clone())
                            .unwrap_or_else(|| id.clone())
                    } else {
                        format!("index:{index}")
                    };
                    let entry = state
                        .pending_tools
                        .entry(key.clone())
                        .or_insert_with(|| PendingToolCall {
                            id: tc
                                .id
                                .clone()
                                .filter(|v| !v.is_empty())
                                .unwrap_or_else(|| format!("call_{}", tc.index.unwrap_or(index))),
                            name: String::new(),
                            arguments: String::new(),
                        });
                    if let Some(id) = tc.id.as_ref().filter(|v| !v.is_empty()) {
                        entry.id = id.clone();
                    }
                    if let Some(function) = &tc.function {
                        if let Some(name) = &function.name {
                            // Standard deltas can split a name; also tolerate
                            // gateways sending the full cumulative name.
                            if name.starts_with(entry.name.as_str()) {
                                entry.name = name.clone();
                            } else {
                                entry.name.push_str(name);
                            }
                        }
                        if let Some(arguments) = &function.arguments {
                            entry.arguments.push_str(arguments);
                        }
                        let _ = tx
                            .send(ModelEvent::ToolCallDelta {
                                tool_call_id: entry.id.clone(),
                                name: function.name.clone(),
                                arguments_delta: function.arguments.clone(),
                            })
                            .await;
                    }
                }
            }
        }
        if let Some(reason) = &choice.finish_reason {
            let fr = match reason.as_str() {
                "stop" => FinishReason::Stop,
                "length" => FinishReason::Length,
                "tool_calls" => FinishReason::ToolCalls,
                "content_filter" => FinishReason::ContentFilter,
                _ => FinishReason::Stop,
            };
            if fr == FinishReason::ToolCalls {
                let completed = std::mem::take(&mut state.pending_tools);
                for call in completed.into_values() {
                    let arguments = serde_json::from_str(&call.arguments)
                        .unwrap_or_else(|_| json!({"_raw_arguments": call.arguments}));
                    let _ = tx
                        .send(ModelEvent::ToolCallComplete {
                            tool_call_id: call.id,
                            name: call.name,
                            arguments,
                        })
                        .await;
                }
            }
            state.finish_reason = Some(fr);
        }
    }
    false
}

/// 发出终止序列：Usage 在前、Finish 在后（runtime 消费到 Finish 即停）。
async fn send_terminal(tx: &mpsc::Sender<ModelEvent>, state: &mut StreamState) {
    if state.terminal_sent {
        return;
    }
    state.terminal_sent = true;
    let _ = tx
        .send(ModelEvent::Usage {
            input_tokens: state.input_tokens,
            output_tokens: state.total_output,
            cache_read_tokens: None,
            cache_write_tokens: None,
        })
        .await;
    let _ = tx
        .send(ModelEvent::Finish {
            finish_reason: state.finish_reason.unwrap_or(FinishReason::Stop),
            completed_at: Utc::now(),
        })
        .await;
}

pub async fn complete(
    client: &Client,
    base_url: &str,
    request: &ModelRequest,
    api_key: &str,
) -> ProviderResult<ModelEvent> {
    let url = endpoint_url(base_url, request, "/v1/chat/completions");
    let body = build_request_body(request, false);
    let checked = tool_wire::validate(&body, WireFormat::Chat)?;
    let model_headers = request
        .extra_params
        .get("request_headers")
        .map(parse_request_headers)
        .unwrap_or_default();

    let http_request = client.post(&url);
    let http_request = if api_key.is_empty() { http_request } else { http_request.bearer_auth(api_key) };
    let response = http_request
        .header("Content-Type", "application/json")
        .headers(model_headers)
        .json(&body)
        .send()
        .await
        .map_err(|e| PErr::Network(e.to_string()))?;

    let status = response.status();
    if !status.is_success() {
        let retry_after_ms = parse_retry_after_ms(response.headers());
        let text = response.text().await.unwrap_or_default();
        return Err(tool_wire::http_error(status.as_u16(), retry_after_ms, &text, &checked));
    }

    let result: ChatCompletionResponse = response
        .json()
        .await
        .map_err(|e| PErr::Parse(e.to_string()))?;

    let text = result
        .choices
        .first()
        .and_then(|c| c.message.content.clone())
        .unwrap_or_default();

    let usage = result.usage;
    let finish_reason = result
        .choices
        .first()
        .map(|choice| map_finish_reason(&choice.finish_reason))
        .unwrap_or(FinishReason::Stop);

    Ok(ModelEvent::Completed {
        text,
        finish_reason,
        input_tokens: Some(usage.prompt_tokens),
        output_tokens: Some(usage.completion_tokens),
        completed_at: Utc::now(),
    })
}

fn map_finish_reason(reason: &str) -> FinishReason {
    match reason {
        "length" => FinishReason::Length,
        "tool_calls" | "function_call" => FinishReason::ToolCalls,
        "content_filter" => FinishReason::ContentFilter,
        "stop" | "" => FinishReason::Stop,
        _ => FinishReason::Error,
    }
}

// ── 请求构建 ───────────────────────────────────────

/// B 消息角色映射（OpenAI Chat Completions 协议约束）：
/// - assistant 的 ToolCall 部分序列化为 `tool_calls` 数组
///   （function.arguments 是 JSON 字符串），不得混入 content 文本；
/// - Tool 角色的每个 ToolResult 生成一条独立 `role:"tool"` 消息并
///   携带 `tool_call_id`（缺失时官方端点与兼容网关直接 400）。
fn build_request_body(request: &ModelRequest, stream: bool) -> serde_json::Value {
    let mut messages: Vec<serde_json::Value> = Vec::with_capacity(request.messages.len());
    for msg in &request.messages {
        match msg.role {
            MessageRole::Tool => {
                for part in &msg.parts {
                    if let ContentPart::ToolResult {
                        tool_call_id,
                        content,
                        ..
                    } = part
                    {
                        messages.push(json!({
                            "role": "tool",
                            "tool_call_id": tool_call_id,
                            "content": content,
                        }));
                    }
                }
            }
            MessageRole::Assistant => {
                let tool_calls: Vec<serde_json::Value> = msg
                    .parts
                    .iter()
                    .filter_map(|part| match part {
                        ContentPart::ToolCall {
                            id,
                            name,
                            arguments,
                        } => Some(json!({
                            "id": id,
                            "type": "function",
                            "function": {
                                "name": name,
                                "arguments": serde_json::to_string(arguments)
                                    .unwrap_or_else(|_| "{}".to_string()),
                            }
                        })),
                        _ => None,
                    })
                    .collect();
                let text: String = msg
                    .parts
                    .iter()
                    .filter(|part| !matches!(part, ContentPart::ToolCall { .. }))
                    .map(text_content_part)
                    .collect::<Vec<_>>()
                    .join("");
                let mut message = json!({"role": "assistant"});
                message["content"] = if text.is_empty() && !tool_calls.is_empty() {
                    serde_json::Value::Null
                } else {
                    serde_json::Value::String(text)
                };
                if !tool_calls.is_empty() {
                    message["tool_calls"] = serde_json::Value::Array(tool_calls);
                }
                messages.push(message);
            }
            MessageRole::User => {
                let has_media = msg.parts.iter().any(|part| {
                    matches!(
                        part,
                        ContentPart::ImageUrl { .. }
                            | ContentPart::ImageBase64 { .. }
                            | ContentPart::AudioUrl { .. }
                            | ContentPart::AudioBase64 { .. }
                    )
                });
                let content = if has_media {
                    serde_json::Value::Array(msg.parts.iter().map(chat_content_part).collect())
                } else {
                    serde_json::Value::String(
                        msg.parts
                            .iter()
                            .map(text_content_part)
                            .collect::<Vec<_>>()
                            .join(""),
                    )
                };
                messages.push(json!({"role": "user", "content": content}));
            }
        }
    }

    let mut body = json!({
        "model": request.model_key,
        "messages": messages,
        "stream": stream,
    });

    // max_tokens 只发送有效正数；0 视为未配置（部分网关对 0 直接 400）
    if let Some(max) = request.max_output_tokens.filter(|value| *value > 0) {
        body["max_tokens"] = json!(max);
    }
    if let Some(temp) = request.temperature {
        body["temperature"] = json!(temp);
    }

    if let Some(reasoning) = &request.reasoning_effort {
        body["reasoning_effort"] = json!(reasoning);
    }

    if !request.tools.is_empty() {
        body["tools"] = json!(request
            .tools
            .iter()
            .map(|t| json!({
                "type": "function",
                "function": {
                    "name": t.name,
                    "description": t.description,
                    "parameters": t.parameters,
                }
            }))
            .collect::<Vec<_>>());
    }

    if let Some(system) = &request.system_prompt {
        let mut messages_with_system = vec![json!({"role": "system", "content": system})];
        if let Some(arr) = body.get("messages").and_then(|m| m.as_array()) {
            messages_with_system.extend(arr.clone());
        }
        body["messages"] = json!(messages_with_system);
    }

    apply_overrides(&mut body, request);

    body
}

fn text_content_part(part: &ContentPart) -> String {
    match part {
        ContentPart::Text { text } => text.clone(),
        ContentPart::ToolCall {
            name, arguments, ..
        } => format!("{}({})", name, arguments),
        ContentPart::ToolResult { content, .. } => content.clone(),
        ContentPart::ArtifactRef { artifact_id, .. } => format!("[artifact:{}]", artifact_id),
        _ => String::new(),
    }
}

fn chat_content_part(part: &ContentPart) -> serde_json::Value {
    match part {
        ContentPart::Text { text } => json!({"type": "text", "text": text}),
        ContentPart::ImageUrl { url, detail } => json!({
            "type": "image_url",
            "image_url": {"url": url, "detail": detail},
        }),
        ContentPart::ImageBase64 { mime_type, data } => json!({
            "type": "image_url",
            "image_url": {"url": format!("data:{};base64,{}", mime_type, data)},
        }),
        ContentPart::AudioUrl { url, mime_type } => json!({
            "type": "input_audio",
            "input_audio": {"data": url, "format": audio_format(mime_type.as_deref())},
        }),
        ContentPart::AudioBase64 { mime_type, data } => json!({
            "type": "input_audio",
            "input_audio": {"data": data, "format": audio_format(Some(mime_type))},
        }),
        ContentPart::ToolCall {
            id,
            name,
            arguments,
        } => json!({
            "type": "text", "text": format!("tool_call {} {} {}", id, name, arguments)
        }),
        ContentPart::ToolResult { content, .. } => json!({"type": "text", "text": content}),
        // OpenAI Chat Completions 不支持回传 reasoning 内容；空块保持数组非空
        ContentPart::Reasoning { .. } => json!({"type": "text", "text": ""}),
        ContentPart::ArtifactRef { artifact_id, .. } => {
            json!({"type": "text", "text": format!("[artifact:{}]", artifact_id)})
        }
    }
}

fn audio_format(mime: Option<&str>) -> &'static str {
    match mime.unwrap_or_default() {
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/mp4" | "audio/m4a" => "mp4",
        _ => "wav",
    }
}

// HTTP 状态分类统一走 monolith_provider::map_http_error（两协议同源）。

// ── 响应类型 ───────────────────────────────────────

#[derive(Debug, Deserialize)]
struct ChatStreamChunk {
    choices: Option<Vec<StreamChoice>>,
    usage: Option<StreamUsage>,
}

#[derive(Debug, Deserialize)]
struct StreamChoice {
    delta: Option<Delta>,
    finish_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Delta {
    content: Option<String>,
    reasoning: Option<String>,
    tool_calls: Option<Vec<ToolCallDelta>>,
}

#[derive(Debug, Deserialize)]
struct ToolCallDelta {
    id: Option<String>,
    index: Option<usize>,
    function: Option<FunctionDelta>,
}

struct PendingToolCall {
    id: String,
    name: String,
    arguments: String,
}

#[derive(Debug, Deserialize)]
struct FunctionDelta {
    name: Option<String>,
    arguments: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct StreamUsage {
    prompt_tokens: u32,
    completion_tokens: u32,
}

#[derive(Debug, Deserialize)]
struct ChatCompletionResponse {
    choices: Vec<CompletionChoice>,
    #[serde(default)]
    usage: StreamUsage,
}

#[derive(Debug, Deserialize)]
struct CompletionChoice {
    message: CompletionMessage,
    #[serde(default)]
    finish_reason: String,
}

#[derive(Debug, Deserialize)]
struct CompletionMessage {
    content: Option<String>,
    #[serde(default)]
    tool_calls: Option<Vec<CompletionToolCall>>,
}

#[derive(Debug, Deserialize)]
struct CompletionToolCall {
    id: String,
    function: CompletionFunction,
}

#[derive(Debug, Deserialize)]
struct CompletionFunction {
    name: String,
    arguments: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_request_preserves_text_and_image_parts() {
        let request = ModelRequest {
            model_key: "vision-model".to_string(),
            messages: vec![monolith_protocol::model::ModelMessage {
                role: MessageRole::User,
                parts: vec![
                    ContentPart::Text {
                        text: "inspect".to_string(),
                    },
                    ContentPart::ImageBase64 {
                        mime_type: "image/png".to_string(),
                        data: "abc".to_string(),
                    },
                ],
            }],
            ..Default::default()
        };
        let body = build_request_body(&request, false);
        let content = &body["messages"][0]["content"];
        assert_eq!(content[0]["type"], "text");
        assert_eq!(content[1]["type"], "image_url");
        assert_eq!(content[1]["image_url"]["url"], "data:image/png;base64,abc");
    }

    #[test]
    fn request_overrides_do_not_replace_transport_fields() {
        let request = ModelRequest {
            model_key: "protected-model".to_string(),
            stream: false,
            extra_params: serde_json::json!({
                "request_overrides": {
                    "temperature": 0.2,
                    "messages": [{"role": "system", "content": "bad"}],
                    "model": "attacker-model",
                    "stream": true
                }
            }),
            ..Default::default()
        };
        let body = build_request_body(&request, false);
        assert_eq!(body["temperature"], 0.2);
        assert!(body["messages"].is_array());
        assert_eq!(body["model"], "protected-model");
        assert_eq!(body["stream"], false);
    }

    #[test]
    fn media_part_order_is_stable_for_mixed_image_and_audio_input() {
        let request = ModelRequest {
            model_key: "mixed-model".to_string(),
            messages: vec![monolith_protocol::model::ModelMessage {
                role: MessageRole::User,
                parts: vec![
                    ContentPart::Text {
                        text: "before".to_string(),
                    },
                    ContentPart::ImageBase64 {
                        mime_type: "image/png".to_string(),
                        data: "img".to_string(),
                    },
                    ContentPart::AudioBase64 {
                        mime_type: "audio/mpeg".to_string(),
                        data: "aud".to_string(),
                    },
                    ContentPart::Text {
                        text: "after".to_string(),
                    },
                ],
            }],
            ..Default::default()
        };
        let content = &build_request_body(&request, false)["messages"][0]["content"];
        assert_eq!(content.as_array().unwrap().len(), 4);
        assert_eq!(content[0]["text"], "before");
        assert_eq!(content[1]["image_url"]["url"], "data:image/png;base64,img");
        assert_eq!(content[2]["input_audio"]["format"], "mp3");
        assert_eq!(content[3]["text"], "after");
    }

    #[test]
    fn maps_non_stream_finish_reasons() {
        assert_eq!(map_finish_reason("length"), FinishReason::Length);
        assert_eq!(map_finish_reason("tool_calls"), FinishReason::ToolCalls);
        assert_eq!(map_finish_reason("stop"), FinishReason::Stop);
    }

    /// B 工具调用历史的角色映射：assistant 的 ToolCall 必须序列化为
    /// `tool_calls` 数组（function.arguments 为 JSON 字符串），tool 角色
    /// 消息必须携带 `tool_call_id`——缺失时 OpenAI 兼容网关直接 400，
    /// 任何带工具的第二轮请求必失败。
    #[test]
    fn tool_history_serializes_tool_calls_array_and_tool_call_id() {
        let request = ModelRequest {
            model_key: "tool-model".to_string(),
            messages: vec![
                monolith_protocol::model::ModelMessage {
                    role: MessageRole::User,
                    parts: vec![ContentPart::Text {
                        text: "read the file".to_string(),
                    }],
                },
                monolith_protocol::model::ModelMessage {
                    role: MessageRole::Assistant,
                    parts: vec![
                        ContentPart::Text {
                            text: "let me read it".to_string(),
                        },
                        ContentPart::ToolCall {
                            id: "call_1".to_string(),
                            name: "file.read".to_string(),
                            arguments: json!({"path": "a.txt"}),
                        },
                    ],
                },
                monolith_protocol::model::ModelMessage {
                    role: MessageRole::Tool,
                    parts: vec![ContentPart::ToolResult {
                        tool_call_id: "call_1".to_string(),
                        content: "file contents".to_string(),
                        is_error: false,
                    }],
                },
            ],
            ..Default::default()
        };
        let names = super::super::ToolNames::new(&request);
        let body = build_request_body(&names.encode(&request), false);
        let messages = body["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 3);

        let assistant = &messages[1];
        assert_eq!(assistant["role"], "assistant");
        assert_eq!(assistant["content"], "let me read it");
        assert_eq!(assistant["tool_calls"][0]["id"], "call_1");
        assert_eq!(assistant["tool_calls"][0]["type"], "function");
        assert_eq!(assistant["tool_calls"][0]["function"]["name"], "file_read");
        // arguments 必须是 JSON 字符串而非对象
        let arguments = assistant["tool_calls"][0]["function"]["arguments"]
            .as_str()
            .expect("arguments must be a JSON string");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(arguments).unwrap(),
            json!({"path": "a.txt"})
        );
        // content 里不得重复渲染 tool_call 文本
        assert!(!assistant["content"].as_str().unwrap().contains("tool_call"));

        let tool = &messages[2];
        assert_eq!(tool["role"], "tool");
        assert_eq!(tool["tool_call_id"], "call_1");
        assert_eq!(tool["content"], "file contents");
    }

    /// B assistant 消息只有工具调用（无正文）时 content 必须为 null，
    /// 不能是空字符串数组之类的非法形态。
    #[test]
    fn tool_only_assistant_message_has_null_content() {
        let request = ModelRequest {
            model_key: "tool-model".to_string(),
            messages: vec![monolith_protocol::model::ModelMessage {
                role: MessageRole::Assistant,
                parts: vec![ContentPart::ToolCall {
                    id: "call_9".to_string(),
                    name: "shell.exec".to_string(),
                    arguments: json!({"cmd": "ls"}),
                }],
            }],
            ..Default::default()
        };
        let body = build_request_body(&request, false);
        let assistant = &body["messages"][0];
        assert!(assistant["content"].is_null());
        assert_eq!(assistant["tool_calls"][0]["id"], "call_9");
    }
}
