//! OpenAI Responses API adapter。

use super::{apply_overrides, endpoint_url, parse_request_headers};
use super::tool_wire::{self, WireFormat};
use chrono::Utc;
use futures_util::StreamExt;
use monolith_protocol::model::{
    ContentPart, FinishReason, MessageRole, ModelEvent, ModelRequest,
};
use monolith_provider::sse::SseParser;
use monolith_provider::{parse_retry_after_ms, ProviderError as PErr, ProviderResult};
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashMap;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub async fn stream(
    client: &Client,
    base_url: &str,
    request: &ModelRequest,
    api_key: &str,
    cancel: CancellationToken,
) -> ProviderResult<mpsc::Receiver<ModelEvent>> {
    let url = endpoint_url(base_url, request, "/v1/responses");
    let body = build_request_body(request, true);
    let checked = tool_wire::validate(&body, WireFormat::Responses)?;
    let model_headers = request
        .extra_params
        .get("request_headers")
        .map(parse_request_headers)
        .unwrap_or_default();
    let response = tokio::select! {
        _ = cancel.cancelled() => return Err(PErr::Cancelled),
        response = client
            .post(url)
            .header("Authorization", format!("Bearer {}", api_key))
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
    let model_call_id = Uuid::now_v7();
    let _ = tx
        .send(ModelEvent::Start {
            model_call_id,
            started_at: Utc::now(),
        })
        .await;

    tokio::spawn(async move {
        let mut bytes = response.bytes_stream();
        let mut parser = SseParser::new();
        let mut tool_calls: HashMap<String, PendingToolCall> = HashMap::new();
        let mut completed = false;
        let mut parsed_any_event = false;
        let mut raw_tail = String::new();

        'outer: loop {
            let Some(chunk) = (tokio::select! {
                _ = cancel.cancelled() => {
                    let _ = tx
                        .send(ModelEvent::Error { error: PErr::Cancelled.to_model_error() })
                        .await;
                    return;
                }
                chunk = bytes.next() => chunk,
            }) else {
                break 'outer;
            };
            // mid-stream 断流按 Error 上报（与 chat_completions 一致），
            // 不能 break 后走 parsed_any_event 分支伪装成正常 Finish。
            let chunk = match chunk {
                Ok(chunk) => chunk,
                Err(e) => {
                    let _ = tx
                        .send(ModelEvent::Error {
                            error: PErr::Network(e.to_string()).to_model_error(),
                        })
                        .await;
                    return;
                }
            };
            let text = String::from_utf8_lossy(&chunk);
            if raw_tail.len() < 512 * 1024 {
                raw_tail.push_str(&text);
            }
            for sse_event in parser.push(&text) {
                let data = sse_event.data.as_str();
                if data.is_empty() || data.trim() == "[DONE]" {
                    continue;
                }
                let Ok(value) = serde_json::from_str::<Value>(data) else {
                    continue;
                };
                parsed_any_event = true;
                let kind = value.get("type").and_then(Value::as_str).unwrap_or("");
                match kind {
                    "response.output_text.delta" => {
                        if let Some(delta) = value.get("delta").and_then(Value::as_str) {
                            let _ = tx
                                .send(ModelEvent::TextDelta {
                                    text: delta.to_string(),
                                })
                                .await;
                        }
                    }
                    "response.reasoning_summary_text.delta" => {
                        if let Some(delta) = value.get("delta").and_then(Value::as_str) {
                            let _ = tx
                                .send(ModelEvent::ThinkingDelta {
                                    text: delta.to_string(),
                                    signature: None,
                                })
                                .await;
                        }
                    }
                    "response.function_call_arguments.delta" => {
                        let id = value
                            .get("item_id")
                            .and_then(Value::as_str)
                            .unwrap_or("response_tool")
                            .to_string();
                        let call =
                            tool_calls
                                .entry(id.clone())
                                .or_insert_with(|| PendingToolCall {
                                    id: id.clone(),
                                    name: value
                                        .get("name")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_string(),
                                    arguments: String::new(),
                                });
                        call.arguments
                            .push_str(value.get("delta").and_then(Value::as_str).unwrap_or(""));
                        let _ = tx
                            .send(ModelEvent::ToolCallDelta {
                                tool_call_id: call.id.clone(),
                                name: (!call.name.is_empty()).then(|| call.name.clone()),
                                arguments_delta: value
                                    .get("delta")
                                    .and_then(Value::as_str)
                                    .map(str::to_string),
                            })
                            .await;
                    }
                    "response.function_call_arguments.done" => {
                        let id = value
                            .get("item_id")
                            .and_then(Value::as_str)
                            .unwrap_or("response_tool")
                            .to_string();
                        let call =
                            tool_calls
                                .entry(id.clone())
                                .or_insert_with(|| PendingToolCall {
                                    id: id.clone(),
                                    name: value
                                        .get("name")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_string(),
                                    arguments: String::new(),
                                });
                        if let Some(arguments) = value.get("arguments").and_then(Value::as_str) {
                            call.arguments = arguments.to_string();
                        }
                        let call = tool_calls.remove(&id).unwrap_or_else(|| PendingToolCall {
                            id,
                            name: String::new(),
                            arguments: String::new(),
                        });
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
                    "response.completed" => {
                        completed = true;
                        if let Some(usage) = value.get("response").and_then(|v| v.get("usage")) {
                            let _ = tx
                                .send(ModelEvent::Usage {
                                    input_tokens: usage
                                        .get("input_tokens")
                                        .and_then(Value::as_u64)
                                        .unwrap_or(0)
                                        as u32,
                                    output_tokens: usage
                                        .get("output_tokens")
                                        .and_then(Value::as_u64)
                                        .unwrap_or(0)
                                        as u32,
                                    cache_read_tokens: None,
                                    cache_write_tokens: None,
                                })
                                .await;
                        }
                        let _ = tx
                            .send(ModelEvent::Finish {
                                finish_reason: FinishReason::Stop,
                                completed_at: Utc::now(),
                            })
                            .await;
                    }
                    "error" | "response.failed" => {
                        let message = value
                            .get("error")
                            .and_then(|v| v.get("message"))
                            .and_then(Value::as_str)
                            .unwrap_or("Responses request failed");
                        let _ = tx
                            .send(ModelEvent::Error {
                                error: PErr::Server {
                                    status: 500,
                                    message: message.to_string(),
                                }
                                .to_model_error(),
                            })
                            .await;
                    }
                    _ => {}
                }
            }
        }
        // 残留缓冲（网关缺最后空行）
        if let Some(sse_event) = parser.finish() {
            if let Ok(value) = serde_json::from_str::<Value>(&sse_event.data) {
                parsed_any_event = true;
                if value.get("type").and_then(Value::as_str) == Some("response.completed") {
                    completed = true;
                    let _ = tx
                        .send(ModelEvent::Finish {
                            finish_reason: FinishReason::Stop,
                            completed_at: Utc::now(),
                        })
                        .await;
                }
            }
        }
        if completed {
            return;
        }
        if parsed_any_event {
            let _ = tx
                .send(ModelEvent::Finish {
                    finish_reason: FinishReason::Stop,
                    completed_at: Utc::now(),
                })
                .await;
            return;
        }
        // 零 SSE 事件：非流式回退（网关可能无视 stream:true 返回整段 JSON）
        if let Ok(payload) = serde_json::from_str::<Value>(&raw_tail) {
            let text = response_text(&payload);
            if !text.is_empty() {
                let _ = tx.send(ModelEvent::TextDelta { text }).await;
                if let Some(usage) = payload.get("usage") {
                    let _ = tx
                        .send(ModelEvent::Usage {
                            input_tokens: usage
                                .get("input_tokens")
                                .and_then(Value::as_u64)
                                .unwrap_or(0) as u32,
                            output_tokens: usage
                                .get("output_tokens")
                                .and_then(Value::as_u64)
                                .unwrap_or(0) as u32,
                            cache_read_tokens: None,
                            cache_write_tokens: None,
                        })
                        .await;
                }
                let _ = tx
                    .send(ModelEvent::Finish {
                        finish_reason: response_finish_reason(&payload),
                        completed_at: Utc::now(),
                    })
                    .await;
                return;
            }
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
    });

    Ok(rx)
}

pub async fn complete(
    client: &Client,
    base_url: &str,
    request: &ModelRequest,
    api_key: &str,
) -> ProviderResult<ModelEvent> {
    let url = endpoint_url(base_url, request, "/v1/responses");
    let mut req = request.clone();
    req.stream = false;
    let body = build_request_body(&req, false);
    let checked = tool_wire::validate(&body, WireFormat::Responses)?;
    let model_headers = req
        .extra_params
        .get("request_headers")
        .map(parse_request_headers)
        .unwrap_or_default();
    let response = client
        .post(url)
        .header("Authorization", format!("Bearer {}", api_key))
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
    let payload: Value = response
        .json()
        .await
        .map_err(|e| PErr::Parse(e.to_string()))?;
    let usage = payload.get("usage");
    Ok(ModelEvent::Completed {
        text: response_text(&payload),
        finish_reason: response_finish_reason(&payload),
        input_tokens: usage
            .and_then(|value| value.get("input_tokens"))
            .and_then(Value::as_u64)
            .map(|value| value as u32),
        output_tokens: usage
            .and_then(|value| value.get("output_tokens"))
            .and_then(Value::as_u64)
            .map(|value| value as u32),
        completed_at: Utc::now(),
    })
}

fn response_text(payload: &Value) -> String {
    if let Some(text) = payload.get("output_text").and_then(Value::as_str) {
        return text.to_string();
    }
    payload
        .get("output")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| item.get("content").and_then(Value::as_array))
        .flatten()
        .filter_map(|part| part.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("")
}

fn response_finish_reason(payload: &Value) -> FinishReason {
    match payload.get("status").and_then(Value::as_str) {
        Some("incomplete") => FinishReason::Length,
        Some("failed") => FinishReason::Error,
        _ => FinishReason::Stop,
    }
}

/// B Responses 输入协议：
/// - user 消息内容用 input_* 类型；assistant 历史正文必须用 output_text；
/// - 工具调用/结果不是消息角色，而是顶层 `function_call` /
///   `function_call_output` items（arguments 为 JSON 字符串）；
///   role:"tool" 会被官方端点拒绝。
fn build_request_body(request: &ModelRequest, stream: bool) -> Value {
    let mut input: Vec<Value> = Vec::with_capacity(request.messages.len());
    for message in &request.messages {
        match message.role {
            MessageRole::Tool => {
                for part in &message.parts {
                    if let ContentPart::ToolResult {
                        tool_call_id,
                        content,
                        ..
                    } = part
                    {
                        input.push(json!({
                            "type": "function_call_output",
                            "call_id": tool_call_id,
                            "output": content,
                        }));
                    }
                }
            }
            MessageRole::Assistant => {
                let content: Vec<Value> = message
                    .parts
                    .iter()
                    .filter(|part| !matches!(part, ContentPart::ToolCall { .. }))
                    .map(assistant_content_part)
                    .collect();
                if !content.is_empty() {
                    input.push(json!({"role": "assistant", "content": content}));
                }
                for part in &message.parts {
                    if let ContentPart::ToolCall {
                        id,
                        name,
                        arguments,
                    } = part
                    {
                        input.push(json!({
                            "type": "function_call",
                            "call_id": id,
                            "name": name,
                            "arguments": serde_json::to_string(arguments)
                                .unwrap_or_else(|_| "{}".to_string()),
                        }));
                    }
                }
            }
            MessageRole::User => {
                input.push(json!({
                    "role": "user",
                    "content": message.parts.iter().map(response_content_part).collect::<Vec<_>>(),
                }));
            }
        }
    }
    let mut body = json!({
        "model": request.model_key,
        "input": input,
        "stream": stream,
    });
    if let Some(system) = &request.system_prompt {
        body["instructions"] = json!(system);
    }
    // 只发送有效正数；0 视为未配置
    if let Some(max) = request.max_output_tokens.filter(|value| *value > 0) {
        body["max_output_tokens"] = json!(max);
    }
    if let Some(reasoning) = &request.reasoning_effort {
        body["reasoning"] = json!({"effort": reasoning});
    }
    if !request.tools.is_empty() {
        body["tools"] = json!(request.tools.iter().map(|tool| json!({
            "type": "function", "name": tool.name, "description": tool.description, "parameters": tool.parameters,
        })).collect::<Vec<_>>());
    }
    apply_overrides(&mut body, request);
    body
}

fn response_content_part(part: &ContentPart) -> Value {
    match part {
        ContentPart::Text { text } => json!({"type": "input_text", "text": text}),
        ContentPart::ImageUrl { url, .. } => json!({"type": "input_image", "image_url": url}),
        ContentPart::ImageBase64 { mime_type, data } => {
            json!({"type": "input_image", "image_url": format!("data:{};base64,{}", mime_type, data)})
        }
        ContentPart::AudioUrl { url, .. } => json!({"type": "input_audio", "audio_url": url}),
        ContentPart::AudioBase64 { mime_type, data } => {
            json!({"type": "input_audio", "audio_url": format!("data:{};base64,{}", mime_type, data)})
        }
        ContentPart::ToolCall {
            id,
            name,
            arguments,
        } => {
            json!({"type": "input_text", "text": format!("tool_call {} {} {}", id, name, arguments)})
        }
        ContentPart::ToolResult { content, .. } => json!({"type": "input_text", "text": content}),
        // OpenAI Responses 不支持回传 reasoning 内容；空块保持数组非空
        ContentPart::Reasoning { .. } => json!({"type": "input_text", "text": ""}),
        ContentPart::ArtifactRef { artifact_id, .. } => {
            json!({"type": "input_text", "text": format!("[artifact:{}]", artifact_id)})
        }
    }
}

/// assistant 历史消息的内容块：正文必须是 output_text（协议要求）。
fn assistant_content_part(part: &ContentPart) -> Value {
    match part {
        ContentPart::Text { text } => json!({"type": "output_text", "text": text}),
        ContentPart::ToolResult { content, .. } => json!({"type": "output_text", "text": content}),
        // Responses 不回传 reasoning 内容
        ContentPart::Reasoning { .. } => json!({"type": "output_text", "text": ""}),
        ContentPart::ArtifactRef { artifact_id, .. } => {
            json!({"type": "output_text", "text": format!("[artifact:{}]", artifact_id)})
        }
        // 图片/音频不会出现在 assistant 历史里；兜底转文字占位
        other => json!({"type": "output_text", "text": format!("{other:?}")}),
    }
}

// HTTP 状态分类统一走 monolith_provider::map_http_error（两协议同源）。

struct PendingToolCall {
    id: String,
    name: String,
    arguments: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_responses_output_text_and_usage_shape() {
        let payload = json!({
            "status": "completed",
            "output": [{
                "type": "message",
                "content": [
                    {"type": "output_text", "text": "hello "},
                    {"type": "output_text", "text": "world"}
                ]
            }],
            "usage": {"input_tokens": 3, "output_tokens": 2}
        });
        assert_eq!(response_text(&payload), "hello world");
        assert_eq!(response_finish_reason(&payload), FinishReason::Stop);
    }

    #[test]
    fn responses_body_uses_input_content_and_preserves_media_order() {
        let request = ModelRequest {
            model_key: "responses-vision".to_string(),
            messages: vec![monolith_protocol::model::ModelMessage {
                role: MessageRole::User,
                parts: vec![
                    ContentPart::Text {
                        text: "inspect".to_string(),
                    },
                    ContentPart::ImageBase64 {
                        mime_type: "image/jpeg".to_string(),
                        data: "abc".to_string(),
                    },
                    ContentPart::AudioBase64 {
                        mime_type: "audio/wav".to_string(),
                        data: "xyz".to_string(),
                    },
                ],
            }],
            ..Default::default()
        };
        let body = build_request_body(&request, false);
        assert!(body["input"].is_array());
        assert!(body["messages"].is_null());
        let content = &body["input"][0]["content"];
        assert_eq!(content[0]["type"], "input_text");
        assert_eq!(content[1]["type"], "input_image");
        assert_eq!(content[1]["image_url"], "data:image/jpeg;base64,abc");
        assert_eq!(content[2]["type"], "input_audio");
    }

    /// B Responses 输入协议：assistant 历史必须用 output_text（input_text
    /// 会被官方端点 400 拒绝）；工具调用/结果必须是顶层 function_call /
    /// function_call_output items，不允许 role:"tool" 消息。
    #[test]
    fn responses_history_uses_output_text_and_function_call_items() {
        let request = ModelRequest {
            model_key: "responses-tools".to_string(),
            messages: vec![
                monolith_protocol::model::ModelMessage {
                    role: MessageRole::User,
                    parts: vec![ContentPart::Text {
                        text: "run it".to_string(),
                    }],
                },
                monolith_protocol::model::ModelMessage {
                    role: MessageRole::Assistant,
                    parts: vec![
                        ContentPart::Text {
                            text: "running".to_string(),
                        },
                        ContentPart::ToolCall {
                            id: "call_2".to_string(),
                            name: "shell.exec".to_string(),
                            arguments: json!({"cmd": "ls"}),
                        },
                    ],
                },
                monolith_protocol::model::ModelMessage {
                    role: MessageRole::Tool,
                    parts: vec![ContentPart::ToolResult {
                        tool_call_id: "call_2".to_string(),
                        content: "ok".to_string(),
                        is_error: false,
                    }],
                },
            ],
            ..Default::default()
        };
        let names = super::super::ToolNames::new(&request);
        let body = build_request_body(&names.encode(&request), false);
        let input = body["input"].as_array().unwrap();

        // user 消息仍是 input_text
        assert_eq!(input[0]["role"], "user");
        assert_eq!(input[0]["content"][0]["type"], "input_text");

        // assistant 正文用 output_text
        assert_eq!(input[1]["role"], "assistant");
        assert_eq!(input[1]["content"][0]["type"], "output_text");
        assert_eq!(input[1]["content"][0]["text"], "running");

        // 工具调用是顶层 function_call item（arguments 为 JSON 字符串）
        let call = &input[2];
        assert_eq!(call["type"], "function_call");
        assert_eq!(call["call_id"], "call_2");
        assert_eq!(call["name"], "shell_exec");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(call["arguments"].as_str().unwrap())
                .unwrap(),
            json!({"cmd": "ls"})
        );

        // 工具结果是顶层 function_call_output item，不存在 role:"tool"
        let output = &input[3];
        assert_eq!(output["type"], "function_call_output");
        assert_eq!(output["call_id"], "call_2");
        assert_eq!(output["output"], "ok");
        assert!(input.iter().all(|item| item["role"] != "tool"));
    }

    #[test]
    fn responses_overrides_cannot_change_transport_shape() {
        let request = ModelRequest {
            model_key: "protected-responses-model".to_string(),
            stream: false,
            extra_params: serde_json::json!({
                "request_overrides": {
                    "model": "wrong",
                    "input": [],
                    "stream": true,
                    "temperature": 0.3
                }
            }),
            ..Default::default()
        };
        let body = build_request_body(&request, false);
        assert_eq!(body["model"], "protected-responses-model");
        assert!(body["input"].is_array());
        assert_eq!(body["stream"], false);
        assert_eq!(body["temperature"], 0.3);
    }
}
