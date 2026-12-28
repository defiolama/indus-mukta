//! Anthropic-compatible Provider Adapter
//!
//! 支持 /v1/messages 流式 API

use async_trait::async_trait;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use chrono::Utc;
use futures_util::StreamExt;
use monolith_protocol::model::{ContentPart, FinishReason, MessageRole, ModelEvent, ModelRequest};
use monolith_provider::sse::SseParser;
use monolith_provider::{
    map_http_error, parse_retry_after_ms, ProviderAdapter, ProviderError as PErr, ProviderResult,
};
use monolith_security::{download_media, ControlledDownloadPolicy};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::Client;
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub struct AnthropicAdapter {
    client: Client,
    base_url: String,
    timeout: Duration,
    max_retries: u32,
}

impl AnthropicAdapter {
    pub fn new(base_url: &str, timeout_ms: u32, max_retries: u32) -> Self {
        Self::new_with_headers(base_url, timeout_ms, max_retries, None)
    }

    pub fn new_with_headers(
        base_url: &str,
        timeout_ms: u32,
        max_retries: u32,
        default_headers_json: Option<&str>,
    ) -> Self {
        // 超时语义：连接超时 + 读空闲超时（含首 Token 等待、流内静默），
        // 不设整请求总超时——流式响应总时长由内容决定，总超时会把长回答
        // 中途截杀。建立阶段与非流式调用由上层 tokio timeout 兜底；读空闲
        // 超时加固定余量，避免与外层 timeout 竞速导致误分类。
        let timeout = Duration::from_millis(timeout_ms.max(1) as u64);
        let builder = Client::builder()
            .connect_timeout(timeout)
            .read_timeout(timeout + Duration::from_millis(250))
            .redirect(reqwest::redirect::Policy::none());
        #[cfg(test)]
        let builder = builder.no_proxy();
        let client = builder
            .default_headers(parse_default_headers(default_headers_json))
            .build()
            .expect("failed to build HTTP client");

        Self {
            client,
            base_url: base_url.trim_end_matches('/').to_string(),
            timeout: Duration::from_millis(timeout_ms as u64),
            max_retries,
        }
    }
}

fn parse_default_headers(raw: Option<&str>) -> HeaderMap {
    let mut headers = HeaderMap::new();
    let Some(raw) = raw else {
        return headers;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return headers;
    };
    let Some(object) = value.as_object() else {
        return headers;
    };
    for (name, value) in object.iter().take(32) {
        let lower = name.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "x-api-key"
                | "authorization"
                | "anthropic-version"
                | "content-type"
                | "content-length"
                | "host"
        ) {
            continue;
        }
        let Some(value) = value.as_str() else {
            continue;
        };
        let Ok(name) = HeaderName::from_bytes(lower.as_bytes()) else {
            continue;
        };
        let Ok(value) = HeaderValue::from_str(value) else {
            continue;
        };
        headers.insert(name, value);
    }
    headers
}

/// Model 级自定义请求头（来自 `extra_params["request_headers"]`）。
/// 规则与 `parse_default_headers` 一致：数量上限 32、只取字符串值、
/// 过滤认证/协议强制头，头名转小写校验。认证头与协议强制头始终由
/// 适配器在请求链上显式设置，模型头无法覆盖。
fn parse_request_headers(raw: &serde_json::Value) -> HeaderMap {
    let mut headers = HeaderMap::new();
    let Some(object) = raw.as_object() else {
        return headers;
    };
    for (name, value) in object.iter().take(32) {
        let lower = name.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "x-api-key"
                | "authorization"
                | "anthropic-version"
                | "content-type"
                | "content-length"
                | "host"
        ) {
            continue;
        }
        let Some(value) = value.as_str() else {
            continue;
        };
        let Ok(name) = HeaderName::from_bytes(lower.as_bytes()) else {
            continue;
        };
        let Ok(value) = HeaderValue::from_str(value) else {
            continue;
        };
        headers.insert(name, value);
    }
    headers
}

/// B4 双鉴权头共用的令牌整形：用户从别处粘贴的密钥可能自带 "Bearer " 前缀，
/// 先剥离（大小写不敏感；`.get(..7)` 非字符边界时返回 None，天然安全）。
fn anthropic_auth_token(api_key: &str) -> &str {
    let trimmed = api_key.trim();
    trimmed
        .get(..7)
        .filter(|prefix| prefix.eq_ignore_ascii_case("bearer "))
        .map(|_| trimmed[7..].trim())
        .unwrap_or(trimmed)
}

/// B3 从 usage JSON 读取缓存用量（`message_start` 的 `message.usage` 与
/// `message_delta` 顶层 `usage` 两处形态一致；网关附带的 OpenAI 风格
/// 字段如 prompt_tokens_details 直接忽略）。
fn read_cache_usage(
    usage: &serde_json::Value,
    cache_read: &mut Option<u32>,
    cache_write: &mut Option<u32>,
) {
    if let Some(v) = usage.get("cache_read_input_tokens").and_then(|t| t.as_u64()) {
        *cache_read = Some(v as u32);
    }
    if let Some(v) = usage
        .get("cache_creation_input_tokens")
        .and_then(|t| t.as_u64())
    {
        *cache_write = Some(v as u32);
    }
}

/// D 重试判定（两协议一致）：网络、429/408（RateLimit）、超时与可恢复 5xx。
/// 可恢复 5xx = 500/502/503/504 与 520+（网关瞬时错误，含 529 overloaded）；
/// 501/505 等实现性错误重试无意义，不重试。
fn is_retryable(error: &PErr) -> bool {
    match error {
        PErr::Network(_) | PErr::RateLimit { .. } | PErr::Timeout(_) => true,
        PErr::Server { status, .. } => matches!(*status, 500 | 502..=504) || *status >= 520,
        _ => false,
    }
}

fn retry_delay(attempt: u32) -> Duration {
    Duration::from_millis(250u64.saturating_mul(2u64.saturating_pow(attempt.min(4))))
}

/// 重试延迟：优先采纳服务端 Retry-After 提示（封顶），否则指数退避。
fn retry_delay_for(error: &PErr, attempt: u32) -> Duration {
    error
        .retry_after_hint_ms()
        .map(Duration::from_millis)
        .unwrap_or_else(|| retry_delay(attempt))
}

#[async_trait]
impl ProviderAdapter for AnthropicAdapter {
    fn protocol(&self) -> &'static str {
        "anthropic"
    }

    async fn stream(
        &self,
        request: &ModelRequest,
        api_key: &str,
        cancel: CancellationToken,
    ) -> ProviderResult<mpsc::Receiver<ModelEvent>> {
        let url = endpoint_url(&self.base_url, request, "/v1/messages");
        let body = build_request_body(&self.client, request, true).await?;
        // B4 双鉴权头：x-api-key 与 Authorization: Bearer 同发（部分中转站只认
        // Bearer），两头共用剥离前缀后的同一 token。
        let token = anthropic_auth_token(api_key);
        let model_headers = request
            .extra_params
            .get("request_headers")
            .map(parse_request_headers)
            .unwrap_or_default();

        // 只有初始 HTTP 请求会重试；2xx 建立流后不再重试，流内错误直接透传。
        // cancel 优先：取消时直接返回 Cancelled，不进入重试。
        let response = {
            let mut attempt = 0u32;
            loop {
                if cancel.is_cancelled() {
                    return Err(PErr::Cancelled);
                }
                let result = tokio::time::timeout(self.timeout, async {
                    tokio::select! {
                        _ = cancel.cancelled() => Err(PErr::Cancelled),
                        response = self
                            .client
                            .post(&url)
                            .header("x-api-key", token)
                            .header("Authorization", format!("Bearer {token}"))
                            .header("anthropic-version", "2023-06-01")
                            .header("Content-Type", "application/json")
                            .headers(model_headers.clone())
                            .json(&body)
                            .send() => response.map_err(|e| PErr::Network(e.to_string())),
                    }
                })
                .await
                .unwrap_or_else(|_| {
                    Err(PErr::Timeout(self.timeout.as_millis() as u64))
                });

                match result {
                    Ok(response) => {
                        let status = response.status();
                        if status.is_success() {
                            break response;
                        }
                        let retry_after_ms = parse_retry_after_ms(response.headers());
                        let text = response.text().await.unwrap_or_default();
                        let error = map_http_error(status.as_u16(), retry_after_ms, &text);
                        if attempt < self.max_retries && is_retryable(&error) {
                            tokio::time::sleep(retry_delay_for(&error, attempt)).await;
                        } else {
                            return Err(error);
                        }
                    }
                    Err(error) if attempt < self.max_retries && is_retryable(&error) => {
                        tokio::time::sleep(retry_delay_for(&error, attempt)).await;
                    }
                    Err(error) => return Err(error),
                }
                attempt += 1;
            }
        };

        let (tx, rx) = mpsc::channel(128);
        let model_call_id = Uuid::now_v7();

        let _ = tx
            .send(ModelEvent::Start {
                model_call_id,
                started_at: Utc::now(),
            })
            .await;

        let mut stream = response.bytes_stream();
        let mut parser = SseParser::new();
        let mut input_tokens = 0u32;
        let mut output_tokens = 0u32;
        // B3 缓存用量随 message_start / message_delta 的 usage 下发
        let mut cache_read: Option<u32> = None;
        let mut cache_write: Option<u32> = None;
        // B2 stop_reason 经 message_delta 下发，message_stop 本身不带原因，
        // 需暂存供各收尾路径统一上报
        let mut finish_reason = FinishReason::Stop;
        let mut pending_tool: Option<PendingToolCall> = None;
        // Anthropic thinking 校验签名：多数服务端经 signature_delta 在
        // thinking 块尾部下发；捕获后随一条空文本 ThinkingDelta 上抛，
        // runtime 会存入 reasoning Item 供历史回传。
        let mut thinking_signature: Option<String> = None;

        tokio::spawn(async move {
            // 终止/回退状态：message_stop 视为正常终止；零事件时尝试
            // 非流式回退（网关可能无视 stream:true 返回整段 JSON）。
            let mut finished = false;
            let mut parsed_any_event = false;
            let mut raw_tail = String::new();
            loop {
                let Some(chunk_result) = (tokio::select! {
                    _ = cancel.cancelled() => {
                        let _ = tx.send(ModelEvent::Error {
                            error: PErr::Cancelled.to_model_error(),
                        }).await;
                        return;
                    }
                    chunk = stream.next() => chunk,
                }) else {
                    break;
                };
                match chunk_result {
                    Ok(chunk) => {
                        let text = String::from_utf8_lossy(&chunk);
                        if raw_tail.len() < 512 * 1024 {
                            raw_tail.push_str(&text);
                        }

                        for sse_event in parser.push(&text) {
                            let data_str = sse_event.data;
                            if data_str.is_empty() {
                                continue;
                            }

                            let data: serde_json::Value = match serde_json::from_str(&data_str) {
                                Ok(v) => v,
                                Err(_) => continue,
                            };
                            parsed_any_event = true;

                            // 兼容缺 event: 行的网关——以 data.type 兜底
                            let event_type = sse_event
                                .event
                                .or_else(|| {
                                    data.get("type")
                                        .and_then(|t| t.as_str())
                                        .map(str::to_string)
                                })
                                .unwrap_or_default();

                            match event_type.as_str() {
                                "content_block_delta" => {
                                    if let Some(delta) = data.get("delta") {
                                        if let Some(text) =
                                            delta.get("text").and_then(|t| t.as_str())
                                        {
                                            let _ = tx
                                                .send(ModelEvent::TextDelta {
                                                    text: text.to_string(),
                                                })
                                                .await;
                                        }
                                        if let Some(thinking) =
                                            delta.get("thinking").and_then(|t| t.as_str())
                                        {
                                            let _ = tx
                                                .send(ModelEvent::ThinkingDelta {
                                                    text: thinking.to_string(),
                                                    signature: thinking_signature.take(),
                                                })
                                                .await;
                                        }
                                        // signature_delta：thinking 块尾部下发校验
                                        // 签名；以空文本增量上抛，runtime 存入
                                        // reasoning Item（历史回传必需，缺失会 400）
                                        if let Some(signature) =
                                            delta.get("signature").and_then(|s| s.as_str())
                                        {
                                            let _ = tx
                                                .send(ModelEvent::ThinkingDelta {
                                                    text: String::new(),
                                                    signature: Some(signature.to_string()),
                                                })
                                                .await;
                                        }
                                        if let Some(pj) = delta
                                            .get("partial_json")
                                            .and_then(|t| t.as_str())
                                            .or_else(|| {
                                                delta
                                                    .get("input_json_delta")
                                                    .and_then(|v| v.get("partial_json"))
                                                    .and_then(|t| t.as_str())
                                            })
                                        {
                                            let tool_call_id = pending_tool
                                                .as_ref()
                                                .map(|v| v.id.clone())
                                                .unwrap_or_default();
                                            if let Some(tool) = pending_tool.as_mut() {
                                                tool.arguments.push_str(pj);
                                            }
                                            // Tool call 增量
                                            let _ = tx
                                                .send(ModelEvent::ToolCallDelta {
                                                    tool_call_id,
                                                    name: pending_tool
                                                        .as_ref()
                                                        .map(|v| v.name.clone()),
                                                    arguments_delta: Some(pj.to_string()),
                                                })
                                                .await;
                                        }
                                    }
                                }
                                "content_block_start" => {
                                    if let Some(block) = data.get("content_block") {
                                        match block.get("type").and_then(|t| t.as_str()) {
                                            Some("tool_use") => {
                                                let name = block
                                                    .get("name")
                                                    .and_then(|n| n.as_str())
                                                    .unwrap_or("");
                                                let id = block
                                                    .get("id")
                                                    .and_then(|i| i.as_str())
                                                    .unwrap_or("");
                                                pending_tool = Some(PendingToolCall {
                                                    id: id.to_string(),
                                                    name: name.to_string(),
                                                    arguments: String::new(),
                                                });
                                                let _ = tx
                                                    .send(ModelEvent::ToolCallDelta {
                                                        tool_call_id: id.to_string(),
                                                        name: Some(name.to_string()),
                                                        arguments_delta: None,
                                                    })
                                                    .await;
                                            }
                                            Some("thinking") => {
                                                // 捕获 thinking 校验签名，供回传使用
                                                if let Some(signature) = block
                                                    .get("signature")
                                                    .and_then(|s| s.as_str())
                                                {
                                                    thinking_signature =
                                                        Some(signature.to_string());
                                                }
                                            }
                                            _ => {}
                                        }
                                    }
                                }
                                "content_block_stop" => {
                                    if let Some(tool) = pending_tool.take() {
                                        let arguments = serde_json::from_str(&tool.arguments)
                                            .unwrap_or_else(
                                                |_| json!({"_raw_arguments": tool.arguments}),
                                            );
                                        let _ = tx
                                            .send(ModelEvent::ToolCallComplete {
                                                tool_call_id: tool.id,
                                                name: tool.name,
                                                arguments,
                                            })
                                            .await;
                                    }
                                }
                                "message_delta" => {
                                    if let Some(usage) = data.get("usage") {
                                        if let Some(ot) =
                                            usage.get("output_tokens").and_then(|t| t.as_u64())
                                        {
                                            output_tokens = ot as u32;
                                        }
                                        read_cache_usage(usage, &mut cache_read, &mut cache_write);
                                    }
                                    if let Some(reason) = data
                                        .get("delta")
                                        .and_then(|d| d.get("stop_reason"))
                                        .and_then(|v| v.as_str())
                                    {
                                        finish_reason = match reason {
                                            "max_tokens" => FinishReason::Length,
                                            "tool_use" => FinishReason::ToolCalls,
                                            // end_turn / stop_sequence / 其他
                                            _ => FinishReason::Stop,
                                        };
                                    }
                                }
                                "message_start" => {
                                    if let Some(message) = data.get("message") {
                                        if let Some(usage) = message.get("usage") {
                                            if let Some(it) =
                                                usage.get("input_tokens").and_then(|t| t.as_u64())
                                            {
                                                input_tokens = it as u32;
                                            }
                                            read_cache_usage(
                                                usage,
                                                &mut cache_read,
                                                &mut cache_write,
                                            );
                                        }
                                    }
                                }
                                "message_stop" => {
                                    finished = true;
                                    let _ = tx
                                        .send(ModelEvent::Usage {
                                            input_tokens,
                                            output_tokens,
                                            cache_read_tokens: cache_read,
                                            cache_write_tokens: cache_write,
                                        })
                                        .await;
                                    let _ = tx
                                        .send(ModelEvent::Finish {
                                            finish_reason,
                                            completed_at: Utc::now(),
                                        })
                                        .await;
                                }
                                "error" => {
                                    let msg = data
                                        .get("error")
                                        .and_then(|e| e.get("message"))
                                        .and_then(|m| m.as_str())
                                        .unwrap_or("unknown error");
                                    let _ = tx
                                        .send(ModelEvent::Error {
                                            error: PErr::Server {
                                                status: 500,
                                                message: msg.to_string(),
                                            }
                                            .to_model_error(),
                                        })
                                        .await;
                                }
                                _ => {}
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

            // 残留缓冲（网关缺最后空行）：常见为尾部 message_stop；
            // 被截断的增量事件按流提前结束处理
            if !finished {
                if let Some(sse_event) = parser.finish() {
                    if let Ok(data) = serde_json::from_str::<serde_json::Value>(&sse_event.data) {
                        parsed_any_event = true;
                        let event_type = sse_event
                            .event
                            .or_else(|| {
                                data.get("type")
                                    .and_then(|t| t.as_str())
                                    .map(str::to_string)
                            })
                            .unwrap_or_default();
                        if event_type == "message_stop" {
                            finished = true;
                            let _ = tx
                                .send(ModelEvent::Usage {
                                    input_tokens,
                                    output_tokens,
                                    cache_read_tokens: cache_read,
                                    cache_write_tokens: cache_write,
                                })
                                .await;
                            let _ = tx
                                .send(ModelEvent::Finish {
                                    finish_reason,
                                    completed_at: Utc::now(),
                                })
                                .await;
                        }
                    }
                }
            }
            if finished {
                return;
            }
            if parsed_any_event {
                // 网关未发 message_stop 即关闭连接：按已捕获的 stop_reason 收尾
                let _ = tx
                    .send(ModelEvent::Usage {
                        input_tokens,
                        output_tokens,
                        cache_read_tokens: cache_read,
                        cache_write_tokens: cache_write,
                    })
                    .await;
                let _ = tx
                    .send(ModelEvent::Finish {
                        finish_reason,
                        completed_at: Utc::now(),
                    })
                    .await;
                return;
            }
            // 零 SSE 事件：非流式回退——尝试把响应体当作完整 Messages JSON
            if let Ok(parsed) = serde_json::from_str::<AnthropicResponse>(&raw_tail) {
                let text = parsed
                    .content
                    .iter()
                    .filter_map(|block| {
                        (block.get("type").and_then(|value| value.as_str()) == Some("text"))
                            .then(|| block.get("text").and_then(|value| value.as_str()))
                            .flatten()
                    })
                    .collect::<Vec<_>>()
                    .join("");
                if !text.is_empty() {
                    let _ = tx.send(ModelEvent::TextDelta { text }).await;
                    let _ = tx
                        .send(ModelEvent::Usage {
                            input_tokens: parsed.usage.input_tokens,
                            output_tokens: parsed.usage.output_tokens,
                            cache_read_tokens: parsed.usage.cache_read_input_tokens,
                            cache_write_tokens: parsed.usage.cache_creation_input_tokens,
                        })
                        .await;
                    let _ = tx
                        .send(ModelEvent::Finish {
                            finish_reason: match parsed.stop_reason.as_deref() {
                                Some("max_tokens") => FinishReason::Length,
                                Some("tool_use") => FinishReason::ToolCalls,
                                _ => FinishReason::Stop,
                            },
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

    async fn complete(&self, request: &ModelRequest, api_key: &str) -> ProviderResult<ModelEvent> {
        let url = endpoint_url(&self.base_url, request, "/v1/messages");
        let body = build_request_body(&self.client, request, false).await?;
        // B4 双鉴权头（与 stream 一致）
        let token = anthropic_auth_token(api_key);
        let model_headers = request
            .extra_params
            .get("request_headers")
            .map(parse_request_headers)
            .unwrap_or_default();

        // complete 是整体重试：网络/限流/服务端/超时错误按退避重试。
        let response = {
            let mut attempt = 0u32;
            loop {
                let result = tokio::time::timeout(self.timeout, async {
                    self.client
                        .post(&url)
                        .header("x-api-key", token)
                        .header("Authorization", format!("Bearer {token}"))
                        .header("anthropic-version", "2023-06-01")
                        .header("Content-Type", "application/json")
                        .headers(model_headers.clone())
                        .json(&body)
                        .send()
                        .await
                        .map_err(|e| PErr::Network(e.to_string()))
                })
                .await
                .unwrap_or_else(|_| {
                    Err(PErr::Timeout(self.timeout.as_millis() as u64))
                });

                match result {
                    Ok(response) => {
                        let status = response.status();
                        if status.is_success() {
                            break response;
                        }
                        let retry_after_ms = parse_retry_after_ms(response.headers());
                        let text = response.text().await.unwrap_or_default();
                        let error = map_http_error(status.as_u16(), retry_after_ms, &text);
                        if attempt < self.max_retries && is_retryable(&error) {
                            tokio::time::sleep(retry_delay_for(&error, attempt)).await;
                        } else {
                            return Err(error);
                        }
                    }
                    Err(error) if attempt < self.max_retries && is_retryable(&error) => {
                        tokio::time::sleep(retry_delay_for(&error, attempt)).await;
                    }
                    Err(error) => return Err(error),
                }
                attempt += 1;
            }
        };

        let result: AnthropicResponse = response
            .json()
            .await
            .map_err(|e| PErr::Parse(e.to_string()))?;

        let text = result
            .content
            .iter()
            .filter_map(|block| {
                (block.get("type").and_then(|value| value.as_str()) == Some("text"))
                    .then(|| block.get("text").and_then(|value| value.as_str()))
                    .flatten()
            })
            .collect::<Vec<_>>()
            .join("");
        Ok(ModelEvent::Completed {
            text,
            finish_reason: match result.stop_reason.as_deref() {
                Some("max_tokens") => FinishReason::Length,
                Some("tool_use") => FinishReason::ToolCalls,
                _ => FinishReason::Stop,
            },
            input_tokens: Some(result.usage.input_tokens),
            output_tokens: Some(result.usage.output_tokens),
            completed_at: Utc::now(),
        })
    }
}

async fn build_request_body(
    client: &Client,
    request: &ModelRequest,
    stream: bool,
) -> ProviderResult<serde_json::Value> {
    let mut messages = Vec::with_capacity(request.messages.len());
    // Anthropic 要求：请求开启 thinking 时，历史 assistant 消息中的 thinking 块
    // 必须原样回传（含 signature）；未开启时回传会报错，应跳过。
    let thinking_enabled = matches!(
        request.reasoning_effort.as_deref(),
        Some(e) if !matches!(e, "off" | "none" | "disabled")
    );
    for msg in &request.messages {
        let mut content = Vec::with_capacity(msg.parts.len());
        for part in &msg.parts {
            if matches!(part, ContentPart::Reasoning { .. }) && !thinking_enabled {
                continue;
            }
            content.push(anthropic_content_part(client, part).await?);
        }
        // Anthropic 拒绝空 content 消息；thinking 关闭时 reasoning-only 的
        // 历史消息会被过滤成空，整条跳过（相邻同角色消息服务端会自行合并）
        if content.is_empty() {
            continue;
        }
        let role = match msg.role {
            MessageRole::User => "user",
            MessageRole::Assistant => "assistant",
            MessageRole::Tool => "user",
        };
        messages.push(json!({"role": role, "content": content}));
    }
    let mut body = json!({
        "model": request.model_key,
        "messages": messages,
        // B max_tokens 是 Messages 协议必填字段（kimi 等兼容网关同样强制）；
        // 未配置或配置为 0 时回退正数默认值，绝不发送 0/缺省。
        "max_tokens": request
            .max_output_tokens
            .filter(|value| *value > 0)
            .unwrap_or(4096),
        "stream": stream,
    });

    // Anthropic thinking/effort 结构映射，不复用 OpenAI 无意义字段：
    // B1 显式 off/none/disabled 必须发 {"type":"disabled"}——默认开思考的模型
    // （如 deepseek-v4-flash）不发字段等于关不掉；其余 effort（low/medium/high/
    // xhigh/max/自定义值）映射为 enabled + budget_tokens，并保证 max_tokens >
    // budget。None（UI「默认值」）保持不发字段，跟随服务端默认。
    if let Some(effort) = &request.reasoning_effort {
        match effort.as_str() {
            "off" | "none" | "disabled" => {
                body["thinking"] = json!({"type": "disabled"});
            }
            other => {
                let budget = match other {
                    "low" => 2048u64,
                    "medium" => 4096u64,
                    "high" => 8192u64,
                    "xhigh" => 16384u64, // B5 新档位
                    "max" => 32768u64,   // B5 新档位
                    _ => 4096u64, // "adaptive" 或自定义值
                };
                let max_tokens = body["max_tokens"].as_u64().unwrap_or(4096);
                if max_tokens <= budget {
                    body["max_tokens"] = json!(budget + 1024);
                }
                body["thinking"] = json!({"type": "enabled", "budget_tokens": budget});
            }
        }
    }

    if let Some(system) = &request.system_prompt {
        body["system"] = json!(system);
    }
    if let Some(temp) = request.temperature {
        body["temperature"] = json!(temp);
    }
    if !request.tools.is_empty() {
        body["tools"] = json!(request
            .tools
            .iter()
            .map(|t| json!({
                "name": t.name, "description": t.description, "input_schema": t.parameters,
            }))
            .collect::<Vec<_>>());
    }
    // B6 prompt 缓存断点（对齐 cursor-byok；在 request_overrides 合并前落位，
    // overrides 仍可整体覆盖）：system 转块数组、末个 tool、末条消息的最后一个
    // 可缓存块（text/tool_result/tool_use）各打一个 ephemeral 断点，总数 ≤ 3，
    // 低于官方上限 4。逃生门：extra_params.prompt_cache=false 时全部跳过
    // （极少数严格网关会对 cache_control 报 400）。
    let prompt_cache_enabled = request
        .extra_params
        .get("prompt_cache")
        .and_then(|v| v.as_bool())
        != Some(false);
    if prompt_cache_enabled {
        if let Some(system) = &request.system_prompt {
            body["system"] = json!([{
                "type": "text",
                "text": system,
                "cache_control": {"type": "ephemeral"},
            }]);
        }
        if let Some(last_tool) = body
            .get_mut("tools")
            .and_then(|tools| tools.as_array_mut())
            .and_then(|tools| tools.last_mut())
        {
            last_tool["cache_control"] = json!({"type": "ephemeral"});
        }
        if let Some(block) = body
            .get_mut("messages")
            .and_then(|messages| messages.as_array_mut())
            .and_then(|messages| messages.last_mut())
            .and_then(|message| message.get_mut("content"))
            .and_then(|content| content.as_array_mut())
            .and_then(|content| {
                content.iter_mut().rev().find(|block| {
                    matches!(
                        block.get("type").and_then(|t| t.as_str()),
                        Some("text" | "tool_result" | "tool_use")
                    )
                })
            })
        {
            block["cache_control"] = json!({"type": "ephemeral"});
        }
    }
    if let Some(overrides) = request
        .extra_params
        .get("request_overrides")
        .and_then(|v| v.as_object())
    {
        if let Some(target) = body.as_object_mut() {
            for (key, value) in overrides {
                if !matches!(key.as_str(), "model" | "messages" | "stream" | "max_tokens") {
                    target.insert(key.clone(), value.clone());
                }
            }
        }
    }
    Ok(body)
}

async fn anthropic_content_part(
    client: &Client,
    part: &ContentPart,
) -> ProviderResult<serde_json::Value> {
    Ok(match part {
        ContentPart::Text { text } => json!({"type": "text", "text": text}),
        ContentPart::ImageBase64 { mime_type, data } => json!({
            "type": "image", "source": {"type": "base64", "media_type": mime_type, "data": data}
        }),
        ContentPart::ImageUrl { url, .. } => {
            let (mime_type, data) = download_image(client, url).await?;
            json!({"type": "image", "source": {"type": "base64", "media_type": mime_type, "data": data}})
        }
        ContentPart::ToolResult {
            tool_call_id,
            content,
            is_error,
        } => json!({
            "type": "tool_result", "tool_use_id": tool_call_id, "content": content, "is_error": is_error,
        }),
        // B 工具调用历史必须回传 tool_use block；渲染成 text 会让后续
        // tool_result 找不到对应 tool_use（服务端 400）
        ContentPart::ToolCall {
            id,
            name,
            arguments,
        } => json!({
            "type": "tool_use", "id": id, "name": name, "input": arguments,
        }),
        ContentPart::Reasoning { text, signature } => {
            let mut block = json!({
                "type": "thinking",
                "thinking": text,
            });
            if let Some(signature) = signature {
                block["signature"] = json!(signature);
            }
            block
        }
        ContentPart::ArtifactRef { artifact_id, .. } => json!({
            "type": "text", "text": format!("[artifact:{}]", artifact_id),
        }),
        ContentPart::AudioUrl { .. } | ContentPart::AudioBase64 { .. } => {
            return Err(PErr::Client { status: 400, message: "Anthropic Messages does not accept audio input; route it to an audio-capable model".to_string() });
        }
    })
}

async fn download_image(_client: &Client, raw_url: &str) -> ProviderResult<(String, String)> {
    let media = download_media(raw_url, &ControlledDownloadPolicy::image())
        .await
        .map_err(|error| {
            let message = error.to_string();
            if message.contains("exceeds") {
                PErr::Client {
                    status: 413,
                    message,
                }
            } else if message.contains("HTTP") || message.contains("not allowed") {
                PErr::Client {
                    status: 400,
                    message,
                }
            } else {
                PErr::Network(message)
            }
        })?;
    Ok((media.mime_type, BASE64.encode(media.bytes)))
}

/// A Base URL + endpoint 路径拼接（与 OpenAI 适配器同一套规则，比较
/// 大小写不敏感、输出保留原始写法）：
/// 1. 绝对 URL 逃生门；2. 尾斜杠剥除、相对路径补前导斜杠；
/// 3. base 已以完整 endpoint 路径（或其操作段 `/messages`）结尾 →
///    直接使用，不再拼接——用户把 `https://…/v1/messages` 整条贴进
///    Base URL 是实测确认的最高频误配（重复拼接 → 404 NOT_FOUND）；
/// 4. base 以 `/v1` 结尾且路径以 `/v1/` 开头时去重，避免 `/v1/v1` 404。
fn endpoint_url(base_url: &str, request: &ModelRequest, default_path: &str) -> String {
    let path = request
        .extra_params
        .get("endpoint_path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or(default_path);
    if path.starts_with("http://") || path.starts_with("https://") {
        return path.to_string();
    }
    let base = base_url.trim().trim_end_matches('/');
    let path = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    };
    let base_lower = base.to_ascii_lowercase();
    let path_lower = path.to_ascii_lowercase();
    let operation_suffix = path_lower.strip_prefix("/v1").unwrap_or(&path_lower);
    if base_lower.ends_with(&path_lower)
        || (operation_suffix.len() > 1 && base_lower.ends_with(operation_suffix))
    {
        return base.to_string();
    }
    let path = if base_lower.ends_with("/v1") && path_lower.starts_with("/v1/") {
        path["/v1".len()..].to_string()
    } else {
        path
    };
    format!("{base}{path}")
}

/*
   The request construction above intentionally stays async so URL media is
   downloaded once, validated, and converted to Anthropic's base64 shape.
*/
/* old implementation removed below */
/*
    let messages: Vec<serde_json::Value> = request
        .messages
        .iter()
        .map(|msg| {
            let role = match msg.role {
                MessageRole::User => "user",
                MessageRole::Assistant => "assistant",
                MessageRole::Tool => "user",
            };

            let content: Vec<serde_json::Value> = msg
                .parts
                .iter()
                .map(|part| match part {
                    ContentPart::Text { text } => json!({"type": "text", "text": text}),
                    ContentPart::ImageBase64 { mime_type, data } => json!({
                        "type": "image",
                        "source": {"type": "base64", "media_type": mime_type, "data": data}
                    }),
                    ContentPart::ToolResult { tool_call_id, content, is_error } => json!({
                        "type": "tool_result",
                        "tool_use_id": tool_call_id,
                        "content": content,
                        "is_error": is_error,
                    }),
                    _ => json!({"type": "text", "text": ""}),
                })
                .collect();

            json!({"role": role, "content": content})
        })
        .collect();

    let mut body = json!({
        "model": request.model_key,
        "messages": messages,
        "max_tokens": request.max_output_tokens.unwrap_or(4096),
        "stream": stream,
    });

    if let Some(system) = &request.system_prompt {
        body["system"] = json!(system);
    }

    if let Some(temp) = request.temperature {
        body["temperature"] = json!(temp);
    }

    if !request.tools.is_empty() {
        body["tools"] = json!(
            request
                .tools
                .iter()
                .map(|t| json!({
                    "name": t.name,
                    "description": t.description,
                    "input_schema": t.parameters,
                }))
                .collect::<Vec<_>>()
        );
    }

    body
*/

// HTTP 状态分类统一走 monolith_provider::map_http_error（两协议同源）。

#[derive(Debug, Deserialize)]
struct AnthropicResponse {
    #[serde(default)]
    content: Vec<serde_json::Value>,
    #[serde(default)]
    stop_reason: Option<String>,
    #[serde(default)]
    usage: AnthropicUsage,
}

#[derive(Debug, Deserialize, Default)]
struct AnthropicUsage {
    #[serde(default)]
    input_tokens: u32,
    #[serde(default)]
    output_tokens: u32,
    #[serde(default)]
    cache_creation_input_tokens: Option<u32>,
    #[serde(default)]
    cache_read_input_tokens: Option<u32>,
}

struct PendingToolCall {
    id: String,
    name: String,
    arguments: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use monolith_protocol::model::{
        ContentPart, MessageRole, ModelMessage, ModelRequest, ToolDefinition,
    };
    use monolith_provider::ProviderAdapter;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn mock_response(status: u16, body: &'static str) -> String {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 8192];
            let size = socket.read(&mut request).await.unwrap();
            assert!(String::from_utf8_lossy(&request[..size]).contains("/v1/messages"));
            let response = format!(
                "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                status,
                body.len(),
                body
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        });
        format!("http://{}", address)
    }

    fn request() -> ModelRequest {
        ModelRequest {
            model_key: "anthropic-mock".to_string(),
            messages: vec![ModelMessage {
                role: MessageRole::User,
                parts: vec![ContentPart::Text {
                    text: "hello".to_string(),
                }],
            }],
            stream: false,
            ..Default::default()
        }
    }

    fn mock_lock() -> &'static tokio::sync::Mutex<()> {
        static LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
        LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
    }

    /// D 重试分类：与 OpenAI 适配器完全一致的可重试错误策略。
    #[test]
    fn retry_classification_covers_only_recoverable_errors() {
        use monolith_provider::ProviderError as E;
        assert!(is_retryable(&E::Network("connection reset".into())));
        assert!(is_retryable(&E::RateLimit {
            retry_after_ms: None,
            message: "429: slow down".into()
        }));
        assert!(is_retryable(&E::Server {
            status: 500,
            message: "oops".into()
        }));
        assert!(is_retryable(&E::Server {
            status: 529,
            message: "overloaded".into()
        }));
        // 501 Not Implemented 不可恢复，不重试
        assert!(!is_retryable(&E::Server {
            status: 501,
            message: "not implemented".into()
        }));
        assert!(is_retryable(&E::Timeout(1_000)));
        assert!(!is_retryable(&E::Auth("403 forbidden".into())));
        assert!(!is_retryable(&E::Client {
            status: 422,
            message: "invalid parameter".into()
        }));
        assert!(!is_retryable(&E::Parse("bad json".into())));
        assert!(!is_retryable(&E::Cancelled));
    }

    /// D HTTP 状态分类（共享 map_http_error，两协议同源）：
    /// 401/403 认证、408/429 可重试限流、5xx 服务端、其余 4xx 协议。
    #[test]
    fn map_error_classifies_http_statuses_consistently() {
        assert!(matches!(map_http_error(401, None, "x"), PErr::Auth(_)));
        assert!(matches!(map_http_error(403, None, "x"), PErr::Auth(_)));
        assert!(matches!(
            map_http_error(408, None, "x"),
            PErr::RateLimit { .. }
        ));
        assert!(matches!(
            map_http_error(429, None, "x"),
            PErr::RateLimit { .. }
        ));
        assert!(matches!(
            map_http_error(500, None, "x"),
            PErr::Server { status: 500, .. }
        ));
        assert!(matches!(
            map_http_error(404, None, "x"),
            PErr::Client { status: 404, .. }
        ));
    }

    /// H 合并顺序：认证/协议强制头 > Model 级 > Provider 级默认头。
    /// 通过捕获真实请求字节验证：Model 头覆盖 Provider 默认头；
    /// Model 头里的受保护头被过滤，认证头始终由适配器持有。
    #[tokio::test]
    async fn model_headers_override_provider_defaults_but_not_protected() {
        let _guard = mock_lock().lock().await;
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let (captured_tx, captured_rx) = tokio::sync::oneshot::channel::<String>();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 16384];
            let size = socket.read(&mut request).await.unwrap();
            let _ = captured_tx.send(String::from_utf8_lossy(&request[..size]).to_string());
            let body = r#"{"content":[{"type":"text","text":"ok"}],"stop_reason":"end_turn","usage":{"input_tokens":1,"output_tokens":1}}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        });

        let adapter = AnthropicAdapter::new_with_headers(
            &format!("http://{}", address),
            2_000,
            0,
            Some(r#"{"x-route":"provider-level","x-base":"provider-value"}"#),
        );
        let mut request = request();
        request.extra_params = serde_json::json!({
            "request_headers": {
                "x-route": "model-level",
                "x-api-key": "leaked-model-key",
                "Authorization": "Bearer leaked"
            }
        });
        adapter.complete(&request, "real-test-key").await.unwrap();

        let raw = captured_rx.await.unwrap().to_ascii_lowercase();
        // Model 级覆盖 Provider 级
        assert!(raw.contains("x-route: model-level"));
        assert!(!raw.contains("provider-level"));
        // 未被覆盖的 Provider 默认头仍然生效
        assert!(raw.contains("x-base: provider-value"));
        // 认证头由适配器持有，Model 头里的伪造值被过滤
        assert!(raw.contains("x-api-key: real-test-key"));
        // B4 双鉴权头：Authorization 与 x-api-key 同发且值一致
        assert!(raw.contains("authorization: bearer real-test-key"));
        assert!(!raw.contains("leaked"));
        // 协议强制头存在
        assert!(raw.contains("anthropic-version: 2023-06-01"));
    }

    #[test]
    fn default_headers_keep_transport_auth_fields_owned_by_the_adapter() {
        let headers = parse_default_headers(Some(
            r#"{"x-api-key":"leaked","anthropic-version":"old","X-Trace":"trace-1","Content-Type":"text/plain"}"#,
        ));
        assert_eq!(
            headers.get("x-trace").and_then(|v| v.to_str().ok()),
            Some("trace-1")
        );
        assert!(headers.get("x-api-key").is_none());
        assert!(headers.get("anthropic-version").is_none());
        assert!(headers.get("content-type").is_none());
    }

    #[test]
    fn request_headers_keep_custom_fields_and_filter_protected() {
        let headers = parse_request_headers(&serde_json::json!({
            "Authorization": "Bearer leaked",
            "x-api-key": "leaked",
            "anthropic-version": "old",
            "Content-Type": "text/plain",
            "X-Route": "proxy-a",
            "X-Trace": "trace-1"
        }));
        assert_eq!(
            headers.get("x-route").and_then(|v| v.to_str().ok()),
            Some("proxy-a")
        );
        assert_eq!(
            headers.get("x-trace").and_then(|v| v.to_str().ok()),
            Some("trace-1")
        );
        assert!(headers.get("authorization").is_none());
        assert!(headers.get("x-api-key").is_none());
        assert!(headers.get("anthropic-version").is_none());
        assert!(headers.get("content-type").is_none());
    }

    /// B4 令牌整形：密钥自带 "Bearer " 前缀（任意大小写）时剥离，其余原样。
    #[test]
    fn auth_token_strips_pasted_bearer_prefix() {
        assert_eq!(anthropic_auth_token("sk-abc"), "sk-abc");
        assert_eq!(anthropic_auth_token(" Bearer sk-abc "), "sk-abc");
        assert_eq!(anthropic_auth_token("BEARER  sk-abc"), "sk-abc");
        assert_eq!(anthropic_auth_token("bearer"), "bearer");
    }

    #[tokio::test]
    async fn complete_retries_a_transient_server_error() {
        let _guard = mock_lock().lock().await;
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for (status, body) in [
                (503, r#"{"error":{"message":"busy"}}"#),
                (
                    200,
                    r#"{"content":[{"type":"text","text":"recovered"}],"stop_reason":"end_turn","usage":{"input_tokens":1,"output_tokens":1}}"#,
                ),
            ] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = [0u8; 8192];
                let _ = socket.read(&mut request).await.unwrap();
                let response = format!(
                    "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    status,
                    body.len(),
                    body
                );
                socket.write_all(response.as_bytes()).await.unwrap();
            }
        });
        let adapter = AnthropicAdapter::new(&format!("http://{}", address), 2_000, 1);
        let event = adapter.complete(&request(), "test-key").await.unwrap();
        assert!(
            matches!(event, ModelEvent::Completed { text, .. } if text == "recovered")
        );
    }

    #[tokio::test]
    async fn thinking_budget_maps_effort_and_lifts_max_tokens() {
        let client = Client::builder().no_proxy().build().unwrap();
        let base = || ModelRequest {
            model_key: "thinking-model".to_string(),
            messages: vec![ModelMessage {
                role: MessageRole::User,
                parts: vec![ContentPart::Text {
                    text: "hi".to_string(),
                }],
            }],
            max_output_tokens: Some(2048),
            reasoning_effort: Some("high".to_string()),
            ..Default::default()
        };

        let body = build_request_body(&client, &base(), false).await.unwrap();
        assert_eq!(body["thinking"]["type"], "enabled");
        assert_eq!(body["thinking"]["budget_tokens"], 8192);
        assert_eq!(body["max_tokens"], 8192 + 1024);

        // medium 且 max_tokens 已大于 budget 时不提升
        let mut req = base();
        req.reasoning_effort = Some("medium".to_string());
        req.max_output_tokens = Some(8192);
        let body = build_request_body(&client, &req, false).await.unwrap();
        assert_eq!(body["thinking"]["budget_tokens"], 4096);
        assert_eq!(body["max_tokens"], 8192);

        // B5 xhigh / max 新档位
        let mut req = base();
        req.reasoning_effort = Some("xhigh".to_string());
        let body = build_request_body(&client, &req, false).await.unwrap();
        assert_eq!(body["thinking"]["budget_tokens"], 16384);
        assert_eq!(body["max_tokens"], 16384 + 1024);

        let mut req = base();
        req.reasoning_effort = Some("max".to_string());
        let body = build_request_body(&client, &req, false).await.unwrap();
        assert_eq!(body["thinking"]["budget_tokens"], 32768);
        assert_eq!(body["max_tokens"], 32768 + 1024);

        // B1 显式 off 必须发 disabled（不发字段对默认开思考的模型关不掉）
        let mut req = base();
        req.reasoning_effort = Some("off".to_string());
        let body = build_request_body(&client, &req, false).await.unwrap();
        assert_eq!(body["thinking"]["type"], "disabled");
        assert!(body["thinking"].get("budget_tokens").is_none());

        // None 不发 thinking
        let mut req = base();
        req.reasoning_effort = None;
        let body = build_request_body(&client, &req, false).await.unwrap();
        assert!(body.get("thinking").is_none());
    }

    /// B6 prompt 缓存断点：system 转块数组，末个 tool 与末条消息的最后一个
    /// 可缓存块各打一个 ephemeral 断点（总数 ≤ 官方上限 4）；
    /// extra_params.prompt_cache=false 为逃生门，请求体不得含 cache_control。
    #[tokio::test]
    async fn cache_control_breakpoints_follow_prompt_cache_switch() {
        let client = Client::builder().no_proxy().build().unwrap();
        let base = || ModelRequest {
            model_key: "cache-model".to_string(),
            system_prompt: Some("system rules".to_string()),
            messages: vec![ModelMessage {
                role: MessageRole::User,
                parts: vec![ContentPart::Text {
                    text: "hello".to_string(),
                }],
            }],
            tools: vec![
                ToolDefinition {
                    name: "file.list".to_string(),
                    description: "list".to_string(),
                    parameters: json!({"type": "object"}),
                },
                ToolDefinition {
                    name: "file.read".to_string(),
                    description: "read".to_string(),
                    parameters: json!({"type": "object"}),
                },
            ],
            ..Default::default()
        };

        let body = build_request_body(&client, &base(), false).await.unwrap();
        // system 为块数组且带断点
        assert_eq!(body["system"][0]["type"], "text");
        assert_eq!(body["system"][0]["text"], "system rules");
        assert_eq!(body["system"][0]["cache_control"]["type"], "ephemeral");
        // 仅末个 tool 打断点
        let tools = body["tools"].as_array().unwrap();
        assert!(tools[0].get("cache_control").is_none());
        assert_eq!(tools[1]["cache_control"]["type"], "ephemeral");
        // 末条消息最后一个可缓存块打断点
        assert_eq!(
            body["messages"][0]["content"][0]["cache_control"]["type"],
            "ephemeral"
        );
        // 断点总数 ≤ 官方上限 4
        let raw = serde_json::to_string(&body).unwrap();
        assert!(raw.matches("cache_control").count() <= 4);

        // 逃生门：prompt_cache=false 时不含任何 cache_control，system 保持字符串
        let mut req = base();
        req.extra_params = serde_json::json!({"prompt_cache": false});
        let body = build_request_body(&client, &req, false).await.unwrap();
        assert!(!serde_json::to_string(&body).unwrap().contains("cache_control"));
        assert_eq!(body["system"], "system rules");
    }

    /// A Base URL 拼接（实测背书：私有 Anthropic 兼容网关）：
    /// - 裸域名 → 拼完整默认路径；
    /// - 已含 /v1 → 只拼操作段，不得出现 /v1/v1（实测重复拼接 → 404
    ///   {"code":"NOT_FOUND"}）；
    /// - **已含完整 endpoint 路径（用户从参考应用直接复制整条接口地址
    ///   贴进 Base URL）→ 直接使用不再拼接**；
    /// - 尾斜杠/双斜杠/大小写健壮；moonshot 类兼容子路径保留。
    #[test]
    fn endpoint_url_joins_all_base_url_shapes_without_v1_duplication() {
        let plain = request();
        for (base, expected) in [
            (
                "https://api.anthropic.com",
                "https://api.anthropic.com/v1/messages",
            ),
            (
                "https://api.anthropic.com/v1",
                "https://api.anthropic.com/v1/messages",
            ),
            (
                "https://api.anthropic.com/v1/",
                "https://api.anthropic.com/v1/messages",
            ),
            // 用户把完整接口地址贴进 Base URL（实测最高嫌疑形态）
            (
                "https://gateway.example/v1/messages",
                "https://gateway.example/v1/messages",
            ),
            (
                "https://gateway.example/v1/messages/",
                "https://gateway.example/v1/messages",
            ),
            // 大小写不规范也不得重复拼接
            (
                "https://gateway.example/V1/Messages",
                "https://gateway.example/V1/Messages",
            ),
            // moonshot / kimi 的 anthropic 兼容入口
            (
                "https://api.moonshot.cn/anthropic",
                "https://api.moonshot.cn/anthropic/v1/messages",
            ),
            (
                "https://api.moonshot.cn/anthropic/v1",
                "https://api.moonshot.cn/anthropic/v1/messages",
            ),
            // 网关子路径本身以完整路径结尾
            (
                "https://gw.example.test/relay/v1/messages",
                "https://gw.example.test/relay/v1/messages",
            ),
        ] {
            assert_eq!(
                endpoint_url(base, &plain, "/v1/messages"),
                expected,
                "base_url = {base}"
            );
        }
        // 空白自定义路径回退默认路径
        let mut blank = request();
        blank.extra_params = serde_json::json!({"endpoint_path":"  "});
        assert_eq!(
            endpoint_url("https://api.anthropic.com/v1", &blank, "/v1/messages"),
            "https://api.anthropic.com/v1/messages"
        );
        // 自定义路径与 base 完整重合时同样直接使用
        let mut custom = request();
        custom.extra_params = serde_json::json!({"endpoint_path":"/anthropic/v1/messages"});
        assert_eq!(
            endpoint_url(
                "https://api.moonshot.cn/anthropic/v1/messages",
                &custom,
                "/v1/messages"
            ),
            "https://api.moonshot.cn/anthropic/v1/messages"
        );
    }

    /// B 工具调用历史必须序列化为 tool_use block；否则后续 user 消息中的
    /// tool_result 找不到对应 tool_use，Anthropic/kimi 网关直接 400。
    #[tokio::test]
    async fn tool_history_serializes_to_tool_use_blocks() {
        let client = Client::builder().no_proxy().build().unwrap();
        let request = ModelRequest {
            model_key: "anthropic-tools".to_string(),
            messages: vec![
                ModelMessage {
                    role: MessageRole::User,
                    parts: vec![ContentPart::Text {
                        text: "list files".to_string(),
                    }],
                },
                ModelMessage {
                    role: MessageRole::Assistant,
                    parts: vec![
                        ContentPart::Text {
                            text: "listing".to_string(),
                        },
                        ContentPart::ToolCall {
                            id: "toolu_1".to_string(),
                            name: "file.list".to_string(),
                            arguments: json!({"dir": "."}),
                        },
                    ],
                },
                ModelMessage {
                    role: MessageRole::Tool,
                    parts: vec![ContentPart::ToolResult {
                        tool_call_id: "toolu_1".to_string(),
                        content: "a.txt".to_string(),
                        is_error: false,
                    }],
                },
            ],
            ..Default::default()
        };
        let body = build_request_body(&client, &request, false).await.unwrap();
        let assistant_content = body["messages"][1]["content"].as_array().unwrap();
        assert_eq!(assistant_content[0]["type"], "text");
        let tool_use = &assistant_content[1];
        assert_eq!(tool_use["type"], "tool_use", "ToolCall must map to tool_use");
        assert_eq!(tool_use["id"], "toolu_1");
        assert_eq!(tool_use["name"], "file.list");
        assert_eq!(tool_use["input"], json!({"dir": "."}));

        let result_block = &body["messages"][2]["content"][0];
        assert_eq!(result_block["type"], "tool_result");
        assert_eq!(result_block["tool_use_id"], "toolu_1");
        // tool 角色映射为 user
        assert_eq!(body["messages"][2]["role"], "user");
    }

    /// B thinking 关闭时 reasoning-only 的历史 assistant 消息会被跳过为
    /// 空 content——Anthropic 拒绝空 content 消息，必须整条过滤。
    #[tokio::test]
    async fn reasoning_only_history_message_is_dropped_when_thinking_disabled() {
        let client = Client::builder().no_proxy().build().unwrap();
        let request = ModelRequest {
            model_key: "anthropic-history".to_string(),
            messages: vec![
                ModelMessage {
                    role: MessageRole::User,
                    parts: vec![ContentPart::Text {
                        text: "question".to_string(),
                    }],
                },
                // 只有 thinking 内容的 assistant 历史消息
                ModelMessage {
                    role: MessageRole::Assistant,
                    parts: vec![ContentPart::Reasoning {
                        text: "hidden chain".to_string(),
                        signature: None,
                    }],
                },
                ModelMessage {
                    role: MessageRole::User,
                    parts: vec![ContentPart::Text {
                        text: "follow-up".to_string(),
                    }],
                },
            ],
            reasoning_effort: None,
            ..Default::default()
        };
        let body = build_request_body(&client, &request, false).await.unwrap();
        let messages = body["messages"].as_array().unwrap();
        assert_eq!(
            messages.len(),
            2,
            "empty-content assistant message must be dropped, got: {messages:?}"
        );
        assert!(messages
            .iter()
            .all(|message| !message["content"].as_array().unwrap().is_empty()));
    }

    /// B max_tokens 必填保护：max_output_tokens=0 或缺省都必须回退到
    /// 正数默认值（kimi 等网关对 max_tokens<=0 直接 400）。
    #[tokio::test]
    async fn max_tokens_is_always_a_positive_number() {
        let client = Client::builder().no_proxy().build().unwrap();
        let mut req = request();
        req.max_output_tokens = Some(0);
        let body = build_request_body(&client, &req, false).await.unwrap();
        assert!(
            body["max_tokens"].as_u64().unwrap() > 0,
            "max_tokens must never be 0"
        );

        let mut req = request();
        req.max_output_tokens = None;
        let body = build_request_body(&client, &req, false).await.unwrap();
        assert_eq!(body["max_tokens"], 4096);
    }

    /// C SSE 容错（kimi 类兼容网关的常见非标准形态一次覆盖）：
    /// CRLF 事件边界、`data:` 冒号后无空格、`: ping` 注释行、
    /// 以及缺 `event:` 行时按 data.type 兜底分发。
    #[tokio::test]
    async fn stream_tolerates_crlf_no_space_ping_and_missing_event_lines() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 16384];
            let _ = socket.read(&mut request).await.unwrap();
            let sse = concat!(
                "HTTP/1.1 200 OK\r\n",
                "Content-Type: text/event-stream\r\n",
                "Connection: close\r\n",
                "\r\n",
                // 注释心跳行
                ": ping\r\n\r\n",
                // 标准 event + CRLF 边界
                "event: message_start\r\n",
                "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":9}}}\r\n\r\n",
                // 真实网关心跳（实测私有网关流内形态）：
                // event: ping + 数据行 {"type":"ping"}，必须被无害忽略
                "event: ping\r\n",
                "data: {\"type\":\"ping\"}\r\n\r\n",
                // 缺 event: 行 + data: 无空格 → 按 data.type 兜底
                "data:{\"type\":\"content_block_delta\",\"delta\":{\"text\":\"hello \"}}\r\n\r\n",
                "data:{\"type\":\"content_block_delta\",\"delta\":{\"text\":\"kimi\"}}\r\n\r\n",
                "event: message_delta\r\n",
                "data: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":5}}\r\n\r\n",
                "event: message_stop\r\n",
                "data: {\"type\":\"message_stop\"}\r\n\r\n",
            );
            socket.write_all(sse.as_bytes()).await.unwrap();
            let _ = socket.shutdown().await;
        });

        let adapter = AnthropicAdapter::new(&format!("http://{}", address), 2_000, 0);
        let mut receiver = adapter
            .stream(&request(), "test-key", CancellationToken::new())
            .await
            .unwrap();
        let mut text = String::new();
        let mut usage: Option<(u32, u32)> = None;
        let mut finished = false;
        while let Some(event) = receiver.recv().await {
            match event {
                ModelEvent::TextDelta { text: delta } => text.push_str(&delta),
                ModelEvent::Usage {
                    input_tokens,
                    output_tokens,
                    ..
                } => usage = Some((input_tokens, output_tokens)),
                ModelEvent::Error { error } => panic!("tolerant parse must not error: {error:?}"),
                ModelEvent::Finish { .. } => {
                    finished = true;
                    break;
                }
                _ => {}
            }
        }
        assert!(finished, "message_stop must produce Finish");
        assert_eq!(text, "hello kimi");
        assert_eq!(usage, Some((9, 5)));
    }

    /// B2 流式 stop_reason：message_delta.delta.stop_reason 必须映射进
    /// Finish 事件（历史缺陷：流式路径恒为 Stop，工具调用停止无法识别）。
    #[tokio::test]
    async fn stream_maps_message_delta_stop_reason_to_finish_reason() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 16384];
            let _ = socket.read(&mut request).await.unwrap();
            let sse = concat!(
                "HTTP/1.1 200 OK\r\n",
                "Content-Type: text/event-stream\r\n",
                "Connection: close\r\n",
                "\r\n",
                "event: message_start\n",
                "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":3}}}\n\n",
                "event: message_delta\n",
                "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"},\"usage\":{\"output_tokens\":7}}\n\n",
                "event: message_stop\n",
                "data: {\"type\":\"message_stop\"}\n\n",
            );
            socket.write_all(sse.as_bytes()).await.unwrap();
            let _ = socket.shutdown().await;
        });

        let adapter = AnthropicAdapter::new(&format!("http://{}", address), 2_000, 0);
        let mut receiver = adapter
            .stream(&request(), "test-key", CancellationToken::new())
            .await
            .unwrap();
        let mut finish: Option<FinishReason> = None;
        while let Some(event) = receiver.recv().await {
            if let ModelEvent::Finish { finish_reason, .. } = event {
                finish = Some(finish_reason);
                break;
            }
        }
        assert_eq!(finish, Some(FinishReason::ToolCalls));
    }

    /// B3 缓存用量：message_start / message_delta 的 usage 中
    /// cache_read/cache_creation_input_tokens 必须透传到 Usage 事件。
    #[tokio::test]
    async fn stream_reports_cache_usage_tokens() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 16384];
            let _ = socket.read(&mut request).await.unwrap();
            let sse = concat!(
                "HTTP/1.1 200 OK\r\n",
                "Content-Type: text/event-stream\r\n",
                "Connection: close\r\n",
                "\r\n",
                "event: message_start\n",
                "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":9,\"cache_creation_input_tokens\":128}}}\n\n",
                "event: message_delta\n",
                "data: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":5,\"cache_read_input_tokens\":256}}\n\n",
                "event: message_stop\n",
                "data: {\"type\":\"message_stop\"}\n\n",
            );
            socket.write_all(sse.as_bytes()).await.unwrap();
            let _ = socket.shutdown().await;
        });

        let adapter = AnthropicAdapter::new(&format!("http://{}", address), 2_000, 0);
        let mut receiver = adapter
            .stream(&request(), "test-key", CancellationToken::new())
            .await
            .unwrap();
        let mut usage: Option<(u32, u32, Option<u32>, Option<u32>)> = None;
        while let Some(event) = receiver.recv().await {
            match event {
                ModelEvent::Usage {
                    input_tokens,
                    output_tokens,
                    cache_read_tokens,
                    cache_write_tokens,
                } => {
                    usage = Some((
                        input_tokens,
                        output_tokens,
                        cache_read_tokens,
                        cache_write_tokens,
                    ))
                }
                ModelEvent::Finish { .. } => break,
                _ => {}
            }
        }
        assert_eq!(usage, Some((9, 5, Some(256), Some(128))));
    }

    /// C thinking 校验签名经 signature_delta 下发时必须被捕获并随
    /// ThinkingDelta 上抛（历史缺陷：只从 content_block_start 取，
    /// 实际签名在块尾的 signature_delta 里，永远取不到 → 多轮 400）。
    #[tokio::test]
    async fn thinking_signature_delta_is_forwarded() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 16384];
            let _ = socket.read(&mut request).await.unwrap();
            let sse = concat!(
                "HTTP/1.1 200 OK\r\n",
                "Content-Type: text/event-stream\r\n",
                "Connection: close\r\n",
                "\r\n",
                "event: content_block_start\n",
                "data: {\"type\":\"content_block_start\",\"content_block\":{\"type\":\"thinking\"}}\n\n",
                "event: content_block_delta\n",
                "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"pondering\"}}\n\n",
                "event: content_block_delta\n",
                "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"signature_delta\",\"signature\":\"sig-abc123\"}}\n\n",
                "event: message_stop\n",
                "data: {\"type\":\"message_stop\"}\n\n",
            );
            socket.write_all(sse.as_bytes()).await.unwrap();
            let _ = socket.shutdown().await;
        });

        let adapter = AnthropicAdapter::new(&format!("http://{}", address), 2_000, 0);
        let mut receiver = adapter
            .stream(&request(), "test-key", CancellationToken::new())
            .await
            .unwrap();
        let mut thinking_text = String::new();
        let mut signature: Option<String> = None;
        while let Some(event) = receiver.recv().await {
            match event {
                ModelEvent::ThinkingDelta {
                    text,
                    signature: sig,
                } => {
                    thinking_text.push_str(&text);
                    if sig.is_some() {
                        signature = sig;
                    }
                }
                ModelEvent::Finish { .. } => break,
                _ => {}
            }
        }
        assert_eq!(thinking_text, "pondering");
        assert_eq!(signature.as_deref(), Some("sig-abc123"));
    }

    #[tokio::test]
    async fn complete_maps_success_and_rate_limit() {
        let url = mock_response(
            200,
            r#"{"content":[{"type":"text","text":"ok"}],"stop_reason":"end_turn","usage":{"input_tokens":2,"output_tokens":3}}"#,
        )
        .await;
        let adapter = AnthropicAdapter::new(&url, 2_000, 0);
        let event = adapter.complete(&request(), "test-key").await.unwrap();
        assert!(
            matches!(event, ModelEvent::Completed { text, input_tokens: Some(2), output_tokens: Some(3), .. } if text == "ok")
        );

        let url = mock_response(429, r#"{"error":{"message":"slow down"}}"#).await;
        let adapter = AnthropicAdapter::new(&url, 2_000, 0);
        assert!(matches!(
            adapter.complete(&request(), "test-key").await,
            Err(monolith_provider::ProviderError::RateLimit { .. })
        ));
    }

    #[tokio::test]
    async fn messages_body_keeps_base64_image_and_protects_transport_fields() {
        let client = Client::builder().no_proxy().build().unwrap();
        let request = ModelRequest {
            model_key: "protected-anthropic".to_string(),
            stream: true,
            messages: vec![ModelMessage {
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
            extra_params: serde_json::json!({
                "request_overrides": {
                    "model": "wrong",
                    "messages": [],
                    "stream": false,
                    "max_tokens": 1,
                    "temperature": 0.2
                }
            }),
            ..Default::default()
        };
        let body = build_request_body(&client, &request, true).await.unwrap();
        assert_eq!(body["model"], "protected-anthropic");
        assert_eq!(body["stream"], true);
        assert_eq!(body["max_tokens"], 4096);
        assert_eq!(body["temperature"], 0.2);
        assert_eq!(body["messages"][0]["content"][1]["type"], "image");
        assert_eq!(
            body["messages"][0]["content"][1]["source"]["media_type"],
            "image/png"
        );
        assert_eq!(body["messages"][0]["content"][1]["source"]["data"], "abc");
    }

    #[tokio::test]
    async fn stream_cancellation_interrupts_a_hanging_response() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 8192];
            let _ = socket.read(&mut request).await.unwrap();
            socket
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n",
                )
                .await
                .unwrap();
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        });

        let adapter = AnthropicAdapter::new(&format!("http://{}", address), 2_000, 0);
        let cancel = CancellationToken::new();
        let mut receiver = adapter
            .stream(&request(), "test-key", cancel.clone())
            .await
            .unwrap();
        assert!(matches!(
            receiver.recv().await,
            Some(ModelEvent::Start { .. })
        ));
        cancel.cancel();
        let event = tokio::time::timeout(std::time::Duration::from_secs(2), receiver.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(
            event,
            ModelEvent::Error { error }
                if error.kind == monolith_protocol::model::ProviderErrorKind::Cancelled
        ));
    }

    #[tokio::test]
    async fn complete_cancellation_interrupts_a_hanging_response() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 8192];
            let _ = socket.read(&mut request).await.unwrap();
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        });

        let adapter = AnthropicAdapter::new(&format!("http://{}", address), 2_000, 0);
        let cancel = CancellationToken::new();
        let task_cancel = cancel.clone();
        let task = tokio::spawn(async move {
            adapter
                .complete_with_cancel(&request(), "test-key", task_cancel)
                .await
        });
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        cancel.cancel();
        let result = tokio::time::timeout(std::time::Duration::from_secs(2), task)
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(
            result,
            Err(monolith_provider::ProviderError::Cancelled)
        ));
    }

    #[test]
    fn rejects_private_and_loopback_addresses() {
        assert!(monolith_security::is_forbidden_ip(
            "127.0.0.1".parse().unwrap()
        ));
        assert!(monolith_security::is_forbidden_ip(
            "10.0.0.2".parse().unwrap()
        ));
        assert!(monolith_security::is_forbidden_ip("::1".parse().unwrap()));
        assert!(!monolith_security::is_forbidden_ip(
            "93.184.216.34".parse().unwrap()
        ));
    }
}
